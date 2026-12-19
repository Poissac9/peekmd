//! The text editor view.
//!
//! Rendering is viewport-only: each frame we take the lines that are on screen (plus nothing
//! else), lex them for colors, and shape them with GPUI's text system. GPUI reuses a shaped line
//! from the previous frame when its text and styling are unchanged, so scrolling and typing only
//! shape what actually changed.
//!
//! Scrolling is anchor-based: `top_line` + `top_offset` (pixels into that line's wrapped block).
//! That keeps word wrap O(visible lines) – we never measure lines above the viewport.

use crate::theme::Theme;
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, Font, FontStyle, FontWeight, GlobalElementId, Hitbox, HitboxBehavior,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollWheelEvent,
    SharedString, Style, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions,
    div, fill, font, point, prelude::*, px, relative, size,
};
use peekmd_core::document::Document;
use peekmd_core::highlight::{self, Lang, Spans, Tok};
use peekmd_core::line_ending::normalize_to;
use peekmd_core::search::{self, Haystack, Query};
use peekmd_core::mdfmt::Fmt;
use peekmd_core::{EditKind, Selection};
use smallvec::SmallVec;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

actions!(
    editor,
    [
        MoveLeft, MoveRight, MoveUp, MoveDown, SelectLeft, SelectRight, SelectUp, SelectDown, WordLeft, WordRight,
        SelectWordLeft, SelectWordRight, LineStart, LineEnd, SelectLineStart, SelectLineEnd, DocStart, DocEnd,
        SelectDocStart, SelectDocEnd, PageUp, PageDown, SelectPageUp, SelectPageDown, Backspace, Delete,
        DeleteWordLeft, DeleteWordRight, Newline, Indent, Outdent, SelectAll, SelectLine, Copy, Cut, Paste, PastePlain, Undo,
        Redo, DuplicateLine, MoveLineUp, MoveLineDown, DeleteLine, ToggleFollow
    ]
);

// Markdown formatting (source editor of .md files); see peekmd_core::mdfmt
actions!(editor, [FmtBold, FmtItalic, FmtStrike, FmtCode, FmtLink, FmtImage, FmtParagraph, FmtH1, FmtH2, FmtH3, FmtH4, FmtH5, FmtH6, FmtBullet, FmtNumbered, FmtTask, FmtQuote, FmtCodeBlock, FmtMath, FmtTable, FmtRule, FmtNote, FmtTip, FmtWarning, FmtDetails, FmtClear]);

pub fn bind_keys(cx: &mut App) {
    let c = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("left", MoveLeft, c),
        KeyBinding::new("right", MoveRight, c),
        KeyBinding::new("up", MoveUp, c),
        KeyBinding::new("down", MoveDown, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new(&crate::keys::k("ctrl-left"), WordLeft, c),
        KeyBinding::new(&crate::keys::k("ctrl-right"), WordRight, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-left"), SelectWordLeft, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-right"), SelectWordRight, c),
        KeyBinding::new("home", LineStart, c),
        KeyBinding::new("end", LineEnd, c),
        KeyBinding::new("shift-home", SelectLineStart, c),
        KeyBinding::new("shift-end", SelectLineEnd, c),
        KeyBinding::new(&crate::keys::k("ctrl-home"), DocStart, c),
        KeyBinding::new(&crate::keys::k("ctrl-end"), DocEnd, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-home"), SelectDocStart, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-end"), SelectDocEnd, c),
        KeyBinding::new("pageup", PageUp, c),
        KeyBinding::new("pagedown", PageDown, c),
        KeyBinding::new("shift-pageup", SelectPageUp, c),
        KeyBinding::new("shift-pagedown", SelectPageDown, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new(&crate::keys::k("ctrl-backspace"), DeleteWordLeft, c),
        KeyBinding::new(&crate::keys::k("ctrl-delete"), DeleteWordRight, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("shift-enter", Newline, c),
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new(&crate::keys::k("ctrl-a"), SelectAll, c),
        KeyBinding::new(&crate::keys::k("ctrl-l"), SelectLine, c),
        KeyBinding::new(&crate::keys::k("ctrl-c"), Copy, c),
        KeyBinding::new(&crate::keys::k("ctrl-insert"), Copy, c),
        KeyBinding::new(&crate::keys::k("ctrl-x"), Cut, c),
        KeyBinding::new("shift-delete", Cut, c),
        KeyBinding::new(&crate::keys::k("ctrl-v"), Paste, c),
        KeyBinding::new("shift-insert", Paste, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-v"), PastePlain, c),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-alt-shift-v", PastePlain, c),
        KeyBinding::new(&crate::keys::k("ctrl-z"), Undo, c),
        KeyBinding::new(&crate::keys::k("ctrl-y"), Redo, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-z"), Redo, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-d"), DuplicateLine, c),
        KeyBinding::new("alt-up", MoveLineUp, c),
        KeyBinding::new("alt-down", MoveLineDown, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-k"), DeleteLine, c),
        // large-file viewer: shift+F toggles tail-follow
        KeyBinding::new("shift-f", ToggleFollow, Some("Editor && readonly")),
    ]);
    let m = Some("Editor && markdown");
    cx.bind_keys([
        KeyBinding::new(&crate::keys::k("ctrl-b"), FmtBold, m),
        KeyBinding::new(&crate::keys::k("ctrl-i"), FmtItalic, m),
        KeyBinding::new(&crate::keys::k("ctrl-shift-x"), FmtStrike, m),
        KeyBinding::new(&crate::keys::k("ctrl-`"), FmtCode, m),
        KeyBinding::new(&crate::keys::k("ctrl-k"), FmtLink, m),
        KeyBinding::new(&crate::keys::k("ctrl-shift-i"), FmtImage, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-0"), FmtParagraph, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-1"), FmtH1, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-2"), FmtH2, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-3"), FmtH3, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-4"), FmtH4, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-5"), FmtH5, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-6"), FmtH6, m),
        KeyBinding::new(&crate::keys::k("ctrl-shift-8"), FmtBullet, m),
        KeyBinding::new(&crate::keys::k("ctrl-shift-7"), FmtNumbered, m),
        KeyBinding::new(&crate::keys::k("ctrl-shift-9"), FmtTask, m),
        KeyBinding::new(&crate::keys::k("ctrl-shift-q"), FmtQuote, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-c"), FmtCodeBlock, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-m"), FmtMath, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-t"), FmtTable, m),
        KeyBinding::new(&crate::keys::k("ctrl-alt-minus"), FmtRule, m),
        KeyBinding::new(&crate::keys::k("ctrl-\\"), FmtClear, m),
    ]);
    // macOS: Cmd+arrows go to line ends (Cmd+Up/Down to document ends come from `keys::k`).
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-left", LineStart, c),
            KeyBinding::new("cmd-right", LineEnd, c),
            KeyBinding::new("cmd-shift-left", SelectLineStart, c),
            KeyBinding::new("cmd-shift-right", SelectLineEnd, c),
        ]);
    }
}

#[derive(Clone, Debug)]
pub enum EditorEvent {
    Edited,
    SelectionChanged,
    Scrolled,
    /// The user typed into a memory-mapped document: the workspace converts it to a rope.
    WantsEditable(String),
    FollowToggled,
    /// Formatted text, an image or files were pasted into a plain untitled tab: it's Markdown
    /// from now on.
    BecameMarkdown,
}

#[derive(Clone, Debug)]
pub struct EditorConfig {
    pub font_family: SharedString,
    pub font_size: f32,
    pub wrap: bool,
    pub line_numbers: bool,
    pub tab_size: u8,
    pub insert_spaces: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectMode {
    Char,
    Word(usize, usize),
    Line(usize, usize),
}

/// Display text for one buffer line: tabs expanded, control characters made visible.
#[derive(Clone, Default)]
pub struct DispMap {
    /// (buffer offset of the tab, extra display bytes added by it)
    tabs: SmallVec<[(u32, u32); 4]>,
}

impl DispMap {
    fn buf_to_disp(&self, b: usize) -> usize {
        let mut extra = 0usize;
        for &(p, e) in &self.tabs {
            if (p as usize) < b {
                extra += e as usize;
            } else {
                break;
            }
        }
        b + extra
    }
    fn disp_to_buf(&self, d: usize) -> usize {
        let mut extra = 0usize;
        for &(p, e) in &self.tabs {
            let ds = p as usize + extra; // display start of the tab
            let de = ds + 1 + e as usize; // display end
            if d < ds {
                break;
            }
            if d < de {
                return if d - ds > (e as usize + 1) / 2 { p as usize + 1 } else { p as usize };
            }
            extra += e as usize;
        }
        d.saturating_sub(extra)
    }
}

pub struct VisLine {
    pub line: usize,
    pub start: usize,
    pub len: usize,
    pub y: Pixels,
    pub height: Pixels,
    pub shaped: WrappedLine,
    pub map: DispMap,
}

pub struct EditorLayout {
    pub bounds: Bounds<Pixels>,
    pub text_x: Pixels,
    pub text_width: Pixels,
    pub line_height: Pixels,
    pub lines: Vec<VisLine>,
    pub rows_visible: usize,
    pub scrollbar: Bounds<Pixels>,
}

pub struct FindState {
    pub query: Option<Query>,
    pub matches: Arc<Vec<Range<usize>>>,
    pub current: Option<usize>,
    pub running: bool,
    pub truncated: bool,
    pub error: Option<String>,
    cancel: Arc<AtomicBool>,
    version: u64,
    _task: Option<Task<()>>,
}

pub struct Editor {
    pub doc: Document,
    pub lang: Lang,
    pub sel: Selection,
    goal_x: Option<Pixels>,
    pub top_line: usize,
    pub top_offset: Pixels,
    pub scroll_x: Pixels,
    autoscroll: bool,
    center_on_autoscroll: bool,
    pub focus: FocusHandle,
    marked: Option<Range<usize>>,
    selecting: Option<SelectMode>,
    pub sbar: crate::scrollbar::Scrollbar,
    /// Split view with synced scrolling: the preview's bar drives both panes, so the editor
    /// draws none (one scrollbar for the pair).
    pub hide_scrollbar: bool,
    sbar_hide: Option<gpui::Task<()>>,
    pub layout: Option<Rc<EditorLayout>>,
    pub cfg: EditorConfig,
    pub theme: Theme,
    hl_states: Option<(u64, Arc<Vec<u8>>)>,
    hl_task: Option<Task<()>>,
    pub find: FindState,
    pub follow: bool,
    /// When the last keystroke arrived (keystroke→pixel benchmark).
    pub input_at: Option<Instant>,
    pub status: Option<SharedString>,
    /// set when the doc is a mapped file being converted into a rope
    pub converting: bool,
    last_click: Option<(Instant, usize)>,
    /// right-click menu, at this window position
    menu: Option<Point<Pixels>>,
    auto: Option<crate::autoscroll::AutoScroll>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Editor {
    pub fn new(doc: Document, cfg: EditorConfig, theme: Theme, cx: &mut Context<Self>) -> Self {
        let lang = doc.path.as_deref().map(Lang::from_path).unwrap_or(Lang::Plain);
        let mut e = Editor {
            doc,
            lang,
            sel: Selection::caret(0),
            goal_x: None,
            top_line: 0,
            top_offset: px(0.),
            scroll_x: px(0.),
            autoscroll: false,
            center_on_autoscroll: false,
            focus: cx.focus_handle(),
            marked: None,
            selecting: None,
            sbar: Default::default(),
            hide_scrollbar: false,
            sbar_hide: None,
            layout: None,
            cfg,
            theme,
            hl_states: None,
            hl_task: None,
            find: FindState {
                query: None,
                matches: Arc::new(vec![]),
                current: None,
                running: false,
                truncated: false,
                error: None,
                cancel: Arc::new(AtomicBool::new(false)),
                version: 0,
                _task: None,
            },
            follow: false,
            input_at: None,
            status: None,
            converting: false,
            last_click: None,
            menu: None,
            auto: None,
        };
        e.schedule_highlight(cx, Duration::ZERO);
        e
    }

    pub fn replace_document(&mut self, doc: Document, keep_position: bool, cx: &mut Context<Self>) {
        let (line, col) = self.doc.offset_to_point(self.sel.head);
        let top = self.top_line;
        self.doc = doc;
        self.lang = self.doc.path.as_deref().map(Lang::from_path).unwrap_or(Lang::Plain);
        if keep_position {
            let off = self.doc.point_to_offset(line, col);
            self.sel = Selection::caret(off);
            self.top_line = top.min(self.doc.line_count().saturating_sub(1));
        } else {
            self.sel = Selection::caret(0);
            self.top_line = 0;
            self.top_offset = px(0.);
        }
        self.hl_states = None;
        self.schedule_highlight(cx, Duration::ZERO);
        self.refresh_search(cx);
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    pub fn is_read_only(&self) -> bool {
        !self.doc.is_editable()
    }

    // ------------------------------------------------------------ highlighting

    /// Highlight again from the start (the language changed).
    pub fn rehighlight(&mut self, cx: &mut Context<Self>) {
        self.hl_states = None;
        self.schedule_highlight(cx, Duration::ZERO);
        cx.notify();
    }

    fn schedule_highlight(&mut self, cx: &mut Context<Self>, delay: Duration) {
        if self.lang.is_stateless() || self.lang == Lang::Plain {
            return;
        }
        let Some(rope) = self.doc.rope().cloned() else { return };
        if rope.len_bytes() > highlight::MAX_STATEFUL_BYTES {
            return;
        }
        let version = self.doc.version;
        let lang = self.lang;
        self.hl_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let states = cx
                .background_spawn(async move {
                    let mut buf = String::new();
                    let mut out = Vec::with_capacity(rope.len_lines());
                    let mut spans = Spans::new();
                    let mut st = 0u8;
                    for line in rope.lines() {
                        out.push(st);
                        buf.clear();
                        for c in line.chunks() {
                            buf.push_str(c);
                        }
                        let t = buf.trim_end_matches(['\n', '\r']);
                        st = highlight::highlight_line(lang, t, st, &mut spans);
                    }
                    out
                })
                .await;
            this.update(cx, |this, cx| {
                this.hl_states = Some((version, Arc::new(states)));
                cx.notify();
            })
            .ok();
        }));
    }

