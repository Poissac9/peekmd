//! The window root: client-side title bar with tab pills, address row, sidebar (outline, open
//! files, recent), a rounded content card holding the editor and the Markdown preview, and the
//! status bar. Layout and colors follow the rustyfiles look.

use crate::bench;
use crate::editor::{Editor, EditorConfig, EditorEvent, Paste};
use crate::icons::icon_path;
use crate::input::{InputEvent, LineInput};
use crate::preview::{Preview, PreviewEvent};
use crate::session::{self, FilePlace, Session, TabState, UiState, WindowState};
use crate::settings::{PreviewMode, Settings, ThemeSetting, settings_path};
use crate::theme::{Theme, ThemeMode};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    Action, AnyElement, App, ClickEvent, Context, Entity, ExternalPaths, FocusHandle, Focusable, KeyBinding,
    PathPromptOptions, PromptLevel, Rgba, ScrollWheelEvent, SharedString, Subscription, Task, Window,
    WindowAppearance, WindowControlArea, actions, div, prelude::*, px, svg,
};
use peekmd_core::document::Document;
use peekmd_core::highlight::Lang;
use peekmd_core::search::Query;
use peekmd_core::{EditKind, Selection};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

actions!(
    workspace,
    [
        NewTab, OpenFile, Save, SaveAs, CloseTab, NextTab, PrevTab, Find, FindReplace, FindNext, FindPrev, GotoLine,
        ToggleWrap, ToggleLineNumbers, CycleView, ShowEditor, ShowSplit, ShowPreview, ToggleZen, ToggleSidebar,
        CommandPalette, ZoomIn, ZoomOut, ZoomReset, ReloadFromDisk, OpenSettings, ToggleTheme, NewWindow,
        RevealInExplorer, Quit, ToggleSyncScroll, CloseOverlay, ToggleTailFollow, CopyPath, RegisterOpenWith, QuickSetup,
        RenameFile, OpenUrl, CheckForUpdates
    ]
);

pub fn bind_keys(cx: &mut App) {
    let c = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new(&crate::keys::k("ctrl-n"), NewTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-t"), NewTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-o"), OpenFile, c),
        KeyBinding::new(&crate::keys::k("ctrl-s"), Save, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-s"), SaveAs, c),
        KeyBinding::new(&crate::keys::k("ctrl-w"), CloseTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-f4"), CloseTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-tab"), NextTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-pagedown"), NextTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-tab"), PrevTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-pageup"), PrevTab, c),
        KeyBinding::new(&crate::keys::k("ctrl-f"), Find, c),
        KeyBinding::new(&crate::keys::k("ctrl-h"), FindReplace, c),
        KeyBinding::new("f3", FindNext, c),
        KeyBinding::new("shift-f3", FindPrev, c),
        KeyBinding::new(&crate::keys::k("ctrl-g"), GotoLine, c),
        KeyBinding::new("f2", RenameFile, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-o"), OpenUrl, c),
        KeyBinding::new("alt-z", ToggleWrap, c),
        KeyBinding::new(&crate::keys::k("ctrl-e"), CycleView, c),
        KeyBinding::new("f11", ToggleZen, c),
        KeyBinding::new(&crate::keys::k("ctrl-b"), ToggleSidebar, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-p"), CommandPalette, c),
        KeyBinding::new("f1", CommandPalette, c),
        KeyBinding::new(&crate::keys::k("ctrl-="), ZoomIn, c),
        KeyBinding::new(&crate::keys::k("ctrl-+"), ZoomIn, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-="), ZoomIn, c),
        KeyBinding::new(&crate::keys::k("ctrl--"), ZoomOut, c),
        KeyBinding::new(&crate::keys::k("ctrl-0"), ZoomReset, c),
        KeyBinding::new(&crate::keys::k("ctrl-shift-n"), NewWindow, c),
        KeyBinding::new(&crate::keys::k("ctrl-,"), OpenSettings, c),
        KeyBinding::new("f5", ReloadFromDisk, c),
        KeyBinding::new("escape", CloseOverlay, c),
        KeyBinding::new(&crate::keys::k("ctrl-q"), Quit, c),
    ]);
}

/// Commands listed in the palette: (icon, label, key hint, action).
fn palette_commands() -> Vec<(&'static str, &'static str, &'static str, Box<dyn Action>)> {
    vec![
        ("plus", "New tab", "Ctrl+N", Box::new(NewTab)),
        ("folder-open", "Open file…", "Ctrl+O", Box::new(OpenFile)),
        ("save", "Save", "Ctrl+S", Box::new(Save)),
        ("file-plus", "Save as…", "Ctrl+Shift+S", Box::new(SaveAs)),
        ("pen", "Rename file…", "F2", Box::new(RenameFile)),
        ("globe", "Open from URL or X post…", "Ctrl+Shift+O", Box::new(OpenUrl)),
        ("x", "Close tab", "Ctrl+W", Box::new(CloseTab)),
        ("search", "Find", "Ctrl+F", Box::new(Find)),
        ("replace", "Find and replace", "Ctrl+H", Box::new(FindReplace)),
        ("jump", "Go to line…", "Ctrl+G", Box::new(GotoLine)),
        ("wrap", "Toggle word wrap", "Alt+Z", Box::new(ToggleWrap)),
        ("lines", "Toggle line numbers", "", Box::new(ToggleLineNumbers)),
        ("code", "Markdown: editor only", "", Box::new(ShowEditor)),
        ("columns", "Markdown: split view", "", Box::new(ShowSplit)),
        ("eye", "Markdown: preview only", "", Box::new(ShowPreview)),
        ("refresh", "Markdown: cycle view", "Ctrl+E", Box::new(CycleView)),
        ("rows", "Markdown: toggle synced scroll", "", Box::new(ToggleSyncScroll)),
        ("zen", "Zen / reader mode", "F11", Box::new(ToggleZen)),
        ("panel-left", "Toggle sidebar", "Ctrl+B", Box::new(ToggleSidebar)),
        ("zoom", "Zoom in", "Ctrl+=", Box::new(ZoomIn)),
        ("zoom", "Zoom out", "Ctrl+-", Box::new(ZoomOut)),
        ("zoom", "Reset zoom", "Ctrl+0", Box::new(ZoomReset)),
        ("moon", "Toggle dark / light theme", "", Box::new(ToggleTheme)),
        ("tail", "Large file: toggle tail-follow", "Shift+F", Box::new(ToggleTailFollow)),
        ("refresh", "Reload from disk", "F5", Box::new(ReloadFromDisk)),
        ("folder", if cfg!(target_os = "macos") { "Reveal in Finder" } else { "Reveal in Explorer" }, "", Box::new(RevealInExplorer)),
        ("copy", "Copy file path", "", Box::new(CopyPath)),
        ("settings", "Open settings (settings.toml)", "Ctrl+,", Box::new(OpenSettings)),
        ("menu", "Register \"Open with PeekMD\"", "", Box::new(RegisterOpenWith)),
        ("wand", "Quick setup", "", Box::new(QuickSetup)),
        ("download", "Check for updates", "", Box::new(CheckForUpdates)),
        ("app-window", "New window", "Ctrl+Shift+N", Box::new(NewWindow)),
        ("power", "Quit", "Ctrl+Q", Box::new(Quit)),
    ]
}

fn fuzzy(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars().flat_map(char::to_lowercase);
    needle.chars().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace()).all(|n| it.any(|h| h == n))
}

pub struct Tab {
    pub editor: Entity<Editor>,
    /// view picked for this tab; untitled tabs start in the editor so typing works at once
    view: Option<PreviewMode>,
    /// zoom of this tab only (1.0 = 100%), remembered per file in the session
    zoom: f32,
    /// editor share of the split view (0.5 = half), remembered per file
    split: f32,
    /// word wrap and sidebar picked for this tab; `None` follows the defaults
    wrap: Option<bool>,
    sidebar: Option<bool>,
    pub preview: Option<Entity<Preview>>,
    md_task: Option<Task<()>>,
    /// a parse is running on the background pool; edits meanwhile set `md_dirty` instead of
    /// starting another one (dropping a Task doesn't stop work that already started)
    md_running: bool,
    md_dirty: bool,
    pub recovery_id: Option<String>,
    recovery_version: u64,
    saved_at: Option<Instant>,
    _subs: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    Palette,
    Goto,
    Rename,
    Url,
}

pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub settings: Settings,
    pub theme: Theme,
    /// sidebar shown for the active tab
    sidebar: bool,
    /// sidebar for files that have no choice of their own
    default_sidebar: bool,
    sidebar_scroll: gpui::ScrollHandle,
    sidebar_sbar: std::rc::Rc<std::cell::RefCell<crate::scrollbar::OverlayState>>,
    view: PreviewMode,
    /// view for Markdown files that have none of their own yet (the Quick setup choice)
    default_view: PreviewMode,
    /// the split divider is being dragged
    split_drag: bool,
    /// where the split panes were drawn last frame, to turn the pointer into a ratio
    split_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    zen: bool,
    tools: bool,
    setup_open: bool,
    /// the user picked a Markdown view at least once (otherwise the viewer is the default)
    view_chosen: bool,
    /// right-click menu of a tab: (tab index, window position)
    tab_menu: Option<(usize, gpui::Point<gpui::Pixels>)>,
    /// tab under the pointer: narrow inactive tabs show their × only then
    hover_tab: Option<usize>,
    /// free width in the title bar last frame (tab strip + spare drag strip), for fitting tab
    /// names to it
    tab_room: std::rc::Rc<std::cell::Cell<f32>>,
    /// the tab strip scrolls sideways when tabs can't shrink further
    tab_scroll: gpui::ScrollHandle,
    /// active tab last scrolled into view
    tab_shown: std::cell::Cell<Option<usize>>,
    /// heading (0) or insert (1) dropdown of the Markdown format toolbar
    fmt_menu: Option<(u8, gpui::Point<gpui::Pixels>)>,
    setup_reg: SetupRegistry,
    window_state: Option<WindowState>,
    find_open: bool,
    replace_open: bool,
    find_case: bool,
    find_regex: bool,
    find_word: bool,
    find_input: Entity<LineInput>,
    replace_input: Entity<LineInput>,
    overlay: Overlay,
    overlay_input: Entity<LineInput>,
    palette_sel: usize,
    toast: Option<(SharedString, Instant)>,
    /// a downloaded update waiting for "Restart"
    update_ready: Option<crate::update::Ready>,
    pub session: Session,
    opened_ms: Option<f64>,
    focus: FocusHandle,
    watcher: Option<notify::RecommendedWatcher>,
    watched: Vec<PathBuf>,
    watch_tx: Option<mpsc::UnboundedSender<PathBuf>>,
    last_recovery: Instant,
    /// Files dragged over the window: blurred copy of the window behind the drop card.
    drop: DropState,
    test_drop_started: bool,
    /// Start-up: the window stays off screen (gpui keeps it cloaked) until the tab in front
    /// can be shown whole, for at most 700 ms, so it appears complete instead of building up.
    pub hold_first_paint: Option<Instant>,
    pub restore_done: bool,
    /// while restoring, tabs are parsed after the loop (the one in front first)
    defer_md: bool,
    pub warm_probe: Option<(u64, PathBuf)>,
    last_title: String,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

pub fn theme_for(setting: ThemeSetting, appearance: WindowAppearance) -> Theme {
    match setting {
        ThemeSetting::Dark => Theme::dark(),
        ThemeSetting::Light => Theme::light(),
        ThemeSetting::System => match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::light(),
            _ => Theme::dark(),
        },
    }
}

fn icon(name: &'static str, color: Rgba, size: f32) -> gpui::Svg {
    // +2 px: icons read slightly larger next to the 14 px UI text
    svg().path(icon_path(name)).size(px(size + 2.)).flex_none().text_color(color)
}

fn capture_window(window: &Window) -> WindowState {
    let (maximized, b) = match window.window_bounds() {
        gpui::WindowBounds::Windowed(b) => (false, b),
        gpui::WindowBounds::Maximized(b) | gpui::WindowBounds::Fullscreen(b) => (true, b),
    };
    WindowState { maximized, x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) }
}

use crate::naming::{doc_title, file_title};

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

