//! PeekMD — a fast Markdown / text viewer and editor for Windows.
//!
//! Startup order (everything that can overlap does):
//!   1. parse args; if another PeekMD is running, hand the files to it over a named pipe and
//!      exit (warm path: no GPU or font initialisation at all);
//!   2. start loading the requested files on a worker thread;
//!   3. initialise GPUI (D3D11 device + DirectWrite, patched to run in parallel);
//!   4. build the window with whatever the worker has produced, paint;
//!   5. after the first frame: file watcher, timers, session restore.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod autoscroll;
mod bench;
mod editor;
mod icons;
mod input;
mod html_md;
mod keys;
#[cfg(target_os = "macos")]
mod macos;
mod menu;
mod naming;
mod paste;
mod update;
mod preview;
mod session;
mod scrollbar;
mod trace;
mod settings;
mod theme;
mod workspace;

use futures::StreamExt;
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};
use peekmd_core::document::Document;
use session::Session;
use settings::Settings;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use workspace::Workspace;

const USAGE: &str = "PeekMD — fast Markdown/text viewer and editor

USAGE: peekmd [FILES...] [OPTIONS]

OPTIONS:
  --new-instance         don't hand files to an already running PeekMD
  --background           start without a window and stay ready (used by Start with Windows)
  --register             add PeekMD to Explorer's \"Open with\" (current user, no admin)
  --unregister           remove that registration
  --bench-startup        print startup timing + memory as JSON once the first frame is shown, then exit
  --bench-typing N       inject N keystrokes with SendInput and report keystroke→frame latency
  --bench-out PATH       write bench JSON to PATH instead of stdout
  --bench-forward PATH   (warm path) forward FILES to the running instance and have it write
                         process-start→frame time to PATH
  -h, --help             this text
";

struct Args {
    files: Vec<PathBuf>,
    new_instance: bool,
    bench: bench::BenchConfig,
    forward_probe: Option<PathBuf>,
    /// started at sign-in: no window until a file is opened or PeekMD is launched again
    background: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { files: Vec::new(), new_instance: false, bench: Default::default(), forward_probe: None, background: false };
    let mut it = std::env::args().skip(1);
    while let Some(s) = it.next() {
        match s.as_str() {
            "-h" | "--help" | "/?" => return Err(USAGE.to_string()),
            "--new-instance" => a.new_instance = true,
            "--background" => a.background = true,
            "--bench-startup" => a.bench.startup = true,
            "--bench-typing" => a.bench.typing = it.next().and_then(|n| n.parse().ok()).ok_or("--bench-typing needs a number")?,
            "--bench-out" => a.bench.out = Some(it.next().ok_or("--bench-out needs a path")?.into()),
            "--bench-forward" => a.forward_probe = Some(it.next().ok_or("--bench-forward needs a path")?.into()),
            "--register" => {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                return Err(match peekmd_win::register::register(&exe) {
                    Ok(()) => "Registered PeekMD under \"Open with\" for the current user.".into(),
                    Err(e) => format!("register failed: {e}"),
                });
            }
            "--unregister" => {
                return Err(match peekmd_win::register::unregister() {
                    Ok(()) => "Unregistered.".into(),
                    Err(e) => format!("unregister failed: {e}"),
                });
            }
            f if f.starts_with("--") => return Err(format!("unknown option {f}\n\n{USAGE}")),
            f => {
                let p = PathBuf::from(f);
                a.files.push(std::path::absolute(&p).unwrap_or(p));
            }
        }
    }
    Ok(a)
}

/// Panics go to `crash.log` in the local state folder (the window app has no console).
/// Stays on this machine; nothing is sent anywhere.
fn install_crash_log() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let dir = settings::state_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = writeln!(f, "--- PeekMD {} panic (unix time {secs})
{info}
{}", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        }
        prev(info);
    }));
}

/// Startup bench: keep drawing until the window is shown, then report and quit.
fn wait_visible(window: &mut gpui::Window, cx: &mut gpui::App, t0: std::time::Instant) {
    if bench::visible_ms().is_some() || t0.elapsed() > std::time::Duration::from_secs(3) {
        bench::write_startup();
        cx.quit();
        return;
    }
    window.refresh();
    window.on_next_frame(move |w, cx| wait_visible(w, cx, t0));
}

