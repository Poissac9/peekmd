//! peekbench — time "launch → visible top-level window whose title contains X" for any editor,
//! then read that process's peak working set and close it.
//!
//!   peekbench --title sample.md --runs 10 -- C:\path\peekmd.exe C:\data\sample.md
//!
//! This is an external, editor-agnostic measurement (it can't see when text is painted, only
//! when the window exists, is visible and has its final title). PeekMD's own
//! `--bench-startup` measures the first painted frame from the inside; BENCHMARKS.md reports both.

#[cfg(windows)]
mod imp {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    };
    use windows::core::BOOL;

    struct Find {
        needle: String,
        found: Option<(HWND, u32)>,
    }

    unsafe extern "system" fn enum_cb(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let f = &mut *(l.0 as *mut Find);
            if !IsWindowVisible(h).as_bool() {
                return BOOL(1);
            }
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(h, &mut buf);
            if n > 0 {
                let t = String::from_utf16_lossy(&buf[..n as usize]);
                if t.to_lowercase().contains(&f.needle) {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    f.found = Some((h, pid));
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
    }

    fn find(needle: &str) -> Option<(HWND, u32)> {
        let mut f = Find { needle: needle.to_lowercase(), found: None };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut f as *mut _ as isize));
        }
        f.found
    }

    fn peak_ws_mb(pid: u32) -> Option<f64> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
            let mut c = PROCESS_MEMORY_COUNTERS::default();
            let ok = GetProcessMemoryInfo(h, &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
            let _ = CloseHandle(h);
            ok.ok()?;
            Some(c.PeakWorkingSetSize as f64 / 1048576.0)
        }
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut title = None;
        let mut runs = 5usize;
        let mut settle_ms = 1500u64;
        let mut i = 0;
        while i < args.len() && args[i] != "--" {
            match args[i].as_str() {
                "--title" => {
                    title = args.get(i + 1).cloned();
                    i += 1;
                }
                "--runs" => {
                    runs = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(5);
                    i += 1;
                }
                "--settle" => {
                    settle_ms = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(1500);
                    i += 1;
                }
                _ => {}
            }
            i += 1;
        }
        let cmd = &args[(i + 1).min(args.len())..];
        let (Some(title), Some(exe)) = (title, cmd.first()) else {
            eprintln!("usage: peekbench --title TEXT [--runs N] [--settle MS] -- EXE [ARGS...]");
            std::process::exit(2);
        };
        if find(&title).is_some() {
            eprintln!("a window titled *{title}* is already open; close it first");
            std::process::exit(1);
        }
        let mut times = Vec::new();
        let mut mems = Vec::new();
        for r in 0..runs {
            let t0 = Instant::now();
            let mut child = match std::process::Command::new(exe).args(&cmd[1..]).spawn() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("spawn failed: {e}");
                    std::process::exit(1);
                }
            };
            let found = loop {
                if let Some(w) = find(&title) {
                    break Some(w);
                }
                if t0.elapsed() > Duration::from_secs(20) {
                    break None;
                }
                std::thread::sleep(Duration::from_micros(500));
            };
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let Some((hwnd, pid)) = found else {
                eprintln!("run {r}: no window within 20 s");
                let _ = child.kill();
                continue;
            };
            std::thread::sleep(Duration::from_millis(settle_ms));
            let mem = peak_ws_mb(pid).unwrap_or(f64::NAN);
            println!("run {r}: window {ms:.1} ms, peak working set {mem:.1} MB (pid {pid})");
            times.push(ms);
            mems.push(mem);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let t = Instant::now();
            while find(&title).is_some() && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.wait();
            std::thread::sleep(Duration::from_millis(400));
        }
        if times.is_empty() {
            return;
        }
        let mut s = times.clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut m = mems.clone();
        m.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "SUMMARY first(run0) {:.1} ms | median {:.1} | mean {:.1} | min {:.1} | max {:.1} | peak WS median {:.1} MB",
            times[0],
            s[s.len() / 2],
            s.iter().sum::<f64>() / s.len() as f64,
            s[0],
            s[s.len() - 1],
            m[m.len() / 2]
        );
    }
}

fn main() {
    #[cfg(windows)]
    imp::main();
}
