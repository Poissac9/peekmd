//! Native Markdown preview: `peekmd_md` blocks rendered as GPUI elements inside a virtualized
//! `list()`, so only blocks on screen are laid out. No HTML, no webview.

use crate::editor::{Copy, DocEnd, DocStart, MoveDown, MoveUp, PageDown, PageUp, Paste, SelectAll};
use crate::icons::icon_path;
use crate::menu;
use crate::theme::Theme;
use gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, EventEmitter, FocusHandle, FontStyle, FontWeight, Hsla,
    InteractiveText, KeyBinding, ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Pixels, Point, SharedString, StrikethroughStyle, StyledText, TextLayout, TextRun, UnderlineStyle,
    Window, div, font, img, list, point, prelude::*, px, svg,
};
use std::cell::RefCell;
use std::rc::Rc;
use peekmd_core::highlight::{self, Lang, Spans};
use peekmd_md::{Align, Block, BlockKind, Callout, Inline, ListMarker, MdDoc, Style};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum PreviewEvent {
    /// The user scrolled the preview: first visible block's first source line.
    ScrolledToLine(f64),
    /// Scrolled with the keyboard or the outline: the editor follows even when the mouse is
    /// elsewhere.
    KeyScrolled(f64),
    ToggleTask(Range<usize>),
    OpenLink(String),
    /// A short status message for the toast.
    Notice(String),
    /// Paste from the menu: the workspace adds it at the end of the document.
    Paste,
}

/// Keys for the viewer (its own context, so they don't reach the hidden editor).
pub fn bind_keys(cx: &mut App) {
    let c = Some("Preview");
    cx.bind_keys([
        // handled by the workspace: opens the split view and pastes at the end
        KeyBinding::new(&crate::keys::k("ctrl-v"), Paste, c),
        KeyBinding::new("up", MoveUp, c),
        KeyBinding::new("down", MoveDown, c),
        KeyBinding::new("pageup", PageUp, c),
        KeyBinding::new("pagedown", PageDown, c),
        KeyBinding::new("shift-space", PageUp, c),
        KeyBinding::new("space", PageDown, c),
        KeyBinding::new("home", DocStart, c),
        KeyBinding::new("end", DocEnd, c),
        KeyBinding::new(&crate::keys::k("ctrl-home"), DocStart, c),
        KeyBinding::new(&crate::keys::k("ctrl-end"), DocEnd, c),
        KeyBinding::new(&crate::keys::k("ctrl-c"), Copy, c),
        KeyBinding::new(&crate::keys::k("ctrl-insert"), Copy, c),
        KeyBinding::new(&crate::keys::k("ctrl-a"), SelectAll, c),
    ]);
}

/// A place in the rendered text: block, text unit inside it (a table cell, or 0), byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPos {
    pub block: usize,
    pub unit: u32,
    pub ix: usize,
}

/// One piece of text drawn this frame, for hit-testing (selection, links under the mouse).
struct Unit {
    key: (usize, u32),
    layout: TextLayout,
    links: Vec<(Range<usize>, String)>,
}

type Registry = Rc<RefCell<Vec<Unit>>>;

struct MenuState {
    pos: Point<Pixels>,
    link: Option<String>,
    image: Option<String>,
}

const LINE_STEP: f32 = 40.;

pub struct Preview {
    pub doc: Arc<MdDoc>,
    pub list: ListState,
    /// a parsed document has been set at least once
    pub parsed: bool,
    pub version: u64,
    pub base_dir: Option<PathBuf>,
    pub theme: Theme,
    auto: Option<crate::autoscroll::AutoScroll>,
    pub ui_font: SharedString,
    pub code_font: SharedString,
    pub zen: bool,
    pub font_scale: f32,
    /// set while we scroll programmatically, so the scroll handler doesn't echo it back
    pub suppress_echo: bool,
    /// scroll position to put back once the document is parsed (a reopened file)
    pub restore_line: Option<f64>,
    /// text selection to put back once the document is parsed
    pub restore_sel: Option<crate::session::ViewSel>,
    pub hovered: bool,
    sbar: std::rc::Rc<std::cell::RefCell<crate::scrollbar::OverlayState>>,
    /// web images being downloaded (see `remote_image_path`)
    fetching: std::collections::HashSet<String>,
    pub remote_images: bool,
    pub focus: FocusHandle,
    reg: Registry,
    /// (anchor, head)
    sel: Option<(TextPos, TextPos)>,
    dragging: bool,
    menu: Option<MenuState>,
    /// set by an image's right-click handler, read by the preview's (which runs after it)
    pending_image: Option<String>,
    outline_hover: bool,
    /// closes the outline card a moment after the mouse leaves (crossing its edge or a gap
    /// between dashes must not make it blink)
    outline_close: Option<gpui::Task<()>>,
    /// the floating outline on the right edge
    pub show_outline: bool,
}

/// Above this many blocks the preview lays out only what is on screen.
const MEASURE_ALL_MAX_BLOCKS: usize = 3000;
/// Tallest an image is shown in the preview.
const IMAGE_MAX_H: f32 = 520.;

impl EventEmitter<PreviewEvent> for Preview {}