    fn line_state(&self, line: usize) -> u8 {
        if self.lang.is_stateless() {
            return 0;
        }
        match &self.hl_states {
            Some((_, v)) => v.get(line).copied().unwrap_or(0),
            None => 0,
        }
    }

    // ------------------------------------------------------------ search

    pub fn set_query(&mut self, q: Option<Query>, cx: &mut Context<Self>) {
        self.find.query = q;
        self.refresh_search(cx);
        // jump to the first match at/after the cursor once results arrive
        self.find.current = None;
    }

    pub fn refresh_search(&mut self, cx: &mut Context<Self>) {
        self.find.cancel.store(true, Ordering::Relaxed);
        self.find.matches = Arc::new(vec![]);
        self.find.error = None;
        self.find.truncated = false;
        let Some(q) = self.find.query.clone() else {
            self.find.running = false;
            cx.notify();
            return;
        };
        let re = match q.compile() {
            Ok(r) => r,
            Err(e) => {
                self.find.error = if q.pattern.is_empty() { None } else { Some(e) };
                self.find.running = false;
                cx.notify();
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.find.cancel = cancel.clone();
        self.find.running = true;
        self.find.version = self.doc.version;
        let hay = Haystack::from(&self.doc.storage);
        let version = self.doc.version;
        self.find._task = Some(cx.spawn(async move |this, cx| {
            let out = cx.background_spawn(async move { search::find_all(&hay, &re, &cancel, |_| {}) }).await;
            if out.cancelled {
                return;
            }
            this.update(cx, |this, cx| {
                if this.doc.version != version {
                    return;
                }
                this.find.matches = Arc::new(out.matches);
                this.find.truncated = out.truncated;
                this.find.running = false;
                if this.find.current.is_none() && !this.find.matches.is_empty() {
                    let ix = this.find.matches.partition_point(|m| m.start < this.sel.range().start);
                    this.find.current = Some(ix % this.find.matches.len());
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let n = self.find.matches.len();
        if n == 0 {
            return;
        }
        let cur = self.sel.range();
        let ix = if forward {
            let i = self.find.matches.partition_point(|m| m.start < cur.end.max(cur.start + if cur.is_empty() { 0 } else { 1 }));
            let i = if self.find.matches.get(i).is_some_and(|m| *m == cur) { i + 1 } else { i };
            i % n
        } else {
            let i = self.find.matches.partition_point(|m| m.start < cur.start);
            (i + n - 1) % n
        };
        self.find.current = Some(ix);
        let m = self.find.matches[ix].clone();
        self.select_range(m.start, m.end, true, cx);
    }

    pub fn replace_current(&mut self, replacement: &str, cx: &mut Context<Self>) {
        let Some(q) = self.find.query.clone() else { return };
        let r = self.sel.range();
        let is_match = self.find.matches.binary_search_by(|m| m.start.cmp(&r.start)).ok().is_some_and(|i| self.find.matches[i] == r);
        if !is_match {
            self.find_step(true, cx);
            return;
        }
        let matched = self.doc.slice_to_string(r.clone());
        let rep = search::expand_one(&matched, &q, replacement);
        let before = self.sel;
        let c = self.doc.edit(r, &rep, EditKind::Other, before);
        self.sel = Selection::caret(c);
        self.after_edit(cx);
        self.refresh_search(cx);
        // move to the next one once the search re-runs
        self.find.current = None;
    }

    pub fn replace_all(&mut self, replacement: String, cx: &mut Context<Self>) {
        let Some(q) = self.find.query.clone() else { return };
        if !self.doc.is_editable() {
            return;
        }
        let text = self.doc.text();
        let version = self.doc.version;
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { search::replace_all(&text, &q, &replacement).map(|(s, n)| (s, n, text.len())) }).await;
            this.update(cx, |this, cx| {
                if this.doc.version != version {
                    return;
                }
                match res {
                    Ok((new_text, n, old_len)) if n > 0 => {
                        let before = this.sel;
                        this.doc.edit_many(&[(0..old_len, new_text)], before, Selection::caret(before.head.min(old_len)));
                        let len = this.doc.len();
                        this.sel = Selection::caret(before.head.min(len));
                        this.status = Some(format!("Replaced {n} occurrence{}", if n == 1 { "" } else { "s" }).into());
                        this.after_edit(cx);
                        this.refresh_search(cx);
                    }
                    Ok(_) => this.status = Some("No matches".into()),
                    Err(e) => this.status = Some(e.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ cursor helpers

    pub fn cursor_point(&self) -> (usize, usize) {
        self.doc.offset_to_point(self.sel.head)
    }

    fn line_string(&self, line: usize) -> String {
        let mut s = String::new();
        self.doc.line_text(line, &mut s);
        s
    }

    fn prev_char(&self, off: usize) -> usize {
        let (line, col) = self.doc.offset_to_point(off);
        if col == 0 {
            if line == 0 {
                return 0;
            }
            return self.doc.line_end(line - 1);
        }
        let s = self.line_string(line);
        let col = col.min(s.len());
        let p = s[..col].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        self.doc.line_start(line) + p
    }

    fn next_char(&self, off: usize) -> usize {
        let (line, col) = self.doc.offset_to_point(off);
        let len = self.doc.line_len(line);
        if col >= len {
            if line + 1 >= self.doc.line_count() {
                return self.doc.len().min(self.doc.line_end(line));
            }
            return self.doc.line_start(line + 1);
        }
        let s = self.line_string(line);
        let n = s[col.min(s.len())..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        self.doc.line_start(line) + col + n
    }

    fn word_left_of(&self, off: usize) -> usize {
        let (line, col) = self.doc.offset_to_point(off);
        if col == 0 {
            return self.prev_char(off);
        }
        let s = self.line_string(line);
        self.doc.line_start(line) + crate::input::word_left(&s, col.min(s.len()))
    }

    fn word_right_of(&self, off: usize) -> usize {
        let (line, col) = self.doc.offset_to_point(off);
        if col >= self.doc.line_len(line) {
            return self.next_char(off);
        }
        let s = self.line_string(line);
        self.doc.line_start(line) + crate::input::word_right(&s, col.min(s.len()))
    }

    fn word_at(&self, off: usize) -> (usize, usize) {
        let (line, col) = self.doc.offset_to_point(off);
        let s = self.line_string(line);
        let col = col.min(s.len());
        let start_ls = self.doc.line_start(line);
        let a = s[..col].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i).unwrap_or(col);
        let b = col + s[col..].chars().take_while(|c| is_word(*c)).map(|c| c.len_utf8()).sum::<usize>();
        if a == b {
            // not on a word: select the single char
            let n = s[col..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            return (start_ls + col, start_ls + col + n);
        }
        (start_ls + a, start_ls + b)
    }

    fn line_bounds(&self, off: usize) -> (usize, usize) {
        let line = self.doc.byte_to_line(off);
        let a = self.doc.line_start(line);
        let b = if line + 1 < self.doc.line_count() { self.doc.line_start(line + 1) } else { self.doc.len() };
        (a, b)
    }

    pub(crate) fn set_head(&mut self, head: usize, extend: bool, cx: &mut Context<Self>) {
        let head = head.min(self.doc.len());
        if extend {
            self.sel.head = head;
        } else {
            self.sel = Selection::caret(head);
        }
        self.doc.undo.seal();
        self.autoscroll = true;
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_range(&mut self, a: usize, b: usize, center: bool, cx: &mut Context<Self>) {
        self.sel = Selection::new(a.min(self.doc.len()), b.min(self.doc.len()));
        self.autoscroll = true;
        self.center_on_autoscroll = center;
        self.goal_x = None;
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    pub fn goto_line(&mut self, line1: usize, cx: &mut Context<Self>) {
        let line = line1.saturating_sub(1).min(self.doc.line_count().saturating_sub(1));
        let off = self.doc.line_start(line);
        // put the target a third of the way down the viewport
        self.top_line = line.saturating_sub(self.rows_visible() / 3);
        self.top_offset = px(0.);
        self.select_range(off, off, false, cx);
        cx.emit(EditorEvent::Scrolled);
    }

    pub fn scroll_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.top_line = line.min(self.doc.line_count().saturating_sub(1));
        self.top_offset = px(0.);
        cx.emit(EditorEvent::Scrolled);
        cx.notify();
    }

    /// Scroll so `line` (fractional: 10.5 = halfway through line 10's wrapped block) is at the top.
    pub fn scroll_to_line_f(&mut self, line: f64, cx: &mut Context<Self>) {
        let n = self.doc.line_count().saturating_sub(1);
        let l = (line.max(0.0).floor() as usize).min(n);
        let frac = if l as f64 > line { 0.0 } else { (line - l as f64).clamp(0.0, 0.999) } as f32;
        let h = self.line_block_height(l);
        let off = h * frac;
        if self.top_line == l && (self.top_offset - off).abs() < px(0.5) {
            return;
        }
        self.top_line = l;
        self.top_offset = off;
        cx.emit(EditorEvent::Scrolled);
        cx.notify();
    }

    /// The top of the view as a fractional source line (see `scroll_to_line_f`).
    pub fn top_line_f(&self) -> f64 {
        let h = f32::from(self.line_block_height(self.top_line)).max(1.0);
        self.top_line as f64 + (f32::from(self.top_offset) / h).clamp(0.0, 0.999) as f64
    }

    /// Height of a source line as laid out (wrapped rows), or one row if not on screen.
    fn line_block_height(&self, line: usize) -> Pixels {
        self.layout
            .as_ref()
            .and_then(|lay| lay.lines.iter().find(|l| l.line == line).map(|l| l.height))
            .filter(|h| *h > px(0.))
            .unwrap_or_else(|| self.line_height())
    }

    fn move_h(&mut self, dir: i32, word: bool, extend: bool, cx: &mut Context<Self>) {
        self.goal_x = None;
        let r = self.sel.range();
        let head = if !extend && !self.sel.is_empty() && !word {
            if dir < 0 { r.start } else { r.end }
        } else if word {
            if dir < 0 { self.word_left_of(self.sel.head) } else { self.word_right_of(self.sel.head) }
        } else if dir < 0 {
            self.prev_char(self.sel.head)
        } else {
            self.next_char(self.sel.head)
        };
        self.set_head(head, extend, cx);
    }

    /// Point (relative to the text origin) of a byte offset, if its line is laid out.
    fn pos_for_offset(&self, off: usize) -> Option<(Point<Pixels>, &VisLine)> {
        let lay = self.layout.as_ref()?;
        let line = self.doc.byte_to_line(off);
        let vl = lay.lines.iter().find(|l| l.line == line)?;
        let col = off.saturating_sub(vl.start).min(vl.len);
        let d = vl.map.buf_to_disp(col);
        let p = vl.shaped.position_for_index(d.min(vl.shaped.len()), lay.line_height).unwrap_or(point(vl.shaped.width(), px(0.)));
        Some((point(p.x, vl.y + p.y), vl))
    }

    /// Byte offset under a point relative to the editor's text origin (y relative to bounds top).
    fn offset_for_point(&self, x: Pixels, y: Pixels) -> usize {
        let Some(lay) = self.layout.as_ref() else { return self.sel.head };
        let Some(first) = lay.lines.first() else { return 0 };
        if y < first.y {
            return if first.line == 0 && self.top_offset <= px(0.) { 0 } else { first.start };
        }
        for vl in &lay.lines {
            if y >= vl.y && y < vl.y + vl.height {
                let local = point(x.max(px(0.)), y - vl.y);
                let d = match vl.shaped.closest_index_for_position(local, lay.line_height) {
                    Ok(i) | Err(i) => i,
                };
                let b = vl.map.disp_to_buf(d).min(vl.len);
                return vl.start + b;
            }
        }
        let last = lay.lines.last().unwrap();
        last.start + last.len
    }

    fn move_v(&mut self, rows: i32, extend: bool, cx: &mut Context<Self>) {
        let line_h = self.layout.as_ref().map(|l| l.line_height).unwrap_or(px(20.));
        let head = self.sel.head;
        if !extend && !self.sel.is_empty() && rows.abs() == 1 {
            let r = self.sel.range();
            let to = if rows < 0 { r.start } else { r.end };
            self.sel = Selection::caret(to);
        }
        // Visual-row movement when the target row is laid out (word wrap aware).
        if let Some((p, _)) = self.pos_for_offset(self.sel.head) {
            let gx = *self.goal_x.get_or_insert(p.x);
            let ty = p.y + line_h * rows as f32 + line_h / 2.;
            let lay = self.layout.as_ref().unwrap();
            let inside = lay.lines.first().is_some_and(|f| ty >= f.y) && lay.lines.last().is_some_and(|l| ty < l.y + l.height);
            if inside {
                let off = self.offset_for_point(gx, ty);
                self.sel = if extend { Selection::new(self.sel.anchor, head) } else { self.sel };
                let gx_keep = self.goal_x;
                self.set_head(off, extend, cx);
                self.goal_x = gx_keep;
                return;
            }
        }
        // Fallback: logical lines, same byte column.
        let (line, col) = self.doc.offset_to_point(self.sel.head);
        let target = (line as i64 + rows as i64).clamp(0, self.doc.line_count().saturating_sub(1) as i64) as usize;
        let off = if rows < 0 && line == 0 {
            0
        } else if rows > 0 && line + 1 >= self.doc.line_count() {
            self.doc.len()
        } else {
            self.doc.point_to_offset(target, col)
        };
        let gx_keep = self.goal_x;
        self.set_head(off, extend, cx);
        self.goal_x = gx_keep;
    }

    fn rows_visible(&self) -> usize {
        self.layout.as_ref().map(|l| l.rows_visible).unwrap_or(30).max(1)
    }

    // ------------------------------------------------------------ editing

    fn ensure_editable(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if self.doc.is_editable() {
            return true;
        }
        if !self.converting {
            cx.emit(EditorEvent::WantsEditable(text.to_string()));
        }
        false
    }

    fn after_edit(&mut self, cx: &mut Context<Self>) {
        self.autoscroll = true;
        self.goal_x = None;
        self.marked = None;
        self.status = None;
        if self.find.query.is_some() {
            self.refresh_search(cx);
        }
        self.schedule_highlight(cx, Duration::from_millis(50));
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    pub fn insert(&mut self, text: &str, kind: EditKind, cx: &mut Context<Self>) {
        if !self.ensure_editable(text, cx) {
            return;
        }
        let before = self.sel;
        let r = self.sel.range();
        let kind = if !r.is_empty() { EditKind::Other } else { kind };
        let c = self.doc.edit(r, text, kind, before);
        self.sel = Selection::caret(c);
        self.after_edit(cx);
    }

    /// Apply an edit coming from elsewhere (e.g. a task checkbox clicked in the preview).
    pub fn apply_external_edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if !self.doc.is_editable() {
            return;
        }
        let before = self.sel;
        self.doc.edit(range, text, EditKind::Other, before);
        self.sel = before;
        self.after_edit(cx);
        self.autoscroll = false;
    }

    fn delete_range(&mut self, r: Range<usize>, cx: &mut Context<Self>) {
        if r.is_empty() || !self.ensure_editable("", cx) {
            return;
        }
        let before = self.sel;
        let c = self.doc.edit(r, "", EditKind::Delete, before);
        self.sel = Selection::caret(c);
        self.after_edit(cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        let r = if self.sel.is_empty() { self.prev_char(self.sel.head)..self.sel.head } else { self.sel.range() };
        self.delete_range(r, cx);
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        let r = if self.sel.is_empty() { self.sel.head..self.next_char(self.sel.head) } else { self.sel.range() };
        self.delete_range(r, cx);
    }
    fn delete_word_left(&mut self, _: &DeleteWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let r = if self.sel.is_empty() { self.word_left_of(self.sel.head)..self.sel.head } else { self.sel.range() };
        self.delete_range(r, cx);
    }
    fn delete_word_right(&mut self, _: &DeleteWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let r = if self.sel.is_empty() { self.sel.head..self.word_right_of(self.sel.head) } else { self.sel.range() };
        self.delete_range(r, cx);
    }

    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        let le = self.doc.line_ending.as_str();
        let (line, col) = self.doc.offset_to_point(self.sel.range().start);
        let s = self.line_string(line);
        let indent: String = s.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut text = format!("{le}{indent}");
        if self.lang == Lang::Markdown && self.sel.is_empty() {
            let rest = &s[indent.len()..];
            let marker = list_marker(rest);
            if let Some((m, mlen)) = marker {
                if rest[mlen..].trim().is_empty() && col >= s.len() {
                    // empty list item: Enter ends the list (remove the marker)
                    let ls = self.doc.line_start(line);
                    let before = self.sel;
                    let c = self.doc.edit(ls..ls + s.len(), "", EditKind::Other, before);
                    self.sel = Selection::caret(c);
                    self.after_edit(cx);
                    return;
                }
                text.push_str(&m);
            }
        }
        self.insert(&text, EditKind::Other, cx);
    }

    fn sel_single_line(&self) -> bool {
        let r = self.sel.range();
        self.doc.byte_to_line(r.start) == self.doc.byte_to_line(r.end)
    }

    /// The clipboard's text when it is one web address.
    fn clipboard_url(&self, cx: &App) -> Option<String> {
        let t = cx.read_from_clipboard().and_then(|i| i.text())?;
        let t = t.trim();
        let ok = (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("mailto:")) && !t.contains(char::is_whitespace) && t.len() < 2048;
        ok.then(|| t.to_string())
    }

    /// Apply a Markdown formatting command to the selection (one undo step).
    pub fn format(&mut self, fmt: Fmt, cx: &mut Context<Self>) {
        if self.lang != Lang::Markdown || !self.ensure_editable("", cx) {
            return;
        }
        let r = self.sel.range();
        let first = self.doc.byte_to_line(r.start);
        let last = self.doc.byte_to_line(r.end);
        let ls = self.doc.line_start(first);
        let le = self.doc.line_end(last);
        let raw = self.doc.slice_to_string(ls..le);
        // work on \n text; map offsets across \r\n
        let crlf = raw.contains('\r');
        let region = if crlf { raw.replace("\r\n", "\n") } else { raw.clone() };
        let to_lf = |abs: usize| {
            let p = abs - ls;
            if crlf { p - raw[..p].matches('\r').count() } else { p }
        };
        let (anchor, head) = (to_lf(self.sel.anchor.clamp(ls, le)), to_lf(self.sel.head.clamp(ls, le)));
        let Some(c) = peekmd_core::mdfmt::apply(&fmt, &region, anchor, head) else { return };
        let le_str = self.doc.line_ending.as_str();
        let from_lf = |s: &str, p: usize| if crlf { p + s[..p].matches('\n').count() * (le_str.len() - 1) } else { p };
        let start = ls + from_lf(&region, c.range.start);
        let end = ls + from_lf(&region, c.range.end);
        let text = if crlf { c.text.replace('\n', le_str) } else { c.text.clone() };
        // the new selection is measured in the region after the change
        let mut after = region.clone();
        after.replace_range(c.range.clone(), &c.text);
        let before = self.sel;
        self.doc.edit(start..end, &text, EditKind::Other, before);
        self.doc.undo.seal();
        self.sel = Selection::new(ls + from_lf(&after, c.anchor), ls + from_lf(&after, c.head));
        self.after_edit(cx);
    }

    fn indent_unit(&self) -> String {
        if self.cfg.insert_spaces { " ".repeat(self.cfg.tab_size as usize) } else { "\t".into() }
    }

    fn selected_lines(&self) -> Range<usize> {
        let r = self.sel.range();
        let a = self.doc.byte_to_line(r.start);
        let mut b = self.doc.byte_to_line(r.end);
        if b > a && self.doc.line_start(b) == r.end {
            b -= 1;
        }
        a..b + 1
    }

    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.ensure_editable("", cx) {
            return;
        }
        let lines = self.selected_lines();
        if self.sel.is_empty() || lines.len() == 1 && !self.sel_covers_line() {
            let unit = if self.cfg.insert_spaces {
                let (_, col) = self.cursor_point();
                " ".repeat(self.cfg.tab_size as usize - col % self.cfg.tab_size as usize)
            } else {
                "\t".into()
            };
            self.insert(&unit, EditKind::Insert, cx);
            return;
        }
        let unit = self.indent_unit();
        let edits: Vec<(Range<usize>, String)> = lines.clone().map(|l| {
            let s = self.doc.line_start(l);
            (s..s, unit.clone())
        }).collect();
        let before = self.sel;
        let n = unit.len();
        let (a, b) = (before.anchor, before.head);
        self.doc.edit_many(&edits, before, before);
        let first_ls = self.doc.line_start(lines.start);
        let shift = |p: usize, lines_before: usize| p + n * lines_before;
        let la = self.doc.byte_to_line(a).saturating_sub(lines.start) + 1;
        let lb = self.doc.byte_to_line(b).saturating_sub(lines.start) + 1;
        let _ = first_ls;
        self.sel = Selection::new(shift(a, la.min(lines.len())), shift(b, lb.min(lines.len())));
        self.after_edit(cx);
    }

    fn sel_covers_line(&self) -> bool {
        let r = self.sel.range();
        let (l, _) = self.doc.offset_to_point(r.start);
        r.end - r.start >= self.doc.line_len(l) && self.doc.line_len(l) > 0
    }

    fn outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.ensure_editable("", cx) {
            return;
        }
        let tab = self.cfg.tab_size as usize;
        let mut edits = vec![];
        for l in self.selected_lines() {
            let s = self.line_string(l);
            let n = if s.starts_with('\t') { 1 } else { s.chars().take(tab).take_while(|c| *c == ' ').count() };
            if n > 0 {
                let ls = self.doc.line_start(l);
                edits.push((ls..ls + n, String::new()));
            }
        }
        if edits.is_empty() {
            return;
        }
        let before = self.sel;
        self.doc.edit_many(&edits, before, before);
        let len = self.doc.len();
        self.sel = Selection::new(before.anchor.min(len), before.head.min(len));
        self.after_edit(cx);
    }

    fn copy_text(&self) -> Option<String> {
        if self.sel.is_empty() {
            // copy the whole line like most editors
            let (a, b) = self.line_bounds(self.sel.head);
            return Some(self.doc.slice_to_string(a..b));
        }
        Some(self.doc.slice_to_string(self.sel.range()))
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.copy_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
        }
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.copy_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
            let r = if self.sel.is_empty() { let (a, b) = self.line_bounds(self.sel.head); a..b } else { self.sel.range() };
            self.delete_range(r, cx);
        }
    }
    fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        // a link pasted over selected words in Markdown makes them a link
        if self.lang == Lang::Markdown && !self.sel.is_empty() && self.sel_single_line() {
            if let Some(url) = self.clipboard_url(cx) {
                let sel_text = self.doc.slice_to_string(self.sel.range());
                if !sel_text.trim().starts_with("http") {
                    self.format(Fmt::Link(Some(url)), cx);
                    return;
                }
            }
        }
        // an untitled tab is plain text until formatted text, an image or files are pasted
        // into it: then it's Markdown
        let untitled = self.doc.path.is_none() && self.lang == Lang::Plain;
        if (self.lang == Lang::Markdown || untitled) && self.doc.is_editable() && self.paste_rich(untitled, cx) {
            return;
        }
        if cx.read_from_clipboard().and_then(|i| i.text()).is_none() && gpui::peekmd_clipboard::has_image_or_files() {
            self.status = Some("Images and files paste into Markdown (.md) files".into());
            cx.notify();
            return;
        }
        self.paste_plain(&PastePlain, w, cx);
    }

    /// Ctrl+V in the viewer: what's on the clipboard goes at the end of the document, after a
    /// blank line.
    pub fn paste_at_end(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let has_something = cx.read_from_clipboard().and_then(|i| i.text()).is_some() || gpui::peekmd_clipboard::has_image_or_files();
        if !has_something || !self.doc.is_editable() {
            return;
        }
        let n = self.doc.len();
        self.set_head(n, false, cx);
        let last = self.doc.byte_to_line(n);
        let blank = |l: usize| self.doc.slice_to_string(self.doc.line_start(l)..self.doc.line_end(l)).trim().is_empty();
        let gap = if !blank(last) { "\n\n" } else if last > 0 && !blank(last - 1) { "\n" } else { "" };
        if !gap.is_empty() {
            let gap = normalize_to(gap, self.doc.line_ending).into_owned();
            self.insert(&gap, EditKind::Other, cx);
        }
        self.paste(&Paste, w, cx);
    }

    /// Ctrl+Shift+V: the clipboard's plain text, whatever else is on it.
    fn paste_plain(&mut self, _: &PastePlain, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
            let t = normalize_to(&t, self.doc.line_ending).into_owned();
            self.insert(&t, EditKind::Other, cx);
        }
    }

    /// Paste into Markdown: formatted text as Markdown, an image as a file in `assets` and a
    /// link to it. False when plain text is the best there is.
    fn paste_rich(&mut self, untitled: bool, cx: &mut Context<Self>) -> bool {
        let rich = crate::paste::read(self.doc.path.as_deref());
        if untitled && !matches!(rich, crate::paste::Rich::Plain) {
            cx.emit(EditorEvent::BecameMarkdown);
        }
        match rich {
            crate::paste::Rich::Plain => false,
            crate::paste::Rich::Markdown(md) => {
                let md = self.fit_blocks(&md);
                let md = normalize_to(&md, self.doc.line_ending).into_owned();
                self.insert(&md, EditKind::Other, cx);
                true
            }
            crate::paste::Rich::Image(job) => {
                self.status = Some("Saving the pasted image…".into());
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let res = cx.background_spawn(async move { job.run() }).await;
                    this.update(cx, |e, cx| match res {
                        Ok(md) => {
                            e.insert(&md, EditKind::Other, cx);
                            e.status = None;
                            cx.notify();
                        }
                        Err(err) => {
                            e.status = Some(err.into());
                            cx.notify();
                        }
                    })
                    .ok();
                })
                .detach();
                true
            }
        }
    }

    /// Pasted blocks (a list, a table, several paragraphs) start on a line of their own and
    /// leave a blank line before the text that follows.
    fn fit_blocks(&self, md: &str) -> String {
        if !md.contains('\n') {
            return md.to_string();
        }
        let r = self.sel.range();
        let (ls, le) = (self.doc.line_start(self.doc.byte_to_line(r.start)), self.doc.line_end(self.doc.byte_to_line(r.end)));
        let before = self.doc.slice_to_string(ls..r.start);
        let after = self.doc.slice_to_string(r.end..le);
        let mut out = String::new();
        if !before.trim().is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(md);
        if !after.trim().is_empty() {
            out.push_str("\n\n");
        }
        out
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.doc.undo() {
            self.sel = s;
            self.after_edit(cx);
        }
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.doc.redo() {
            self.sel = s;
            self.after_edit(cx);
        }
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.sel = Selection::new(0, self.doc.len());
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }
    fn select_line(&mut self, _: &SelectLine, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.sel.range();
        let (a, _) = self.line_bounds(r.start);
        let (_, b) = self.line_bounds(if r.end > r.start { r.end - 1 } else { r.end });
        let b = if self.sel.is_empty() || self.sel.range().start != a { b } else { self.line_bounds(b.min(self.doc.len())).1 };
        self.select_range(a, b, false, cx);
    }
    fn duplicate_line(&mut self, _: &DuplicateLine, _: &mut Window, cx: &mut Context<Self>) {
        if !self.ensure_editable("", cx) {
            return;
        }
        let lines = self.selected_lines();
        let a = self.doc.line_start(lines.start);
        let b = self.doc.line_end(lines.end - 1);
        let text = self.doc.slice_to_string(a..b);
        let le = self.doc.line_ending.as_str();
        let before = self.sel;
        self.doc.edit(b..b, &format!("{le}{text}"), EditKind::Other, before);
        let shift = text.len() + le.len();
        self.sel = Selection::new(before.anchor + shift, before.head + shift);
        self.after_edit(cx);
    }
    fn delete_line(&mut self, _: &DeleteLine, _: &mut Window, cx: &mut Context<Self>) {
        let lines = self.selected_lines();
        let a = self.doc.line_start(lines.start);
        let b = if lines.end < self.doc.line_count() { self.doc.line_start(lines.end) } else { self.doc.len() };
        // deleting the last line also removes the break before it
        let a = if b == self.doc.len() && lines.start > 0 { self.doc.line_end(lines.start - 1) } else { a };
        self.delete_range(a..b, cx);
    }
    fn move_line(&mut self, up: bool, cx: &mut Context<Self>) {
        if !self.ensure_editable("", cx) {
            return;
        }
        let lines = self.selected_lines();
        if (up && lines.start == 0) || (!up && lines.end >= self.doc.line_count()) {
            return;
        }
        let le = self.doc.line_ending.as_str().to_string();
        let a = self.doc.line_start(lines.start);
        let b = self.doc.line_end(lines.end - 1);
        let block = self.doc.slice_to_string(a..b);
        let before = self.sel;
        if up {
            let pa = self.doc.line_start(lines.start - 1);
            let prev = self.doc.slice_to_string(pa..self.doc.line_end(lines.start - 1));
            self.doc.edit_many(&[(pa..b, format!("{block}{le}{prev}"))], before, before);
            let d = prev.len() + le.len();
            self.sel = Selection::new(before.anchor - d, before.head - d);
        } else {
            let nb = self.doc.line_end(lines.end);
            let next = self.doc.slice_to_string(self.doc.line_start(lines.end)..nb);
            self.doc.edit_many(&[(a..nb, format!("{next}{le}{block}"))], before, before);
            let d = next.len() + le.len();
            self.sel = Selection::new(before.anchor + d, before.head + d);
        }
        self.after_edit(cx);
    }

    fn page(&mut self, dir: i32, extend: bool, cx: &mut Context<Self>) {
        let rows = self.rows_visible().saturating_sub(1).max(1);
        let (line, col) = self.cursor_point();
        let target = (line as i64 + dir as i64 * rows as i64).clamp(0, self.doc.line_count().saturating_sub(1) as i64) as usize;
        self.top_line = (self.top_line as i64 + dir as i64 * rows as i64).clamp(0, self.doc.line_count().saturating_sub(1) as i64) as usize;
        self.top_offset = px(0.);
        let off = self.doc.point_to_offset(target, col);
        self.set_head(off, extend, cx);
        cx.emit(EditorEvent::Scrolled);
    }

    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        if self.follow {
            self.scroll_to_end(cx);
        }
        cx.emit(EditorEvent::FollowToggled);
        cx.notify();
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows_visible();
        let n = self.doc.line_count();
        self.top_line = n.saturating_sub(rows.saturating_sub(1)).min(n.saturating_sub(1));
        self.top_offset = px(0.);
        cx.emit(EditorEvent::Scrolled);
        cx.notify();
    }

    // ------------------------------------------------------------ scrolling

    fn line_height(&self) -> Pixels {
        px((self.cfg.font_size * 1.5).round())
    }

    fn scroll_by(&mut self, dy: Pixels, cx: &mut Context<Self>) {
        let lh = self.line_height();
        let n = self.doc.line_count();
        // Line heights for wrapped lines come from the last layout when available.
        let height_of = |this: &Self, line: usize| -> Pixels {
            if !this.cfg.wrap {
                return lh;
            }
            this.layout.as_ref().and_then(|l| l.lines.iter().find(|v| v.line == line)).map(|v| v.height).unwrap_or(lh)
        };
        let mut off = self.top_offset + dy;
        while off < px(0.) && self.top_line > 0 {
            self.top_line -= 1;
            off += height_of(self, self.top_line);
        }
        if off < px(0.) {
            off = px(0.);
        }
        loop {
            let h = height_of(self, self.top_line);
            if off >= h && self.top_line + 1 < n {
                off -= h;
                self.top_line += 1;
            } else {
                break;
            }
        }
        if self.top_line + 1 >= n {
            off = px(0.);
        }
        self.top_offset = off;
        if dy > px(0.) && self.follow && self.top_line + self.rows_visible() < n {
            // scrolling manually doesn't cancel follow; scrolling up does
        }
        if dy < px(0.) && self.follow {
            self.follow = false;
            cx.emit(EditorEvent::FollowToggled);
        }
        cx.emit(EditorEvent::Scrolled);
        cx.notify();
    }

    fn on_scroll(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.modifiers.control {
            return; // zoom is handled by the workspace
        }
        let lh = self.line_height();
        let d = ev.delta.pixel_delta(lh);
        if ev.modifiers.shift || d.x.abs() > d.y.abs() {
            if !self.cfg.wrap {
                let dx = if ev.modifiers.shift { d.y } else { d.x };
                self.scroll_x = (self.scroll_x - dx).max(px(0.));
                cx.notify();
            }
            return;
        }
        self.scroll_by(-d.y, cx);
        self.show_scrollbar(cx);
    }

    /// Show the overlay scrollbar and schedule its fade-out.
    pub fn show_scrollbar(&mut self, cx: &mut Context<Self>) {
        self.sbar.poke();
        self.sbar_hide = Some(crate::scrollbar::hide_timer(cx));
    }

    /// Scrolled fraction (0..=1) and visible fraction of the document, in lines.
    fn scroll_fracs(&self, rows: usize) -> (f64, f64) {
        let n = self.doc.line_count().max(1);
        let max = n.saturating_sub(rows).max(1) as f64;
        let top = self.top_line as f64 + f64::from(self.top_offset) / f64::from(self.line_height()).max(1.0);
        ((top / max).clamp(0.0, 1.0), (rows as f64 / n as f64).min(1.0))
    }

    fn thumb(&self, lay: &EditorLayout) -> crate::scrollbar::Thumb {
        let (pos, vis) = self.scroll_fracs(lay.rows_visible);
        crate::scrollbar::Thumb::new(lay.scrollbar, pos, vis)
    }

    // ------------------------------------------------------------ mouse

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let Some(lay) = self.layout.clone() else { return };
        if lay.scrollbar.contains(&ev.position) && self.doc.line_count() > lay.rows_visible {
            // grab the thumb where it was hit; a track click centres the thumb under the
            // pointer and keeps dragging from there
            let th = self.thumb(&lay);
            let grab = if th.contains_y(ev.position.y) { f32::from(ev.position.y - th.top) } else { f32::from(th.height) / 2. };
            let (start, _) = self.scroll_fracs(lay.rows_visible);
            self.sbar.drag = Some((grab, start));
            self.scroll_from_bar(ev.position.y, cx);
            return;
        }
        let x = ev.position.x - lay.text_x + self.scroll_x;
        let y = ev.position.y - lay.bounds.top();
        let off = self.offset_for_point(x, y);
        let now = Instant::now();
        let clicks = match self.last_click {
            Some((t, n)) if now.duration_since(t) < Duration::from_millis(450) => n + 1,
            _ => 1,
        };
        let clicks = if ev.click_count > 1 { ev.click_count } else { clicks };
        self.last_click = Some((now, clicks));
        self.goal_x = None;
        self.doc.undo.seal();
        match clicks {
            1 => {
                if ev.modifiers.shift {
                    self.sel.head = off;
                } else {
                    self.sel = Selection::caret(off);
                }
                self.selecting = Some(SelectMode::Char);
            }
            2 => {
                let (a, b) = self.word_at(off);
                self.sel = Selection::new(a, b);
                self.selecting = Some(SelectMode::Word(a, b));
            }
            _ => {
                let (a, b) = self.line_bounds(off);
                self.sel = Selection::new(a, b);
                self.selecting = Some(SelectMode::Line(a, b));
            }
        }
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    fn scroll_from_bar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(lay) = self.layout.clone() else { return };
        let Some((grab, _)) = self.sbar.drag else { return };
        let th = self.thumb(&lay);
        let frac = crate::scrollbar::pos_for(lay.scrollbar, th.height, y, grab);
        self.set_scroll_frac(frac, &lay);
        self.show_scrollbar(cx);
        self.after_bar_scroll(frac, cx);
    }

    fn set_scroll_frac(&mut self, frac: f64, lay: &EditorLayout) {
        // f64 maths: exact for millions of lines; the sub-line part becomes a pixel offset
        let n = self.doc.line_count();
        let max = n.saturating_sub(lay.rows_visible) as f64;
        let top = (frac * max).clamp(0.0, max.max(0.0));
        self.top_line = (top.floor() as usize).min(n.saturating_sub(1));
        self.top_offset = if self.cfg.wrap { px(0.) } else { lay.line_height * (top.fract() as f32) };
    }

    fn after_bar_scroll(&mut self, frac: f64, cx: &mut Context<Self>) {
        if self.follow && frac < 0.98 {
            self.follow = false;
            cx.emit(EditorEvent::FollowToggled);
        }
        cx.emit(EditorEvent::Scrolled);
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, start)) = self.sbar.drag {
            let Some(lay) = self.layout.clone() else { return };
            let strip = lay.scrollbar;
            if (ev.position.x - strip.center().x).abs() > px(crate::scrollbar::SNAP_BACK) {
                // pointer far beside the bar: snap back to where the drag began (Windows)
                self.set_scroll_frac(start, &lay);
                self.show_scrollbar(cx);
                self.after_bar_scroll(start, cx);
            } else {
                self.scroll_from_bar(ev.position.y, cx);
            }
            return;
        }
        if ev.pressed_button.is_none() {
            if let Some(lay) = self.layout.as_ref() {
                let strip = lay.scrollbar;
                if self.sbar.set_hover(strip, ev.position) {
                    if !self.sbar.hovered {
                        self.show_scrollbar(cx);
                    }
                    cx.notify();
                }
            }
        }
        let Some(mode) = self.selecting else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = None;
            return;
        }
        let Some(lay) = self.layout.clone() else { return };
        // drag beyond the edges scrolls
        if ev.position.y < lay.bounds.top() {
            self.scroll_by(-lay.line_height, cx);
        } else if ev.position.y > lay.bounds.bottom() {
            self.scroll_by(lay.line_height, cx);
        }
        let x = ev.position.x - lay.text_x + self.scroll_x;
        let y = ev.position.y - lay.bounds.top();
        let off = self.offset_for_point(x, y);
        match mode {
            SelectMode::Char => self.sel.head = off,
            SelectMode::Word(a, b) => {
                let (wa, wb) = self.word_at(off);
                self.sel = if off < a { Selection::new(b, wa) } else { Selection::new(a, wb.max(b)) };
            }
            SelectMode::Line(a, b) => {
                let (la, lb) = self.line_bounds(off);
                self.sel = if off < a { Selection::new(b, la) } else { Selection::new(a, lb.max(b)) };
            }
        }
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting = None;
        if self.sbar.drag.take().is_some() {
            self.show_scrollbar(cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ utf-16 helpers for IME

    fn utf16_to_byte(&self, u: usize) -> usize {
        match self.doc.rope() {
            Some(r) => {
                let u = u.min(r.len_utf16_cu());
                r.char_to_byte(r.utf16_cu_to_char(u))
            }
            None => u,
        }
    }
    fn byte_to_utf16(&self, b: usize) -> usize {
        match self.doc.rope() {
            Some(r) => {
                let b = b.min(r.len_bytes());
                r.char_to_utf16_cu(r.byte_to_char(b))
            }
            None => b,
        }
    }
}

/// Markdown list continuation: returns the marker to insert on the next line and the length of
/// the marker on this one.
fn list_marker(rest: &str) -> Option<(String, usize)> {
    for b in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] "] {
        if rest.starts_with(b) {
            return Some((format!("{}[ ] ", &b[..2]), b.len()));
        }
    }
    for b in ["- ", "* ", "+ "] {
        if rest.starts_with(b) {
            return Some((b.to_string(), 2));
        }
    }
    let digits = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 10 {
        let after = &rest[digits..];
        if after.starts_with(". ") || after.starts_with(") ") {
            let n: u64 = rest[..digits].parse().ok()?;
            return Some((format!("{}{} ", n + 1, &after[..1]), digits + 2));
        }
    }
    if rest.starts_with("> ") {
        return Some(("> ".into(), 2));
    }
    None
}

impl EntityInputHandler for Editor {
    fn text_for_range(&mut self, range_utf16: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let a = self.utf16_to_byte(range_utf16.start);
        let b = self.utf16_to_byte(range_utf16.end);
        actual.replace(self.byte_to_utf16(a)..self.byte_to_utf16(b));
        Some(self.doc.slice_to_string(a..b))
    }

    fn selected_text_range(&mut self, _ignore: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let r = self.sel.range();
        Some(UTF16Selection { range: self.byte_to_utf16(r.start)..self.byte_to_utf16(r.end), reversed: self.sel.head < self.sel.anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.byte_to_utf16(r.start)..self.byte_to_utf16(r.end))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.input_at = Some(Instant::now());
        if !self.ensure_editable(text, cx) {
            return;
        }
        let range = range_utf16
            .map(|r| self.utf16_to_byte(r.start)..self.utf16_to_byte(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.sel.range());
        let before = self.sel;
        // typing a mark over a selection wraps it: *word*, `code`, ~~word~~, [word]
        if self.lang == Lang::Markdown && range == self.sel.range() && self.marked.is_none() && !self.sel.is_empty() && self.sel_single_line() {
            let wrap = match text {
                "*" => Some(Fmt::Italic),
                "`" => Some(Fmt::Code),
                "~" => Some(Fmt::Strike),
                _ => None,
            };
            if let Some(f) = wrap {
                self.format(f, cx);
                return;
            }
            if let Some((open, close)) = match text { "_" => Some(("_", "_")), "[" => Some(("[", "]")), "(" => Some(("(", ")")), "\"" => Some(("\"", "\"")), _ => None } {
                let r = self.sel.range();
                let inner = self.doc.slice_to_string(r.clone());
                let before = self.sel;
                self.doc.edit(r.clone(), &format!("{open}{inner}{close}"), EditKind::Other, before);
                self.sel = Selection::new(r.start + open.len(), r.end + open.len());
                self.after_edit(cx);
                return;
            }
        }
        let text = if text.contains(['\n', '\r']) { normalize_to(text, self.doc.line_ending).into_owned() } else { text.to_string() };
        let kind = if range.is_empty() && text.chars().count() == 1 { EditKind::Insert } else { EditKind::Other };
        let c = self.doc.edit(range, &text, kind, before);
        self.sel = Selection::caret(c);
        self.marked = None;
        self.after_edit(cx);
    }

    fn replace_and_mark_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, new_sel: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        if !self.ensure_editable(text, cx) {
            return;
        }
        let range = range_utf16
            .map(|r| self.utf16_to_byte(r.start)..self.utf16_to_byte(r.end))
            .or(self.marked.clone())
            .unwrap_or(self.sel.range());
        let before = self.sel;
        let c = self.doc.edit(range.clone(), text, EditKind::Other, before);
        self.marked = if text.is_empty() { None } else { Some(range.start..range.start + text.len()) };
        self.sel = match new_sel {
            Some(ns) => {
                // new_sel is relative to the inserted text, in UTF-16
                let base16 = self.byte_to_utf16(range.start);
                Selection::new(self.utf16_to_byte(base16 + ns.start), self.utf16_to_byte(base16 + ns.end))
            }
            None => Selection::caret(c),
        };
        let marked = self.marked.clone();
        self.after_edit(cx);
        self.marked = marked;
    }

    fn bounds_for_range(&mut self, range_utf16: Range<usize>, _bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let a = self.utf16_to_byte(range_utf16.start);
        let lay = self.layout.as_ref()?;
        let (p, _) = self.pos_for_offset(a)?;
        let origin = point(lay.text_x - self.scroll_x + p.x, lay.bounds.top() + p.y);
        Some(Bounds::new(origin, size(px(2.), lay.line_height)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let lay = self.layout.as_ref()?;
        let off = self.offset_for_point(p.x - lay.text_x + self.scroll_x, p.y - lay.bounds.top());
        Some(self.byte_to_utf16(off))
    }
}

impl Render for Editor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.render_menu(cx);
        let auto_theme = self.theme.clone();
        let auto = crate::autoscroll::overlay(self, cx.entity(), &auto_theme);
        let mut ctx = gpui::KeyContext::new_with_defaults();
        ctx.add("Editor");
        if self.is_read_only() {
            ctx.add("readonly");
        }
        if self.lang == Lang::Markdown {
            ctx.add("markdown");
        }
        div()
            .id("editor")
            .key_context(ctx)
            .track_focus(&self.focus)
            .size_full()
            .cursor(gpui::CursorStyle::IBeam)
            .on_action(cx.listener(|e, _: &MoveLeft, _, cx| e.move_h(-1, false, false, cx)))
            .on_action(cx.listener(|e, _: &MoveRight, _, cx| e.move_h(1, false, false, cx)))
            .on_action(cx.listener(|e, _: &SelectLeft, _, cx| e.move_h(-1, false, true, cx)))
            .on_action(cx.listener(|e, _: &SelectRight, _, cx| e.move_h(1, false, true, cx)))
            .on_action(cx.listener(|e, _: &WordLeft, _, cx| e.move_h(-1, true, false, cx)))
            .on_action(cx.listener(|e, _: &WordRight, _, cx| e.move_h(1, true, false, cx)))
            .on_action(cx.listener(|e, _: &SelectWordLeft, _, cx| e.move_h(-1, true, true, cx)))
            .on_action(cx.listener(|e, _: &SelectWordRight, _, cx| e.move_h(1, true, true, cx)))
            .on_action(cx.listener(|e, _: &MoveUp, _, cx| e.move_v(-1, false, cx)))
            .on_action(cx.listener(|e, _: &MoveDown, _, cx| e.move_v(1, false, cx)))
            .on_action(cx.listener(|e, _: &SelectUp, _, cx| e.move_v(-1, true, cx)))
            .on_action(cx.listener(|e, _: &SelectDown, _, cx| e.move_v(1, true, cx)))
            .on_action(cx.listener(|e, _: &LineStart, _, cx| e.home(false, cx)))
            .on_action(cx.listener(|e, _: &SelectLineStart, _, cx| e.home(true, cx)))
            .on_action(cx.listener(|e, _: &LineEnd, _, cx| { let (l, _) = e.cursor_point(); let off = e.doc.line_end(l); e.set_head(off, false, cx) }))
            .on_action(cx.listener(|e, _: &SelectLineEnd, _, cx| { let (l, _) = e.cursor_point(); let off = e.doc.line_end(l); e.set_head(off, true, cx) }))
            .on_action(cx.listener(|e, _: &DocStart, _, cx| e.set_head(0, false, cx)))
            .on_action(cx.listener(|e, _: &DocEnd, _, cx| { let n = e.doc.len(); e.set_head(n, false, cx) }))
            .on_action(cx.listener(|e, _: &SelectDocStart, _, cx| e.set_head(0, true, cx)))
            .on_action(cx.listener(|e, _: &SelectDocEnd, _, cx| { let n = e.doc.len(); e.set_head(n, true, cx) }))
            .on_action(cx.listener(|e, _: &PageUp, _, cx| e.page(-1, false, cx)))
            .on_action(cx.listener(|e, _: &PageDown, _, cx| e.page(1, false, cx)))
            .on_action(cx.listener(|e, _: &SelectPageUp, _, cx| e.page(-1, true, cx)))
            .on_action(cx.listener(|e, _: &SelectPageDown, _, cx| e.page(1, true, cx)))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(|e, _: &FmtBold, _, cx| e.format(Fmt::Bold, cx)))
            .on_action(cx.listener(|e, _: &FmtItalic, _, cx| e.format(Fmt::Italic, cx)))
            .on_action(cx.listener(|e, _: &FmtStrike, _, cx| e.format(Fmt::Strike, cx)))
            .on_action(cx.listener(|e, _: &FmtCode, _, cx| e.format(Fmt::Code, cx)))
            .on_action(cx.listener(|e, _: &FmtLink, _, cx| { let url = e.clipboard_url(cx); e.format(Fmt::Link(url), cx) }))
            .on_action(cx.listener(|e, _: &FmtImage, _, cx| e.format(Fmt::Image, cx)))
            .on_action(cx.listener(|e, _: &FmtParagraph, _, cx| e.format(Fmt::Heading(0), cx)))
            .on_action(cx.listener(|e, _: &FmtH1, _, cx| e.format(Fmt::Heading(1), cx)))
            .on_action(cx.listener(|e, _: &FmtH2, _, cx| e.format(Fmt::Heading(2), cx)))
            .on_action(cx.listener(|e, _: &FmtH3, _, cx| e.format(Fmt::Heading(3), cx)))
            .on_action(cx.listener(|e, _: &FmtH4, _, cx| e.format(Fmt::Heading(4), cx)))
            .on_action(cx.listener(|e, _: &FmtH5, _, cx| e.format(Fmt::Heading(5), cx)))
            .on_action(cx.listener(|e, _: &FmtH6, _, cx| e.format(Fmt::Heading(6), cx)))
            .on_action(cx.listener(|e, _: &FmtBullet, _, cx| e.format(Fmt::Bullet, cx)))
            .on_action(cx.listener(|e, _: &FmtNumbered, _, cx| e.format(Fmt::Numbered, cx)))
            .on_action(cx.listener(|e, _: &FmtTask, _, cx| e.format(Fmt::Task, cx)))
            .on_action(cx.listener(|e, _: &FmtQuote, _, cx| e.format(Fmt::Quote, cx)))
            .on_action(cx.listener(|e, _: &FmtCodeBlock, _, cx| e.format(Fmt::CodeBlock, cx)))
            .on_action(cx.listener(|e, _: &FmtMath, _, cx| e.format(Fmt::Math, cx)))
            .on_action(cx.listener(|e, _: &FmtTable, _, cx| e.format(Fmt::Table, cx)))
            .on_action(cx.listener(|e, _: &FmtRule, _, cx| e.format(Fmt::Rule, cx)))
            .on_action(cx.listener(|e, _: &FmtNote, _, cx| e.format(Fmt::Callout("NOTE"), cx)))
            .on_action(cx.listener(|e, _: &FmtTip, _, cx| e.format(Fmt::Callout("TIP"), cx)))
            .on_action(cx.listener(|e, _: &FmtWarning, _, cx| e.format(Fmt::Callout("WARNING"), cx)))
            .on_action(cx.listener(|e, _: &FmtDetails, _, cx| e.format(Fmt::Details, cx)))
            .on_action(cx.listener(|e, _: &FmtClear, _, cx| e.format(Fmt::Clear, cx)))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::select_line))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_plain))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::duplicate_line))
            .on_action(cx.listener(Self::delete_line))
            .on_action(cx.listener(|e, _: &MoveLineUp, _, cx| e.move_line(true, cx)))
            .on_action(cx.listener(|e, _: &MoveLineDown, _, cx| e.move_line(false, cx)))
            .on_action(cx.listener(|e, _: &ToggleFollow, _, cx| e.toggle_follow(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_click))
            .on_mouse_down(MouseButton::Middle, cx.listener(|e, ev: &MouseDownEvent, _, cx| crate::autoscroll::middle_down(e, ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .child(EditorElement { editor: cx.entity() })
            .children(menu)
            .children(auto)
    }
}

impl crate::autoscroll::AutoScrollHost for Editor {
    fn autoscroll(&mut self) -> &mut Option<crate::autoscroll::AutoScroll> {
        &mut self.auto
    }
    fn autoscroll_by(&mut self, dy: f32, cx: &mut Context<Self>) {
        self.scroll_by(px(dy), cx);
        self.show_scrollbar(cx);
    }
}

impl Editor {
    /// Right-click: a click outside the selection moves the caret there first, like other
    /// Windows editors, then the menu opens.
    fn right_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if let Some(lay) = self.layout.clone() {
            if !lay.scrollbar.contains(&ev.position) {
                let x = ev.position.x - lay.text_x + self.scroll_x;
                let y = ev.position.y - lay.bounds.top();
                let off = self.offset_for_point(x, y);
                let r = self.sel.range();
                if self.sel.is_empty() || off < r.start || off > r.end {
                    self.sel = Selection::new(off, off);
                    cx.emit(EditorEvent::SelectionChanged);
                }
            }
        }
        self.menu = Some(ev.position);
        cx.notify();
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use crate::menu;
        let pos = self.menu?;
        let w = cx.weak_entity();
        let editable = !self.is_read_only();
        let has_sel = !self.sel.is_empty();
        let md_file = self.lang == Lang::Markdown;
        let can_paste = editable && (cx.read_from_clipboard().is_some() || md_file && gpui::peekmd_clipboard::has_image_or_files());
        let can_undo = editable && self.doc.undo.can_undo();
        let can_redo = editable && self.doc.undo.can_redo();
        let on = |f: fn(&mut Editor, &mut Window, &mut Context<Editor>)| {
            let w = w.clone();
            move |window: &mut Window, cx: &mut App| {
                w.update(cx, |e, cx| f(e, window, cx)).ok();
            }
        };
        let fmt_row = |names: &[&'static str]| {
            menu::Entry::Icons(
                names
                    .iter()
                    .map(|&n| {
                        let ico = FORMATS.iter().find(|f| f.0 == n).map_or("x", |f| f.2);
                        let w = w.clone();
                        menu::icon_button(ico, editable, move |_: &mut Window, cx: &mut App| {
                            w.update(cx, |e, cx| e.format_named(n, cx)).ok();
                        })
                    })
                    .collect(),
            )
        };
        let md = self.lang == Lang::Markdown;
        let mut entries = vec![
            menu::Entry::Icons(vec![
                menu::icon_button("scissors", editable && has_sel, on(|e, w, cx| e.cut(&Cut, w, cx))),
                menu::icon_button("copy", has_sel, on(|e, w, cx| e.copy(&Copy, w, cx))),
                menu::icon_button("paste", can_paste, on(|e, w, cx| e.paste(&Paste, w, cx))),
                menu::icon_button("select-all", true, on(|e, w, cx| e.select_all(&SelectAll, w, cx))),
                menu::icon_button("trash", editable && has_sel, on(|e, w, cx| e.delete(&Delete, w, cx))),
            ]),
            menu::Entry::Separator,
            menu::item("scissors", "Cut", "Ctrl+X", editable && has_sel, on(|e, w, cx| e.cut(&Cut, w, cx))),
            menu::item("copy", "Copy", "Ctrl+C", has_sel, on(|e, w, cx| e.copy(&Copy, w, cx))),
            menu::item("paste", "Paste", "Ctrl+V", can_paste, on(|e, w, cx| e.paste(&Paste, w, cx))),
            menu::item("select-all", "Select all", "Ctrl+A", true, on(|e, w, cx| e.select_all(&SelectAll, w, cx))),
            menu::Entry::Separator,
            menu::item("undo", "Undo", "Ctrl+Z", can_undo, on(|e, w, cx| e.undo(&Undo, w, cx))),
            menu::item("redo", "Redo", "Ctrl+Y", can_redo, on(|e, w, cx| e.redo(&Redo, w, cx))),
        ];
        if md {
            let has_text = editable && cx.read_from_clipboard().and_then(|i| i.text()).is_some();
            let at = entries.iter().position(|e| matches!(e, menu::Entry::Item { label, .. } if label.as_ref() == "Paste")).map_or(entries.len(), |i| i + 1);
            entries.insert(at, menu::item("paste", "Paste as text", "Ctrl+Shift+V", has_text, on(|e, w, cx| e.paste_plain(&PastePlain, w, cx))));
            // Markdown formatting, two rows of icons under the edit commands
            entries.insert(1, menu::Entry::Separator);
            entries.insert(2, fmt_row(&["FmtBold", "FmtItalic", "FmtStrike", "FmtCode", "FmtLink"]));
            entries.insert(3, fmt_row(&["FmtH2", "FmtBullet", "FmtNumbered", "FmtTask", "FmtQuote"]));
        }
        let dismiss: menu::Handler = Rc::new(move |_, cx| {
            w.update(cx, |e, cx| {
                e.menu = None;
                cx.notify();
            })
            .ok();
        });
        Some(menu::render("editor-menu", &self.theme, pos, 250., entries, dismiss))
    }
}

impl Editor {
    fn home(&mut self, extend: bool, cx: &mut Context<Self>) {
        let (line, col) = self.cursor_point();
        let s = self.line_string(line);
        let first = s.len() - s.trim_start_matches([' ', '\t']).len();
        let target = if col == first { 0 } else { first };
        let off = self.doc.line_start(line) + target;
        self.set_head(off, extend, cx);
    }
}

// ================================================================ element

struct EditorElement {
    editor: Entity<Editor>,
}

impl IntoElement for EditorElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

pub struct Prepaint {
    layout: Rc<EditorLayout>,
    gutter: Vec<(Pixels, gpui::ShapedLine, bool)>,
    hitbox: Hitbox,
    font_size: Pixels,
}

fn build_display(raw: &str, tab: usize) -> (String, DispMap) {
    let mut map = DispMap::default();
    if !raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return (raw.to_string(), map);
    }
    let mut out = String::with_capacity(raw.len() + 8);
    let mut col = 0usize;
    for (i, c) in raw.char_indices() {
        if c == '\t' {
            let w = tab - (col % tab);
            out.extend(std::iter::repeat_n(' ', w));
            map.tabs.push((i as u32, (w - 1) as u32));
            col += w;
        } else if (c as u32) < 0x20 || c == '\x7f' {
            out.push('·');
            // '·' is 2 bytes in UTF-8 but the control char was 1: record as a 1-byte "tab"
            map.tabs.push((i as u32, 1));
            col += 1;
        } else {
            out.push(c);
            col += 1;
        }
    }
    (out, map)
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _id: Option<&GlobalElementId>, _i: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _id: Option<&GlobalElementId>, _i: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _r: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let _t = crate::trace::span("ed_prepaint");
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.editor.update(cx, |ed, _cx| {
            let font_size = px(ed.cfg.font_size);
            let lh = ed.line_height();
            let base_font = Font { family: ed.cfg.font_family.clone(), ..font(ed.cfg.font_family.clone()) };
            let ts = window.text_system().clone();
            let font_id = ts.resolve_font(&base_font);
            let digit_w = ts.advance(font_id, font_size, '0').map(|s| s.width).unwrap_or(font_size * 0.6);
            let n_lines = ed.doc.line_count();
            let digits = (n_lines.max(1) as f64).log10().floor() as usize + 1;
            let gutter_w = if ed.cfg.line_numbers { digit_w * (digits.max(3) as f32) + px(28.) } else { px(14.) };
            let scrollbar_w = if ed.hide_scrollbar { px(0.) } else { px(crate::scrollbar::HIT_W) };
            let text_x = bounds.left() + gutter_w;
            let text_width = (bounds.size.width - gutter_w - scrollbar_w - px(8.)).max(px(40.));
            let wrap_width = if ed.cfg.wrap { Some(text_width) } else { None };
            let tab = ed.cfg.tab_size as usize;
            let theme = ed.theme.clone();
            let default_color: gpui::Hsla = theme.text.into();
            let lang = ed.lang;
            let highlight_ok = lang != Lang::Plain && (lang.is_stateless() || ed.doc.len() <= highlight::MAX_STATEFUL_BYTES);

            let mut raw = String::new();
            let mut spans = Spans::new();
            let mut shape = |ed: &Editor, line: usize| -> Option<VisLine> {
                if line >= ed.doc.line_count() {
                    return None;
                }
                let start = ed.doc.line_start(line);
                let len = ed.doc.line_len(line);
                ed.doc.line_text(line, &mut raw);
                let (disp, map) = build_display(&raw, tab);
                let mut runs: SmallVec<[TextRun; 16]> = SmallVec::new();
                let mk = |len: usize, color: gpui::Hsla, t: Tok| TextRun {
                    len,
                    font: match t {
                        Tok::Heading | Tok::Strong => Font { weight: FontWeight::BOLD, ..base_font.clone() },
                        Tok::Emphasis => Font { style: FontStyle::Italic, ..base_font.clone() },
                        _ => base_font.clone(),
                    },
                    color,
                    background_color: None,
                    underline: if t == Tok::Link { Some(UnderlineStyle { color: None, thickness: px(1.), wavy: false }) } else { None },
                    strikethrough: None,
                };
                if highlight_ok && !raw.is_empty() {
                    highlight::highlight_line(lang, &raw, ed.line_state(line), &mut spans);
                    let mut pos = 0usize; // display coords
                    for &(a, b, t) in spans.iter() {
                        let (a, b) = (map.buf_to_disp(a as usize).min(disp.len()), map.buf_to_disp(b as usize).min(disp.len()));
                        if a < pos || b <= a || !disp.is_char_boundary(a) || !disp.is_char_boundary(b) {
                            continue;
                        }
                        if a > pos {
                            runs.push(mk(a - pos, default_color, Tok::Text));
                        }
                        runs.push(mk(b - a, theme.tok_color(t).unwrap_or(default_color), t));
                        pos = b;
                    }
                    if pos < disp.len() {
                        runs.push(mk(disp.len() - pos, default_color, Tok::Text));
                    }
                } else {
                    runs.push(mk(disp.len(), default_color, Tok::Text));
                }
                let shaped = ts
                    .shape_text(SharedString::from(disp), font_size, &runs, wrap_width, None)
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .unwrap_or_default();
                let rows = shaped.wrap_boundaries().len() + 1;
                Some(VisLine { line, start, len, y: px(0.), height: lh * rows as f32, shaped, map })
            };

            let layout_from = |ed: &Editor, shape: &mut dyn FnMut(&Editor, usize) -> Option<VisLine>| -> Vec<VisLine> {
                let mut out = Vec::new();
                let mut y = px(4.) - ed.top_offset;
                let mut line = ed.top_line;
                while y < bounds.size.height {
                    let Some(mut vl) = shape(ed, line) else { break };
                    vl.y = y;
                    y += vl.height;
                    out.push(vl);
                    line += 1;
                }
                out
            };

            let n = ed.doc.line_count();
            if ed.top_line >= n {
                ed.top_line = n.saturating_sub(1);
                ed.top_offset = px(0.);
            }
            let mut lines = layout_from(ed, &mut shape);

            // autoscroll: keep the cursor's line on screen
            if ed.autoscroll {
                ed.autoscroll = false;
                let cl = ed.doc.byte_to_line(ed.sel.head);
                let rows = ((bounds.size.height / lh) as usize).max(1);
                let fully_visible = lines.iter().any(|v| v.line == cl && v.y >= px(0.) && v.y + v.height <= bounds.size.height);
                if !fully_visible || ed.center_on_autoscroll {
                    if ed.center_on_autoscroll && !fully_visible {
                        ed.top_line = cl.saturating_sub(rows / 3);
                        ed.top_offset = px(0.);
                    } else if cl <= ed.top_line {
                        ed.top_line = cl;
                        ed.top_offset = px(0.);
                    } else {
                        // walk up from the cursor line until the viewport is full
                        let mut h = px(8.);
                        let mut top = cl;
                        loop {
                            let lhgt = shape(ed, top).map(|v| v.height).unwrap_or(lh);
                            if h + lhgt > bounds.size.height || top == 0 {
                                if h + lhgt > bounds.size.height {
                                    top += 1;
                                }
                                break;
                            }
                            h += lhgt;
                            top -= 1;
                        }
                        ed.top_line = top.min(cl);
                        ed.top_offset = px(0.);
                    }
                    lines = layout_from(ed, &mut shape);
                }
                ed.center_on_autoscroll = false;
                // horizontal
                if !ed.cfg.wrap {
                    if let Some(vl) = lines.iter().find(|v| v.line == cl) {
                        let col = ed.sel.head.saturating_sub(vl.start).min(vl.len);
                        let x = vl.shaped.position_for_index(vl.map.buf_to_disp(col), lh).map(|p| p.x).unwrap_or(px(0.));
                        let margin = digit_w * 4.;
                        if x - ed.scroll_x > text_width - margin {
                            ed.scroll_x = x - text_width + margin;
                        } else if x < ed.scroll_x + margin {
                            ed.scroll_x = (x - margin).max(px(0.));
                        }
                    }
                }
            }
            if ed.cfg.wrap {
                ed.scroll_x = px(0.);
            }

            // gutter numbers
            let mut gutter = Vec::new();
            if ed.cfg.line_numbers {
                let cur_line = ed.doc.byte_to_line(ed.sel.head);
                for vl in &lines {
                    let label = SharedString::from((vl.line + 1).to_string());
                    let active = vl.line == cur_line;
                    let color: gpui::Hsla = if active { theme.gutter_text_active.into() } else { theme.gutter_text.into() };
                    let run = TextRun { len: label.len(), font: base_font.clone(), color, background_color: None, underline: None, strikethrough: None };
                    let shaped = ts.shape_line(label, font_size * 0.92, &[run], None);
                    gutter.push((vl.y, shaped, active));
                }
            }

            let rows_visible = ((bounds.size.height / lh) as usize).max(1);
            let scrollbar = Bounds::new(point(bounds.right() - scrollbar_w, bounds.top()), size(scrollbar_w, bounds.size.height));
            let layout = Rc::new(EditorLayout { bounds, text_x, text_width, line_height: lh, lines, rows_visible, scrollbar });
            ed.layout = Some(layout.clone());
            Prepaint { layout, gutter, hitbox, font_size }
        })
    }

    fn paint(&mut self, _id: Option<&GlobalElementId>, _i: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _r: &mut (), pp: &mut Prepaint, window: &mut Window, cx: &mut App) {
        let _t = crate::trace::span("ed_paint");
        let focus = self.editor.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        window.set_cursor_style(gpui::CursorStyle::IBeam, &pp.hitbox);
        let ed = self.editor.read(cx);
        let theme = ed.theme.clone();
        let theme = &theme;
        let sel = ed.sel.range();
        let head = ed.sel.head;
        let cur_line = ed.doc.byte_to_line(head);
        let scroll_x = ed.scroll_x;
        let matches = ed.find.matches.clone();
        let find_current = ed.find.current;
        let line_numbers = ed.cfg.line_numbers;
        let line_count = ed.doc.line_count();
        let doc_len = ed.doc.len();
        let sbar = ed.sbar.clone();
        let thumb = ed.thumb(&pp.layout);
        let input_at = ed.input_at;
        let lay = &pp.layout;
        let lh = lay.line_height;
        let focused = focus.is_focused(window);
        let _ = pp.font_size;
        window.paint_quad(fill(bounds, theme.editor_bg));

        let text_area = Bounds::new(point(lay.text_x - px(2.), bounds.top()), size(bounds.right() - lay.text_x + px(2.) - px(12.), bounds.size.height));
        let origin_x = lay.text_x - scroll_x;

        // rects covering [a,b) (buffer cols) within a visual line
        let rects_for = |vl: &VisLine, a: usize, b: usize, to_eol: bool| -> SmallVec<[Bounds<Pixels>; 2]> {
            let mut out = SmallVec::new();
            let da = vl.map.buf_to_disp(a.min(vl.len));
            let db = vl.map.buf_to_disp(b.min(vl.len));
            let sh = &vl.shaped;
            let mut row_starts: SmallVec<[usize; 4]> = SmallVec::new();
            row_starts.push(0);
            let pa = sh.position_for_index(da, lh).unwrap_or(point(sh.width(), px(0.)));
            let pb = sh.position_for_index(db, lh).unwrap_or(point(sh.width(), px(0.)));
            let eol_extra = if to_eol { px(6.) } else { px(0.) };
            if pa.y == pb.y {
                out.push(Bounds::from_corners(point(origin_x + pa.x, bounds.top() + vl.y + pa.y), point(origin_x + pb.x + eol_extra, bounds.top() + vl.y + pa.y + lh)));
            } else {
                // first row to its end, full middle rows, last row from its start
                out.push(Bounds::from_corners(point(origin_x + pa.x, bounds.top() + vl.y + pa.y), point(origin_x + lay.text_width, bounds.top() + vl.y + pa.y + lh)));
                if pb.y > pa.y + lh {
                    out.push(Bounds::from_corners(point(origin_x, bounds.top() + vl.y + pa.y + lh), point(origin_x + lay.text_width, bounds.top() + vl.y + pb.y)));
                }
                out.push(Bounds::from_corners(point(origin_x, bounds.top() + vl.y + pb.y), point(origin_x + pb.x + eol_extra, bounds.top() + vl.y + pb.y + lh)));
            }
            out
        };

        window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
            // current line
            if sel.is_empty() {
                if let Some(vl) = lay.lines.iter().find(|v| v.line == cur_line) {
                    window.paint_quad(fill(Bounds::new(point(bounds.left(), bounds.top() + vl.y), size(bounds.size.width, vl.height)), theme.line_highlight));
                }
            }
            // find matches (only the visible ones: binary search into the sorted list)
            if let (Some(first), Some(last)) = (lay.lines.first(), lay.lines.last()) {
                let vis_a = first.start;
                let vis_b = last.start + last.len;
                let m = &matches;
                let mut i = m.partition_point(|r| r.end < vis_a);
                while i < m.len() && m[i].start <= vis_b {
                    let r = &m[i];
                    let color = if find_current == Some(i) { theme.find_current } else { theme.find_match };
                    for vl in &lay.lines {
                        let (ls, le) = (vl.start, vl.start + vl.len);
                        if r.end < ls || r.start > le {
                            continue;
                        }
                        let a = r.start.max(ls) - ls;
                        let b = r.end.min(le) - ls;
                        for rc in rects_for(vl, a, b, false) {
                            window.paint_quad(fill(rc, color));
                        }
                    }
                    i += 1;
                }
            }
            // selection
            if !sel.is_empty() {
                for vl in &lay.lines {
                    let (ls, le) = (vl.start, vl.start + vl.len);
                    if sel.end < ls || sel.start > le {
                        continue;
                    }
                    let a = sel.start.max(ls) - ls;
                    let b = sel.end.min(le) - ls;
                    let to_eol = sel.end > le;
                    for rc in rects_for(vl, a, b, to_eol) {
                        window.paint_quad(fill(rc, theme.selection));
                    }
                }
            }
            // text
            for vl in &lay.lines {
                vl.shaped.paint(point(origin_x, bounds.top() + vl.y), lh, TextAlign::Left, None, window, cx).ok();
            }
            // cursor
            if focused && sel.is_empty() || focused && !sel.is_empty() {
                if let Some(vl) = lay.lines.iter().find(|v| v.line == cur_line) {
                    let col = head.saturating_sub(vl.start).min(vl.len);
                    let d = vl.map.buf_to_disp(col);
                    let p = vl.shaped.position_for_index(d, lh).unwrap_or(point(vl.shaped.width(), px(0.)));
                    window.paint_quad(fill(Bounds::new(point(origin_x + p.x - px(0.5), bounds.top() + vl.y + p.y + px(2.)), size(px(2.), lh - px(4.))), theme.cursor));
                }
            }
        });

        // gutter
        if line_numbers {
            let gutter_right = lay.text_x - px(14.);
            for (y, shaped, _active) in &pp.gutter {
                let w = shaped.width;
                shaped.paint(point(gutter_right - w, bounds.top() + *y + px(1.)), lh, window, cx).ok();
            }
        }

        // overlay scrollbar (see scrollbar.rs): search hits and the cursor line as ticks on the
        // track, shown while the bar is, so the thumb can be dragged straight to them
        let n = line_count.max(1);
        if n > lay.rows_visible && lay.scrollbar.size.width > px(0.) {
            let track = lay.scrollbar;
            let idle = theme.scrollbar;
            let mut active = theme.scrollbar;
            active.a = (active.a * 2.4).min(1.0);
            sbar.paint(window, track, thumb, idle, active);
            let (o, _) = sbar.opacity();
            let m = &matches;
            if o > 0.0 && !m.is_empty() && m.len() < 20_000 {
                let total = doc_len.max(1) as f32;
                let mut c = theme.accent;
                c.a *= o;
                let mut last_y = px(-10.);
                for r in m.iter() {
                    let ty = track.top() + track.size.height * (r.start as f32 / total);
                    if ty - last_y >= px(2.) {
                        window.paint_quad(fill(Bounds::new(point(track.left() + px(1.), ty), size(px(4.), px(2.))), c));
                        last_y = ty;
                    }
                }
            }
            if o > 0.0 {
                let mut c = theme.cursor;
                c.a *= o;
                let ty = track.top() + track.size.height * (cur_line as f32 / n as f32);
                window.paint_quad(fill(Bounds::new(point(track.left() + px(1.), ty), size(px(crate::scrollbar::HIT_W - 2.), px(2.))), c));
            }
        }

        // keystroke→pixel latency probe: stamp when this frame is presented
        if let Some(t) = input_at {
            let ent = self.editor.clone();
            window.on_next_frame(move |_, cx| {
                let dt = t.elapsed();
                ent.update(cx, |e, _| {
                    e.input_at = None;
                    crate::bench::record_keystroke(dt);
                });
            });
        }
    }
}