impl Workspace {
    pub fn new(docs: Vec<Document>, settings: Settings, session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = theme_for(settings.theme, window.appearance());
        let find_input = cx.new(|cx| LineInput::new("Find", theme.clone(), cx));
        let replace_input = cx.new(|cx| LineInput::new("Replace with", theme.clone(), cx));
        let overlay_input = cx.new(|cx| LineInput::new("", theme.clone(), cx));
        let subs = vec![
            cx.subscribe_in(&find_input, window, Self::on_find_input),
            cx.subscribe_in(&replace_input, window, Self::on_replace_input),
            cx.subscribe_in(&overlay_input, window, Self::on_overlay_input),
            cx.observe_window_appearance(window, |this, window, cx| this.apply_theme(window, cx)),
            cx.observe_window_bounds(window, |this, window, _| this.window_state = Some(capture_window(window))),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.refresh_setup_registry(cx);
                }
            }),
        ];
        let mut ws = Workspace {
            tabs: Vec::new(),
            active: 0,
            sidebar: session.ui.sidebar.unwrap_or(settings.sidebar),
            default_sidebar: session.ui.sidebar.unwrap_or(settings.sidebar),
            sidebar_scroll: Default::default(),
            sidebar_sbar: Default::default(),
            view: if session.ui.view_chosen { session.ui.view.unwrap_or(PreviewMode::Preview) } else { PreviewMode::Preview },
            default_view: if session.ui.view_chosen { session.ui.view.unwrap_or(PreviewMode::Preview) } else { PreviewMode::Preview },
            split_drag: false,
            split_bounds: Default::default(),
            zen: session.ui.zen,
            tools: session.ui.tools,
            setup_open: !session.ui.setup_closed,
            view_chosen: session.ui.view_chosen,
            tab_menu: None,
            hover_tab: None,
            tab_room: Default::default(),
            tab_scroll: gpui::ScrollHandle::new(),
            tab_shown: Default::default(),
            fmt_menu: None,
            setup_reg: if session.ui.setup_closed { SetupRegistry::default() } else { SetupRegistry::read() },
            window_state: session.window.clone(),
            settings,
            theme,
            find_open: false,
            replace_open: false,
            find_case: false,
            find_regex: false,
            find_word: false,
            find_input,
            replace_input,
            overlay: Overlay::None,
            overlay_input,
            palette_sel: 0,
            toast: None,
            update_ready: None,
            session,
            opened_ms: None,
            focus: cx.focus_handle(),
            watcher: None,
            watched: Vec::new(),
            watch_tx: None,
            last_recovery: Instant::now(),
            drop: DropState::None,
            test_drop_started: false,
            hold_first_paint: None,
            restore_done: false,
            defer_md: false,
            warm_probe: None,
            last_title: String::new(),
            _tasks: Vec::new(),
            _subs: subs,
        };
        for d in docs {
            let place = d.path.as_deref().and_then(|p| ws.session.place_for(p)).cloned();
            let ix = ws.add_tab(d, window, cx);
            if let Some(place) = place {
                ws.restore_place(ix, &place, cx);
            }
        }
        if ws.tabs.is_empty() {
            ws.add_tab(Document::empty(), window, cx);
        }
        ws.active = 0;
        ws.apply_file_view(cx);
        ws.focus_editor(window, cx);
        ws.start_update_checks(window, cx);
        ws
    }

    // ------------------------------------------------------------ updates

    fn start_update_checks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::update::should_start(self.settings.auto_update) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let mut wait = crate::update::FIRST_CHECK;
            loop {
                cx.background_executor().timer(wait).await;
                wait = crate::update::EVERY;
                let on = this.update(cx, |this, _| this.settings.auto_update && this.update_ready.is_none());
                match on {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(_) => break,
                }
                let r = cx.background_spawn(async { crate::update::check() }).await;
                if this.update(cx, |this, cx| this.update_found(r, false, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn check_updates_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_toast("Checking for updates…".into(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_spawn(async { crate::update::check() }).await;
            this.update(cx, |this, cx| this.update_found(r, true, cx)).ok();
        })
        .detach();
    }

    fn update_found(&mut self, r: Result<Option<crate::update::Ready>, String>, manual: bool, cx: &mut Context<Self>) {
        match r {
            Ok(Some(u)) => {
                if manual || self.session.skipped_update.as_deref() != Some(u.version.as_str()) {
                    if manual {
                        self.toast = None;
                    }
                    self.update_ready = Some(u);
                    cx.notify();
                }
            }
            Ok(None) if manual => self.show_toast(format!("PeekMD {} is the latest version", env!("CARGO_PKG_VERSION")), cx),
            Err(e) if manual => self.show_toast(e, cx),
            _ => {}
        }
    }

    fn update_later(&mut self, cx: &mut Context<Self>) {
        if let Some(u) = self.update_ready.take() {
            self.session.skipped_update = Some(u.version);
            self.save_session(cx);
        }
        cx.notify();
    }

    fn update_restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(u) = self.update_ready.clone() else { return };
        if !self.prepare_close(window, cx) {
            return;
        }
        match crate::update::install_and_restart(&u.exe) {
            Ok(()) => cx.quit(),
            Err(e) => self.show_toast(e, cx),
        }
    }

    fn render_update(&self, u: &crate::update::Ready, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let danger = gpui::rgb(0xe5484d);
        let (title, body) = if u.important {
            (format!("Important update: PeekMD {}", u.version), "It brings important fixes. Restart now.".to_string())
        } else {
            (format!("PeekMD {} is ready", u.version), "Restart to use it. Your tabs come back as they are.".to_string())
        };
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .px(px(14.))
                .h(px(30.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(13.5))
                .cursor_pointer()
                .when(primary, |d| d.bg(t.accent).text_color(gpui::rgb(0xffffff)).hover(|s| s.opacity(0.9)))
                .when(!primary, |d| d.bg(t.pill_bg).text_color(t.text).border_1().border_color(t.tab_border).hover(|s| s.bg(t.chrome_hover)))
                .child(label)
        };
        div()
            .absolute()
            .right(px(16.))
            .bottom(px(40.))
            .w(px(360.))
            .p(px(14.))
            .rounded(px(10.))
            .bg(t.card_bg)
            .border(px(if u.important { 2. } else { 1. }))
            .border_color(if u.important { danger } else { t.card_border })
            .shadow_lg()
            .flex()
            .gap(px(12.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(icon(if u.important { "alert" } else { "download" }, if u.important { danger } else { t.accent }, 18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(4.))
                    .child(div().text_size(px(14.5)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text).child(title))
                    .child(div().text_size(px(13.5)).text_color(t.text_muted).child(body))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .mt(px(8.))
                            .child(button("upd-restart", "Restart", true).on_click(cx.listener(|this, _, window, cx| this.update_restart(window, cx))))
                            .child(button("upd-later", "Later", false).on_click(cx.listener(|this, _, _, cx| this.update_later(cx)))),
                    ),
            )
    }

    /// Show the active file in the view it was last read in (viewer, split or editor).
    fn apply_file_view(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        self.sidebar = tab.sidebar.unwrap_or(self.default_sidebar);
        if let Some(v) = tab.view {
            self.view = v;
            return;
        }
        // a file keeps its own view; one never set uses the default, not the previous tab's
        let path = tab.editor.read(cx).doc.path.clone();
        self.view = path
            .and_then(|p| self.session.file_views.iter().find(|(q, _)| same_path(q, &p)).map(|(_, v)| *v))
            .unwrap_or(self.default_view);
    }

    /// Work that is not needed for the first frame: file watcher, timers.
    pub fn set_opened_ms(&mut self, ms: f64, cx: &mut Context<Self>) {
        self.opened_ms = Some(ms);
        cx.notify();
    }

    pub fn start_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tx, mut rx) = mpsc::unbounded::<PathBuf>();
        let tx2 = tx.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                if matches!(ev.kind, notify::EventKind::Modify(_) | notify::EventKind::Create(_)) {
                    for p in ev.paths {
                        let _ = tx2.unbounded_send(p);
                    }
                }
            }
        });
        self.watcher = watcher.ok();
        self.watch_tx = Some(tx);
        if let Some(dir) = settings_path().parent() {
            let _ = std::fs::create_dir_all(dir);
            self.watch(dir.to_path_buf());
        }
        let paths: Vec<PathBuf> = self.tabs.iter().filter_map(|t| t.editor.read(cx).doc.path.clone()).collect();
        for p in paths {
            self.watch(p);
        }
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            while let Some(p) = rx.next().await {
                // coalesce bursts (editors often write a file in several steps)
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let mut set = vec![p];
                while let Ok(q) = rx.try_recv() {
                    if !set.contains(&q) {
                        set.push(q);
                    }
                }
                if this.update_in(cx, |this, window, cx| for p in set { this.on_disk_change(p, window, cx) }).is_err() {
                    break;
                }
            }
        }));
        self._tasks.push(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                if this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn watch(&mut self, p: PathBuf) {
        use notify::Watcher;
        if self.watched.iter().any(|w| w == &p) {
            return;
        }
        if let Some(w) = self.watcher.as_mut() {
            if w.watch(&p, notify::RecursiveMode::NonRecursive).is_ok() {
                self.watched.push(p);
            }
        }
    }

    // ------------------------------------------------------------ tabs

    fn editor_config(&self, zoom: f32, wrap: Option<bool>) -> EditorConfig {
        EditorConfig {
            font_family: self.settings.font_family.clone().into(),
            font_size: (self.settings.font_size * zoom).clamp(6.0, 72.0),
            wrap: wrap.unwrap_or(self.settings.word_wrap),
            line_numbers: self.settings.line_numbers,
            tab_size: self.settings.tab_size.max(1),
            insert_spaces: self.settings.insert_spaces,
        }
    }

    pub fn add_tab(&mut self, doc: Document, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let zoom = doc.path.as_deref().map_or(1.0, |p| self.session.zoom_for(p));
        let split = doc.path.as_deref().map_or(0.5, |p| self.session.split_for(p));
        let wrap = doc.path.as_deref().and_then(|p| session::flag_for(&self.session.file_wraps, p));
        let sidebar = doc.path.as_deref().and_then(|p| session::flag_for(&self.session.file_sidebars, p));
        let cfg = self.editor_config(zoom, wrap);
        let theme = self.theme.clone();
        let base_dir = doc.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
        let untitled = doc.path.is_none();
        let editor = cx.new(|cx| Editor::new(doc, cfg, theme.clone(), cx));
        let mut subs = vec![cx.subscribe_in(&editor, window, Self::on_editor_event)];
        let preview = if editor.read(cx).lang == Lang::Markdown {
            let (p, sub) = self.make_preview(base_dir, zoom, window, cx);
            subs.push(sub);
            Some(p)
        } else {
            None
        };
        // Replace a pristine untitled tab instead of stacking another one.
        if self.tabs.len() == 1 {
            let e = self.tabs[0].editor.read(cx);
            if e.doc.path.is_none() && e.doc.is_empty() && !e.doc.is_dirty() {
                self.tabs.clear();
            }
        }
        self.tabs.push(Tab {
            editor,
            view: if untitled { Some(PreviewMode::Editor) } else { None },
            zoom,
            split,
            wrap,
            sidebar,
            preview,
            md_task: None,
            md_running: false,
            md_dirty: false,
            recovery_id: None,
            recovery_version: 0,
            saved_at: None,
            _subs: subs,
        });
        let ix = self.tabs.len() - 1;
        self.active = ix;
        self.apply_file_view(cx);
        if !self.defer_md {
            self.schedule_md(ix, Duration::ZERO, cx);
        }
        cx.notify();
        ix
    }

    /// An untitled tab got an image pasted into it: Markdown from now on, in split view so
    /// the picture shows next to its link.
    fn make_markdown(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.tabs[ix].editor.clone();
        editor.update(cx, |e, cx| {
            e.lang = Lang::Markdown;
            e.rehighlight(cx);
        });
        if self.tabs[ix].preview.is_none() {
            let zoom = self.tabs[ix].zoom;
            let (pv, sub) = self.make_preview(None, zoom, window, cx);
            self.tabs[ix].preview = Some(pv);
            self.tabs[ix]._subs.push(sub);
        }
        self.tabs[ix].view = Some(PreviewMode::Split);
        if ix == self.active {
            self.apply_file_view(cx);
        }
        self.schedule_md(ix, Duration::ZERO, cx);
        cx.notify();
    }

    /// Ctrl+V while the viewer has the keys: show the editor next to it and paste at the end.
    fn paste_in_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view == PreviewMode::Editor || !self.is_markdown_tab(cx) {
            return;
        }
        let Some(editor) = self.tabs.get(self.active).map(|t| t.editor.clone()) else { return };
        if !editor.read(cx).doc.is_editable() {
            self.show_toast("This file is read-only".into(), cx);
            return;
        }
        if self.view == PreviewMode::Preview {
            self.set_view(PreviewMode::Split, window, cx);
        } else {
            self.focus_editor(window, cx);
        }
        editor.update(cx, |e, cx| e.paste_at_end(window, cx));
    }

    fn make_preview(&self, base_dir: Option<PathBuf>, zoom: f32, window: &mut Window, cx: &mut Context<Self>) -> (Entity<Preview>, Subscription) {
        let theme = self.theme.clone();
        let ui: SharedString = self.settings.ui_font_family.clone().into();
        let code: SharedString = self.settings.font_family.clone().into();
        let zen = self.zen;
        let remote = self.settings.remote_images;
        let p = cx.new(|cx| {
            let mut p = Preview::new(theme, ui, code, cx);
            p.remote_images = remote;
            p.base_dir = base_dir;
            p.font_scale = zoom;
            p.zen = zen;
            p
        });
        let sub = cx.subscribe_in(&p, window, Self::on_preview_event);
        (p, sub)
    }

    /// A tab's file got a new path (Save as, Rename). Its language follows the new
    /// extension; a file that becomes Markdown gets the viewer at once, one that stops being
    /// Markdown goes back to the editor.
    fn path_changed(&mut self, ix: usize, p: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        let editor = tab.editor.clone();
        let was_md = editor.read(cx).lang == Lang::Markdown;
        editor.update(cx, |e, cx| {
            e.lang = Lang::from_path(&p);
            e.doc.path = Some(p.clone());
            e.rehighlight(cx);
        });
        let is_md = editor.read(cx).lang == Lang::Markdown;
        let base_dir = p.parent().map(Path::to_path_buf);
        if is_md && self.tabs[ix].preview.is_none() {
            let zoom = self.tabs[ix].zoom;
            let (pv, sub) = self.make_preview(base_dir.clone(), zoom, window, cx);
            self.tabs[ix].preview = Some(pv);
            self.tabs[ix]._subs.push(sub);
        }
        if let Some(pv) = &self.tabs[ix].preview {
            pv.update(cx, |pv, _| pv.base_dir = base_dir);
        }
        if is_md && !was_md {
            let v = if self.default_view == PreviewMode::Editor { PreviewMode::Preview } else { self.default_view };
            self.tabs[ix].view = Some(v);
            self.session.remember_view(p.clone(), v);
            self.schedule_md(ix, Duration::ZERO, cx);
        } else if !is_md && was_md {
            self.tabs[ix].preview = None;
            self.tabs[ix].view = Some(PreviewMode::Editor);
        }
        if ix == self.active {
            self.apply_file_view(cx);
        }
        self.save_session(cx);
        cx.notify();
    }

    /// Open a link as a new Markdown tab (Ctrl+Shift+O): an X post or Article, a GitHub file,
    /// a raw .md/.txt file or a web page. Downloads run on a background thread with Windows'
    /// own downloader; the tab shows the viewer and stays untitled until saved.
    fn open_url(&mut self, input: String, window: &mut Window, cx: &mut Context<Self>) {
        let plan = match peekmd_web::plan(&input) {
            Ok(p) => p,
            Err(e) => {
                self.show_toast(e, cx);
                return;
            }
        };
        self.show_toast("Opening link…".into(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_spawn(async move { fetch_link(plan) }).await;
            this.update_in(cx, |this, window, cx| match res {
                Ok(d) => this.open_web_doc(d, window, cx),
                Err(e) => this.show_toast(e, cx),
            })
            .ok();
        })
        .detach();
    }

    fn open_web_doc(&mut self, d: peekmd_web::WebDoc, window: &mut Window, cx: &mut Context<Self>) {
        let doc = Document::from_text(d.markdown, None, peekmd_core::encoding::TextEncoding::Utf8);
        let ix = self.add_tab(doc, window, cx);
        let editor = self.tabs[ix].editor.clone();
        editor.update(cx, |e, cx| {
            e.lang = Lang::Markdown;
            e.rehighlight(cx);
        });
        if self.tabs[ix].preview.is_none() {
            let zoom = self.tabs[ix].zoom;
            let (pv, sub) = self.make_preview(None, zoom, window, cx);
            pv.update(cx, |p, _| p.remote_images = true);
            self.tabs[ix].preview = Some(pv);
            self.tabs[ix]._subs.push(sub);
        }
        self.tabs[ix].view = Some(PreviewMode::Preview);
        self.apply_file_view(cx);
        self.schedule_md(ix, Duration::ZERO, cx);
        self.show_toast(format!("Opened {} — {} saves it as a file", crate::naming::clip(&d.title, 48), crate::keys::hint("Ctrl+S")), cx);
        cx.notify();
    }

    /// Rename the active tab's file on disk (F2). A bare name keeps the folder; a name
    /// without an extension keeps the old one.
    fn rename_active(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.active_path(cx) else { return };
        let name = name.trim();
        if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.show_toast("That isn't a valid file name".into(), cx);
            return;
        }
        let mut new = old.with_file_name(name);
        if new.extension().is_none() {
            if let Some(ext) = old.extension() {
                new.set_extension(ext);
            }
        }
        if new == old {
            return;
        }
        let case_only = new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase();
        if new.exists() && !case_only {
            self.show_toast(format!("{} already exists", file_title(&Some(new))), cx);
            return;
        }
        if let Err(e) = std::fs::rename(&old, &new) {
            self.show_toast(format!("Can't rename: {e}"), cx);
            return;
        }
        let ix = self.active;
        self.watched.retain(|w| w != &old);
        self.path_changed(ix, new.clone(), window, cx);
        self.session.recent.retain(|r| r != &old);
        self.session.push_recent(new.clone());
        self.watch(new.clone());
        self.show_toast(format!("Renamed to {}", file_title(&Some(new))), cx);
    }

    fn tab_ix_for_editor(&self, e: &Entity<Editor>) -> Option<usize> {
        self.tabs.iter().position(|t| &t.editor == e)
    }

    fn tab_ix_for_preview(&self, p: &Entity<Preview>) -> Option<usize> {
        self.tabs.iter().position(|t| t.preview.as_ref() == Some(p))
    }

    pub fn active_editor(&self) -> Option<&Entity<Editor>> {
        self.tabs.get(self.active).map(|t| &t.editor)
    }

    /// An untitled tab in the editor with the caret ready, so typing works at once.
    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_tab(Document::empty(), window, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        // the editor is hidden in viewer mode and behind the Quick setup dialog: keys go to
        // the window then (Esc, shortcuts), not to an invisible text field
        if self.setup_open {
            window.focus(&self.focus);
            return;
        }
        if self.view == PreviewMode::Preview && self.is_markdown_tab(cx) {
            // the viewer takes the keys: arrows scroll, Ctrl+C copies the selection
            match self.tabs.get(self.active).and_then(|t| t.preview.clone()) {
                Some(p) => window.focus(&p.read(cx).focus),
                None => window.focus(&self.focus),
            }
            return;
        }
        if let Some(e) = self.active_editor() {
            let f = e.read(cx).focus.clone();
            window.focus(&f);
        }
    }

    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.tabs.len() {
            self.active = ix;
            if self.find_open {
                self.push_query(cx);
            }
            self.apply_file_view(cx);
            self.focus_editor(window, cx);
            self.save_session(cx);
            cx.notify();
        }
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Some(ix) = self.tabs.iter().position(|t| t.editor.read(cx).doc.path.as_deref().is_some_and(|p| same_path(p, &path))) {
            self.activate(ix, window, cx);
            self.fire_warm_probe(window);
            return;
        }
        if path.is_dir() {
            self.show_toast(format!("{} is a folder", path.display()), cx);
            return;
        }
        let t0 = Instant::now();
        let threshold = self.settings.large_file_mb.max(1) << 20;
        let task = cx.spawn_in(window, async move |this, cx| {
            let p2 = path.clone();
            let res = cx.background_spawn(async move { Document::load(&p2, threshold) }).await;
            this.update_in(cx, |this, window, cx| match res {
                Ok(doc) => {
                    this.add_loaded(doc, t0, window, cx);
                }
                Err(e) => this.show_toast(format!("Can't open {}: {e}", path.display()), cx),
            })
            .ok();
        });
        task.detach();
    }

    pub fn add_loaded(&mut self, doc: Document, t0: Instant, window: &mut Window, cx: &mut Context<Self>) {
        let path = doc.path.clone();
        let ix = self.add_tab(doc, window, cx);
        self.opened_ms = Some(t0.elapsed().as_secs_f64() * 1000.0);
        if let Some(place) = path.as_deref().and_then(|p| self.session.place_for(p)).cloned() {
            self.restore_place(ix, &place, cx);
        }
        if let Some(p) = path {
            self.session.push_recent(p.clone());
            self.watch(p);
        }
        self.apply_file_view(cx);
        self.focus_editor(window, cx);
        self.save_session(cx);
        self.fire_warm_probe(window);
    }

    /// `--bench-forward`: report process-start→frame of the forwarding process.
    fn fire_warm_probe(&mut self, window: &mut Window) {
        if let Some((t0_ft, out)) = self.warm_probe.take() {
            window.on_next_frame(move |_, _| {
                let ms = (peekmd_win::sys::now_filetime().saturating_sub(t0_ft)) as f64 / 10_000.0;
                let _ = std::fs::write(out, format!("{{\n  \"forwarded_open_to_paint_ms\": {ms:.2}\n}}\n"));
            });
        }
    }

    fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        let dirty = self.tabs[ix].editor.read(cx).doc.is_dirty();
        if dirty {
            let name = doc_title(&self.tabs[ix].editor.read(cx).doc);
            let rx = window.prompt(
                PromptLevel::Warning,
                &format!("Save changes to {name}?"),
                Some("Your changes will be lost if you don't save them."),
                &["Save", "Don't save", "Cancel"],
                cx,
            );
            let editor = self.tabs[ix].editor.clone();
            cx.spawn_in(window, async move |this, cx| {
                let Ok(answer) = rx.await else { return };
                this.update_in(cx, |this, window, cx| {
                    let Some(ix) = this.tab_ix_for_editor(&editor) else { return };
                    match answer {
                        0 => {
                            this.active = ix;
                            if this.save_active(false, window, cx) {
                                this.remove_tab(ix, window, cx);
                            }
                        }
                        1 => this.remove_tab(ix, window, cx),
                        _ => {}
                    }
                })
                .ok();
            })
            .detach();
            return;
        }
        self.remove_tab(ix, window, cx);
    }

    /// The × on a Recent entry: forget the file and close its tab if it is open.
    fn close_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.session.recent.retain(|r| !same_path(r, &path));
        let open = self.tabs.iter().position(|t| t.editor.read(cx).doc.path.as_deref().is_some_and(|p| same_path(p, &path)));
        match open {
            Some(ix) => self.close_tab(ix, window, cx),
            None => {
                self.save_session(cx);
                cx.notify();
            }
        }
    }

    fn remove_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.place_of(ix, cx) {
            self.session.remember_place(place);
        }
        let tab = self.tabs.remove(ix);
        if let Some(id) = &tab.recovery_id {
            session::remove_recovery(id);
        }
        if self.tabs.is_empty() {
            self.add_tab(Document::empty(), window, cx);
        }
        self.active = self.active.min(self.tabs.len() - 1);
        if ix < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
        self.apply_file_view(cx);
        self.focus_editor(window, cx);
        self.save_session(cx);
        cx.notify();
    }

    // ------------------------------------------------------------ saving

    /// Returns false if a dialog was needed (Save As) and the save happens later.
    fn save_active(&mut self, force_dialog: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.tabs.get(self.active) else { return true };
        let editor = tab.editor.clone();
        let path = editor.read(cx).doc.path.clone();
        match path {
            Some(p) if !force_dialog => {
                self.save_to(editor, p, cx);
                true
            }
            _ => {
                let dir = path
                    .as_ref()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
                    .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents")))
                    .unwrap_or_default();
                let name = match &path {
                    Some(p) => file_title(&Some(p.clone())),
                    None => {
                        let e = editor.read(cx);
                        let ext = if e.lang == Lang::Markdown || e.lang == Lang::Plain { "md" } else { "txt" };
                        crate::naming::suggested_file_name(&e.doc, ext)
                    }
                };
                let rx = cx.prompt_for_new_path(&dir, Some(&name));
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(p))) = rx.await {
                        this.update_in(cx, |this, window, cx| {
                            if let Some(ix) = this.tab_ix_for_editor(&editor) {
                                this.path_changed(ix, p.clone(), window, cx);
                            }
                            this.save_to(editor.clone(), p.clone(), cx);
                            this.session.push_recent(p.clone());
                            this.watch(p);
                            cx.notify();
                        })
                        .ok();
                    }
                })
                .detach();
                false
            }
        }
    }

    fn save_to(&mut self, editor: Entity<Editor>, path: PathBuf, cx: &mut Context<Self>) {
        let e = editor.read(cx);
        if e.doc.is_mapped() {
            self.show_toast("Large-file view is read-only; nothing to save".into(), cx);
            return;
        }
        let Some(rope) = e.doc.rope().cloned() else { return };
        let enc = e.doc.encoding;
        let version = e.doc.version;
        if let Some(ix) = self.tab_ix_for_editor(&editor) {
            self.tabs[ix].saved_at = Some(Instant::now());
        }
        cx.spawn(async move |this, cx| {
            let p2 = path.clone();
            let res = cx
                .background_spawn(async move {
                    let bytes = peekmd_core::encoding::encode(&rope.to_string(), enc);
                    peekmd_core::document::write_atomic(&p2, &bytes)
                })
                .await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(()) => {
                        editor.update(cx, |e, cx| {
                            e.doc.set_saved_version(version);
                            cx.notify();
                        });
                        if let Some(ix) = this.tab_ix_for_editor(&editor) {
                            this.tabs[ix].saved_at = Some(Instant::now());
                            if let Some(id) = this.tabs[ix].recovery_id.take() {
                                session::remove_recovery(&id);
                            }
                        }
                        this.save_session(cx);
                    }
                    Err(e) => this.show_toast(format!("Save failed: {e}"), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Snapshot of the open tabs for session restore. Dirty buffers get a recovery file.
    fn session_state(&mut self, blocking: bool, cx: &mut Context<Self>) -> Session {
        let mut tabs = Vec::new();
        for t in self.tabs.iter_mut() {
            let e = t.editor.read(cx);
            if e.doc.path.is_none() && e.doc.is_empty() {
                continue;
            }
            let mut recovery = None;
            if e.doc.is_dirty() {
                if let Some(rope) = e.doc.rope() {
                    let id = t.recovery_id.get_or_insert_with(session::new_recovery_id).clone();
                    if blocking || t.recovery_version != e.doc.version {
                        let text = rope.to_string();
                        if blocking {
                            let _ = std::fs::create_dir_all(session::recovery_dir());
                            let _ = std::fs::write(session::recovery_dir().join(format!("{id}.txt")), text);
                        } else {
                            session::write_recovery(id.clone(), text);
                        }
                        t.recovery_version = e.doc.version;
                    }
                    recovery = Some(id);
                }
            }
            let view_line = t.preview.as_ref().and_then(|p| p.read(cx).saved_line());
            let view_sel = t.preview.as_ref().and_then(|p| p.read(cx).saved_sel());
            let anchor = (e.sel.anchor != e.sel.head).then_some(e.sel.anchor);
            tabs.push(TabState { path: e.doc.path.clone(), recovery, cursor: e.sel.head, top_line: e.top_line, view_line, anchor, view_sel });
        }
        // open files keep their spot too, in case they are closed without the session
        for ix in 0..self.tabs.len() {
            if let Some(place) = self.place_of(ix, cx) {
                self.session.remember_place(place);
            }
        }
        Session {
            skipped_update: self.session.skipped_update.clone(),
            tabs,
            active: self.active,
            recent: self.session.recent.clone(),
            file_views: self.session.file_views.clone(),
            file_zooms: self.session.file_zooms.clone(),
            file_splits: self.session.file_splits.clone(),
            file_places: self.session.file_places.clone(),
            file_wraps: self.session.file_wraps.clone(),
            file_sidebars: self.session.file_sidebars.clone(),
            ui: UiState { sidebar: Some(self.default_sidebar), view: Some(self.default_view), view_chosen: self.view_chosen, zen: self.zen, zoom: None, tools: self.tools, setup_closed: !self.setup_open },
            window: self.window_state.clone(),
        }
    }

    fn save_session(&mut self, cx: &mut Context<Self>) {
        let s = self.session_state(false, cx);
        self.session = s.clone();
        s.save_async();
    }

    /// Called when the window is about to close. Returns true to let it close.
    pub fn prepare_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings.restore_session {
            let s = self.session_state(true, cx);
            s.save_blocking();
            return true;
        }
        let dirty = self.tabs.iter().filter(|t| t.editor.read(cx).doc.is_dirty()).count();
        if dirty == 0 {
            let s = self.session_state(true, cx);
            s.save_blocking();
            return true;
        }
        let rx = window.prompt(
            PromptLevel::Warning,
            &format!("{dirty} file(s) have unsaved changes."),
            Some("Close anyway and discard them?"),
            &["Discard and close", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(0) = rx.await {
                this.update_in(cx, |this, window, cx| {
                    for t in &this.tabs {
                        t.editor.update(cx, |e, _| e.doc.mark_saved());
                    }
                    window.remove_window();
                })
                .ok();
            }
        })
        .detach();
        false
    }

    // ------------------------------------------------------------ restore

    pub fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.session.clone();
        let threshold = self.settings.large_file_mb.max(1) << 20;
        let active = s.active;
        cx.spawn_in(window, async move |this, cx| {
            let tabs = s.tabs.clone();
            let docs = cx
                .background_spawn(async move {
                    let mut out = Vec::new();
                    for t in tabs {
                        let recovered = t.recovery.as_deref().and_then(session::read_recovery);
                        let doc = match (&t.path, recovered) {
                            (Some(p), rec) => match Document::load(p, threshold) {
                                Ok(mut d) => {
                                    if let Some(text) = rec {
                                        if d.is_editable() && !d.is_mapped() {
                                            let n = d.len();
                                            d.edit(0..n, &text, EditKind::Other, Selection::caret(0));
                                        }
                                    }
                                    Some(d)
                                }
                                Err(_) => rec.map(|text| {
                                    let mut d = Document::empty();
                                    d.edit(0..0, &text, EditKind::Other, Selection::caret(0));
                                    d
                                }),
                            },
                            (None, Some(text)) => {
                                let mut d = Document::empty();
                                d.edit(0..0, &text, EditKind::Other, Selection::caret(0));
                                Some(d)
                            }
                            (None, None) => None,
                        };
                        if let Some(d) = doc {
                            let place = FilePlace {
                                path: t.path.clone().unwrap_or_default(),
                                cursor: t.cursor,
                                top_line: t.top_line,
                                view_line: t.view_line,
                                anchor: t.anchor,
                                view_sel: t.view_sel,
                            };
                            out.push((d, t.recovery.clone(), place));
                        }
                    }
                    out
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                // files given on the command line stay in front; session tabs join them
                let had_files = this.tabs.iter().any(|t| t.editor.read(cx).doc.path.is_some());
                let keep = this.active;
                let first_new = this.tabs.len();
                this.defer_md = true;
                for (doc, rec, place) in docs {
                    let path = doc.path.clone();
                    if let Some(p) = &path {
                        if this.tabs.iter().any(|t| t.editor.read(cx).doc.path.as_deref().is_some_and(|q| same_path(q, p))) {
                            continue;
                        }
                    }
                    let ix = this.add_tab(doc, window, cx);
                    this.tabs[ix].recovery_id = rec;
                    this.restore_place(ix, &place, cx);
                    if let Some(p) = path {
                        this.watch(p);
                    }
                }
                this.defer_md = false;
                this.active = if had_files { keep.min(this.tabs.len().saturating_sub(1)) } else { active.min(this.tabs.len().saturating_sub(1)) };
                // parse the tab in front first; the others follow once it has had the CPU
                for ix in first_new..this.tabs.len() {
                    let delay = if ix == this.active { Duration::ZERO } else { Duration::from_millis(120) };
                    this.schedule_md(ix, delay, cx);
                }
                // the tab in front shows its own view and sidebar, not the last restored tab's
                this.apply_file_view(cx);
                this.restore_done = true;
                this.focus_editor(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ events

    fn on_editor_event(&mut self, editor: &Entity<Editor>, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tab_ix_for_editor(editor) else { return };
        match ev {
            EditorEvent::Edited => {
                self.schedule_md(ix, Duration::from_millis(50), cx);
                cx.notify();
            }
            EditorEvent::SelectionChanged => cx.notify(),
            EditorEvent::Scrolled => {
                if self.settings.sync_scroll {
                    if let Some(p) = &self.tabs[ix].preview {
                        if !p.read(cx).hovered {
                            let line = editor.read(cx).top_line_f();
                            let show = self.view == PreviewMode::Split;
                            p.update(cx, |p, cx| p.scroll_to_line_f(line, show, cx));
                        }
                    }
                }
            }
            EditorEvent::WantsEditable(text) => self.make_editable(ix, text.clone(), window, cx),
            EditorEvent::FollowToggled => cx.notify(),
            EditorEvent::BecameMarkdown => self.make_markdown(ix, window, cx),
        }
    }

    fn on_preview_event(&mut self, preview: &Entity<Preview>, ev: &PreviewEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tab_ix_for_preview(preview) else { return };
        let editor = self.tabs[ix].editor.clone();
        match ev {
            PreviewEvent::ScrolledToLine(line) => {
                if self.settings.sync_scroll && preview.read(cx).hovered {
                    let line = *line;
                    editor.update(cx, |e, cx| e.scroll_to_line_f(line, cx));
                }
            }
            PreviewEvent::ToggleTask(range) => {
                let range = range.clone();
                editor.update(cx, |e, cx| {
                    if range.end > e.doc.len() {
                        return;
                    }
                    let s = e.doc.slice_to_string(range.clone());
                    if let Some((r, t)) = peekmd_md::toggle_task(&s, &(0..s.len())) {
                        e.apply_external_edit(range.start + r.start..range.start + r.end, t, cx);
                    }
                });
            }
            PreviewEvent::KeyScrolled(line) => {
                if self.settings.sync_scroll {
                    let line = *line;
                    editor.update(cx, |e, cx| e.scroll_to_line_f(line, cx));
                }
            }
            PreviewEvent::OpenLink(url) => self.open_link(ix, url.clone(), window, cx),
            PreviewEvent::Notice(msg) => self.show_toast(msg.clone(), cx),
            PreviewEvent::Paste => self.paste_in_viewer(window, cx),
        }
    }

    fn open_link(&mut self, ix: usize, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if url.starts_with('#') {
            if let Some(p) = self.tabs[ix].preview.clone() {
                let target = p.read(cx).doc.anchor_block(&url);
                if let Some(b) = target {
                    let line = p.read(cx).doc.blocks[b].lines.0;
                    p.update(cx, |p, cx| p.scroll_to_block(b, cx));
                    self.tabs[ix].editor.update(cx, |e, cx| e.scroll_to_line(line, cx));
                }
            }
            return;
        }
        let lower = url.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
            cx.open_url(&url);
            return;
        }
        let base = self.tabs[ix].preview.as_ref().and_then(|p| p.read(cx).base_dir.clone());
        if let Some(p) = crate::preview::resolve_image(&base, &url) {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if Lang::from_ext(&ext) != Lang::Plain || matches!(ext.as_str(), "txt" | "md" | "markdown" | "log" | "") {
                self.open_path(p, window, cx);
            } else {
                cx.open_url(&p.to_string_lossy());
            }
        }
    }

    fn make_editable(&mut self, ix: usize, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.tabs[ix].editor.clone();
        let Some(mf) = editor.read(cx).doc.mapped().cloned() else { return };
        if mf.len() > peekmd_core::document::MAX_EDITABLE {
            self.show_toast(format!("Files over {} MB open read-only", peekmd_core::document::MAX_EDITABLE >> 20), cx);
            return;
        }
        if !mf.is_indexed() {
            self.show_toast("Still indexing; try again in a moment".into(), cx);
            return;
        }
        editor.update(cx, |e, cx| {
            e.converting = true;
            e.status = Some("Converting to editable buffer…".into());
            cx.notify();
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_spawn(async move { Document::mapped_to_rope(&mf) }).await;
            this.update_in(cx, |this, _window, cx| match res {
                Ok(rope) => {
                    editor.update(cx, |e, cx| {
                        e.doc.replace_storage_with_rope(rope);
                        e.converting = false;
                        e.follow = false;
                        e.status = None;
                        e.insert(&text, EditKind::Insert, cx);
                    });
                    cx.notify();
                }
                Err(err) => {
                    editor.update(cx, |e, _| {
                        e.converting = false;
                        e.status = None;
                    });
                    this.show_toast(err, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn schedule_md(&mut self, ix: usize, delay: Duration, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(ix) else { return };
        let Some(preview) = tab.preview.clone() else { return };
        if tab.md_running {
            tab.md_dirty = true;
            return;
        }
        tab.md_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            // snapshot the rope only once the debounce has elapsed
            let Ok(Some((rope, version, prev))) = this.update(cx, |ws, cx| {
                let tab = ws.tabs.iter_mut().find(|t| t.preview.as_ref() == Some(&preview))?;
                let ed = tab.editor.read(cx);
                let r = (ed.doc.rope().cloned()?, ed.doc.version, preview.read(cx).doc.clone());
                tab.md_running = true;
                tab.md_dirty = false;
                Some(r)
            }) else {
                return;
            };
            let t = Instant::now();
            let (doc, diff) = cx
                .background_spawn(async move {
                    let doc = Arc::new(peekmd_md::parse(&rope.to_string()));
                    drop(rope);
                    let d = peekmd_md::changed_blocks(&prev.blocks, &doc.blocks);
                    (doc, (prev, d))
                })
                .await;
            bench::note("markdown_parse_ms", t.elapsed().as_secs_f64() * 1000.0);
            preview
                .update(cx, |p, cx| {
                    if version >= p.version {
                        p.set_doc(doc, version, Some(diff), cx);
                    }
                })
                .ok();
            this.update(cx, |ws, cx| {
                let Some(ix) = ws.tabs.iter().position(|t| t.preview.as_ref() == Some(&preview)) else { return };
                let tab = &mut ws.tabs[ix];
                tab.md_running = false;
                if std::mem::take(&mut tab.md_dirty) {
                    ws.schedule_md(ix, Duration::from_millis(30), cx);
                }
            })
            .ok();
        }));
    }

    fn on_disk_change(&mut self, p: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if p.file_name() == settings_path().file_name() && p.parent() == settings_path().parent() {
            self.reload_settings(window, cx);
            return;
        }
        let Some(ix) = self.tabs.iter().position(|t| t.editor.read(cx).doc.path.as_deref().is_some_and(|q| same_path(q, &p))) else {
            return;
        };
        if self.tabs[ix].saved_at.is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
            return; // our own save
        }
        let editor = self.tabs[ix].editor.clone();
        let e = editor.read(cx);
        if let Some(mf) = e.doc.mapped().cloned() {
            // large-file view: pick up appended data (tail-follow scrolls to it)
            let follow = e.follow;
            cx.spawn(async move |_, cx| {
                let changed = cx.background_spawn(async move { mf.refresh().unwrap_or(false) }).await;
                if changed {
                    editor
                        .update(cx, |e, cx| {
                            if follow {
                                e.scroll_to_end(cx);
                            }
                            cx.notify();
                        })
                        .ok();
                }
            })
            .detach();
            return;
        }
        if e.doc.is_dirty() {
            self.show_toast(format!("{} changed on disk. Press F5 to reload.", doc_title(&e.doc)), cx);
            return;
        }
        self.reload_tab(ix, window, cx);
    }

    fn reload_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.tabs[ix].editor.clone();
        let Some(path) = editor.read(cx).doc.path.clone() else { return };
        let threshold = self.settings.large_file_mb.max(1) << 20;
        cx.spawn_in(window, async move |this, cx| {
            let res = cx.background_spawn(async move { Document::load(&path, threshold) }).await;
            this.update_in(cx, |this, _window, cx| match res {
                Ok(doc) => {
                    editor.update(cx, |e, cx| {
                        let follow = e.follow;
                        e.replace_document(doc, true, cx);
                        if follow {
                            let end = e.doc.len();
                            e.select_range(end, end, false, cx);
                            e.scroll_to_end(cx);
                        }
                    });
                    if let Some(ix) = this.tab_ix_for_editor(&editor) {
                        this.schedule_md(ix, Duration::ZERO, cx);
                    }
                }
                Err(e) => this.show_toast(format!("Reload failed: {e}"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // tail-follow polling (ReadDirectoryChanges can lag for files held open by a writer)
        for t in &self.tabs {
            let e = t.editor.read(cx);
            if let Some(mf) = e.doc.mapped().cloned() {
                if e.follow {
                    let editor = t.editor.clone();
                    cx.spawn(async move |_, cx| {
                        let changed = cx.background_spawn(async move { mf.refresh().unwrap_or(false) }).await;
                        if changed {
                            editor.update(cx, |e, cx| e.scroll_to_end(cx)).ok();
                        }
                    })
                    .detach();
                } else if !mf.is_indexed() {
                    cx.notify(); // status bar shows index progress
                }
            }
        }
        // crash-recovery snapshots
        let every = Duration::from_secs(self.settings.recovery_interval_secs.max(1));
        if self.last_recovery.elapsed() >= every {
            self.last_recovery = Instant::now();
            let changed = self.tabs.iter().any(|t| {
                let d = &t.editor.read(cx).doc;
                d.is_dirty() && d.version != t.recovery_version
            });
            if changed {
                self.save_session(cx);
            }
            // optional autosave to the file itself
            if self.settings.autosave_secs > 0 {
                let ix = self.active;
                if let Some(t) = self.tabs.get(ix) {
                    let d = &t.editor.read(cx).doc;
                    if d.is_dirty() && d.path.is_some() && !d.is_mapped() {
                        let idle = t.editor.read(cx).input_at.is_none();
                        if idle {
                            let ed = t.editor.clone();
                            let p = d.path.clone().unwrap();
                            self.save_to(ed, p, cx);
                        }
                    }
                }
            }
        }
        if let Some((_, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(4) {
                self.toast = None;
                cx.notify();
            }
        }
        let _ = window;
    }

    // ------------------------------------------------------------ settings & theme

    fn reload_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (s, err) = Settings::load();
        if let Some(e) = err {
            self.show_toast(format!("settings.toml: {e}"), cx);
            return;
        }
        if s == self.settings {
            return;
        }
        self.default_sidebar = s.sidebar;
        self.settings = s;
        self.apply_file_view(cx);
        self.apply_editor_config(cx);
        self.apply_theme(window, cx);
        self.show_toast("Settings reloaded".into(), cx);
    }

    fn apply_editor_config(&mut self, cx: &mut Context<Self>) {
        let zen = self.zen;
        for t in &self.tabs {
            let cfg = self.editor_config(t.zoom, t.wrap);
            let zoom = t.zoom;
            t.editor.update(cx, |e, cx| {
                e.cfg = cfg;
                cx.notify();
            });
            if let Some(p) = &t.preview {
                p.update(cx, |p, cx| {
                    p.font_scale = zoom;
                    p.zen = zen;
                    let n = p.doc.blocks.len();
                    p.list.reset(n);
                    cx.notify();
                });
            }
        }
        cx.notify();
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = theme_for(self.settings.theme, window.appearance());
        if theme.mode == self.theme.mode && self.tabs.iter().all(|t| t.editor.read(cx).theme.mode == theme.mode) {
            return;
        }
        self.theme = theme.clone();
        for t in &self.tabs {
            let th = theme.clone();
            t.editor.update(cx, |e, cx| {
                e.theme = th.clone();
                cx.notify();
            });
            if let Some(p) = &t.preview {
                p.update(cx, |p, cx| {
                    p.theme = th;
                    let n = p.doc.blocks.len();
                    p.list.reset(n);
                    cx.notify();
                });
            }
        }
        for i in [&self.find_input, &self.replace_input, &self.overlay_input] {
            let th = theme.clone();
            i.update(cx, |i, cx| {
                i.theme = th;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// The restored tab in front has what it shows: its text, or in the viewer its parsed page.
    fn front_tab_ready(&self, cx: &App) -> bool {
        if !self.restore_done {
            return false;
        }
        let Some(tab) = self.tabs.get(self.active) else { return true };
        match &tab.preview {
            Some(p) if self.view != PreviewMode::Editor => p.read(cx).parsed,
            _ => true,
        }
    }

    /// Word wrap of the active tab.
    fn active_wrap(&self) -> bool {
        self.tabs.get(self.active).and_then(|t| t.wrap).unwrap_or(self.settings.word_wrap)
    }

    /// Wrap or unwrap the active file only, and remember it for that file.
    fn toggle_wrap(&mut self, cx: &mut Context<Self>) {
        let on = !self.active_wrap();
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        t.wrap = Some(on);
        if let Some(p) = t.editor.read(cx).doc.path.clone() {
            session::remember_flag(&mut self.session.file_wraps, p, on);
        }
        self.apply_editor_config(cx);
        self.save_session(cx);
        self.show_toast(format!("Word wrap {} for this file", if on { "on" } else { "off" }), cx);
    }

    /// Show or hide the sidebar for the active file only, and remember it for that file.
    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let on = !self.sidebar;
        self.sidebar = on;
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.sidebar = Some(on);
            if let Some(p) = t.editor.read(cx).doc.path.clone() {
                session::remember_flag(&mut self.session.file_sidebars, p, on);
            }
        }
        self.save_session(cx);
        cx.notify();
    }

    /// Set the active tab's split and remember it for its file.
    fn set_split(&mut self, r: f32, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        t.split = r.clamp(0.2, 0.8);
        let r = t.split;
        if let Some(p) = t.editor.read(cx).doc.path.clone() {
            self.session.remember_split(p, r);
        }
        self.save_session(cx);
        cx.notify();
    }

    fn end_split_drag(&mut self, cx: &mut Context<Self>) {
        if !self.split_drag {
            return;
        }
        self.split_drag = false;
        let r = self.tabs.get(self.active).map_or(0.5, |t| t.split);
        self.set_split(r, cx);
    }

    /// Caret and scroll position of a tab's file (None for untitled tabs).
    fn place_of(&self, ix: usize, cx: &App) -> Option<FilePlace> {
        let t = self.tabs.get(ix)?;
        let e = t.editor.read(cx);
        let path = e.doc.path.clone()?;
        // a viewer not parsed yet keeps the spot it is about to restore
        let view_line = t.preview.as_ref().and_then(|p| p.read(cx).saved_line()).or_else(|| self.session.place_for(&path).and_then(|q| q.view_line));
        let view_sel = t.preview.as_ref().and_then(|p| p.read(cx).saved_sel());
        let anchor = (e.sel.anchor != e.sel.head).then_some(e.sel.anchor);
        Some(FilePlace { path, cursor: e.sel.head, top_line: e.top_line, view_line, anchor, view_sel })
    }

    /// Put a tab back at a saved caret and scroll position (editor and viewer).
    fn restore_place(&mut self, ix: usize, place: &FilePlace, cx: &mut Context<Self>) {
        let (cursor, top, view_line) = (place.cursor, place.top_line, place.view_line);
        let Some(t) = self.tabs.get(ix) else { return };
        if let (Some(p), Some(s)) = (&t.preview, place.view_sel) {
            p.update(cx, |p, _| {
                if p.doc.blocks.is_empty() {
                    p.restore_sel = Some(s);
                } else {
                    p.apply_sel(s);
                }
            });
        }
        t.editor.update(cx, |e, cx| {
            let len = e.doc.len();
            let snap = |mut o: usize| {
                o = o.min(len);
                while o > 0 && !e.doc.is_char_boundary(o) {
                    o -= 1;
                }
                o
            };
            let head = snap(cursor);
            let anchor = place.anchor.map_or(head, snap);
            e.sel = Selection::new(anchor, head);
            e.top_line = top.min(e.doc.line_count().saturating_sub(1));
            cx.notify();
        });
        if let (Some(p), Some(line)) = (&t.preview, view_line) {
            p.update(cx, |p, cx| {
                if p.doc.blocks.is_empty() {
                    p.restore_line = Some(line);
                } else {
                    p.scroll_to_line_f(line, false, cx);
                }
            });
        }
    }

    /// Zoom of the active tab (1.0 = 100%).
    fn zoom(&self) -> f32 {
        self.tabs.get(self.active).map_or(1.0, |t| t.zoom)
    }

    /// Zoom the active tab only, and remember it for that file.
    fn set_zoom(&mut self, z: f32, cx: &mut Context<Self>) {
        let z = ((z * 10.0).round() / 10.0).clamp(0.5, 3.0);
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        t.zoom = z;
        let path = t.editor.read(cx).doc.path.clone();
        if let Some(p) = path {
            self.session.remember_zoom(p, z);
        }
        self.apply_editor_config(cx);
        self.save_session(cx);
        self.show_toast(format!("Zoom {}%", (z * 100.0).round()), cx);
    }

    pub fn show_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.toast = Some((msg.into(), Instant::now()));
        cx.notify();
    }

    // ------------------------------------------------------------ find / overlays

    fn push_query(&mut self, cx: &mut Context<Self>) {
        let pattern = self.find_input.read(cx).text().to_string();
        let q = (!pattern.is_empty()).then(|| Query {
            pattern,
            regex: self.find_regex,
            case_sensitive: self.find_case,
            whole_word: self.find_word,
        });
        if let Some(e) = self.active_editor().cloned() {
            e.update(cx, |e, cx| e.set_query(q, cx));
        }
        cx.notify();
    }

    fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        self.replace_open = replace;
        // seed with the selection
        if let Some(e) = self.active_editor() {
            let e = e.read(cx);
            let r = e.sel.range();
            if !r.is_empty() && r.len() < 200 {
                let s = e.doc.slice_to_string(r);
                if !s.contains('\n') {
                    self.find_input.update(cx, |i, cx| i.set_text(&s, cx));
                }
            }
        }
        let f = self.find_input.read(cx).focus_handle.clone();
        window.focus(&f);
        self.push_query(cx);
    }

    fn on_find_input(&mut self, _: &Entity<LineInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Changed => self.push_query(cx),
            InputEvent::Submit { shift } => {
                let fwd = !*shift;
                if let Some(e) = self.active_editor().cloned() {
                    e.update(cx, |e, cx| e.find_step(fwd, cx));
                }
            }
            InputEvent::Down => {
                if let Some(e) = self.active_editor().cloned() {
                    e.update(cx, |e, cx| e.find_step(true, cx));
                }
            }
            InputEvent::Up => {
                if let Some(e) = self.active_editor().cloned() {
                    e.update(cx, |e, cx| e.find_step(false, cx));
                }
            }
            InputEvent::Cancel => self.close_overlays(window, cx),
        }
    }

    fn on_replace_input(&mut self, _: &Entity<LineInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::Submit { shift } => {
                let r = self.replace_input.read(cx).text().to_string();
                if let Some(e) = self.active_editor().cloned() {
                    if *shift {
                        e.update(cx, |e, cx| e.replace_all(r, cx));
                    } else {
                        e.update(cx, |e, cx| e.replace_current(&r, cx));
                    }
                }
            }
            InputEvent::Cancel => self.close_overlays(window, cx),
            _ => {}
        }
    }

    fn open_overlay(&mut self, o: Overlay, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = o;
        self.palette_sel = 0;
        let placeholder = match o {
            Overlay::Palette => "Type a command".to_string(),
            Overlay::Goto => {
                let n = self.active_editor().map(|e| e.read(cx).doc.line_count()).unwrap_or(1);
                format!("Go to line (1 – {n}), or line:column")
            }
            Overlay::Rename => "New file name".to_string(),
            Overlay::Url => "Paste a link: a web page, a .md file, a GitHub file or an X post".to_string(),
            Overlay::None => String::new(),
        };
        // rename starts from the current name with the part before the extension selected
        let (text, sel) = match o {
            Overlay::Rename => {
                let name = self.active_path(cx).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
                let stem = name.rfind('.').filter(|&i| i > 0).unwrap_or(name.len());
                (name, 0..stem)
            }
            Overlay::Url => {
                // a link on the clipboard is offered right away
                let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                let clip = clip.trim();
                if clip.starts_with("http://") || clip.starts_with("https://") || clip.starts_with("x.com/") {
                    (clip.to_string(), 0..clip.len())
                } else {
                    (String::new(), 0..0)
                }
            }
            _ => (String::new(), 0..0),
        };
        self.overlay_input.update(cx, |i, cx| {
            i.placeholder = placeholder.into();
            i.set_text_selecting(&text, sel, cx);
        });
        let f = self.overlay_input.read(cx).focus_handle.clone();
        window.focus(&f);
        cx.notify();
    }

    fn palette_matches(&self, cx: &App) -> Vec<(&'static str, &'static str, &'static str, Box<dyn Action>)> {
        let q = self.overlay_input.read(cx).text().to_string();
        palette_commands().into_iter().filter(|(_, l, _, _)| fuzzy(l, &q)).collect()
    }

    fn on_overlay_input(&mut self, _: &Entity<LineInput>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match (self.overlay, ev) {
            (_, InputEvent::Cancel) => self.close_overlays(window, cx),
            (Overlay::Palette, InputEvent::Changed) => {
                self.palette_sel = 0;
                cx.notify();
            }
            (Overlay::Palette, InputEvent::Up) => {
                self.palette_sel = self.palette_sel.saturating_sub(1);
                cx.notify();
            }
            (Overlay::Palette, InputEvent::Down) => {
                let n = self.palette_matches(cx).len();
                self.palette_sel = (self.palette_sel + 1).min(n.saturating_sub(1));
                cx.notify();
            }
            (Overlay::Palette, InputEvent::Submit { .. }) => {
                let m = self.palette_matches(cx);
                if let Some((_, _, _, a)) = m.into_iter().nth(self.palette_sel) {
                    self.run_palette(a, window, cx);
                }
            }
            (Overlay::Rename, InputEvent::Submit { .. }) => {
                let name = self.overlay_input.read(cx).text().trim().to_string();
                self.close_overlays(window, cx);
                self.rename_active(&name, window, cx);
            }
            (Overlay::Url, InputEvent::Submit { .. }) => {
                let url = self.overlay_input.read(cx).text().trim().to_string();
                self.close_overlays(window, cx);
                if !url.is_empty() {
                    self.open_url(url, window, cx);
                }
            }
            (Overlay::Goto, InputEvent::Submit { .. }) => {
                let t = self.overlay_input.read(cx).text().trim().to_string();
                let mut it = t.split([':', ',']);
                let line = it.next().and_then(|s| s.trim().parse::<usize>().ok());
                let col = it.next().and_then(|s| s.trim().parse::<usize>().ok());
                self.close_overlays(window, cx);
                if let (Some(line), Some(e)) = (line, self.active_editor().cloned()) {
                    e.update(cx, |e, cx| {
                        e.goto_line(line, cx);
                        if let Some(c) = col {
                            let l = line.saturating_sub(1).min(e.doc.line_count().saturating_sub(1));
                            let off = e.doc.point_to_offset(l, c.saturating_sub(1));
                            e.select_range(off, off, true, cx);
                        }
                    });
                }
            }
            _ => {}
        }
    }

    fn run_palette(&mut self, a: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlays(window, cx);
        window.dispatch_action(a, cx);
    }

    fn close_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup_open && self.overlay == Overlay::None {
            self.close_quick_setup(cx);
            self.focus_editor(window, cx);
            return;
        }
        if self.overlay != Overlay::None {
            self.overlay = Overlay::None;
        } else if self.find_open {
            self.find_open = false;
            self.replace_open = false;
            if let Some(e) = self.active_editor().cloned() {
                e.update(cx, |e, cx| e.set_query(None, cx));
            }
        } else if self.zen {
            self.zen = false;
            self.apply_editor_config(cx);
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    // ------------------------------------------------------------ actions

    fn is_markdown_tab(&self, cx: &App) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.preview.is_some() && t.editor.read(cx).doc.rope().is_some())
    }

    fn set_view(&mut self, v: PreviewMode, window: &mut Window, cx: &mut Context<Self>) {
        self.view = v;
        self.view_chosen = true;
        // remembered per file; new files open in the last view picked
        if let Some(p) = self.active_path(cx) {
            self.session.remember_view(p, v);
        }
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.view = Some(v);
        }
        self.save_session(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn active_path(&self, cx: &App) -> Option<PathBuf> {
        self.tabs.get(self.active).and_then(|t| t.editor.read(cx).doc.path.clone())
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Settings::ensure_file() {
            Ok(p) => self.open_path(p, window, cx),
            Err(e) => self.show_toast(format!("Can't create settings file: {e}"), cx),
        }
    }

    fn register_open_with(&mut self, cx: &mut Context<Self>) {
        let msg = match std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| peekmd_win::register::register(&exe)) {
            Ok(()) => "Registered: PeekMD now appears in \"Open with\" for text and Markdown files".to_string(),
            Err(e) => format!("Registration failed: {e}"),
        };
        self.show_toast(msg, cx);
    }

    fn on_action_toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = if self.theme.mode == ThemeMode::Dark { ThemeSetting::Light } else { ThemeSetting::Dark };
        self.apply_theme(window, cx);
        self.settings.save();
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

// ================================================================ rendering

impl Workspace {
    fn icon_button(&self, id: impl Into<gpui::ElementId>, name: &'static str, active: bool) -> gpui::Stateful<gpui::Div> {
        let t = &self.theme;
        div()
            .id(id.into())
            .flex_none()
            .size(px(30.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .when(active, |d| d.bg(t.sel_item_bg).border_1().border_color(t.sel_item_border))
            .hover(|s| s.bg(t.chrome_hover))
            .child(icon(name, if active { t.text } else { t.icon }, 16.))
    }

    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let mut tabs = div().id("tab-strip").flex().flex_row().items_center().gap(px(6.)).min_w(px(0.)).overflow_x_scroll().track_scroll(&self.tab_scroll);
        if self.tab_shown.get() != Some(self.active) {
            // before the first layout there's nothing to scroll: try again next frame
            if self.tab_scroll.bounds_for_item(self.active).is_some() {
                self.tab_shown.set(Some(self.active));
                self.tab_scroll.scroll_to_item(self.active);
            } else {
                window.refresh();
            }
        }
        let ui_font = gpui::font(SharedString::from(self.settings.ui_font_family.clone()));
        // Room each tab gets: the bar less its buttons, shared out. Labels are cut to fit from
        // the middle, so a narrow window still shows how each file name starts and ends.
        let n = self.tabs.len().max(1);
        let room = match self.tab_room.get() {
            r if r > 0. => r,
            // first frame: a guess from the window width; the next frame measures
            _ => f32::from(window.viewport_size().width) - if self.is_markdown_tab(cx) { 520. } else { 410. },
        };
        // the active tab is served first, the others share the rest; below ~64px a name can't
        // be read, so the strip scrolls instead
        let active_w = (room / n as f32 - 6.).clamp(150., 220.).min(room.max(96.));
        let slot = if n > 1 { ((room - active_w - 6.) / (n - 1) as f32 - 6.).clamp(64., 220.) } else { active_w };
        let compact = slot < 120.;
        let titles: Vec<(String, Option<PathBuf>)> = self.tabs.iter().map(|t| {
            let d = &t.editor.read(cx).doc;
            (doc_title(d), d.path.clone())
        }).collect();
        for (ix, tab) in self.tabs.iter().enumerate() {
            let e = tab.editor.read(cx);
            let active = ix == self.active;
            let dirty = e.doc.is_dirty();
            let (title, path) = titles[ix].clone();
            // two open files with one name: add the folder
            let folder = path.as_ref().and_then(|p| p.parent()).and_then(|p| p.file_name()).map(|f| f.to_string_lossy().into_owned());
            let twin = path.is_some() && titles.iter().enumerate().any(|(j, (t, _))| j != ix && *t == title);
            let full = match (&folder, twin) {
                (Some(f), true) => format!("{title} · {f}"),
                _ => title.clone(),
            };
            let show_icon = active || !compact;
            let show_close = active || !compact || dirty || self.hover_tab == Some(ix);
            let width = if active { active_w } else { slot };
            let extras = if show_close { 16. } else { 20. } + if show_icon { 23. } else { 0. } + if show_close { 28. } else { 0. };
            let (name, text_w) = fit_tab_label(window, &ui_font, &full, width - extras);
            // a short name takes only the room it needs
            let width = (text_w + extras + 1.).min(width);
            let where_ = path.as_ref().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_else(|| "Not saved yet".into());
            let ico = if e.lang == Lang::Markdown { "file-md" } else { "file-text" };
            tabs = tabs.child(
                div()
                    .id(("tab", ix))
                    .group("tab")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .pl(px(10.))
                    .pr(px(if show_close { 6. } else { 10. }))
                    .max_w(px(220.))
                    // many tabs share the strip: each shrinks to its share instead of
                    // pushing the last tabs out of view
                    .flex_none()
                    .w(px(width))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        let next = if *hovered { Some(ix) } else if this.hover_tab == Some(ix) { None } else { this.hover_tab };
                        if next != this.hover_tab {
                            this.hover_tab = next;
                            cx.notify();
                        }
                    }))
                    // the full name and its folder (not over an open tab menu)
                    .when(self.tab_menu.is_none(), |d| d.tooltip({
                        let theme = t.clone();
                        let (label, key): (SharedString, SharedString) = (full.clone().into(), where_.into());
                        move |_, cx| {
                            let (theme, label, key) = (theme.clone(), label.clone(), key.clone());
                            cx.new(|_| Tip { label, key, theme }).into()
                        }
                    }))
                    .rounded(px(8.))
                    .text_size(px(14.))
                    .when(active, |d| d.bg(t.tab_bg).border_1().border_color(t.tab_border).text_color(t.text))
                    .when(!active, |d| d.text_color(t.text_muted).hover(|s| s.bg(t.chrome_hover)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.activate(ix, window, cx)))
                    // drag a tab along the strip to move it; the tab it's dropped on marks the
                    // side it will land on
                    .on_drag(DraggedTab { ix, name: full.clone().into(), md: e.lang == Lang::Markdown, theme: t.clone() }, |d, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<DraggedTab>({
                        let accent = t.accent;
                        move |s, d, _, _| {
                            let s = s.border_color(accent);
                            if d.ix > ix {
                                s.border_l_2()
                            } else if d.ix < ix {
                                s.border_r_2()
                            } else {
                                s
                            }
                        }
                    })
                    .on_drop(cx.listener(move |this, d: &DraggedTab, _, cx| this.move_tab(d.ix, ix, cx)))
                    .on_mouse_down(gpui::MouseButton::Middle, cx.listener(move |this, _, window, cx| this.close_tab(ix, window, cx)))
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        this.tab_menu = Some((ix, ev.position));
                        cx.notify();
                    }))
                    .when(show_icon, |d| d.child(div().flex_none().child(icon(ico, t.folder, 15.))))
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(SharedString::from(name)))
                    .when(show_close, |d| d.child(
                        div()
                            .id(("tab-close", ix))
                            .size(px(20.))
                            .flex_none()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(t.chrome_hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(ix, window, cx)
                            }))
                            .child(if dirty {
                                // unsaved: a pen, not a dot
                                icon("pen", t.accent, 12.).into_any_element()
                            } else {
                                icon("x", t.text_faint, 12.).into_any_element()
                            }),
                    )),
            );
        }
        let maxed = window.is_maximized();
        let ctrl = |id: &'static str, name: &'static str, area: WindowControlArea, close: bool| {
            div()
                .id(id)
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .window_control_area(area)
                .hover(move |s| if close { s.bg(t.close_hover) } else { s.bg(t.chrome_hover) })
                .child(icon(name, t.icon, 14.))
        };
        let t = &self.theme;
        // The whole bar drags the window, like other Windows apps: the gaps between tabs,
        // the strip above them and the space around the buttons. Tabs and buttons sit on
        // top and keep their clicks (only the topmost hitbox counts, gpui patch 12).
        div()
            .id("titlebar")
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .flex_row()
            .items_center()
            .h(px(44.))
            .flex_none()
            // macOS draws its window buttons at the left edge of this bar
            .pl(px(if cfg!(target_os = "macos") { 80. } else { 8. }))
            .gap(px(6.))
            .child(self.icon_button("palette-open", "command", self.overlay == Overlay::Palette).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                if this.overlay == Overlay::Palette {
                    this.close_overlays(window, cx);
                } else {
                    this.open_overlay(Overlay::Palette, window, cx);
                }
            })))
            .child(
                self.icon_button("sidebar-toggle", "panel-left", false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_sidebar(cx))),
            )
            .child(tabs.relative().child(room_probe(self.tab_room.clone(), 0)))
            .child(self.icon_button("new-tab", "plus", false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_tab(window, cx))))
            // keeps a strip to grab even when many tabs are open (the tabs shrink first)
            .child(
                div().flex_1().min_w(px(48.)).h_full().relative().child(room_probe(self.tab_room.clone(), 1)).when(cfg!(target_os = "macos"), |d| {
                    d.on_mouse_down(gpui::MouseButton::Left, |e: &gpui::MouseDownEvent, window: &mut Window, _: &mut App| {
                        if e.click_count == 2 {
                            window.titlebar_double_click();
                        } else {
                            window.start_window_move();
                        }
                    })
                }),
            )
            .when(self.is_markdown_tab(cx), |d| d.child(self.view_segment(cx)))
            .child(self.icon_button("tb-search", "search", self.find_open).on_click(|_: &ClickEvent, window: &mut Window, cx: &mut App| window.dispatch_action(Box::new(Find), cx)))
            .child(
                self.icon_button("tools-toggle", if self.tools { "chevron-up" } else { "chevron-down" }, self.tools)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.tools = !this.tools;
                        this.save_session(cx);
                        cx.notify();
                    })),
            )
            .when(!cfg!(target_os = "macos"), |d| d.child(
                div()
                    .flex()
                    .flex_row()
                    .h_full()
                    .ml(px(6.))
                    .text_color(t.icon)
                    .child(ctrl("min", "minimize", WindowControlArea::Min, false))
                    .child(ctrl("max", if maxed { "restore" } else { "maximize" }, WindowControlArea::Max, false))
                    .child(ctrl("close", "x", WindowControlArea::Close, true)),
            ))
            .when(cfg!(target_os = "macos"), |d| d.pr(px(8.)))
    }

    fn render_address(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let path = self.active_editor().and_then(|e| e.read(cx).doc.path.clone());
        let mut crumbs = div().flex().flex_row().items_center().gap(px(4.)).min_w(px(0.)).overflow_hidden().text_size(px(14.));
        match &path {
            Some(p) => {
                let comps: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().trim_end_matches('\\').to_string()).filter(|s| !s.is_empty()).collect();
                let skip = comps.len().saturating_sub(5);
                if skip > 0 {
                    crumbs = crumbs.child(div().text_color(t.text_faint).child("…")).child(icon("chevron-right", t.text_faint, 12.));
                }
                let n = comps.len();
                for (i, c) in comps.into_iter().enumerate().skip(skip) {
                    let last = i + 1 == n;
                    if i == 0 && skip == 0 {
                        crumbs = crumbs.child(icon("home", t.icon, 14.));
                    }
                    crumbs = crumbs.child(div().flex_none().text_color(if last { t.text } else { t.text_muted }).child(SharedString::from(c)));
                    if !last {
                        crumbs = crumbs.child(icon("chevron-right", t.text_faint, 12.));
                    }
                }
            }
            None => crumbs = crumbs.child(icon("file", t.icon, 14.)).child(div().text_color(t.text_muted).child("Untitled — not saved yet")),
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(40.))
            .flex_none()
            .px(px(8.))
            .gap(px(6.))
            .child(self.icon_button("reveal", "folder-open", false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.dispatch_action(Box::new(RevealInExplorer), cx);
                let _ = this;
            })))
            .child(self.icon_button("reload", "refresh", false).on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(ReloadFromDisk), cx))))
            .child(
                div()
                    .id("crumbs")
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .bg(t.pill_bg)
                    .border_1()
                    .border_color(t.card_border)
                    .flex()
                    .items_center()
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(CopyPath), cx)))
                    .child(crumbs),
            )
            .child(
                div()
                    .id("search-pill")
                    .w(px(240.))
                    .flex_none()
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .bg(t.pill_bg)
                    .border_1()
                    .border_color(t.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(14.))
                    .text_color(t.text_faint)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_find(false, window, cx)))
                    .child(icon("search", t.icon, 14.))
                    .child(div().flex_1().child("Search in file"))
                    .child(div().text_size(px(12.)).child(crate::keys::hint("Ctrl+F"))),
            )
            .child(self.icon_button("palette", "command", self.overlay == Overlay::Palette).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_overlay(Overlay::Palette, window, cx))))
    }

    /// Close every tab after `ix` (right to left, so indices stay valid; unsaved ones ask).
    /// Move a tab to another place in the strip; the active tab stays active.
    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let active = self.tabs[self.active].editor.clone();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.tab_ix_for_editor(&active).unwrap_or(to);
        self.tab_menu = None;
        self.save_session(cx);
        cx.notify();
    }

    fn close_tabs_right(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        for j in (ix + 1..self.tabs.len()).rev() {
            self.close_tab(j, window, cx);
        }
    }

    fn close_other_tabs(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs_right(ix, window, cx);
        for j in (0..ix.min(self.tabs.len())).rev() {
            self.close_tab(j, window, cx);
        }
    }

    /// Run a Markdown format command (see `editor::FORMATS`) in the active editor.
    fn format_active(&mut self, name: &str, cx: &mut Context<Self>) {
        self.fmt_menu = None;
        if let Some(e) = self.active_editor().cloned() {
            e.update(cx, |e, cx| e.format_named(name, cx));
        }
        cx.notify();
    }

    fn render_fmt_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (kind, pos) = self.fmt_menu?;
        let names: &[&str] = if kind == 0 {
            &["FmtParagraph", "FmtH1", "FmtH2", "FmtH3", "FmtH4", "FmtH5", "FmtH6"]
        } else {
            &["FmtCodeBlock", "FmtTable", "FmtImage", "FmtRule", "FmtMath", "", "FmtNote", "FmtTip", "FmtWarning", "FmtDetails"]
        };
        let w = cx.weak_entity();
        let mut entries = Vec::new();
        for &n in names {
            if n.is_empty() {
                entries.push(crate::menu::Entry::Separator);
                continue;
            }
            let Some(&(_, label, ico, key)) = crate::editor::FORMATS.iter().find(|f| f.0 == n) else { continue };
            let w = w.clone();
            let hint = shortcut_label(key);
            entries.push(crate::menu::item(ico, label, hint, true, move |_, cx: &mut App| {
                w.update(cx, |this, cx| this.format_active(n, cx)).ok();
            }));
        }
        let dismiss: crate::menu::Handler = std::rc::Rc::new(move |_, cx| {
            w.update(cx, |this, cx| {
                this.fmt_menu = None;
                cx.notify();
            })
            .ok();
        });
        Some(crate::menu::render("fmt-menu", &self.theme, pos, 260., entries, dismiss))
    }

    fn render_tab_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (ix, pos) = self.tab_menu?;
        if ix >= self.tabs.len() {
            return None;
        }
        let n = self.tabs.len();
        let path = self.tabs[ix].editor.read(cx).doc.path.clone();
        let saved = path.is_some();
        let reveal = if cfg!(target_os = "macos") { "Show in Finder" } else { "Open file location" };
        let w = cx.weak_entity();
        let act = |f: fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)| {
            let w = w.clone();
            move |window: &mut Window, cx: &mut App| {
                w.update(cx, |this, cx| f(this, ix, window, cx)).ok();
            }
        };
        let entries = vec![
            crate::menu::item("plus", "New tab", "Ctrl+N", true, act(|this, _, window, cx| this.new_tab(window, cx))),
            crate::menu::item("x", "Close tab", "Ctrl+W", true, act(|this, ix, window, cx| this.close_tab(ix, window, cx))),
            crate::menu::item("pen", "Rename…", "F2", true, act(|this, ix, window, cx| {
                this.activate(ix, window, cx);
                window.dispatch_action(Box::new(RenameFile), cx);
            })),
            crate::menu::Entry::Separator,
            crate::menu::item("folder-open", reveal, "", saved, {
                let (w, p) = (w.clone(), path.clone());
                move |_: &mut Window, cx: &mut App| {
                    if let Some(p) = &p {
                        cx.reveal_path(p);
                    }
                    w.update(cx, |this, cx| {
                        this.tab_menu = None;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            crate::menu::item("copy", "Copy path", "", saved, {
                let (w, p) = (w.clone(), path.clone());
                move |_: &mut Window, cx: &mut App| {
                    if let Some(p) = &p {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(p.display().to_string()));
                    }
                    w.update(cx, |this, cx| {
                        this.tab_menu = None;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            crate::menu::Entry::Separator,
            crate::menu::item("tabs-x", "Close other tabs", "", n > 1, act(|this, ix, window, cx| this.close_other_tabs(ix, window, cx))),
            crate::menu::item("tabs-right", "Close tabs to the right", "", ix + 1 < n, act(|this, ix, window, cx| this.close_tabs_right(ix, window, cx))),
        ];
        let dismiss: crate::menu::Handler = std::rc::Rc::new(move |_, cx| {
            w.update(cx, |this, cx| {
                this.tab_menu = None;
                cx.notify();
            })
            .ok();
        });
        Some(crate::menu::render("tab-menu", &self.theme, pos, 270., entries, dismiss))
    }

    /// The small × at the end of a sidebar row, shown while the row is hovered.
    fn row_close(&self, id: impl Into<gpui::ElementId>, tip_dirty: bool) -> gpui::Stateful<gpui::Div> {
        let t = &self.theme;
        div()
            .id(id.into())
            .size(px(20.))
            .flex_none()
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .opacity(0.)
            .group_hover("srow", |s| s.opacity(1.))
            .hover(|s| s.bg(t.chrome_hover))
            .child(icon(if tip_dirty { "pen" } else { "x" }, if tip_dirty { t.accent } else { t.text_faint }, 12.))
    }

    fn sidebar_row(&self, id: impl Into<gpui::ElementId>, ico: &'static str, ico_color: Rgba, label: String, selected: bool, indent: f32) -> gpui::Stateful<gpui::Div> {
        let t = &self.theme;
        div()
            .id(id.into())
            .group("srow")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .h(px(30.))
            .pl(px(10. + indent))
            .pr(px(8.))
            .rounded(px(8.))
            .text_size(px(14.))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(selected, |d| d.bg(t.sel_item_bg).border_color(t.sel_item_border).text_color(t.text))
            .when(!selected, |d| d.text_color(t.text_muted).hover(|s| s.bg(t.chrome_hover)))
            .child(div().flex_none().child(icon(ico, ico_color, 15.)))
            .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(SharedString::from(label)))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let header = |s: &'static str| div().px(px(10.)).pt(px(14.)).pb(px(6.)).text_size(px(12.)).text_color(t.text_faint).child(s);
        let mut col = div().flex().flex_col().gap(px(2.));

        // outline (Markdown TOC)
        if let Some(tab) = self.tabs.get(self.active) {
            if let Some(p) = &tab.preview {
                let doc = p.read(cx).doc.clone();
                if !doc.toc.is_empty() {
                    let top = tab.editor.read(cx).top_line;
                    // toc is sorted by line: binary search, and show a 400-row window around the
                    // current heading so huge documents stay cheap to render
                    let cur = doc.toc.partition_point(|e| e.line <= top + 1).checked_sub(1);
                    let min_level = doc.min_toc_level();
                    let start = cur.unwrap_or(0).saturating_sub(100);
                    col = col.child(header("OUTLINE"));
                    for (i, entry) in doc.toc.iter().enumerate().skip(start).take(400) {
                        let (block, line) = (entry.block, entry.line);
                        col = col.child(
                            self.sidebar_row(("toc", i), if entry.level <= min_level { "hash" } else { "corner-down-right" }, t.folder, entry.title.clone(), cur == Some(i), (entry.level.saturating_sub(min_level)) as f32 * 12.)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(tab) = this.tabs.get(this.active) {
                                        if let Some(p) = &tab.preview {
                                            p.update(cx, |p, cx| p.scroll_to_block(block, cx));
                                        }
                                        tab.editor.update(cx, |e, cx| e.scroll_to_line(line, cx));
                                    }
                                })),
                        );
                    }
                }
            }
        }
        col = col.child(header("OPEN"));
        for (ix, tab) in self.tabs.iter().enumerate() {
            let e = tab.editor.read(cx);
            let ico = if e.doc.is_dirty() { "pen" } else if e.lang == Lang::Markdown { "file-md" } else { "file-text" };
            let label = doc_title(&e.doc);
            col = col.child(
                self.sidebar_row(("open", ix), ico, t.folder, label, ix == self.active, 0.)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.activate(ix, window, cx)))
                    .child(self.row_close(("open-close", ix), false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.close_tab(ix, window, cx)
                    }))),
            );
        }
        if !self.session.recent.is_empty() {
            col = col.child(header("RECENT"));
            for (i, p) in self.session.recent.iter().take(8).enumerate() {
                let path = p.clone();
                let path2 = p.clone();
                col = col.child(
                    self.sidebar_row(("recent", i), "clock", t.icon, file_title(&Some(p.clone())), false, 0.)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_path(path.clone(), window, cx)))
                        .child(self.row_close(("recent-close", i), false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.close_recent(path2.clone(), window, cx)
                        }))),
                );
            }
        }
        div()
            .w(px(232.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .px(px(8.))
            .pb(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .relative()
                    .child(div().id("sidebar-scroll").size_full().overflow_y_scroll().track_scroll(&self.sidebar_scroll).child(col))
                    .child(crate::scrollbar::overlay(self.sidebar_sbar.clone(), crate::scrollbar::Source::Handle(self.sidebar_scroll.clone()), cx.entity_id(), t.scrollbar)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(t.divider)
                    .child(self.sidebar_row("theme", if t.mode == ThemeMode::Dark { "moon" } else { "sun" }, t.icon, if t.mode == ThemeMode::Dark { "Dark theme".into() } else { "Light theme".into() }, false, 0.).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.on_action_toggle_theme(window, cx))))
                    .child(self.sidebar_row("settings", "settings", t.icon, "Settings".into(), false, 0.).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_settings(window, cx)))),
            )
    }

    /// Editor / split / preview switch for Markdown tabs (lives in the title bar).
    fn view_segment(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let seg = |id: &'static str, name: &'static str, mode: PreviewMode| {
            let on = self.view == mode;
            div()
                .id(id)
                .h(px(26.))
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .when(on, |d| d.bg(t.tab_bg))
                .hover(|s| s.bg(t.chrome_hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.set_view(mode, window, cx)))
                .child(icon(name, if on { t.text } else { t.icon }, 15.))
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .mr(px(4.))
            .rounded(px(8.))
            .bg(t.pill_bg)
            .border_1()
            .border_color(t.card_border)
            .child(seg("seg-preview", "eye", PreviewMode::Preview))
            .child(seg("seg-editor", "code", PreviewMode::Editor))
            .child(seg("seg-split", "columns", PreviewMode::Split))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let (read_only, mapped, follow) = self
            .active_editor()
            .map(|e| {
                let e = e.read(cx);
                (e.is_read_only(), e.doc.is_mapped() || e.lang == Lang::Log, e.follow)
            })
            .unwrap_or((false, false, false));
        let sep = || div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(t.divider);
        let md_edit = !read_only && self.view != PreviewMode::Preview && self.is_markdown_tab(cx);
        let act = |id: &'static str, name: &'static str, on: bool, a: fn() -> Box<dyn Action>| {
            self.icon_button(id, name, on).on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| window.dispatch_action(a(), cx))
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(42.))
            .flex_none()
            .px(px(8.))
            .gap(px(2.))
            .border_b_1()
            .border_color(t.divider)
            .child(act("tb-new", "file-plus", false, || Box::new(NewTab)))
            .child(act("tb-open", "folder-open", false, || Box::new(OpenFile)))
            .child(act("tb-save", "save", false, || Box::new(Save)))
            .child(sep())
            .child(act("tb-undo", "undo", false, || Box::new(crate::editor::Undo)))
            .child(act("tb-redo", "redo", false, || Box::new(crate::editor::Redo)))
            .child(sep())
            .when(md_edit, |d| {
                let fbtn = |name: &'static str| {
                    let (_, label, ico, key) = *crate::editor::FORMATS.iter().find(|f| f.0 == name).expect("format");
                    self.icon_button(SharedString::from(format!("tb-{name}")), ico, false)
                        .tooltip(tip(&self.theme, label, key))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.format_active(name, cx)))
                };
                let drop = |id: &'static str, ico: &'static str, kind: u8, label: &'static str| {
                    let open = self.fmt_menu.is_some_and(|m| m.0 == kind);
                    self.icon_button(id, ico, open)
                        .tooltip(tip(&self.theme, label, ""))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.fmt_menu = Some((kind, gpui::point(ev.position.x - px(14.), ev.position.y + px(22.))));
                                cx.notify();
                            }),
                        )
                };
                d.child(fbtn("FmtBold"))
                    .child(fbtn("FmtItalic"))
                    .child(fbtn("FmtStrike"))
                    .child(fbtn("FmtCode"))
                    .child(fbtn("FmtLink"))
                    .child(sep())
                    .child(drop("tb-heading", "heading", 0, "Heading"))
                    .child(fbtn("FmtBullet"))
                    .child(fbtn("FmtNumbered"))
                    .child(fbtn("FmtTask"))
                    .child(fbtn("FmtQuote"))
                    .child(sep())
                    .child(fbtn("FmtCodeBlock"))
                    .child(fbtn("FmtTable"))
                    .child(fbtn("FmtImage"))
                    .child(drop("tb-insert", "insert", 1, "Insert"))
                    .child(fbtn("FmtClear"))
                    .child(sep())
            })
            .child(act("tb-find", "search", self.find_open && !self.replace_open, || Box::new(Find)))
            .child(act("tb-replace", "replace", self.replace_open, || Box::new(FindReplace)))
            .child(act("tb-goto", "jump", self.overlay == Overlay::Goto, || Box::new(GotoLine)))
            .child(sep())
            .child(act("tb-wrap", "wrap", self.active_wrap(), || Box::new(ToggleWrap)))
            .child(act("tb-lines", "hash", self.settings.line_numbers, || Box::new(ToggleLineNumbers)))
            .when(mapped, |d| d.child(sep()).child(act("tb-tail", "tail", follow, || Box::new(ToggleTailFollow))))
            .child(div().flex_1())
            .when(read_only, |d| {
                d.child(div().flex().flex_row().items_center().gap(px(6.)).mr(px(8.)).text_size(px(13.)).text_color(t.text_faint).child(icon("lock", t.text_faint, 13.)).child("Read-only view"))
            })
            .child(act("tb-zen", "zen", self.zen, || Box::new(ToggleZen)))
    }

    fn render_findbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let (count, err) = self
            .active_editor()
            .map(|e| {
                let f = &e.read(cx).find;
                let n = f.matches.len();
                let s = if f.running {
                    "searching…".to_string()
                } else if n == 0 {
                    if self.find_input.read(cx).text().is_empty() { String::new() } else { "no results".into() }
                } else {
                    format!("{} of {}{}", f.current.map(|c| c + 1).unwrap_or(0), n, if f.truncated { "+" } else { "" })
                };
                (s, f.error.clone())
            })
            .unwrap_or_default();
        let toggle = |id: &'static str, label: &'static str, on: bool, which: u8| {
            div()
                .id(id)
                .h(px(24.))
                .min_w(px(26.))
                .px(px(5.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .font_family(crate::settings::MONO_FONT)
                .text_color(if on { t.text } else { t.text_faint })
                .when(on, |d| d.bg(t.sel_item_bg).border_1().border_color(t.sel_item_border))
                .hover(|s| s.bg(t.chrome_hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    match which {
                        0 => this.find_case = !this.find_case,
                        1 => this.find_regex = !this.find_regex,
                        _ => this.find_word = !this.find_word,
                    }
                    this.push_query(cx);
                }))
                .child(label)
        };
        let field = |input: &Entity<LineInput>| {
            div().w(px(260.)).h(px(28.)).px(px(8.)).rounded(px(7.)).bg(t.pill_bg).border_1().border_color(t.card_border).flex().items_center().child(input.clone())
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .px(px(10.))
            .py(px(6.))
            .gap(px(6.))
            .border_b_1()
            .border_color(t.divider)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("search", t.icon, 14.))
                    .child(field(&self.find_input))
                    .child(toggle("f-case", "Aa", self.find_case, 0))
                    .child(toggle("f-word", "ab", self.find_word, 2))
                    .child(toggle("f-regex", ".*", self.find_regex, 1))
                    .child(div().min_w(px(90.)).text_size(px(13.)).text_color(if err.is_some() { t.syn.error } else { t.text_muted }).child(SharedString::from(err.unwrap_or(count))))
                    .child(self.icon_button("f-prev", "chevron-up", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(e) = this.active_editor().cloned() {
                            e.update(cx, |e, cx| e.find_step(false, cx));
                        }
                    })))
                    .child(self.icon_button("f-next", "chevron-down", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(e) = this.active_editor().cloned() {
                            e.update(cx, |e, cx| e.find_step(true, cx));
                        }
                    })))
                    .child(div().flex_1())
                    .child(self.icon_button("f-close", "x", false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.find_open = false;
                        this.replace_open = false;
                        if let Some(e) = this.active_editor().cloned() {
                            e.update(cx, |e, cx| e.set_query(None, cx));
                        }
                        this.focus_editor(window, cx);
                        cx.notify();
                    }))),
            )
            .when(self.replace_open, |d| {
                let btn = |id: &'static str, label: &'static str| {
                    div()
                        .id(id)
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .text_color(t.text)
                        .bg(t.tab_bg)
                        .border_1()
                        .border_color(t.tab_border)
                        .hover(|s| s.bg(t.chrome_hover))
                        .child(label)
                };
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(icon("replace", t.icon, 14.))
                        .child(field(&self.replace_input))
                        .child(btn("r-one", "Replace").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            let r = this.replace_input.read(cx).text().to_string();
                            if let Some(e) = this.active_editor().cloned() {
                                e.update(cx, |e, cx| e.replace_current(&r, cx));
                            }
                        })))
                        .child(btn("r-all", "Replace all").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            let r = this.replace_input.read(cx).text().to_string();
                            if let Some(e) = this.active_editor().cloned() {
                                e.update(cx, |e, cx| e.replace_all(r, cx));
                            }
                        }))),
                )
            })
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme;
        let Some(tab) = self.tabs.get(self.active) else { return div().into_any_element() };
        let is_md = self.is_markdown_tab(cx);
        let view = if is_md { self.view } else { PreviewMode::Editor };
        let ed = div().flex_1().min_w(px(0.)).h_full().child(tab.editor.clone());
        match (view, &tab.preview) {
            (PreviewMode::Split, Some(p)) => {
                let cell = self.split_bounds.clone();
                let dragging = self.split_drag;
                // pixel widths from last frame's measured width, so the line and its grab
                // handle line up exactly (a first frame falls back to a fraction)
                let w = self.split_bounds.get().size.width;
                let ed_w: gpui::DefiniteLength = if w > px(100.) { (w * tab.split).floor().into() } else { gpui::relative(tab.split) };
                let handle_left: gpui::DefiniteLength = if w > px(100.) { ((w * tab.split).floor() - px(4.)).into() } else { gpui::relative(tab.split) };
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(div().flex_none().w(ed_w).min_w(px(0.)).h_full().child(tab.editor.clone()))
                    .child(div().flex_none().w(px(1.)).h_full().bg(if dragging { t.accent } else { t.divider }))
                    .child(div().flex_1().min_w(px(0.)).h_full().child(p.clone()))
                    .child(
                        gpui::canvas(
                            move |b, window, _| {
                                if cell.get() != b {
                                    cell.set(b);
                                    window.refresh(); // redraw once with the new width
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(
                        // drawn last so it sits over both panes: 9 px to grab around the line;
                        // drag to resize, double-click for half and half
                        div()
                            .id("split-divider")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(handle_left)
                            .w(px(9.))
                            .cursor(gpui::CursorStyle::ResizeLeftRight)
                            .occlude()
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if ev.click_count >= 2 {
                                    this.set_split(0.5, cx);
                                    this.split_drag = false;
                                } else {
                                    this.split_drag = true;
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            (PreviewMode::Preview, Some(p)) => div().flex().flex_1().min_h(px(0.)).child(div().size_full().child(p.clone())).into_any_element(),
            _ => div().flex().flex_1().min_h(px(0.)).child(ed).into_any_element(),
        }
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        // (icon, text) segments, separated by space, not by dots
        let mut left: Vec<(&'static str, String)> = Vec::new();
        let mut right: Vec<(&'static str, String)> = Vec::new();
        if let Some(e) = self.active_editor() {
            let e = e.read(cx);
            let (l, c) = e.cursor_point();
            left.push(("cursor", format!("Ln {}, Col {}", l + 1, c + 1)));
            let sel = e.sel.range().len();
            if sel > 0 {
                left.push(("select", format!("{sel} selected")));
            }
            match e.doc.mapped() {
                Some(mf) if !mf.is_indexed() => left.push(("refresh", format!("indexing lines {:.0}%", mf.index_progress() * 100.0))),
                _ => left.push(("lines", format!("{} lines", e.doc.line_count()))),
            }
            if let Some(st) = &e.status {
                left.push(("info", st.to_string()));
            }
            if e.doc.is_mapped() {
                let mb = e.doc.len() as f64 / 1048576.0;
                right.push(("layers", if mb >= 1024.0 { format!("{:.2} GB mapped", mb / 1024.0) } else { format!("{mb:.0} MB mapped") }));
                if e.follow {
                    right.push(("tail", "following".into()));
                }
            }
            if self.zoom() != 1.0 {
                right.push(("zoom", format!("{}%", (self.zoom() * 100.0).round())));
            }
            right.push(("globe", e.doc.encoding.label().to_string()));
            right.push(("return", e.doc.line_ending.label().to_string()));
            right.push(("code", e.lang.name().to_string()));
        }
        if let Some(ms) = self.opened_ms {
            right.push(("bolt", format!("opened in {} ms", ms.round())));
        }
        let seg = |(ico, text): (&'static str, String)| {
            div().flex().flex_row().items_center().gap(px(5.)).flex_none().child(icon(ico, t.text_faint, 12.)).child(SharedString::from(text))
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(30.))
            .flex_none()
            .px(px(14.))
            .gap(px(18.))
            .text_size(px(13.))
            .text_color(t.text_muted)
            .whitespace_nowrap()
            .child(
                div()
                    .id("status-setup")
                    .flex_none()
                    .ml(px(-8.))
                    .size(px(26.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(self.setup_open, |d| d.bg(t.sel_item_bg))
                    .hover(|s| s.bg(t.chrome_hover))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if this.setup_open {
                            this.close_quick_setup(cx);
                        } else {
                            this.open_quick_setup(cx);
                        }
                    }))
                    .child(icon("wand", t.accent, 15.)),
            )
            .child(div().flex().flex_row().items_center().gap(px(18.)).flex_1().min_w(px(0.)).overflow_hidden().children(left.into_iter().map(seg)))
            .child(div().flex().flex_row().items_center().gap(px(18.)).flex_none().children(right.into_iter().map(seg)))
    }

    fn render_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.overlay == Overlay::None {
            return None;
        }
        let t = &self.theme;
        let mut card = div()
            .id("overlay")
            .occlude()
            .w(px(560.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(t.card_bg)
            .border_1()
            .border_color(t.tab_border)
            .shadow_lg()
            .p(px(8.))
            .gap(px(4.))
            .child(
                div()
                    .h(px(36.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .bg(t.pill_bg)
                    .border_1()
                    .border_color(t.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(
                        match self.overlay {
                            Overlay::Goto => "jump",
                            Overlay::Rename => "pen",
                            Overlay::Url => "globe",
                            _ => "command",
                        },
                        t.icon,
                        15.,
                    ))
                    .child(div().flex_1().child(self.overlay_input.clone()))
                    .child(
                        div()
                            .id("overlay-close")
                            .size(px(24.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(t.chrome_hover))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close_overlays(window, cx)))
                            .child(icon("x", t.icon, 13.)),
                    ),
            );
        if self.overlay == Overlay::Palette {
            let items = self.palette_matches(cx);
            let sel = self.palette_sel.min(items.len().saturating_sub(1));
            let start = sel.saturating_sub(11);
            for (i, (ico, label, keys, _)) in items.into_iter().enumerate().skip(start).take(12) {
                card = card.child(
                    div()
                        .id(("cmd", i))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(7.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .text_size(px(14.))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .when(i == sel, |d| d.bg(t.sel_item_bg).border_color(t.sel_item_border).text_color(t.text))
                        .when(i != sel, |d| d.text_color(t.text_muted).hover(|s| s.bg(t.chrome_hover)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if let Some((_, _, _, a)) = this.palette_matches(cx).into_iter().nth(i) {
                                this.run_palette(a, window, cx);
                            }
                        }))
                        .gap(px(10.))
                        .child(icon(ico, if i == sel { t.accent } else { t.icon }, 15.))
                        .child(div().flex_1().child(label))
                        .child(div().text_size(px(12.)).text_color(t.text_faint).child(crate::keys::hint(keys))),
                );
            }
        }
        // click anywhere outside the card closes it; the palette opens under its title-bar
        // button (top left), go-to-line stays centred
        let card = card.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let palette = self.overlay == Overlay::Palette;
        Some(
            div()
                .id("overlay-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .flex_col()
                .when(palette, |d| d.items_start().pt(px(44.)).pl(px(8.)))
                .when(!palette, |d| d.items_center().pt(px(56.)))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| this.close_overlays(window, cx)))
                .child(card)
                .into_any_element(),
        )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _t = crate::trace::span("ws_render");
        if !self.test_drop_started {
            self.test_drop_started = true;
            crate::trace::start_test_drop(window, cx);
        }
        if let Some(since) = self.hold_first_paint {
            if self.front_tab_ready(cx) || since.elapsed() > Duration::from_millis(700) {
                self.hold_first_paint = None;
                gpui::PEEKMD_HOLD_REVEAL.store(false, std::sync::atomic::Ordering::Release);
            } else {
                window.request_animation_frame();
                return div().id("workspace").size_full().bg(self.theme.window_bg).into_any_element();
            }
        }
        let drop_layer = self.render_drop(window, cx);
        let t = self.theme.clone();
        let zen = self.zen;
        if let Some(e) = self.active_editor() {
            let d = &e.read(cx).doc;
            let title = format!("{}{} — PeekMD", doc_title(d), if d.is_dirty() { " (unsaved)" } else { "" });
            if title != self.last_title {
                window.set_window_title(&title);
                self.last_title = title;
            }
        }
        // split view with synced scrolling shows one scrollbar (the preview's) for both panes
        if let Some(tab) = self.tabs.get(self.active) {
            let one_bar = self.view == PreviewMode::Split && tab.preview.is_some() && self.settings.sync_scroll;
            if tab.editor.read(cx).hide_scrollbar != one_bar {
                tab.editor.update(cx, |e, cx| {
                    e.hide_scrollbar = one_bar;
                    cx.notify();
                });
            }
        }
        // the active tab's visible editor or viewer may hold focus before it is first drawn
        // (a new tab): `contains_focused` only knows the previous frame
        let md = self.is_markdown_tab(cx);
        let pane_focused = self.tabs.get(self.active).is_some_and(|t| {
            (t.editor.read(cx).focus.is_focused(window) && !(md && self.view == PreviewMode::Preview))
                || t.preview.as_ref().is_some_and(|p| p.read(cx).focus.is_focused(window) && self.view != PreviewMode::Editor)
        });
        if !pane_focused && !self.focus.contains_focused(window, cx) && self.overlay == Overlay::None {
            // focus was on something no longer drawn (e.g. the editor after switching to the
            // viewer): take it back so keyboard shortcuts keep working
            window.focus(&self.focus);
        }
        let mut root = div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.window_bg)
            .text_color(t.text)
            .font_family(SharedString::from(self.settings.ui_font_family.clone()))
            .when(self.split_drag, |d| {
                d.cursor(gpui::CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                        if ev.pressed_button != Some(gpui::MouseButton::Left) {
                            this.end_split_drag(cx);
                            return;
                        }
                        let b = this.split_bounds.get();
                        if b.size.width > px(100.) {
                            let r = f32::from(ev.position.x - b.origin.x) / f32::from(b.size.width);
                            if let Some(t) = this.tabs.get_mut(this.active) {
                                t.split = r.clamp(0.2, 0.8);
                            }
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.end_split_drag(cx)))
            })
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste_in_viewer(window, cx)))
            .on_action(cx.listener(|_, _: &OpenFile, window, cx| {
                let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = rx.await {
                        this.update_in(cx, |this, window, cx| {
                            for p in paths {
                                this.open_path(p, window, cx);
                            }
                        })
                        .ok();
                    }
                })
                .detach();
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                this.save_active(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| {
                this.save_active(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close_tab(this.active, window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                let n = this.tabs.len();
                this.activate((this.active + 1) % n, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                let n = this.tabs.len();
                this.activate((this.active + n - 1) % n, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(false, window, cx)))
            .on_action(cx.listener(|this, _: &FindReplace, window, cx| this.open_find(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| {
                if let Some(e) = this.active_editor().cloned() {
                    e.update(cx, |e, cx| e.find_step(true, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &FindPrev, _, cx| {
                if let Some(e) = this.active_editor().cloned() {
                    e.update(cx, |e, cx| e.find_step(false, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &GotoLine, window, cx| this.open_overlay(Overlay::Goto, window, cx)))
            .on_action(cx.listener(|this, _: &RenameFile, window, cx| {
                if this.active_path(cx).is_some() {
                    this.open_overlay(Overlay::Rename, window, cx)
                } else {
                    // never saved: naming it means saving it
                    this.save_active(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenUrl, window, cx| this.open_overlay(Overlay::Url, window, cx)))
            .on_action(cx.listener(|this, _: &CheckForUpdates, window, cx| this.check_updates_now(window, cx)))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| this.open_overlay(Overlay::Palette, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleWrap, _, cx| this.toggle_wrap(cx)))
            .on_action(cx.listener(|this, _: &ToggleLineNumbers, _, cx| {
                this.settings.line_numbers = !this.settings.line_numbers;
                this.settings.save();
                this.apply_editor_config(cx);
            }))
            .on_action(cx.listener(|this, _: &CycleView, window, cx| {
                let v = match this.view {
                    PreviewMode::Editor => PreviewMode::Split,
                    PreviewMode::Split => PreviewMode::Preview,
                    PreviewMode::Preview => PreviewMode::Editor,
                };
                this.set_view(v, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowEditor, window, cx| this.set_view(PreviewMode::Editor, window, cx)))
            .on_action(cx.listener(|this, _: &ShowSplit, window, cx| this.set_view(PreviewMode::Split, window, cx)))
            .on_action(cx.listener(|this, _: &ShowPreview, window, cx| this.set_view(PreviewMode::Preview, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleZen, _, cx| {
                this.zen = !this.zen;
                this.save_session(cx);
                this.apply_editor_config(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &ToggleSyncScroll, _, cx| {
                this.settings.sync_scroll = !this.settings.sync_scroll;
                this.settings.save();
                let s = if this.settings.sync_scroll { "on" } else { "off" };
                this.show_toast(format!("Synced scrolling {s}"), cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.set_zoom(this.zoom() + 0.1, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.set_zoom(this.zoom() - 0.1, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.set_zoom(1.0, cx)))
            .on_action(cx.listener(|this, _: &ReloadFromDisk, window, cx| {
                let ix = this.active;
                if this.tabs.get(ix).is_some() {
                    this.reload_tab(ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleTheme, window, cx| this.on_action_toggle_theme(window, cx)))
            .on_action(cx.listener(|this, _: &RevealInExplorer, _, cx| {
                if let Some(p) = this.active_editor().and_then(|e| e.read(cx).doc.path.clone()) {
                    cx.reveal_path(&p);
                }
            }))
            .on_action(cx.listener(|this, _: &CopyPath, _, cx| {
                if let Some(p) = this.active_editor().and_then(|e| e.read(cx).doc.path.clone()) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(p.to_string_lossy().into_owned()));
                    this.show_toast("Path copied".into(), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTailFollow, _, cx| {
                if let Some(e) = this.active_editor().cloned() {
                    e.update(cx, |e, cx| e.toggle_follow(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &RegisterOpenWith, _, cx| this.register_open_with(cx)))
            .on_action(cx.listener(|this, _: &QuickSetup, _, cx| this.open_quick_setup(cx)))
            .on_action(cx.listener(|this, _: &NewWindow, _, cx| {
                let settings = this.settings.clone();
                cx.defer(move |cx| crate::open_window(Vec::new(), settings, Session::default(), false, cx));
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.prepare_close(window, cx) {
                    cx.quit();
                }
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, window, cx| this.close_overlays(window, cx)))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                if ev.modifiers.control {
                    let dy = ev.delta.pixel_delta(px(16.)).y;
                    if dy > px(0.) {
                        this.set_zoom(this.zoom() + 0.1, cx);
                    } else if dy < px(0.) {
                        this.set_zoom(this.zoom() - 0.1, cx);
                    }
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                for p in paths.paths() {
                    this.open_path(p.clone(), window, cx);
                }
            }))
            ;

        let t = &self.theme;
        if !zen {
            root = root.child(self.render_titlebar(window, cx));
            if self.tools {
                root = root.child(self.render_address(cx));
            }
        }
        let mut card = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .bg(t.card_bg)
            .border_1()
            .border_color(t.card_border)
            .rounded(px(10.))
            .overflow_hidden();
        if !zen && self.tools {
            card = card.child(self.render_toolbar(cx));
        }
        if self.find_open {
            card = card.child(self.render_findbar(cx));
        }
        card = card.child(self.render_body(cx));
        let main = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.))
            .when(!zen, |d| d.pr(px(8.)))
            .when(self.sidebar && !zen, |d| d.child(self.render_sidebar(cx)))
            .when(!self.sidebar && !zen, |d| d.pl(px(8.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(card),
            );
        root = root.child(main);
        if !zen {
            root = root.child(self.render_status(cx));
        } else {
            root = root.child(div().h(px(8.)).flex_none());
        }
        if let Some(o) = self.render_overlay(cx) {
            root = root.child(o);
        }
        if let Some(m) = self.render_fmt_menu(cx) {
            root = root.child(m);
        }
        if let Some(m) = self.render_tab_menu(cx) {
            root = root.child(m);
        }
        if self.setup_open {
            let t = &self.theme;
            let mut dim = t.window_bg;
            dim.a = 0.72;
            root = root.child(
                div()
                    .id("setup-backdrop")
                    .occlude()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(dim)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.close_quick_setup(cx)))
                    .child(
                        div()
                            .w(px(940.))
                            .max_w_full()
                            .shadow_lg()
                            .rounded(px(12.))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(self.render_setup(cx)),
                    ),
            );
        }
        if let Some(o) = drop_layer {
            root = root.child(o);
        }
        if let Some(u) = self.update_ready.clone() {
            root = root.child(self.render_update(&u, cx));
        }
        if let Some((msg, _)) = &self.toast {
            root = root.child(
                div().absolute().bottom(px(40.)).left_0().right_0().flex().justify_center().child(
                    div()
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(t.tab_bg)
                        .border_1()
                        .border_color(t.tab_border)
                        .shadow_md()
                        .text_size(px(14.))
                        .text_color(t.text)
                        .child(msg.clone()),
                ),
            );
        }
        root.into_any_element()
    }
}

// ------------------------------------------------------------ quick setup

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(target_os = "macos", allow(dead_code))] // the Explorer and Windows switches
enum SetupItem {
    DefaultApp,
    ContextMenu,
    Background,
    Reopen,
    StartWithWindows,
    Autosave,
    PreviewBeside,
    OneWindow,
}

/// Registry-backed switches, read when the card opens and when the window regains focus
/// (the user may come back from Windows' Default apps page), never per frame.
#[derive(Clone, Copy, Default, Debug)]
pub struct SetupRegistry {
    default_app: bool,
    context_menu: bool,
    run_at_login: bool,
}

impl SetupRegistry {
    fn read() -> Self {
        SetupRegistry {
            default_app: peekmd_win::register::is_default_for("md"),
            context_menu: peekmd_win::register::context_menu_enabled(),
            run_at_login: peekmd_win::register::run_at_login(),
        }
    }
}

#[cfg(not(target_os = "macos"))]
const SETUP_LEFT: &[SetupItem] = &[SetupItem::DefaultApp, SetupItem::ContextMenu, SetupItem::Background, SetupItem::Reopen];
#[cfg(not(target_os = "macos"))]
const SETUP_RIGHT: &[SetupItem] = &[SetupItem::StartWithWindows, SetupItem::Autosave, SetupItem::PreviewBeside, SetupItem::OneWindow];
// macOS: file types come from the app's Info.plist (Finder → Get Info → Open with), and the
// Explorer and Windows start-up switches have no counterpart yet.
#[cfg(target_os = "macos")]
const SETUP_LEFT: &[SetupItem] = &[SetupItem::Reopen, SetupItem::Autosave];
#[cfg(target_os = "macos")]
const SETUP_RIGHT: &[SetupItem] = &[SetupItem::PreviewBeside, SetupItem::OneWindow];

impl SetupItem {
    fn icon(self) -> &'static str {
        match self {
            SetupItem::DefaultApp => "app-window",
            SetupItem::ContextMenu => "menu",
            SetupItem::Background => "bolt",
            SetupItem::Reopen => "history",
            SetupItem::StartWithWindows => "power",
            SetupItem::Autosave => "save",
            SetupItem::PreviewBeside => "columns",
            SetupItem::OneWindow => "layers",
        }
    }
    fn title(self) -> &'static str {
        match self {
            SetupItem::DefaultApp => "Open Markdown and text files in PeekMD",
            SetupItem::ContextMenu => "\u{201c}Open with PeekMD\u{201d} in Explorer",
            SetupItem::Background => "Keep running in the background",
            SetupItem::Reopen => "Reopen your files",
            SetupItem::StartWithWindows => "Start with Windows",
            SetupItem::Autosave => "Save automatically",
            SetupItem::PreviewBeside => "Source next to the preview",
            SetupItem::OneWindow => "One window, many tabs",
        }
    }
    fn detail(self) -> &'static str {
        match self {
            SetupItem::DefaultApp => ".md, .txt and .log open with a double-click; pick PeekMD on Windows' page",
            SetupItem::ContextMenu => "Right-click any file to open it here",
            SetupItem::Background => "Stays ready after the window closes; files open at once",
            SetupItem::Reopen => "Tabs, unsaved changes and layout come back next time",
            SetupItem::StartWithWindows => "Starts in the background when you sign in",
            SetupItem::Autosave => "Writes changes to the file after 10 seconds of quiet",
            SetupItem::PreviewBeside => "Show the Markdown source and the rendered page side by side",
            SetupItem::OneWindow => "Opening another file adds a tab instead of a window",
        }
    }
}

impl Workspace {
    fn setup_is_on(&self, item: SetupItem) -> bool {
        let r = &self.setup_reg;
        match item {
            SetupItem::DefaultApp => r.default_app,
            SetupItem::ContextMenu => r.context_menu,
            SetupItem::Background => self.settings.stay_resident,
            SetupItem::Reopen => self.settings.restore_session,
            SetupItem::StartWithWindows => r.run_at_login,
            SetupItem::Autosave => self.settings.autosave_secs > 0,
            SetupItem::PreviewBeside => self.default_view == PreviewMode::Split,
            SetupItem::OneWindow => self.settings.single_instance,
        }
    }

    pub fn open_quick_setup(&mut self, cx: &mut Context<Self>) {
        self.setup_reg = SetupRegistry::read();
        self.setup_open = true;
        self.save_session(cx);
        cx.notify();
    }

    pub fn close_quick_setup(&mut self, cx: &mut Context<Self>) {
        self.setup_open = false;
        self.save_session(cx);
        cx.notify();
    }

    pub fn refresh_setup_registry(&mut self, cx: &mut Context<Self>) {
        if self.setup_open {
            self.setup_reg = SetupRegistry::read();
            cx.notify();
        }
    }

    fn toggle_setup(&mut self, item: SetupItem, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.setup_is_on(item);
        let exe = std::env::current_exe().ok();
        let mut result: Result<(), String> = Ok(());
        match item {
            SetupItem::DefaultApp => {
                if let Some(exe) = &exe {
                    result = peekmd_win::register::register_app(exe);
                }
                if result.is_ok() {
                    peekmd_win::register::open_default_apps_page();
                    self.show_toast("Pick PeekMD for the file types you want on Windows' page".into(), cx);
                }
            }
            SetupItem::ContextMenu => {
                if let Some(exe) = &exe {
                    if !on && !peekmd_win::register::is_app_registered() {
                        result = peekmd_win::register::register_app(exe);
                    }
                    if result.is_ok() {
                        result = peekmd_win::register::set_context_menu(exe, !on);
                    }
                }
            }
            SetupItem::StartWithWindows => {
                if let Some(exe) = &exe {
                    result = peekmd_win::register::set_run_at_login(exe, !on);
                }
            }
            SetupItem::Background => self.settings.stay_resident = !on,
            SetupItem::Reopen => self.settings.restore_session = !on,
            SetupItem::Autosave => self.settings.autosave_secs = if on { 0 } else { 10 },
            SetupItem::PreviewBeside => {
                self.default_view = if on { PreviewMode::Preview } else { PreviewMode::Split };
                self.set_view(self.default_view, window, cx);
            }
            SetupItem::OneWindow => self.settings.single_instance = !on,
        }
        if let Err(e) = result {
            self.show_toast(format!("{}: {e}", item.title()), cx);
        }
        self.settings.save();
        self.setup_reg = SetupRegistry::read();
        cx.notify();
    }

    fn render_setup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let all: Vec<SetupItem> = SETUP_LEFT.iter().chain(SETUP_RIGHT.iter()).copied().collect();
        let on_count = all.iter().filter(|i| self.setup_is_on(**i)).count();
        let row = |item: SetupItem, cx: &mut Context<Self>| {
            let on = self.setup_is_on(item);
            let control: AnyElement = if item == SetupItem::DefaultApp {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .when(on, |d| d.child(div().text_size(px(15.)).text_color(t.text_muted).child("On")))
                    .child(
                        div()
                            .id(("setup", item as usize))
                            .h(px(34.))
                            .px(px(18.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .bg(t.pill_bg)
                            .border_1()
                            .border_color(t.card_border)
                            .text_size(px(15.))
                            .text_color(t.text)
                            .hover(|s| s.bg(t.chrome_hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_setup(item, window, cx)))
                            .child(if on { "Change" } else { "Select" }),
                    )
                    .into_any_element()
            } else {
                div()
                    .id(("setup", item as usize))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.toggle_setup(item, window, cx)))
                    .child(div().w(px(28.)).text_size(px(15.)).text_color(t.text_muted).child(if on { "On" } else { "Off" }))
                    .child(
                        // switch: accent pill when on, outlined when off
                        div()
                            .w(px(46.))
                            .h(px(24.))
                            .rounded(px(12.))
                            .px(px(4.))
                            .flex()
                            .items_center()
                            .when(on, |d| d.justify_end().bg(t.accent))
                            .when(!on, |d| d.justify_start().border_1().border_color(t.text_faint))
                            .child(div().size(px(14.)).rounded(px(7.)).bg(if on { t.window_bg } else { t.text_muted })),
                    )
                    .into_any_element()
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.))
                .min_h(px(54.))
                .child(icon(item.icon(), t.accent, 18.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(3.))
                        .child(div().text_size(px(16.)).text_color(t.text).child(item.title()))
                        .child(div().text_size(px(14.)).text_color(t.text_muted).child(item.detail())),
                )
                .child(control)
        };
        // one row per pair, so both columns line up even when a description wraps
        let pairs: Vec<AnyElement> = SETUP_LEFT
            .iter()
            .zip(SETUP_RIGHT.iter())
            .map(|(l, r)| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(36.))
                    .py(px(4.))
                    .child(div().flex_1().min_w(px(0.)).child(row(*l, cx)))
                    .child(div().flex_1().min_w(px(0.)).child(row(*r, cx)))
                    .into_any_element()
            })
            .collect();
        div()
            .id("quick-setup")
            .flex_none()
            .px(px(22.))
            .pt(px(16.))
            .pb(px(14.))
            .rounded(px(10.))
            .bg(t.card_bg)
            .border_1()
            .border_color(t.card_border)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("wand", t.accent, 18.))
                    .child(div().text_size(px(17.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text).child("Quick setup"))
                    .child(div().text_size(px(14.)).text_color(t.text_faint).child(SharedString::from(format!("{on_count} / {}", all.len()))))
                    .child(div().flex_1())
                    .child(self.icon_button("setup-close", "x", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_quick_setup(cx)))),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(t.text_muted)
                    .pb(px(6.))
                    .child("What we suggest to get the most out of PeekMD. Nothing turns on unless you turn it on; everything can be undone here or in Settings."),
            )
            .child(div().flex().flex_col().children(pairs))
    }
}

// ------------------------------------------------------------ drop overlay

/// Files dragged in from Explorer: a full-window "Drop to open" card over a blurred copy of
/// the window. GPUI has no backdrop blur, so the window is captured once when the drag
/// enters (PrintWindow on a worker), shrunk 16x with box blur and drawn stretched.
#[derive(Default)]
pub enum DropState {
    #[default]
    None,
    /// capture running; nothing drawn yet so the capture shows the plain window
    Capturing,
    /// backdrop ready (None: capture failed, a solid scrim is used instead)
    Shown(Option<Arc<gpui::RenderImage>>),
}

impl Workspace {
    fn render_drop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let paths: Option<Vec<PathBuf>> = cx.active_drag_value::<ExternalPaths>().map(|p| p.paths().to_vec());
        let Some(paths) = paths else {
            self.drop = DropState::None;
            return None;
        };
        if matches!(self.drop, DropState::None) {
            self.drop = DropState::Capturing;
            let hwnd = window_hwnd(window);
            cx.spawn(async move |this, cx| {
                let img = cx
                    .background_spawn(async move {
                        let (w, h, px) = peekmd_win::capture::window_bgra(hwnd?)?;
                        let (sw, sh, small) = peekmd_win::capture::blur_down(w, h, &px, 16);
                        let buf = image::RgbaImage::from_raw(sw, sh, small)?;
                        Some(Arc::new(gpui::RenderImage::new(smallvec::smallvec![image::Frame::new(buf)])))
                    })
                    .await;
                this.update(cx, |this, cx| {
                    if matches!(this.drop, DropState::Capturing) {
                        this.drop = DropState::Shown(img);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        let DropState::Shown(backdrop) = &self.drop else { return None };
        let t = &self.theme;
        let mut scrim = t.window_bg;
        scrim.a = if backdrop.is_some() { 0.45 } else { 0.88 };
        let names: Vec<String> = paths.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        let what = match names.len() {
            1 => names[0].clone(),
            n => format!("{n} files"),
        };
        let mut layer = div().absolute().top_0().left_0().size_full();
        if let Some(img) = backdrop {
            layer = layer.child(gpui::img(img.clone()).absolute().top_0().left_0().size_full().object_fit(gpui::ObjectFit::Fill));
        }
        let mut ring = t.accent;
        ring.a = 0.85;
        let mut glow = t.accent;
        glow.a = 0.10;
        Some(
            layer
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(scrim)
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(32.))
                        .child(
                            div()
                                .w(px(460.))
                                .max_w_full()
                                .py(px(40.))
                                .px(px(32.))
                                .rounded(px(18.))
                                .bg(t.card_bg)
                                .border_2()
                                .border_dashed()
                                .border_color(ring)
                                .shadow_lg()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.))
                                .child(div().size(px(76.)).rounded(px(38.)).bg(glow).flex().items_center().justify_center().child(icon("file-plus", t.accent, 36.)))
                                .child(div().pt(px(6.)).text_size(px(24.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text).child("Drop to open"))
                                .child(div().max_w_full().text_size(px(15.)).text_color(t.text_muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(SharedString::from(what)))
                                .child(div().text_size(px(13.)).text_color(t.text_faint).child(if names.len() == 1 { "Opens in a new tab" } else { "Each opens in its own tab" })),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn window_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// Download `url` to a temporary file and return its bytes.
fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("peekmd-link-{}-{n}.tmp", std::process::id()));
    peekmd_win::net::download(url, &tmp).map_err(|e| format!("Couldn't download the link: {}", e.trim()))?;
    let bytes = std::fs::read(&tmp).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&tmp);
    bytes
}

/// Blocking: fetch what a link points to and convert it (runs on the background pool).
fn fetch_link(plan: peekmd_web::Plan) -> Result<peekmd_web::WebDoc, String> {
    use peekmd_web::Plan;
    match plan {
        Plan::X { api, .. } => {
            let json = peekmd_web::decode(&download_bytes(&api)?);
            let mut fetch = |id: &str| download_bytes(&format!("https://api.fxtwitter.com/i/status/{id}")).ok().map(|b| peekmd_web::decode(&b));
            peekmd_web::x_to_markdown(&json, &mut fetch)
        }
        Plan::Raw { url } => {
            let body = peekmd_web::decode(&download_bytes(&url)?);
            Ok(peekmd_web::body_to_markdown(&body, &url, true))
        }
        Plan::Page { mut url } => {
            for _ in 0..3 {
                let body = peekmd_web::decode(&download_bytes(&url)?);
                match peekmd_web::meta_refresh(&body, &url) {
                    Some(next) if next != url => url = next,
                    _ => {
                        let mut d = peekmd_web::body_to_markdown(&body, &url, false);
                        d.markdown = format!("{}\n---\n\n<sub>Saved from <{}></sub>\n", d.markdown.trim_end(), url);
                        return Ok(d);
                    }
                }
            }
            Err("The page kept redirecting".into())
        }
    }
}

/// "ctrl-shift-x" → "Ctrl+Shift+X" (or "⇧⌘X" on macOS)
pub fn shortcut_label(key: &str) -> String {
    crate::keys::hint(key)
}

/// The widest form of `full` that fits in `width` pixels of tab text.
fn fit_tab_label(window: &mut Window, font: &gpui::Font, full: &str, width: f32) -> (String, f32) {
    let mut measure = |s: &str| {
        let run = gpui::TextRun { len: s.len(), font: font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        // a little over the shaped width: drawn text rounds to whole pixels
        f32::from(window.text_system().layout_line(s, px(14.), &[run], None).width) + 4.
    };
    let w = measure(full);
    if w <= width {
        return (full.to_string(), w);
    }
    // longest label that fits, by halving
    let (mut lo, mut hi) = (3usize, full.chars().count());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if measure(&crate::naming::fit_label(full, mid)) <= width { lo = mid } else { hi = mid - 1 }
    }
    let label = crate::naming::fit_label(full, lo);
    let w = measure(&label);
    (label, w)
}

thread_local! {
    static ROOM: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new([0.; 2]) };
}

/// Measures the tab strip (part 0) and the drag strip after it (part 1) as they are laid out;
/// their sum, less the drag strip's minimum, is the room the tabs may take next frame.
fn room_probe(room: std::rc::Rc<std::cell::Cell<f32>>, part: usize) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, _| {
            let mut parts = ROOM.with(|r| r.get());
            parts[part] = f32::from(bounds.size.width);
            ROOM.with(|r| r.set(parts));
            if part == 1 {
                let free = parts[0] + (parts[1] - 48.).max(0.);
                if (free - room.get()).abs() > 1. {
                    room.set(free);
                    window.refresh();
                }
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A tab being dragged to a new place, drawn under the pointer while it moves.
#[derive(Clone)]
struct DraggedTab {
    ix: usize,
    name: SharedString,
    md: bool,
    theme: Theme,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .px(px(10.))
            .max_w(px(220.))
            .rounded(px(8.))
            .bg(t.tab_bg)
            .border_1()
            .border_color(t.accent)
            .shadow_md()
            .opacity(0.92)
            .text_size(px(14.))
            .text_color(t.text)
            .child(icon(if self.md { "file-md" } else { "file-text" }, t.folder, 15.))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(self.name.clone()))
    }
}

/// Small hover card naming a toolbar button and its shortcut.
struct Tip {
    label: SharedString,
    key: SharedString,
    theme: Theme,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(t.card_bg)
            .border_1()
            .border_color(t.tab_border)
            .shadow_md()
            .text_size(px(12.5))
            .text_color(t.text)
            .flex()
            .gap(px(10.))
            .child(self.label.clone())
            .when(!self.key.is_empty(), |d| d.child(div().text_color(t.text_faint).child(self.key.clone())))
    }
}

fn tip(theme: &Theme, label: &'static str, key: &'static str) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let theme = theme.clone();
    move |_, cx| {
        let theme = theme.clone();
        cx.new(|_| Tip { label: label.into(), key: shortcut_label(key).into(), theme }).into()
    }
}