impl Preview {
    pub fn new(theme: Theme, ui_font: SharedString, code_font: SharedString, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(600.));
        let weak = cx.weak_entity();
        list.set_scroll_handler(move |_ev, _window, cx| {
            // The list is still borrowed while it calls this; read its position afterwards.
            let weak = weak.clone();
            cx.defer(move |cx| {
                weak.update(cx, |p, cx| {
                    if p.suppress_echo {
                        p.suppress_echo = false;
                        return;
                    }
                    if let Some(line) = p.top_line_f() {
                        cx.emit(PreviewEvent::ScrolledToLine(line));
                    }
                })
                .ok();
            });
        });
        Preview {
            doc: Arc::new(MdDoc::default()),
            list,
            version: 0,
            parsed: false,
            base_dir: None,
            theme,
            auto: None,
            ui_font,
            code_font,
            zen: false,
            font_scale: 1.0,
            suppress_echo: false,
            restore_line: None,
            restore_sel: None,
            hovered: false,
            sbar: Default::default(),
            fetching: Default::default(),
            remote_images: true,
            focus: cx.focus_handle(),
            reg: Default::default(),
            sel: None,
            dragging: false,
            menu: None,
            pending_image: None,
            outline_hover: false,
            outline_close: None,
            show_outline: true,
        }
    }

    /// `diff` is `changed_blocks(current, doc)` computed off the UI thread; it is only trusted
    /// if `based_on` is still the document on screen.
    pub fn set_doc(&mut self, doc: Arc<MdDoc>, version: u64, diff: Option<(Arc<MdDoc>, (usize, usize, usize))>, cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        let old = self.list.logical_scroll_top();
        let new_len = doc.blocks.len();
        // Re-measure only the blocks the edit touched; the list keeps the scroll position
        // and the cached heights of everything else.
        let (prefix, old_n, new_n) = match diff {
            Some((based_on, d)) if Arc::ptr_eq(&based_on, &self.doc) => d,
            _ => (0, self.doc.blocks.len(), new_len),
        };
        // Freeing a big block list takes milliseconds; do it on a worker.
        let prev = std::mem::replace(&mut self.doc, doc);
        cx.background_spawn(async move { drop(prev) }).detach();
        self.version = version;
        self.parsed = true;
        if old_n > 0 || new_n > 0 {
            self.splice_keep_top(prefix..prefix + old_n, new_n);
        }
        if old.item_ix >= new_len {
            self.suppress_echo = true;
            self.list.scroll_to(ListOffset { item_ix: new_len.saturating_sub(1), offset_in_item: px(0.) });
        }
        if let Some(line) = self.restore_line.take() {
            if new_len > 0 {
                self.scroll_to_line_f(line, false, cx);
            }
        }
        if let Some(s) = self.restore_sel.take() {
            self.apply_sel(s);
        }
        crate::bench::note("preview_set_doc_ms", t.elapsed().as_secs_f64() * 1000.0);
        self.fetch_remote_images(cx);
        cx.notify();
    }

    /// `ListState::splice` moves the scroll anchor past anything inserted at or before it,
    /// so replacing the blocks under the top of the view (or loading a document into an
    /// empty list) jumped to the end. Keep the anchor on the same index instead.
    fn splice_keep_top(&mut self, range: std::ops::Range<usize>, new_n: usize) {
        let top = self.list.logical_scroll_top();
        self.list.splice(range.clone(), new_n);
        // Measure every block of normal-sized documents up front so the scrollbar thumb
        // tracks pixels exactly; huge documents fall back to the scrollbar's estimate.
        if self.list.item_count() <= MEASURE_ALL_MAX_BLOCKS {
            self.list.measure_unmeasured();
        }
        if top.item_ix >= range.start && top.item_ix < range.end.max(range.start + 1) {
            let n = self.list.item_count();
            let ix = top.item_ix.min(n.saturating_sub(1));
            let off = if ix == top.item_ix && range.len() == new_n { top.offset_in_item } else { px(0.) };
            self.suppress_echo = true;
            self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: off });
        }
    }

    /// Download web images the document links that aren't cached yet, two at a time, and
    /// re-measure their blocks when each arrives.
    fn fetch_remote_images(&mut self, cx: &mut Context<Self>) {
        if !self.remote_images {
            return;
        }
        let mut todo = Vec::new();
        for b in self.doc.blocks.iter() {
            if let BlockKind::Image { url, .. } = &b.kind {
                if is_remote(url) && !self.fetching.contains(url) {
                    if let Some(p) = remote_image_path(url) {
                        if !p.exists() {
                            self.fetching.insert(url.clone());
                            todo.push((url.clone(), p));
                        }
                    }
                }
            }
        }
        if todo.is_empty() {
            return;
        }
        let todo = std::sync::Arc::new(std::sync::Mutex::new(todo));
        for _ in 0..2 {
            let todo = todo.clone();
            cx.spawn(async move |this, cx| loop {
                let Some((url, path)) = todo.lock().unwrap().pop() else { break };
                let p2 = path.clone();
                let u2 = url.clone();
                let ok = cx.background_spawn(async move {
                    if let Some(dir) = p2.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    peekmd_win::net::download(&u2, &p2).is_ok()
                }).await;
                let alive = this.update(cx, |p, cx| {
                    if ok {
                        p.fetching.remove(&url);
                        // the block grows from a one-line placeholder to the picture
                        let ixs: Vec<usize> = p.doc.blocks.iter().enumerate().filter(|(_, b)| matches!(&b.kind, BlockKind::Image { url: u, .. } if *u == url)).map(|(i, _)| i).collect();
                        for i in ixs {
                            p.splice_keep_top(i..i + 1, 1);
                        }
                    }
                    // failures stay in `fetching`, so they aren't retried every edit
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }).detach();
        }
    }

    /// Follow the editor: put fractional source line `line` at the top, moving through tall
    /// blocks in proportion (a long code block scrolls smoothly instead of jumping). `show`
    /// flashes this pane's scrollbar, which stands for both panes in split view.
    pub fn scroll_to_line_f(&mut self, line: f64, show: bool, cx: &mut Context<Self>) {
        if self.doc.blocks.is_empty() {
            return;
        }
        let l = line.max(0.0).floor() as usize;
        let ix = self.doc.block_for_line(l);
        let b = &self.doc.blocks[ix];
        let span = (b.lines.1 + 1).saturating_sub(b.lines.0).max(1) as f64;
        let frac = ((line - b.lines.0 as f64) / span).clamp(0.0, 1.0) as f32;
        let off = self.list.item_height(ix).map(|h| h * frac).unwrap_or(px(0.));
        let cur = self.list.logical_scroll_top();
        if cur.item_ix == ix && (cur.offset_in_item - off).abs() < px(0.5) {
            return;
        }
        self.suppress_echo = true;
        self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: off });
        if show {
            self.sbar.borrow_mut().show(cx.entity_id(), cx);
        }
        cx.notify();
    }

    /// The top of the view as a fractional source line.
    pub fn top_line_f(&self) -> Option<f64> {
        let top = self.list.logical_scroll_top();
        let b = self.doc.blocks.get(top.item_ix)?;
        let span = (b.lines.1 + 1).saturating_sub(b.lines.0).max(1) as f64;
        let frac = match self.list.item_height(top.item_ix) {
            Some(h) if h > px(0.) => (f32::from(top.offset_in_item) / f32::from(h)).clamp(0.0, 0.999) as f64,
            _ => 0.0,
        };
        Some(b.lines.0 as f64 + frac * span)
    }

    /// Scroll position to save: the one still waiting to be restored, else the current one.
    /// The text selection, for remembering it with the file.
    pub fn saved_sel(&self) -> Option<crate::session::ViewSel> {
        if let Some(s) = self.restore_sel {
            return Some(s);
        }
        let (a, h) = self.sel?;
        if a == h {
            return None;
        }
        Some([a.block, a.unit as usize, a.ix, h.block, h.unit as usize, h.ix])
    }

    /// Select again a remembered range, if it still fits the document.
    pub fn apply_sel(&mut self, s: crate::session::ViewSel) {
        let n = self.doc.blocks.len();
        if s[0] < n && s[3] < n {
            let a = TextPos { block: s[0], unit: s[1] as u32, ix: s[2] };
            let h = TextPos { block: s[3], unit: s[4] as u32, ix: s[5] };
            let fits = |p: &TextPos| unit_texts(&self.doc.blocks[p.block]).iter().any(|(u, t)| *u == p.unit && p.ix <= t.len() && t.is_char_boundary(p.ix));
            if fits(&a) && fits(&h) {
                self.sel = Some((a, h));
            }
        }
    }

    pub fn saved_line(&self) -> Option<f64> {
        self.restore_line.or_else(|| self.top_line_f())
    }

    pub fn scroll_to_block(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.suppress_echo = true;
        self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
        cx.notify();
    }

    // ------------------------------------------------------------ keyboard scrolling

    fn scroll_px(&mut self, dy: f32, cx: &mut Context<Self>) {
        self.list.scroll_by(px(dy));
        self.after_key_scroll(cx);
    }

    fn after_key_scroll(&mut self, cx: &mut Context<Self>) {
        self.suppress_echo = true;
        if let Some(line) = self.top_line_f() {
            cx.emit(PreviewEvent::KeyScrolled(line));
        }
        self.sbar.borrow_mut().show(cx.entity_id(), cx);
        cx.notify();
    }

    fn page(&self) -> f32 {
        let h = f32::from(self.list.viewport_bounds().size.height);
        if h > 100. { h * 0.9 } else { 600. }
    }

    // ------------------------------------------------------------ selection

    fn ordered(&self) -> Option<(TextPos, TextPos)> {
        self.sel.map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
    }

    pub fn has_selection(&self) -> bool {
        self.ordered().is_some_and(|(a, b)| a < b)
    }

    /// The selected text, read from the document (so it works for blocks scrolled away):
    /// blocks on separate lines, table cells split by tabs.
    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.ordered() else { return String::new() };
        let mut out = String::new();
        let mut prev: Option<(usize, u32)> = None;
        let last = b.block.min(self.doc.blocks.len().saturating_sub(1));
        for blk in a.block..=last {
            let Some(block) = self.doc.blocks.get(blk) else { break };
            let cols = match &block.kind {
                BlockKind::Table { header, .. } => header.len().max(1) as u32,
                _ => 1,
            };
            for (u, text) in unit_texts(block) {
                let key = (blk, u);
                if key < (a.block, a.unit) || key > (b.block, b.unit) {
                    continue;
                }
                let s = if key == (a.block, a.unit) { a.ix.min(text.len()) } else { 0 };
                let e = if key == (b.block, b.unit) { b.ix.min(text.len()) } else { text.len() };
                if let Some(p) = prev {
                    out.push(if p.0 == blk && p.1 / cols == u / cols { '\t' } else { '\n' });
                }
                if let Some(t) = text.get(s..e.max(s)) {
                    out.push_str(t);
                }
                prev = Some(key);
            }
        }
        out
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if self.has_selection() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.selected_text()));
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.doc.blocks.len().checked_sub(1) else { return };
        // up to the end of the last block that has text
        let end = (0..=last)
            .rev()
            .find_map(|i| unit_texts(&self.doc.blocks[i]).pop().map(|(u, t)| TextPos { block: i, unit: u, ix: t.len() }));
        if let Some(end) = end {
            self.sel = Some((TextPos { block: 0, unit: 0, ix: 0 }, end));
            cx.notify();
        }
    }

    fn unit_text(&self, key: (usize, u32)) -> Option<String> {
        unit_texts(self.doc.blocks.get(key.0)?).into_iter().find(|(u, _)| *u == key.1).map(|(_, t)| t)
    }

    /// The text position nearest to window point `p` among the text drawn this frame.
    fn hit(&self, p: Point<Pixels>) -> Option<TextPos> {
        let reg = self.reg.borrow();
        let mut best: Option<(f32, TextPos)> = None;
        for u in reg.iter().rev() {
            let Some(b) = u.layout.try_bounds() else { continue };
            let len = u.layout.len();
            let (dist, ix) = if p.y < b.top() {
                (f32::from(b.top() - p.y), 0)
            } else if p.y > b.bottom() {
                (f32::from(p.y - b.bottom()), len)
            } else {
                let dx = if p.x < b.left() { b.left() - p.x } else if p.x > b.right() { p.x - b.right() } else { px(0.) };
                let q = point(p.x.clamp(b.left(), b.right()), p.y);
                let ix = match u.layout.index_for_position(q) {
                    Ok(i) | Err(i) => i,
                };
                (f32::from(dx) * 0.0001, ix)
            };
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, TextPos { block: u.key.0, unit: u.key.1, ix: ix.min(len) }));
            }
        }
        best.map(|(_, t)| t)
    }

    /// The link under window point `p`, if any.
    fn link_at(&self, p: Point<Pixels>) -> Option<String> {
        let reg = self.reg.borrow();
        for u in reg.iter().rev() {
            let Some(b) = u.layout.try_bounds() else { continue };
            if u.links.is_empty() || !b.contains(&p) {
                continue;
            }
            if let Ok(ix) = u.layout.index_for_position(p) {
                return u.links.iter().find(|(r, _)| r.contains(&ix)).map(|(_, l)| l.clone());
            }
        }
        None
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.menu = None;
        let Some(pos) = self.hit(ev.position) else {
            self.sel = None;
            cx.notify();
            return;
        };
        match ev.click_count {
            2 => {
                let text = self.unit_text((pos.block, pos.unit)).unwrap_or_default();
                let (s, e) = word_at(&text, pos.ix);
                self.sel = Some((TextPos { ix: s, ..pos }, TextPos { ix: e, ..pos }));
            }
            n if n >= 3 => {
                let len = self.unit_text((pos.block, pos.unit)).map(|t| t.len()).unwrap_or(0);
                self.sel = Some((TextPos { ix: 0, ..pos }, TextPos { ix: len, ..pos }));
            }
            _ => match (ev.modifiers.shift, self.sel) {
                (true, Some((a, _))) => self.sel = Some((a, pos)),
                _ => self.sel = Some((pos, pos)),
            },
        }
        self.dragging = ev.click_count <= 1;
        cx.notify();
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        if let (Some(h), Some((a, old))) = (self.hit(ev.position), self.sel) {
            if h != old {
                self.sel = Some((a, h));
                cx.notify();
            }
        }
    }

    fn right_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let link = self.link_at(ev.position);
        let image = self.pending_image.take();
        // a right-click outside the selection drops it, like a browser
        if let (Some(p), Some((a, b))) = (self.hit(ev.position), self.ordered()) {
            if a < b && (p < a || p > b) {
                self.sel = None;
            }
        }
        self.menu = Some(MenuState { pos: ev.position, link, image });
        cx.notify();
    }

    fn copy_image(&self, url: String, cx: &mut Context<Self>) {
        let Some(path) = resolve_image(&self.base_dir, &url) else {
            cx.emit(PreviewEvent::Notice("This image can't be copied".into()));
            return;
        };
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let im = image::ImageReader::open(&path)
                        .map_err(|e| e.to_string())?
                        .with_guessed_format()
                        .map_err(|e| e.to_string())?
                        .decode()
                        .map_err(|e| e.to_string())?;
                    let rgba = im.to_rgba8();
                    let mut png = Vec::new();
                    image::DynamicImage::ImageRgba8(rgba.clone())
                        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                        .map_err(|e| e.to_string())?;
                    peekmd_win::clipboard::set_image(rgba.width(), rgba.height(), rgba.as_raw(), &png)
                })
                .await;
            this.update(cx, |_, cx| {
                cx.emit(PreviewEvent::Notice(match r {
                    Ok(()) => "Image copied".into(),
                    Err(e) => format!("Couldn't copy the image: {e}"),
                }))
            })
            .ok();
        })
        .detach();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.emit(PreviewEvent::Paste);
        cx.notify();
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let w = cx.weak_entity();
        let has_sel = self.has_selection();
        let can_paste = cx.read_from_clipboard().is_some() || gpui::peekmd_clipboard::has_image_or_files();
        let on = |f: fn(&mut Preview, &mut Context<Preview>)| {
            let w = w.clone();
            move |_: &mut Window, cx: &mut App| {
                w.update(cx, |p, cx| f(p, cx)).ok();
            }
        };
        let mut entries = vec![
            menu::Entry::Icons(vec![
                menu::icon_button("scissors", false, |_, _| {}),
                menu::icon_button("copy", has_sel, on(|p, cx| p.copy(cx))),
                menu::icon_button("paste", can_paste, on(|p, cx| p.paste(cx))),
                menu::icon_button("select-all", true, on(|p, cx| p.select_all(cx))),
                menu::icon_button("trash", false, |_, _| {}),
            ]),
            menu::Entry::Separator,
        ];
        if let Some(link) = m.link.clone() {
            let (w1, l1) = (w.clone(), link.clone());
            entries.push(menu::item("external", "Open link", "", true, move |_, cx| {
                let l = l1.clone();
                w1.update(cx, |_, cx| cx.emit(PreviewEvent::OpenLink(l))).ok();
            }));
            entries.push(menu::item("link", "Copy link", "", true, move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(link.clone()))));
            entries.push(menu::Entry::Separator);
        }
        if let Some(url) = m.image.clone() {
            let (w1, u1) = (w.clone(), url.clone());
            entries.push(menu::item("image", "Open image", "", true, move |_, cx| {
                let u = u1.clone();
                w1.update(cx, |_, cx| cx.emit(PreviewEvent::OpenLink(u))).ok();
            }));
            let (w2, u2) = (w.clone(), url.clone());
            entries.push(menu::item("image-copy", "Copy image", "", true, move |_, cx| {
                let u = u2.clone();
                w2.update(cx, |p, cx| p.copy_image(u, cx)).ok();
            }));
            entries.push(menu::item("link", "Copy image address", "", true, move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))));
            entries.push(menu::Entry::Separator);
        }
        entries.push(menu::item("copy", "Copy", "Ctrl+C", has_sel, on(|p, cx| p.copy(cx))));
        entries.push(menu::item("paste", "Paste at the end", "Ctrl+V", can_paste, on(|p, cx| p.paste(cx))));
        entries.push(menu::item("select-all", "Select all", "Ctrl+A", true, on(|p, cx| p.select_all(cx))));
        entries.push(menu::item("undo", "Undo", "Ctrl+Z", false, |_, _| {}));
        let dismiss: menu::Handler = Rc::new(move |_, cx| {
            w.update(cx, |p, cx| {
                p.menu = None;
                cx.notify();
            })
            .ok();
        });
        Some(menu::render("preview-menu", &self.theme, m.pos, 250., entries, dismiss))
    }

    // ------------------------------------------------------------ floating outline

    fn set_outline_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.outline_close = None;
            if !self.outline_hover {
                self.outline_hover = true;
                cx.notify();
            }
            return;
        }
        if !self.outline_hover || self.outline_close.is_some() {
            return;
        }
        self.outline_close = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
            this.update(cx, |p, cx| {
                p.outline_close = None;
                p.outline_hover = false;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Dashes on the right edge, one per heading (the current section in the accent colour);
    /// hovering them opens the outline card, and a click jumps to the heading.
    fn render_outline(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toc = &self.doc.toc;
        if !self.show_outline || toc.len() < 2 {
            return None;
        }
        let t = &self.theme;
        let top = self.list.logical_scroll_top().item_ix;
        let cur = toc.iter().rposition(|e| e.block <= top).unwrap_or(0);
        let min_level = toc.iter().map(|e| e.level).min().unwrap_or(1);
        let dash_w = |level: u8| [18., 14., 11., 8., 6., 6.][(level.saturating_sub(min_level) as usize).min(5)];
        let body: AnyElement = if !self.outline_hover {
            let (start, n) = if toc.len() <= 32 { (0, toc.len()) } else { (cur.saturating_sub(16).min(toc.len() - 32), 32) };
            let mut rail = div().flex().flex_col().items_end().gap(px(9.)).py(px(10.)).px(px(6.));
            for (i, e) in toc.iter().enumerate().skip(start).take(n) {
                rail = rail.child(div().w(px(dash_w(e.level))).h(px(2.)).rounded(px(1.)).bg(if i == cur { t.accent } else { t.text_faint }));
            }
            rail.into_any_element()
        } else {
            let mut panel = div()
                .id("outline-panel")
                .w(px(280.))
                .max_h(px((f32::from(self.list.viewport_bounds().size.height) * 0.7).max(200.)))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.tab_border)
                .shadow_lg()
                .p(px(6.));
            for (i, e) in toc.iter().enumerate() {
                let block = e.block;
                let indent = 12. * e.level.saturating_sub(min_level) as f32;
                panel = panel.child(
                    div()
                        .id(("outline-row", i))
                        .h(px(30.))
                        .flex_none()
                        .pl(px(10. + indent))
                        .pr(px(10.))
                        .rounded(px(7.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .text_size(px(13.5))
                        .text_color(if i == cur { t.text } else { t.text_muted })
                        .when(i == cur, |d| d.font_weight(FontWeight::MEDIUM))
                        .hover(|s| s.bg(t.chrome_hover).text_color(t.text))
                        .active(|s| s.bg(t.sel_item_bg))
                        .cursor_pointer()
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.scroll_to_block(block, cx);
                            if let Some(line) = p.top_line_f() {
                                cx.emit(PreviewEvent::KeyScrolled(line));
                            }
                        }))
                        .child(div().flex_1().min_w(px(0.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(SharedString::from(e.title.clone())))
                        .child(div().flex_none().w(px(dash_w(e.level))).h(px(2.)).rounded(px(1.)).bg(if i == cur { t.accent } else { t.text_faint })),
                );
            }
            panel.into_any_element()
        };
        Some(
            div()
                .absolute()
                .top_0()
                .right(px(16.))
                .h_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_end()
                .child(
                    div()
                        .id("outline")
                        // one hitbox for rail and card: blocks the text behind it, and nothing
                        // inside it can take the hover away
                        .occlude()
                        .on_hover(cx.listener(|p, h: &bool, _, cx| p.set_outline_hover(*h, cx)))
                        .child(body),
                )
                .into_any_element(),
        )
    }

}

fn word_at(text: &str, ix: usize) -> (usize, usize) {
    let mut ix = ix.min(text.len());
    while !text.is_char_boundary(ix) {
        ix -= 1;
    }
    let is_w = |c: char| c.is_alphanumeric() || c == '_';
    let mut s = ix;
    while let Some(c) = text[..s].chars().next_back().filter(|c| is_w(*c)) {
        s -= c.len_utf8();
    }
    let mut e = ix;
    while let Some(c) = text[e..].chars().next().filter(|c| is_w(*c)) {
        e += c.len_utf8();
    }
    (s, e)
}

/// What a code block shows: tabs as four spaces, no carriage returns.
fn code_display(text: &str) -> String {
    text.split('\n').map(|l| l.trim_end_matches('\r').replace('\t', "    ")).collect::<Vec<_>>().join("\n")
}

/// The selectable text units of a block, in reading order, as rendered.
fn unit_texts(block: &Block) -> Vec<(u32, String)> {
    match &block.kind {
        BlockKind::Heading { text, .. } | BlockKind::Paragraph(text) | BlockKind::ListItem { text, .. } | BlockKind::FootnoteDef { text, .. } => {
            vec![(0, text.text.clone())]
        }
        BlockKind::Code { text, .. } => vec![(0, code_display(text))],
        BlockKind::Html(h) | BlockKind::FrontMatter(h) => vec![(0, h.clone())],
        BlockKind::Table { header, rows, .. } => {
            let cols = header.len().max(1);
            let mut v: Vec<(u32, String)> = header.iter().enumerate().map(|(c, h)| (c as u32, h.text.clone())).collect();
            for (r, row) in rows.iter().enumerate() {
                for c in 0..cols {
                    v.push((((r + 1) * cols + c) as u32, row.get(c).map(|i| i.text.clone()).unwrap_or_default()));
                }
            }
            v
        }
        _ => vec![],
    }
}

/// Paint `s..e` of the runs with the selection background.
fn split_runs(runs: Vec<TextRun>, s: usize, e: usize, bg: Hsla) -> Vec<TextRun> {
    let mut out = Vec::with_capacity(runs.len() + 2);
    let mut pos = 0;
    for r in runs {
        let (a, b) = (pos, pos + r.len);
        pos = b;
        let cuts = [a, s.clamp(a, b), e.clamp(a, b), b];
        for k in 0..3 {
            let (x, y) = (cuts[k], cuts[k + 1]);
            if y > x {
                let mut piece = r.clone();
                piece.len = y - x;
                if k == 1 {
                    piece.background_color = Some(bg);
                }
                out.push(piece);
            }
        }
    }
    out
}

fn is_remote(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Disk cache location for a web image: `%LOCALAPPDATA%\PeekMD\images\<hash>.img`
/// (format is sniffed from the bytes when decoding).
pub fn remote_image_path(url: &str) -> Option<PathBuf> {
    // FNV-1a 64: stable across runs and builds, unlike std's hasher
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Some(crate::settings::state_dir().join("images").join(format!("{h:016x}.img")))
}

pub fn resolve_image(base_dir: &Option<PathBuf>, url: &str) -> Option<PathBuf> {
    if is_remote(url) {
        return remote_image_path(url);
    }
    if url.starts_with("data:") {
        return None;
    }
    let u = url.split(['?', '#']).next().unwrap_or(url);
    let u = u.strip_prefix("file:///").unwrap_or(u);
    let p = PathBuf::from(percent_decode(u));
    Some(if p.is_absolute() { p } else { base_dir.clone().unwrap_or_default().join(p) })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct Ctx {
    theme: Theme,
    ui_font: SharedString,
    code_font: SharedString,
    scale: f32,
    /// ordered selection
    sel: Option<(TextPos, TextPos)>,
    sel_bg: Hsla,
    reg: Registry,
}

impl Ctx {
    fn highlight(&self, key: (usize, u32), len: usize, runs: &mut Vec<TextRun>) {
        let Some((a, b)) = self.sel else { return };
        let (ak, bk) = ((a.block, a.unit), (b.block, b.unit));
        if key < ak || key > bk {
            return;
        }
        let s = if key == ak { a.ix.min(len) } else { 0 };
        let e = if key == bk { b.ix.min(len) } else { len };
        if s < e {
            *runs = split_runs(std::mem::take(runs), s, e, self.sel_bg);
        }
    }

    fn register(&self, key: (usize, u32), layout: &TextLayout, links: Vec<(Range<usize>, String)>) {
        self.reg.borrow_mut().push(Unit { key, layout: layout.clone(), links });
    }

    fn runs(&self, inl: &Inline, size_bold: bool) -> (SharedString, Vec<TextRun>, Vec<(Range<usize>, usize)>) {
        let mut runs = Vec::with_capacity(inl.spans.len() + 1);
        let mut links = Vec::new();
        let base = font(self.ui_font.clone());
        let mut pos = 0;
        for s in &inl.spans {
            if s.range.start > pos {
                runs.push(TextRun { len: s.range.start - pos, font: base.clone(), color: self.theme.md_text.into(), background_color: None, underline: None, strikethrough: None });
            }
            let mut f = if s.style.has(Style::CODE) || s.style.has(Style::MATH) { font(self.code_font.clone()) } else { base.clone() };
            if s.style.has(Style::BOLD) || size_bold {
                f.weight = FontWeight::BOLD;
            }
            if s.style.has(Style::ITALIC) {
                f.style = FontStyle::Italic;
            }
            let is_link = s.style.has(Style::LINK);
            let color = if is_link {
                self.theme.md_link
            } else if s.style.has(Style::MATH) {
                self.theme.syn.number
            } else if s.style.has(Style::SUP) {
                self.theme.md_link
            } else {
                self.theme.md_text
            };
            runs.push(TextRun {
                len: s.range.len(),
                font: f,
                color: color.into(),
                background_color: if s.style.has(Style::CODE) { Some(self.theme.md_code_inline_bg.into()) } else { None },
                underline: if is_link { Some(UnderlineStyle { color: None, thickness: px(1.), wavy: false }) } else { None },
                strikethrough: if s.style.has(Style::STRIKE) { Some(StrikethroughStyle { color: None, thickness: px(1.) }) } else { None },
            });
            if let (true, Some(l)) = (is_link, s.link) {
                links.push((s.range.clone(), l));
            }
            pos = s.range.end;
        }
        if pos < inl.text.len() {
            runs.push(TextRun { len: inl.text.len() - pos, font: base, color: self.theme.md_text.into(), background_color: None, underline: None, strikethrough: None });
        }
        (SharedString::from(inl.text.clone()), runs, links)
    }

    fn inline(&self, id: ElementId, key: (usize, u32), inl: &Inline, bold: bool, entity: &gpui::WeakEntity<Preview>) -> AnyElement {
        let (text, mut runs, links) = self.runs(inl, bold);
        if runs.is_empty() {
            runs.push(TextRun { len: text.len(), font: font(self.ui_font.clone()), color: self.theme.md_text.into(), background_color: None, underline: None, strikethrough: None });
        }
        self.highlight(key, text.len(), &mut runs);
        let styled = StyledText::new(text).with_runs(runs);
        let ranges: Vec<Range<usize>> = links.iter().map(|(r, _)| r.clone()).collect();
        let urls: Vec<String> = links.iter().map(|(_, l)| inl.links.get(*l).cloned().unwrap_or_default()).collect();
        self.register(key, styled.layout(), ranges.iter().cloned().zip(urls.iter().cloned()).collect());
        if links.is_empty() {
            return styled.into_any_element();
        }
        let entity = entity.clone();
        InteractiveText::new(id, styled)
            .on_click(ranges, move |ix, _window, cx| {
                if let Some(u) = urls.get(ix) {
                    let u = u.clone();
                    entity.update(cx, |_, cx| cx.emit(PreviewEvent::OpenLink(u))).ok();
                }
            })
            .into_any_element()
    }

    fn code_block(&self, key: (usize, u32), lang: &str, text: &str) -> AnyElement {
        let lang_id = Lang::from_fence(lang);
        let mut runs = Vec::new();
        let base = font(self.code_font.clone());
        let mut spans = Spans::new();
        let mut st = 0u8;
        let mut display = String::with_capacity(text.len());
        let lines: Vec<&str> = text.split('\n').collect();
        for (i, raw) in lines.iter().enumerate() {
            let line = raw.trim_end_matches('\r').replace('\t', "    ");
            let mut pos = 0;
            if lang_id != Lang::Plain {
                st = highlight::highlight_line(lang_id, &line, st, &mut spans);
                for &(a, b, t) in spans.iter() {
                    let (a, b) = (a as usize, b as usize);
                    if a < pos || b > line.len() {
                        continue;
                    }
                    if a > pos {
                        runs.push(TextRun { len: a - pos, font: base.clone(), color: self.theme.text.into(), background_color: None, underline: None, strikethrough: None });
                    }
                    runs.push(TextRun { len: b - a, font: base.clone(), color: self.theme.tok_color(t).unwrap_or(self.theme.text.into()), background_color: None, underline: None, strikethrough: None });
                    pos = b;
                }
            }
            let tail = line.len() - pos + if i + 1 < lines.len() { 1 } else { 0 };
            if tail > 0 {
                runs.push(TextRun { len: tail, font: base.clone(), color: self.theme.text.into(), background_color: None, underline: None, strikethrough: None });
            }
            display.push_str(&line);
            if i + 1 < lines.len() {
                display.push('\n');
            }
        }
        div()
            .w_full()
            .rounded(px(8.))
            .bg(self.theme.md_code_bg)
            .border_1()
            .border_color(self.theme.card_border)
            .px(px(14.))
            .py(px(10.))
            .text_size(px(13. * self.scale))
            .line_height(px(20. * self.scale))
            .overflow_hidden()
            .when(!lang.is_empty(), |d| {
                d.child(div().text_size(px(11. * self.scale)).text_color(self.theme.text_faint).pb(px(4.)).child(SharedString::from(lang.to_string())))
            })
            .child({
                self.highlight(key, display.len(), &mut runs);
                let st = StyledText::new(SharedString::from(display)).with_runs(runs);
                self.register(key, st.layout(), vec![]);
                st
            })
            .into_any_element()
    }

    fn plain(&self, key: (usize, u32), text: &str, f: SharedString, color: gpui::Rgba) -> StyledText {
        let mut runs = vec![TextRun { len: text.len(), font: font(f), color: color.into(), background_color: None, underline: None, strikethrough: None }];
        self.highlight(key, text.len(), &mut runs);
        let st = StyledText::new(SharedString::from(text.to_string())).with_runs(runs);
        self.register(key, st.layout(), vec![]);
        st
    }
}

impl Render for Preview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _t = crate::trace::span("pv_render");
        let doc = self.doc.clone();
        self.reg.borrow_mut().clear();
        let ctx = Arc::new(Ctx {
            theme: self.theme.clone(),
            ui_font: self.ui_font.clone(),
            code_font: self.code_font.clone(),
            scale: self.font_scale * 1.07,
            sel: self.ordered().filter(|(a, b)| a < b),
            sel_bg: self.theme.selection.into(),
            reg: self.reg.clone(),
        });
        let menu = self.render_menu(cx);
        let auto_theme = self.theme.clone();
        let auto = crate::autoscroll::overlay(self, cx.entity(), &auto_theme);
        let outline = self.render_outline(cx);
        let weak = cx.weak_entity();
        let base_dir = self.base_dir.clone();
        let zen = self.zen;
        let theme = self.theme.clone();
        let resolver = move |url: &str| resolve_image(&base_dir, url);
        div()
            .id("preview")
            .size_full()
            .bg(theme.editor_bg)
            .text_color(theme.md_text)
            .font_family(self.ui_font.clone())
            .on_hover(cx.listener(|p, h: &bool, _, _| p.hovered = *h))
            .track_focus(&self.focus)
            .key_context("Preview")
            .on_action(cx.listener(|p, _: &MoveDown, _, cx| p.scroll_px(LINE_STEP, cx)))
            .on_action(cx.listener(|p, _: &MoveUp, _, cx| p.scroll_px(-LINE_STEP, cx)))
            .on_action(cx.listener(|p, _: &PageDown, _, cx| {
                let d = p.page();
                p.scroll_px(d, cx)
            }))
            .on_action(cx.listener(|p, _: &PageUp, _, cx| {
                let d = p.page();
                p.scroll_px(-d, cx)
            }))
            .on_action(cx.listener(|p, _: &DocStart, _, cx| {
                p.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                p.after_key_scroll(cx);
            }))
            .on_action(cx.listener(|p, _: &DocEnd, _, cx| {
                p.list.scroll_by(px(1.0e9));
                p.after_key_scroll(cx);
            }))
            .on_action(cx.listener(|p, _: &Copy, _, cx| p.copy(cx)))
            .on_action(cx.listener(|p, _: &SelectAll, _, cx| p.select_all(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|p, ev: &MouseDownEvent, window, cx| p.mouse_down(ev, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(|p, ev: &MouseDownEvent, window, cx| p.right_click(ev, window, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(|p, ev: &MouseDownEvent, _, cx| crate::autoscroll::middle_down(p, ev, cx)))
            .on_mouse_move(cx.listener(|p, ev: &MouseMoveEvent, _, cx| p.mouse_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|p, _, _, _| p.dragging = false))
            .relative()
            .child(
                list(self.list.clone(), move |ix, _window, _cx| {
                    let Some(block) = doc.blocks.get(ix) else { return div().into_any_element() };
                    let first_in_callout = block.callout.is_some()
                        && (ix == 0 || doc.blocks.get(ix - 1).is_none_or(|p| p.callout != block.callout || p.quote < block.quote));
                    render_block(ix, block, &ctx, &weak, &resolver, zen, first_in_callout)
                })
                .size_full(),
            )
            .child({
                let weak = cx.weak_entity();
                crate::scrollbar::overlay(self.sbar.clone(), crate::scrollbar::Source::List(self.list.clone()), cx.entity_id(), theme.scrollbar).on_scroll(move |_, cx| {
                    // dragging the bar moves the editor too, like wheel scrolling does
                    weak.update(cx, |p, cx| {
                        if let Some(line) = p.top_line_f() {
                            cx.emit(PreviewEvent::ScrolledToLine(line));
                        }
                    })
                    .ok();
                })
            })
            .children(outline)
            .children(menu)
            .children(auto)
    }
}

impl crate::autoscroll::AutoScrollHost for Preview {
    fn autoscroll(&mut self) -> &mut Option<crate::autoscroll::AutoScroll> {
        &mut self.auto
    }
    fn autoscroll_by(&mut self, dy: f32, cx: &mut Context<Self>) {
        self.scroll_px(dy, cx);
    }
}

fn render_block(
    ix: usize,
    block: &Block,
    ctx: &Ctx,
    weak: &gpui::WeakEntity<Preview>,
    resolve: &dyn Fn(&str) -> Option<PathBuf>,
    zen: bool,
    first_in_callout: bool,
) -> AnyElement {
    let t = &ctx.theme;
    let s = ctx.scale;
    let indent = px(22. * block.depth.saturating_sub(1) as f32);
    let id = ElementId::Integer(ix as u64);
    let body: AnyElement = match &block.kind {
        BlockKind::Heading { level, text, .. } => {
            let size = match level {
                1 => 28.,
                2 => 22.,
                3 => 18.,
                4 => 16.,
                _ => 14.5,
            } * s;
            div()
                .w_full()
                .pt(px(if *level <= 2 { 18. } else { 12. } * s))
                .pb(px(if *level <= 2 { 8. } else { 4. } * s))
                .when(*level <= 2, |d| d.border_b_1().border_color(t.md_rule))
                .text_size(px(size))
                .line_height(px(size * 1.3))
                .text_color(t.md_heading)
                .font_weight(FontWeight::BOLD)
                .child(ctx.inline(id, (ix, 0), text, true, weak))
                .into_any_element()
        }
        BlockKind::Paragraph(inl) => div().w_full().py(px(5. * s)).child(ctx.inline(id, (ix, 0), inl, false, weak)).into_any_element(),
        BlockKind::ListItem { marker, text } => {
            let marker_el: AnyElement = match marker {
                // bullets are small line icons, not dots
                ListMarker::Bullet => div()
                    .w(px(18.))
                    .h(px(22. * s))
                    .flex()
                    .items_center()
                    .flex_none()
                    .child(
                        svg()
                            .path(icon_path(if block.depth <= 1 { "chevron-right" } else if block.depth == 2 { "minimize" } else { "corner-down-right" }))
                            .size(px(12. * s))
                            .text_color(t.text_muted),
                    )
                    .into_any_element(),
                ListMarker::Ordered(n) => div().min_w(px(22.)).flex_none().text_color(t.text_muted).child(SharedString::from(format!("{n}."))).into_any_element(),
                ListMarker::Task { checked, src } => {
                    let src = src.clone();
                    let w = weak.clone();
                    div()
                        .id(ElementId::NamedInteger("task".into(), ix as u64))
                        .w(px(22.))
                        .flex_none()
                        .pt(px(3. * s))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            let r = src.clone();
                            w.update(cx, |_, cx| cx.emit(PreviewEvent::ToggleTask(r))).ok();
                        })
                        .child(
                            svg()
                                .path(icon_path(if *checked { "check-square" } else { "square" }))
                                .size(px(15. * s))
                                .text_color(if *checked { t.accent } else { t.text_muted }),
                        )
                        .into_any_element()
                }
            };
            let done = matches!(marker, ListMarker::Task { checked: true, .. });
            div()
                .w_full()
                .flex()
                .flex_row()
                .pl(indent + px(6.))
                .py(px(2. * s))
                .child(marker_el)
                .child(div().flex_1().min_w(px(0.)).when(done, |d| d.text_color(t.text_muted)).child(ctx.inline(id, (ix, 0), text, false, weak)))
                .into_any_element()
        }
        BlockKind::Code { lang, text } => div().w_full().py(px(6. * s)).pl(indent).child(ctx.code_block((ix, 0), lang, text)).into_any_element(),
        BlockKind::Table { aligns, header, rows } => {
            let cols = header.len().max(1);
            let cell = |inl: &Inline, col: usize, head: bool, key: u64, unit: u32| {
                let a = aligns.get(col).copied().unwrap_or(Align::None);
                div()
                    .flex_1()
                    .min_w(px(40.))
                    .px(px(10.))
                    .py(px(6.))
                    .border_r_1()
                    .border_color(t.md_table_border)
                    .when(a == Align::Center, |d| d.flex().justify_center())
                    .when(a == Align::Right, |d| d.flex().justify_end())
                    .when(head, |d| d.font_weight(FontWeight::BOLD))
                    .child(ctx.inline(ElementId::NamedInteger("cell".into(), key), (ix, unit), inl, head, weak))
            };
            let mut table = div().w_full().flex().flex_col().border_1().border_color(t.md_table_border).rounded(px(6.)).overflow_hidden();
            let mut hr = div().flex().flex_row().w_full().bg(t.md_table_head_bg).border_b_1().border_color(t.md_table_border);
            for (c, h) in header.iter().enumerate() {
                hr = hr.child(cell(h, c, true, (ix as u64) << 20 | c as u64, c as u32));
            }
            table = table.child(hr);
            for (r, row) in rows.iter().enumerate() {
                let mut rr = div().flex().flex_row().w_full().when(r + 1 < rows.len(), |d| d.border_b_1().border_color(t.md_table_border));
                for c in 0..cols {
                    let empty = Inline::default();
                    let inl = row.get(c).unwrap_or(&empty);
                    rr = rr.child(cell(inl, c, false, (ix as u64) << 20 | ((r as u64 + 1) << 8) | c as u64, ((r + 1) * cols + c) as u32));
                }
                table = table.child(rr);
            }
            div().w_full().py(px(8. * s)).pl(indent).child(table).into_any_element()
        }
        BlockKind::Rule => div().w_full().py(px(12. * s)).child(div().h(px(1.)).w_full().bg(t.md_rule)).into_any_element(),
        BlockKind::Image { url, alt } => match resolve(url).and_then(|p| image_dims(&p).map(|d| (p, d))) {
            Some((path, dims)) => {
                let image = img(path).object_fit(ObjectFit::ScaleDown).rounded(px(6.));
                let body: AnyElement = match dims {
                    // Reserve the final box before the image decodes, so blocks keep their
                    // height while scrolling (otherwise each image grows the document as it
                    // appears): as wide as the column allows, at most natural size and
                    // IMAGE_MAX_H tall, height from the aspect ratio.
                    Some((w, h)) => {
                        let ratio = w as f32 / h as f32;
                        let max_w = (w as f32).min(IMAGE_MAX_H * ratio);
                        let mut frame = div().w_full().max_w(px(max_w));
                        frame.style().aspect_ratio = Some(ratio);
                        frame.child(image.size_full()).into_any_element()
                    }
                    None => image.max_w_full().max_h(px(IMAGE_MAX_H)).into_any_element(),
                };
                let (u1, u2, w1, w2) = (url.clone(), url.clone(), weak.clone(), weak.clone());
                div()
                    .w_full()
                    .py(px(6.))
                    .pl(indent)
                    .child(
                        div()
                            .id(ElementId::NamedInteger("img".into(), ix as u64))
                            .cursor_pointer()
                            .on_click(move |ev, _, cx| {
                                if ev.click_count() == 1 {
                                    let u = u1.clone();
                                    w1.update(cx, |_, cx| cx.emit(PreviewEvent::OpenLink(u))).ok();
                                }
                            })
                            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                                let u = u2.clone();
                                w2.update(cx, |p, _| p.pending_image = Some(u)).ok();
                            })
                            .child(body),
                    )
                    .into_any_element()
            }
            _ => {
                // why there's no picture, then the address and the alt text, wrapped to the column
                let why = if url.starts_with("data:") {
                    "Embedded image"
                } else if is_remote(url) {
                    "Web image not loaded"
                } else {
                    "Image not found"
                };
                let shown = if url.starts_with("data:") { "data:…".to_string() } else { url.clone() };
                div()
                    .w_full()
                    .py(px(4.))
                    .pl(indent)
                    .child(
                        div()
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(t.card_border)
                            .text_size(px(12.5 * s))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(8.))
                                    .items_center()
                                    .child(svg().path(icon_path("image")).flex_none().size(px(14.)).text_color(t.text_muted))
                                    .child(div().flex_none().text_color(t.text_muted).child(why))
                                    .child(div().min_w_0().text_color(t.text_faint).font_family(ctx.code_font.clone()).child(SharedString::from(shown))),
                            )
                            .when(!alt.is_empty(), |d| d.child(div().w_full().text_color(t.text_muted).child(SharedString::from(alt.clone())))),
                    )
                    .into_any_element()
            }
        },
        BlockKind::Html(h) | BlockKind::FrontMatter(h) => div()
            .w_full()
            .py(px(4.))
            .pl(indent)
            .child(
                div()
                    .rounded(px(6.))
                    .bg(t.md_code_inline_bg)
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(12. * s))
                    .font_family(ctx.code_font.clone())
                    .text_color(t.text_muted)
                    .child(ctx.plain((ix, 0), h, ctx.code_font.clone(), t.text_muted)),
            )
            .into_any_element(),
        BlockKind::FootnoteDef { label, text } => div()
            .w_full()
            .flex()
            .flex_row()
            .gap(px(6.))
            .py(px(2.))
            .text_size(px(12.5 * s))
            .text_color(t.text_muted)
            .child(SharedString::from(format!("[{label}]")))
            .child(div().flex_1().min_w(px(0.)).child(ctx.inline(id, (ix, 0), text, false, weak)))
            .into_any_element(),
    };
    // block quotes / callouts: a bar per nesting level
    let mut el = body;
    if block.quote > 0 {
        let (bar, title) = match &block.callout {
            Some(Callout::Note) => (t.syn.info, Some("Note")),
            Some(Callout::Tip) => (t.syn.added, Some("Tip")),
            Some(Callout::Important) => (t.syn.marker, Some("Important")),
            Some(Callout::Warning) => (t.syn.warn, Some("Warning")),
            Some(Callout::Caution) => (t.syn.error, Some("Caution")),
            None => (t.md_quote_bar, None),
        };
        if let (true, Some(title)) = (first_in_callout, title) {
            el = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(bar).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(el)
                .into_any_element();
        }
        for _ in 0..block.quote {
            el = div().w_full().flex().flex_row().child(div().w(px(3.)).flex_none().bg(bar).rounded(px(2.))).child(div().flex_1().min_w(px(0.)).pl(px(12.)).text_color(t.text_muted).child(el)).into_any_element();
        }
    }
    let max_w = if zen { px(720.) } else { px(980.) };
    div()
        .w_full()
        .flex()
        .justify_center()
        .px(px(if zen { 32. } else { 28. }))
        .text_size(px(15. * s))
        .line_height(px(24. * s))
        .when(ix == 0, |d| d.pt(px(14.)))
        .child(div().w_full().max_w(max_w).cursor_text().child(el))
        .into_any_element()
}


/// Pixel size of an image file read from its header (no decode), cached per path.
/// `None`: the file isn't there (yet); `Some(None)`: there but not a raster format we can size.
fn image_dims(path: &std::path::Path) -> Option<Option<(u32, u32)>> {
    use std::collections::HashMap;
    thread_local! {
        static DIMS: std::cell::RefCell<HashMap<PathBuf, Option<(u32, u32)>>> = Default::default();
    }
    if let Some(d) = DIMS.with(|m| m.borrow().get(path).copied()) {
        return Some(d);
    }
    if !path.exists() {
        return None;
    }
    let d = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.into_dimensions().ok())
        .filter(|(w, h)| *w > 0 && *h > 0);
    DIMS.with(|m| m.borrow_mut().insert(path.to_path_buf(), d));
    Some(d)
}