/// Formatting commands for menus and the toolbar: (action name, label, icon, shortcut).
pub const FORMATS: &[(&str, &str, &str, &str)] = &[
    ("FmtBold", "Bold", "bold", "ctrl-b"),
    ("FmtItalic", "Italic", "italic", "ctrl-i"),
    ("FmtStrike", "Strikethrough", "strike", "ctrl-shift-x"),
    ("FmtCode", "Inline code", "code", "ctrl-`"),
    ("FmtLink", "Link", "link", "ctrl-k"),
    ("FmtImage", "Image", "image", "ctrl-shift-i"),
    ("FmtParagraph", "Normal text", "type", "ctrl-alt-0"),
    ("FmtH1", "Heading 1", "heading", "ctrl-alt-1"),
    ("FmtH2", "Heading 2", "heading", "ctrl-alt-2"),
    ("FmtH3", "Heading 3", "heading", "ctrl-alt-3"),
    ("FmtH4", "Heading 4", "heading", "ctrl-alt-4"),
    ("FmtH5", "Heading 5", "heading", "ctrl-alt-5"),
    ("FmtH6", "Heading 6", "heading", "ctrl-alt-6"),
    ("FmtBullet", "Bulleted list", "list", "ctrl-shift-8"),
    ("FmtNumbered", "Numbered list", "list-ordered", "ctrl-shift-7"),
    ("FmtTask", "Task list", "check-square", "ctrl-shift-9"),
    ("FmtQuote", "Quote", "quote", "ctrl-shift-q"),
    ("FmtCodeBlock", "Code block", "braces", "ctrl-alt-c"),
    ("FmtMath", "Math block", "sigma", "ctrl-alt-m"),
    ("FmtTable", "Table", "table", "ctrl-alt-t"),
    ("FmtRule", "Divider", "minus", "ctrl-alt-minus"),
    ("FmtNote", "Note callout", "info", ""),
    ("FmtTip", "Tip callout", "bolt", ""),
    ("FmtWarning", "Warning callout", "alert", ""),
    ("FmtDetails", "Collapsible section", "chevron-down", ""),
    ("FmtClear", "Clear formatting", "eraser", "ctrl-\\"),
];

