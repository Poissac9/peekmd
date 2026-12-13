//! Single instance via a per-user, per-session named pipe.
//!
//! The first process creates the pipe (`FILE_FLAG_FIRST_PIPE_INSTANCE`) and serves it on a
//! background thread. Later launches connect, write `cwd\0arg\0arg...`, and exit within a few
//! milliseconds; the running process opens the files in a new window without paying GPU/font
//! initialisation again.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Forwarded {
    pub cwd: PathBuf,
    pub args: Vec<String>,
}

impl Forwarded {
    fn encode(cwd: &std::path::Path, args: &[String]) -> Vec<u8> {
        let mut v = cwd.to_string_lossy().into_owned().into_bytes();
        for a in args {
            v.push(0);
            v.extend_from_slice(a.as_bytes());
        }
        v
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        let s = std::str::from_utf8(bytes).ok()?;
        let mut parts = s.split('\0');
        let cwd = PathBuf::from(parts.next()?);
        Some(Forwarded { cwd, args: parts.map(str::to_string).collect() })
    }
    /// Arguments resolved against the sender's working directory.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.args
            .iter()
            .filter(|a| !a.starts_with("--"))
            .map(|a| {
                let p = PathBuf::from(a);
                if p.is_absolute() { p } else { self.cwd.join(p) }
            })
            .collect()
    }
}

pub fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let session = sys::session_id();
    format!(r"\\.\pipe\PeekMD-{user}-{session}")
}

use crate::sys;

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile,
        WriteFile, FILE_FLAGS_AND_ATTRIBUTES,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::HSTRING;

    pub struct Server {
        first: HANDLE,
    }
    unsafe impl Send for Server {}

    fn create(name: &HSTRING, first: bool) -> windows::core::Result<HANDLE> {
        let mut flags = PIPE_ACCESS_INBOUND;
        if first {
            flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let h = unsafe {
            CreateNamedPipeW(
                name,
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                64 * 1024,
                0,
                None,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            Err(windows::core::Error::from_win32())
        } else {
            Ok(h)
        }
    }

    /// Become the primary instance. Fails if another process already owns the pipe.
    pub fn claim() -> Option<Server> {
        let name = HSTRING::from(pipe_name());
        create(&name, true).ok().map(|first| Server { first })
    }

    impl Server {
        /// Serve forwarded launches forever on a background thread.
        pub fn serve(self, on_message: impl Fn(Forwarded) + Send + 'static) {
            let first = self.first;
            let first_raw = first.0 as isize;
            std::thread::Builder::new()
                .name("peekmd-pipe".into())
                .spawn(move || {
                    let name = HSTRING::from(pipe_name());
                    let mut h = HANDLE(first_raw as *mut _);
                    loop {
                        let connected = unsafe { ConnectNamedPipe(h, None) };
                        let ok = connected.is_ok() || windows::core::Error::from_win32().code() == ERROR_PIPE_CONNECTED.to_hresult();
                        if ok {
                            let mut buf = Vec::new();
                            let mut chunk = [0u8; 4096];
                            loop {
                                let mut n = 0u32;
                                let r = unsafe { ReadFile(h, Some(&mut chunk), Some(&mut n), None) };
                                if r.is_err() || n == 0 {
                                    break;
                                }
                                buf.extend_from_slice(&chunk[..n as usize]);
                            }
                            if let Some(m) = Forwarded::decode(&buf) {
                                on_message(m);
                            }
                        }
                        unsafe {
                            let _ = DisconnectNamedPipe(h);
                        }
                        // reuse the same instance; if that ever fails make a new one
                        if !ok {
                            unsafe {
                                let _ = CloseHandle(h);
                            }
                            match create(&name, false) {
                                Ok(nh) => h = nh,
                                Err(_) => return,
                            }
                        }
                    }
                })
                .ok();
        }
    }

    /// Try to hand our arguments to a running instance. Returns true if it took them.
    pub fn forward(args: &[String]) -> bool {
        let name = HSTRING::from(pipe_name());
        let cwd = std::env::current_dir().unwrap_or_default();
        let msg = Forwarded::encode(&cwd, args);
        for attempt in 0..3 {
            let h = unsafe {
                CreateFileW(&name, GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
            };
            match h {
                Ok(h) => {
                    unsafe {
                        // let the running instance bring its new window to the front
                        let _ = AllowSetForegroundWindow(ASFW_ANY);
                        let mut written = 0u32;
                        let ok = WriteFile(h, Some(&msg), Some(&mut written), None).is_ok();
                        let _ = CloseHandle(h);
                        return ok;
                    }
                }
                Err(_) => {
                    // ERROR_PIPE_BUSY: the server is between clients; retry briefly
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
        }
        false
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub struct Server;
    pub fn claim() -> Option<Server> {
        Some(Server)
    }
    impl Server {
        pub fn serve(self, _on_message: impl Fn(Forwarded) + Send + 'static) {}
    }
    pub fn forward(_args: &[String]) -> bool {
        false
    }
}

pub use imp::{Server, claim, forward};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encode_decode() {
        let f = Forwarded::decode(&Forwarded::encode(std::path::Path::new(r"C:\w"), &["a.md".into(), r"D:\b.txt".into(), "--new-window".into()])).unwrap();
        assert_eq!(f.cwd, PathBuf::from(r"C:\w"));
        let p = f.paths();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], PathBuf::from(r"C:\w").join("a.md"));
    }
}
