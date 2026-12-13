//! Small system queries: time since process creation, memory counters, session id, console.

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetProcessTimes};

    fn ft(f: FILETIME) -> u64 {
        ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
    }

    /// Current time as a FILETIME (100 ns ticks since 1601).
    pub fn now_filetime() -> u64 {
        unsafe { ft(GetSystemTimePreciseAsFileTime()) }
    }

    /// When the OS created this process, as a FILETIME.
    pub fn process_creation_filetime() -> u64 {
        unsafe {
            let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_err() {
                return 0;
            }
            ft(c)
        }
    }

    /// Milliseconds since the OS created this process (includes loader time before `main`).
    pub fn ms_since_process_start() -> f64 {
        unsafe {
            let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_err() {
                return 0.0;
            }
            let now = GetSystemTimePreciseAsFileTime();
            (ft(now).saturating_sub(ft(c))) as f64 / 10_000.0
        }
    }

    #[derive(Debug, Clone, Copy, Default)]
    pub struct Mem {
        pub working_set: u64,
        pub peak_working_set: u64,
        pub private_bytes: u64,
    }

    pub fn memory() -> Mem {
        unsafe {
            let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
            let ok = GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            );
            if ok.is_err() {
                return Mem::default();
            }
            Mem { working_set: c.WorkingSetSize as u64, peak_working_set: c.PeakWorkingSetSize as u64, private_bytes: c.PrivateUsage as u64 }
        }
    }

    pub fn session_id() -> u32 {
        let mut s = 0u32;
        unsafe {
            let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut s);
        }
        s
    }

    /// Synthesize one typed character (KEYEVENTF_UNICODE) to the foreground window.
    pub fn send_unicode_char(c: u16) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
        };
        let mk = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        };
        let inputs = [mk(KEYEVENTF_UNICODE), mk(KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)];
        unsafe {
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    /// GUI-subsystem exes have no console; attach to the parent's so CLI output is visible.
    pub fn attach_parent_console() {
        unsafe {
            let _ = windows::Win32::System::Console::AttachConsole(windows::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Mem {
        pub working_set: u64,
        pub peak_working_set: u64,
        pub private_bytes: u64,
    }
    /// Outside Windows: milliseconds since the first call, which PeekMD makes at the top of
    /// `main` (so the dynamic loader's time before `main` isn't counted).
    pub fn ms_since_process_start() -> f64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
    pub fn memory() -> Mem {
        Mem::default()
    }
    pub fn session_id() -> u32 {
        0
    }
    pub fn attach_parent_console() {}
    pub fn now_filetime() -> u64 {
        0
    }
    pub fn process_creation_filetime() -> u64 {
        0
    }
    pub fn send_unicode_char(_c: u16) {}
}

pub use imp::*;

/// Windows' "Always show scrollbars" accessibility setting
/// (`HKCU\Control Panel\Accessibility\DynamicScrollbars` = 0).
#[cfg(windows)]
pub fn always_show_scrollbars() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Control Panel\Accessibility")
        .and_then(|k| k.get_u32("DynamicScrollbars"))
        .map(|v| v == 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn always_show_scrollbars() -> bool {
    false
}