fn main() {
    bench::mark_main();
    let _ = gpui::PEEKMD_ON_REVEAL.set(bench::on_reveal);
    install_crash_log();
    std::thread::spawn(update::clean_up);
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            peekmd_win::sys::attach_parent_console();
            println!("{msg}");
            return;
        }
    };
    let (settings, _err) = Settings::load();
    let bench_mode = args.bench.startup || args.bench.typing > 0;

    // Warm path: an instance is already running → forward and exit.
    if settings.single_instance && !args.new_instance && !bench_mode || args.forward_probe.is_some() {
        let mut fwd: Vec<String> = args.files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if let Some(out) = &args.forward_probe {
            fwd.push(format!("--bench-t0={}", peekmd_win::sys::process_creation_filetime()));
            fwd.push(format!("--bench-warm-out={}", out.display()));
        }
        if args.background {
            // already running: nothing to do
            if peekmd_win::instance::forward(&["--noop".to_string()]) {
                return;
            }
        } else if peekmd_win::instance::forward(&fwd) {
            return;
        }
    }
    let server = if settings.single_instance && !bench_mode { peekmd_win::instance::claim() } else { None };
    bench::init(args.bench.clone());

    // Load files while the GPU and fonts initialise.
    let threshold = settings.large_file_mb.max(1) << 20;
    let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, std::io::Result<Document>, f64)>();
    {
        let files = args.files.clone();
        std::thread::Builder::new()
            .name("prefetch".into())
            .spawn(move || {
                for f in files {
                    let t = Instant::now();
                    let r = Document::load(&f, threshold);
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    if tx.send((f, r, ms)).is_err() {
                        break;
                    }
                }
            })
            .ok();
    }

    let files = args.files.clone();
    let args_background = args.background;
    let app = Application::new().with_assets(icons::Assets);
    // macOS hands files from Finder (and from `open -a PeekMD file.md`) to the running app as
    // URLs, including the ones it was launched with.
    #[cfg(target_os = "macos")]
    let (url_tx, mut url_rx) = futures::channel::mpsc::unbounded::<Vec<String>>();
    #[cfg(target_os = "macos")]
    {
        app.on_open_urls(move |urls| {
            let _ = url_tx.unbounded_send(urls);
        });
        let s = settings.clone();
        app.on_reopen(move |cx| {
            if cx.windows().is_empty() {
                open_window(Vec::new(), s.clone(), Session::load(), s.restore_session, cx);
            }
        });
    }
    bench::note("gpui_init_done_ms_since_main", bench::since_main());
    app.run(move |cx: &mut App| {
        bench::note("run_callback_ms_since_main", bench::since_main());
        editor::bind_keys(cx);
        preview::bind_keys(cx);
        input::bind_keys(cx);
        workspace::bind_keys(cx);
        #[cfg(target_os = "macos")]
        {
            macos::set_menus(cx);
            let settings = settings.clone();
            cx.spawn(async move |cx| {
                while let Some(urls) = url_rx.next().await {
                    let paths = macos::paths_from_urls(&urls);
                    let settings = settings.clone();
                    cx.update(|cx| open_paths(paths, settings, cx)).ok();
                }
            })
            .detach();
        }

        let mut docs = Vec::new();
        let mut late = Vec::new();
        let mut errors = Vec::new();
        for f in &files {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok((_, Ok(d), ms)) => {
                    bench::note("document_load_ms", ms);
                    docs.push(d);
                }
                Ok((p, Err(e), _)) => errors.push(format!("Can't open {}: {e}", p.display())),
                Err(_) => late.push(f.clone()),
            }
        }
        let session = Session::load();
        // remember everything: session tabs come back even when a file was passed (it stays in front)
        let restore = settings.restore_session && !bench_mode;
        let stay = settings.stay_resident || args_background;
        if !args_background {
            open_window_with(docs, late, errors, settings.clone(), session, restore, cx);
        }

        cx.on_window_closed(move |cx| {
            // re-read: "Keep running in the background" can change while the app runs
            if cx.windows().is_empty() && !stay && !Settings::load().0.stay_resident {
                cx.quit();
            }
        })
        .detach();

        if let Some(server) = server {
            let (ftx, mut frx) = futures::channel::mpsc::unbounded();
            server.serve(move |f| {
                let _ = ftx.unbounded_send(f);
            });
            let settings = settings.clone();
            cx.spawn(async move |cx| {
                while let Some(f) = frx.next().await {
                    let settings = settings.clone();
                    cx.update(|cx| handle_forward(f, settings, cx)).ok();
                }
            })
            .detach();
        }
        cx.activate(true);
    });
}