impl Editor {
    /// Run a FORMATS entry by its action name (toolbar and menus call this directly, so it
    /// works whichever pane has the keyboard).
    pub fn format_named(&mut self, name: &str, cx: &mut Context<Self>) {
        let f = match name {
            "FmtLink" => Fmt::Link(self.clipboard_url(cx)),
            "FmtBold" => Fmt::Bold,
            "FmtItalic" => Fmt::Italic,
            "FmtStrike" => Fmt::Strike,
            "FmtCode" => Fmt::Code,
            "FmtImage" => Fmt::Image,
            "FmtParagraph" => Fmt::Heading(0),
            "FmtH1" => Fmt::Heading(1),
            "FmtH2" => Fmt::Heading(2),
            "FmtH3" => Fmt::Heading(3),
            "FmtH4" => Fmt::Heading(4),
            "FmtH5" => Fmt::Heading(5),
            "FmtH6" => Fmt::Heading(6),
            "FmtBullet" => Fmt::Bullet,
            "FmtNumbered" => Fmt::Numbered,
            "FmtTask" => Fmt::Task,
            "FmtQuote" => Fmt::Quote,
            "FmtCodeBlock" => Fmt::CodeBlock,
            "FmtMath" => Fmt::Math,
            "FmtTable" => Fmt::Table,
            "FmtRule" => Fmt::Rule,
            "FmtNote" => Fmt::Callout("NOTE"),
            "FmtTip" => Fmt::Callout("TIP"),
            "FmtWarning" => Fmt::Callout("WARNING"),
            "FmtDetails" => Fmt::Details,
            "FmtClear" => Fmt::Clear,
            _ => return,
        };
        self.format(f, cx);
    }
}
