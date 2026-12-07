//! `PEEKMD_TRACE_FRAMES=path`: append one line per traced event (ms since start, tag, ms
//! spent) so frame gaps and slow handlers can be found. Off unless the variable is set; then
//! each call costs one unbuffered file write.

use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static OUT: OnceLock<Option<(Instant, Mutex<std::fs::File>)>> = OnceLock::new();

fn out() -> &'static Option<(Instant, Mutex<std::fs::File>)> {
    OUT.get_or_init(|| {
        let p = std::env::var_os("PEEKMD_TRACE_FRAMES")?;
        let f = std::fs::File::create(p).ok()?;
        Some((Instant::now(), Mutex::new(f)))
    })
}

pub fn enabled() -> bool {
    out().is_some()
}

pub fn event(tag: &str, spent_ms: f64) {
    if let Some((t0, f)) = out() {
        let _ = writeln!(f.lock().unwrap(), "{:.2} {tag} {spent_ms:.2}", { let _ = t0; std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0 % 100_000_000.0 });
    }
}

/// Times a scope: `let _t = trace::span("tag");`
pub struct Span(&'static str, Instant);
pub fn span(tag: &'static str) -> Option<Span> {
    enabled().then(|| Span(tag, Instant::now()))
}
impl Drop for Span {
    fn drop(&mut self) {
        event(self.0, self.1.elapsed().as_secs_f64() * 1000.0);
    }
}

/// UI test hook: `PEEKMD_TEST_DROP=path` replays a file drag from Explorer into the first
/// window (enter after 1.5 s, hover, then drop at 5 s; `PEEKMD_TEST_DROP_END=exit` leaves
/// instead). Lets the drop overlay be tested without moving the real mouse.
pub fn start_test_drop<V: 'static>(window: &mut gpui::Window, cx: &mut gpui::Context<V>) {
    use gpui::{ExternalPaths, FileDropEvent, PlatformInput, point, px};
    let Some(path) = std::env::var_os("PEEKMD_TEST_DROP") else { return };
    let leave = std::env::var("PEEKMD_TEST_DROP_END").is_ok_and(|v| v == "exit");
    let paths = ExternalPaths::new([std::path::PathBuf::from(path)]);
    cx.spawn_in(window, async move |_, cx| {
        let wait = |ms| cx.background_executor().timer(std::time::Duration::from_millis(ms));
        wait(1500).await;
        let at = point(px(400.), px(300.));
        let _ = cx.update(|window, cx| window.simulate_input(PlatformInput::FileDrop(FileDropEvent::Entered { position: at, paths }), cx));
        for i in 0..20 {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            let p = point(px(400. + i as f32 * 5.), px(300.));
            let _ = cx.update(|window, cx| window.simulate_input(PlatformInput::FileDrop(FileDropEvent::Pending { position: p }), cx));
        }
        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
        let end = if leave { FileDropEvent::Exited } else { FileDropEvent::Submit { position: point(px(500.), px(300.)) } };
        let _ = cx.update(|window, cx| window.simulate_input(PlatformInput::FileDrop(end), cx));
    })
    .detach();
}
