//! Native Markdown preview: `peekmd_md` blocks rendered as GPUI elements inside a virtualized
//! `list()`, so only blocks on screen are laid out. No HTML, no webview.

use crate::icons::icon_path;
use crate::theme::Theme;
use gpui::{
    AnyElement, Context, ElementId, EventEmitter, FontStyle, FontWeight, InteractiveText, ListAlignment,
    ListOffset, ListState, ObjectFit, SharedString, StrikethroughStyle, StyledText, TextRun, UnderlineStyle, Window,
    div, font, img, list, prelude::*, px, svg,
};
use peekmd_core::highlight::{self, Lang, Spans};
use peekmd_md::{Align, Block, BlockKind, Callout, Inline, ListMarker, MdDoc, Style};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum PreviewEvent {
    /// The user scrolled the preview: first visible block's first source line.
    ScrolledToLine(f64),
    ToggleTask(Range<usize>),
    OpenLink(String),
}

pub struct Preview {
    pub doc: Arc<MdDoc>,
    pub list: ListState,
    pub version: u64,
    pub base_dir: Option<PathBuf>,
    pub theme: Theme,
    pub ui_font: SharedString,
    pub code_font: SharedString,
    pub zen: bool,
    pub font_scale: f32,
    /// set while we scroll programmatically, so the scroll handler doesn't echo it back
    pub suppress_echo: bool,
    pub hovered: bool,
    sbar: std::rc::Rc<std::cell::RefCell<crate::scrollbar::OverlayState>>,
    /// web images being downloaded (see `remote_image_path`)
    fetching: std::collections::HashSet<String>,
    pub remote_images: bool,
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
            base_dir: None,
            theme,
            ui_font,
            code_font,
            zen: false,
            font_scale: 1.0,
            suppress_echo: false,
            hovered: false,
            sbar: Default::default(),
            fetching: Default::default(),
            remote_images: true,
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
        if old_n > 0 || new_n > 0 {
            self.splice_keep_top(prefix..prefix + old_n, new_n);
        }
        if old.item_ix >= new_len {
            self.suppress_echo = true;
            self.list.scroll_to(ListOffset { item_ix: new_len.saturating_sub(1), offset_in_item: px(0.) });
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

    pub fn scroll_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.scroll_to_line_f(line as f64, false, cx);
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
    fn top_line_f(&self) -> Option<f64> {
        let top = self.list.logical_scroll_top();
        let b = self.doc.blocks.get(top.item_ix)?;
        let span = (b.lines.1 + 1).saturating_sub(b.lines.0).max(1) as f64;
        let frac = match self.list.item_height(top.item_ix) {
            Some(h) if h > px(0.) => (f32::from(top.offset_in_item) / f32::from(h)).clamp(0.0, 0.999) as f64,
            _ => 0.0,
        };
        Some(b.lines.0 as f64 + frac * span)
    }

    pub fn scroll_to_block(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.suppress_echo = true;
        self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
        cx.notify();
    }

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
}

impl Ctx {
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

    fn inline(&self, id: ElementId, inl: &Inline, bold: bool, entity: &gpui::WeakEntity<Preview>) -> AnyElement {
        let (text, mut runs, links) = self.runs(inl, bold);
        if runs.is_empty() {
            runs.push(TextRun { len: text.len(), font: font(self.ui_font.clone()), color: self.theme.md_text.into(), background_color: None, underline: None, strikethrough: None });
        }
        let styled = StyledText::new(text).with_runs(runs);
        if links.is_empty() {
            return styled.into_any_element();
        }
        let ranges: Vec<Range<usize>> = links.iter().map(|(r, _)| r.clone()).collect();
        let urls: Vec<String> = links.iter().map(|(_, l)| inl.links.get(*l).cloned().unwrap_or_default()).collect();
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

    fn code_block(&self, lang: &str, text: &str) -> AnyElement {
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
            .child(StyledText::new(SharedString::from(display)).with_runs(runs))
            .into_any_element()
    }
}

impl Render for Preview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _t = crate::trace::span("pv_render");
        let doc = self.doc.clone();
        let ctx = Arc::new(Ctx { theme: self.theme.clone(), ui_font: self.ui_font.clone(), code_font: self.code_font.clone(), scale: self.font_scale * 1.07 });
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
                .child(ctx.inline(id, text, true, weak))
                .into_any_element()
        }
        BlockKind::Paragraph(inl) => div().w_full().py(px(5. * s)).child(ctx.inline(id, inl, false, weak)).into_any_element(),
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
                .child(div().flex_1().min_w(px(0.)).when(done, |d| d.text_color(t.text_muted)).child(ctx.inline(id, text, false, weak)))
                .into_any_element()
        }
        BlockKind::Code { lang, text } => div().w_full().py(px(6. * s)).pl(indent).child(ctx.code_block(lang, text)).into_any_element(),
        BlockKind::Table { aligns, header, rows } => {
            let cols = header.len().max(1);
            let cell = |inl: &Inline, col: usize, head: bool, key: u64| {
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
                    .child(ctx.inline(ElementId::NamedInteger("cell".into(), key), inl, head, weak))
            };
            let mut table = div().w_full().flex().flex_col().border_1().border_color(t.md_table_border).rounded(px(6.)).overflow_hidden();
            let mut hr = div().flex().flex_row().w_full().bg(t.md_table_head_bg).border_b_1().border_color(t.md_table_border);
            for (c, h) in header.iter().enumerate() {
                hr = hr.child(cell(h, c, true, (ix as u64) << 20 | c as u64));
            }
            table = table.child(hr);
            for (r, row) in rows.iter().enumerate() {
                let mut rr = div().flex().flex_row().w_full().when(r + 1 < rows.len(), |d| d.border_b_1().border_color(t.md_table_border));
                for c in 0..cols {
                    let empty = Inline::default();
                    let inl = row.get(c).unwrap_or(&empty);
                    rr = rr.child(cell(inl, c, false, (ix as u64) << 20 | ((r as u64 + 1) << 8) | c as u64));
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
                div().w_full().py(px(6.)).pl(indent).child(body).into_any_element()
            }
            _ => div()
                .w_full()
                .py(px(4.))
                .pl(indent)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .items_center()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.card_border)
                        .text_color(t.text_muted)
                        .text_size(px(12.5 * s))
                        .child(svg().path(icon_path("image")).size(px(14.)).text_color(t.text_muted))
                        .when(!alt.is_empty(), |d| d.child(SharedString::from(alt.clone())).child(svg().path(icon_path("link")).size(px(12.)).text_color(t.text_faint)))
                        .child(SharedString::from(url.clone())),
                )
                .into_any_element(),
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
                    .child(SharedString::from(h.clone())),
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
            .child(div().flex_1().min_w(px(0.)).child(ctx.inline(id, text, false, weak)))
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
        .child(div().w_full().max_w(max_w).child(el))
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
