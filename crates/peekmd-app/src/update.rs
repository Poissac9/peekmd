//! Auto-update from GitHub releases.
//!
//! A first check runs 30 s after start, then every 2 hours (setting `auto_update`). A newer
//! release's `peekmd.exe` is downloaded in the background to `%LOCALAPPDATA%\PeekMD\update`;
//! only then does the window offer it ("Restart" / "Later"). Restart swaps the files the way
//! Windows allows for a running program: the running exe is renamed aside, the new one takes
//! its name, and it starts with the session restored. The renamed file is removed on the
//! next start. Nothing runs, and nothing is sent, when `auto_update = false`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const REPO: &str = "Poissac9/peekmd";
pub const ASSET: &str = "peekmd.exe";
pub const FIRST_CHECK: Duration = Duration::from_secs(30);
pub const EVERY: Duration = Duration::from_secs(2 * 60 * 60);

/// One checker per process, however many windows are open.
pub static CHECKER: AtomicBool = AtomicBool::new(false);

/// A downloaded update, ready to install.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: String,
    pub important: bool,
    pub exe: PathBuf,
}

fn feed_url() -> String {
    // PEEKMD_UPDATE_FEED points the check at another release feed (a file:// URL in tests)
    std::env::var("PEEKMD_UPDATE_FEED").unwrap_or_else(|_| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        // the query defeats the WinINet cache, so a new release is seen at once
        format!("https://api.github.com/repos/{REPO}/releases/latest?t={t}")
    })
}

fn update_dir() -> PathBuf {
    crate::settings::state_dir().join("update")
}

/// Blocking: look for a newer release and download it. `Ok(None)` = up to date.
pub fn check() -> Result<Option<Ready>, String> {
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let feed = dir.join("latest.json");
    peekmd_win::net::download(&feed_url(), &feed).map_err(|e| format!("Couldn't reach GitHub: {}", e.trim()))?;
    let json = std::fs::read_to_string(&feed).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&feed);
    let rel = peekmd_web::release::parse_latest(&json, ASSET)?;
    if !peekmd_web::release::is_newer(&rel.version, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let exe = dir.join(format!("peekmd-{}.exe", rel.version));
    if !exe.metadata().is_ok_and(|m| m.len() > 100_000) {
        let part = dir.join(format!("peekmd-{}.part", rel.version));
        peekmd_win::net::download(&rel.asset_url, &part).map_err(|e| format!("Update download failed: {}", e.trim()))?;
        let ok = std::fs::read(&part).is_ok_and(|b| b.len() > 100_000 && b.starts_with(b"MZ"));
        if !ok {
            let _ = std::fs::remove_file(&part);
            return Err("The downloaded update isn't a Windows program".into());
        }
        std::fs::rename(&part, &exe).map_err(|e| e.to_string())?;
    }
    // older downloads are no longer needed
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for f in rd.flatten() {
            if f.path() != exe {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    Ok(Some(Ready { version: rel.version, important: rel.important, exe }))
}

/// Put the new exe in place of the running one and start it. The caller quits afterwards.
pub fn install_and_restart(new_exe: &Path) -> Result<(), String> {
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let aside = free_aside(&cur)?;
    std::fs::rename(&cur, &aside).map_err(|e| format!("Couldn't replace PeekMD: {e}"))?;
    if let Err(e) = std::fs::copy(new_exe, &cur) {
        let _ = std::fs::rename(&aside, &cur);
        return Err(format!("Couldn't install the update: {e}"));
    }
    let _ = std::fs::remove_file(new_exe);
    std::process::Command::new(&cur).arg("--new-instance").spawn().map_err(|e| format!("Installed; start PeekMD again ({e})"))?;
    Ok(())
}

/// A name to move the running exe to: `peekmd.old.exe`, or `peekmd.prev.exe` when the old
/// one is still in use by another running copy.
fn free_aside(cur: &Path) -> Result<PathBuf, String> {
    for name in ["peekmd.old.exe", "peekmd.prev.exe"] {
        let p = cur.with_file_name(name);
        if !p.exists() || std::fs::remove_file(&p).is_ok() {
            return Ok(p);
        }
    }
    Err("An older PeekMD is still running; close it and try again".into())
}

/// Remove the exe a previous update moved aside (fails quietly while it still runs).
pub fn clean_up() {
    if let Ok(cur) = std::env::current_exe() {
        for name in ["peekmd.old.exe", "peekmd.prev.exe"] {
            let p = cur.with_file_name(name);
            if p.exists() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// Start the periodic check for this process (first window only).
pub fn should_start(auto_update: bool) -> bool {
    auto_update && std::env::var_os("PEEKMD_NO_UPDATE").is_none() && !CHECKER.swap(true, Ordering::SeqCst)
}