fn handle_forward(f: peekmd_win::instance::Forwarded, settings: Settings, cx: &mut App) {
    let mut probe: Option<(u64, PathBuf)> = None;
    let mut t0 = None;
    let mut out = None;
    for a in &f.args {
        if let Some(v) = a.strip_prefix("--bench-t0=") {
            t0 = v.parse::<u64>().ok();
        } else if let Some(v) = a.strip_prefix("--bench-warm-out=") {
            out = Some(PathBuf::from(v));
        }
    }
    if let (Some(t), Some(o)) = (t0, out) {
        probe = Some((t, o));
    }
    if f.args.iter().any(|a| a == "--noop") {
        return;
    }
    let paths = f.paths();
    open_paths_probe(paths, probe, settings, cx);
}

/// Open files in the front window, or in a new window if none is open.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn open_paths(paths: Vec<PathBuf>, settings: Settings, cx: &mut App) {
    if paths.is_empty() {
        return;
    }
    open_paths_probe(paths, None, settings, cx);
}

fn open_paths_probe(paths: Vec<PathBuf>, probe: Option<(u64, PathBuf)>, settings: Settings, cx: &mut App) {
    let target = cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>());
    match target {
        Some(handle) => {
            handle
                .update(cx, |ws, window, cx| {
                    ws.warm_probe = probe;
                    // launched again without files (taskbar, Start menu): just bring the window up
                    for p in paths {
                        ws.open_path(p, window, cx);
                    }
                    window.activate_window();
                })
                .ok();
        }
        None => {
            let session = Session::load();
            let restore = settings.restore_session;
            open_window_with(Vec::new(), paths, Vec::new(), settings, session, restore, cx);
        }
    }
}

pub fn open_window(docs: Vec<Document>, settings: Settings, session: Session, restore: bool, cx: &mut App) {
    open_window_with(docs, Vec::new(), Vec::new(), settings, session, restore, cx);
}

