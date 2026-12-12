//! Built-in measurement hooks (`--bench-startup`, `--bench-typing N`).
//!
//! Everything here is off unless a bench flag is passed; the only cost in normal runs is one
//! atomic load per painted keystroke.
//!
//! * startup: the first frame that contains the document fires `first_paint`, which records
//!   milliseconds since the OS created the process (so loader time before `main` is included)
//!   plus memory counters, writes JSON and quits.
//! * typing: after the first paint a thread injects N characters with `SendInput` (real OS
//!   keyboard input, 60 ms apart). For each one we record (a) SendInput call → frame presented
//!   and (b) WM_CHAR handled by the editor → frame presented.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct BenchConfig {
    pub startup: bool,
    pub typing: usize,
    pub out: Option<PathBuf>,
}

static CONFIG: OnceLock<BenchConfig> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);
static KEY_SENT: Mutex<Option<Instant>> = Mutex::new(None);
static SAMPLES: Mutex<Vec<(f64, Option<f64>)>> = Mutex::new(Vec::new());
static MAIN_AT: OnceLock<(Instant, f64)> = OnceLock::new();
/// (key, first value, max, sum, count)
static EXTRA: Mutex<Vec<(String, f64, f64, f64, u32)>> = Mutex::new(Vec::new());

pub fn init(cfg: BenchConfig) {
    ACTIVE.store(cfg.startup || cfg.typing > 0, Ordering::Relaxed);
    let _ = CONFIG.set(cfg);
}

pub fn config() -> &'static BenchConfig {
    CONFIG.get_or_init(BenchConfig::default)
}

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// Call first thing in `main`.
pub fn mark_main() {
    let _ = MAIN_AT.set((Instant::now(), peekmd_win::sys::ms_since_process_start()));
}

/// Milliseconds since `main` started.
pub fn since_main() -> f64 {
    MAIN_AT.get().map(|(t, _)| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0)
}

pub fn note(key: &str, ms: f64) {
    if active() {
        let mut v = EXTRA.lock().unwrap();
        match v.iter_mut().find(|e| e.0 == key) {
            Some(e) => {
                e.2 = e.2.max(ms);
                e.3 += ms;
                e.4 += 1;
            }
            None => v.push((key.to_string(), ms, ms, ms, 1)),
        }
    }
}

/// Called by the editor after painting a frame that followed a keystroke.
pub fn record_keystroke(handler_to_present: Duration) {
    if config().typing == 0 {
        return;
    }
    let sent = KEY_SENT.lock().unwrap().take();
    SAMPLES
        .lock()
        .unwrap()
        .push((handler_to_present.as_secs_f64() * 1000.0, sent.map(|s| s.elapsed().as_secs_f64() * 1000.0)));
}

fn write_json(mut fields: Vec<(String, String)>) {
    let m = peekmd_win::sys::memory();
    fields.push(("working_set_mb".into(), format!("{:.1}", m.working_set as f64 / 1048576.0)));
    fields.push(("peak_working_set_mb".into(), format!("{:.1}", m.peak_working_set as f64 / 1048576.0)));
    fields.push(("private_mb".into(), format!("{:.1}", m.private_bytes as f64 / 1048576.0)));
    if let Some((_, pre)) = MAIN_AT.get() {
        fields.push(("process_start_to_main_ms".into(), format!("{pre:.2}")));
    }
    for (k, first, max, sum, n) in EXTRA.lock().unwrap().iter() {
        fields.push((k.clone(), format!("{first:.2}")));
        if *n > 1 {
            fields.push((format!("{k}_count"), n.to_string()));
            fields.push((format!("{k}_mean"), format!("{:.2}", sum / *n as f64)));
            fields.push((format!("{k}_max"), format!("{max:.2}")));
        }
    }
    let body = fields.iter().map(|(k, v)| format!("  \"{k}\": {v}")).collect::<Vec<_>>().join(",\n");
    let json = format!("{{\n{body}\n}}\n");
    match &config().out {
        Some(p) => {
            let _ = std::fs::write(p, json);
        }
        None => {
            peekmd_win::sys::attach_parent_console();
            print!("{json}");
        }
    }
}

static FIRST_PAINT: std::sync::Mutex<Option<(f64, f64)>> = std::sync::Mutex::new(None);
static VISIBLE_BITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// gpui calls this when the window stops being cloaked (it is on screen from then on).
pub fn on_reveal() {
    let ms = peekmd_win::sys::ms_since_process_start();
    VISIBLE_BITS.store(ms.to_bits(), std::sync::atomic::Ordering::Release);
}

pub fn visible_ms() -> Option<f64> {
    let b = VISIBLE_BITS.load(std::sync::atomic::Ordering::Acquire);
    (b != 0).then(|| f64::from_bits(b))
}

/// First frame with the document painted. Returns true in startup-bench mode: the caller
/// then waits for the window to be shown and calls `write_startup`.
pub fn first_paint() -> bool {
    let cfg = config();
    if !cfg.startup {
        return false;
    }
    *FIRST_PAINT.lock().unwrap() = Some((peekmd_win::sys::ms_since_process_start(), since_main()));
    cfg.typing == 0
}

pub fn write_startup() {
    let (ms, main) = FIRST_PAINT.lock().unwrap().unwrap_or((0.0, 0.0));
    let mut f = vec![
        ("first_paint_ms_since_process_start".into(), format!("{ms:.2}")),
        ("first_paint_ms_since_main".into(), format!("{main:.2}")),
    ];
    if let Some(v) = visible_ms() {
        f.push(("visible_ms_since_process_start".into(), format!("{v:.2}")));
    }
    write_json(f);
}

/// Start the typing benchmark thread; `done` is called (on that thread) when finished.
pub fn start_typing(done: impl FnOnce() + Send + 'static) {
    let n = config().typing;
    if n == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let chars: Vec<u16> = "the quick brown fox jumps over the lazy dog ".encode_utf16().collect();
        for i in 0..n {
            *KEY_SENT.lock().unwrap() = Some(Instant::now());
            peekmd_win::sys::send_unicode_char(chars[i % chars.len()]);
            std::thread::sleep(Duration::from_millis(60));
        }
        std::thread::sleep(Duration::from_millis(300));
        let samples = SAMPLES.lock().unwrap().clone();
        let mut a: Vec<f64> = samples.iter().map(|s| s.0).collect();
        let mut b: Vec<f64> = samples.iter().filter_map(|s| s.1).collect();
        let stats = |v: &mut Vec<f64>| -> String {
            if v.is_empty() {
                return "null".into();
            }
            v.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
            let mean = v.iter().sum::<f64>() / v.len() as f64;
            format!(
                "{{\"n\": {}, \"mean\": {:.2}, \"p50\": {:.2}, \"p95\": {:.2}, \"max\": {:.2}}}",
                v.len(),
                mean,
                p(0.5),
                p(0.95),
                v[v.len() - 1]
            )
        };
        write_json(vec![
            ("keys_sent".into(), n.to_string()),
            ("sendinput_to_present_ms".into(), stats(&mut b)),
            ("handler_to_present_ms".into(), stats(&mut a)),
        ]);
        done();
    });
}