fn open_window_with(
    docs: Vec<Document>,
    late: Vec<PathBuf>,
    errors: Vec<String>,
    settings: Settings,
    session: Session,
    restore: bool,
    cx: &mut App,
) {
    let n = cx.windows().len() as f32;
    let mut bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
    bounds.origin = bounds.origin + point(px(28. * n), px(28. * n));
    // First window: last placement if it is still on a screen; first run opens full window.
    let window_bounds = match (&session.window, n == 0.0) {
        (Some(w), true) => {
            let b = Bounds { origin: point(px(w.x), px(w.y)), size: size(px(w.w.max(520.)), px(w.h.max(340.))) };
            let on_screen = cx.displays().iter().any(|d| d.bounds().intersects(&b));
            let b = if on_screen { b } else { bounds };
            if w.maximized { WindowBounds::Maximized(b) } else { WindowBounds::Windowed(b) }
        }
        (None, true) => WindowBounds::Maximized(bounds),
        _ => WindowBounds::Windowed(bounds),
    };
    // macOS: gpui opens a "maximized" window at its normal size and then sends a zoom, which
    // toggles; when AppKit already sees the window as zoomed it un-zooms instead, and the
    // window came up drawn at half size in one corner. Open a window that already fits the
    // screen (below the menu bar, above the Dock) and never ask for a zoom at start-up.
    #[cfg(target_os = "macos")]
    let window_bounds = {
        let screen = cx.primary_display().map(|d| d.bounds()).unwrap_or(bounds);
        let b = match window_bounds {
            WindowBounds::Windowed(b) | WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => b,
        };
        let max_w = screen.size.width - px(40.);
        let max_h = screen.size.height - px(140.); // menu bar and Dock
        let fill = n == 0.0 && (session.window.is_none() || session.window.as_ref().is_some_and(|w| w.maximized));
        let w = if fill || b.size.width > max_w { max_w } else { b.size.width };
        let h = if fill || b.size.height > max_h { max_h } else { b.size.height };
        let x = screen.origin.x + (screen.size.width - w) / 2. + px(if n == 0.0 { 0. } else { 28. * n });
        let y = screen.origin.y + px(34.) + px(if n == 0.0 { 0. } else { 28. * n });
        WindowBounds::Windowed(Bounds { origin: point(x, y), size: size(w, h) })
    };
    let opts = WindowOptions {
        // macOS: the red/yellow/green buttons sit in PeekMD's own 44 px title bar
        titlebar: Some(TitlebarOptions {
            title: Some("PeekMD".into()),
            appears_transparent: true,
            traffic_light_position: if cfg!(target_os = "macos") { Some(point(px(14.), px(15.))) } else { None },
        }),
        window_bounds: Some(window_bounds),
        window_min_size: Some(size(px(520.), px(340.))),
        app_id: Some("PeekMD".into()),
        ..Default::default()
    };
    bench::note("open_window_start_ms_since_main", bench::since_main());
    // keep the new window off screen until the tab in front can be shown whole (its text, or
    // its parsed page in the viewer), so it appears complete instead of building up
    let hold = restore && late.is_empty();
    let will_restore = restore && settings.restore_session && !session.tabs.is_empty();
    gpui::PEEKMD_HOLD_REVEAL.store(hold, std::sync::atomic::Ordering::Release);
    let res = cx.open_window(opts, move |window, cx| {
        bench::note("hwnd_ready_ms_since_main", bench::since_main());
        let ws = cx.new(|cx| {
            let mut ws = Workspace::new(docs, settings, session, window, cx);
            if hold {
                ws.hold_first_paint = Some(std::time::Instant::now());
                ws.restore_done = !will_restore;
            }
            ws
        });
        bench::note("workspace_built_ms_since_main", bench::since_main());
        let weak = ws.downgrade();
        window.on_window_should_close(cx, move |window, cx| weak.update(cx, |ws, cx| ws.prepare_close(window, cx)).unwrap_or(true));
        // PEEKMD_DIAG=1: print the window's scale and size a few times (platform bring-up)
        if std::env::var_os("PEEKMD_DIAG").is_some() {
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                for (secs, wait) in [(1u64, 1u64), (5, 4), (12, 7)] {
                    cx.background_executor().timer(std::time::Duration::from_secs(wait)).await;
                    let _ = handle.update(cx, |_, window, _| {
                        println!(
                            "diag t={secs}s scale={} viewport={:?} bounds={:?} maximized={}",
                            window.scale_factor(),
                            window.viewport_size(),
                            window.bounds(),
                            window.is_maximized()
                        );
                    });
                }
            })
            .detach();
        }
        let ws2 = ws.clone();
        window.on_next_frame(move |window, cx| {
            if bench::first_paint() {
                wait_visible(window, cx, std::time::Instant::now());
                return;
            }
            if bench::config().typing > 0 {
                let (tx, rx) = futures::channel::oneshot::channel::<()>();
                bench::start_typing(move || {
                    let _ = tx.send(());
                });
                cx.spawn(async move |cx| {
                    let _ = rx.await;
                    cx.update(|cx| cx.quit()).ok();
                })
                .detach();
            }
            let opened = peekmd_win::sys::ms_since_process_start();
            ws2.update(cx, |ws, cx| {
                if ws.tabs.iter().any(|t| t.editor.read(cx).doc.path.is_some()) {
                    ws.set_opened_ms(opened, cx);
                }
                ws.start_background(window, cx);
                if restore && ws.settings.restore_session {
                    ws.restore_session(window, cx);
                }
                for p in late {
                    ws.open_path(p, window, cx);
                }
                for e in errors {
                    ws.show_toast(e, cx);
                }
            });
        });
        ws
    });
    bench::note("open_window_returned_ms_since_main", bench::since_main());
    if let Err(e) = res {
        eprintln!("failed to open window: {e}");
    }
}
