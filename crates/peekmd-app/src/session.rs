//! Session restore and crash recovery.
//!
//! * `%LOCALAPPDATA%\PeekMD\session.json` lists open tabs (path, cursor, scroll) and recent files.
//! * Unsaved buffers are snapshotted to `recovery\<id>.txt` every few seconds (off the UI
//!   thread). Closing the window never loses work: the next launch restores those buffers as
//!   unsaved tabs, like Windows 11 Notepad does.

use crate::settings::state_dir;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TabState {
    pub path: Option<PathBuf>,
    /// recovery snapshot id (file name in the recovery folder), if the tab had unsaved changes
    pub recovery: Option<String>,
    pub cursor: usize,
    pub top_line: usize,
}

/// Panels and modes the user switched; `None` means "use the settings default".
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub sidebar: Option<bool>,
    pub view: Option<crate::settings::PreviewMode>,
    /// `view` was picked by the user (sessions before this flag defaulted to split view)
    pub view_chosen: bool,
    pub zen: bool,
    pub zoom: Option<f32>,
    /// address row + toolbar shown (collapsed by default)
    pub tools: bool,
    /// quick setup card dismissed
    pub setup_closed: bool,
}

/// Last window placement (logical pixels).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WindowState {
    pub maximized: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<TabState>,
    pub active: usize,
    pub recent: Vec<PathBuf>,
    pub ui: UiState,
    pub window: Option<WindowState>,
    /// view (editor / split / viewer) last used for each file, most recent first
    pub file_views: Vec<(PathBuf, crate::settings::PreviewMode)>,
    /// zoom of each file that is not at 100%, most recent first
    pub file_zooms: Vec<(PathBuf, f32)>,
}

pub fn session_path() -> PathBuf {
    state_dir().join("session.json")
}

pub fn recovery_dir() -> PathBuf {
    state_dir().join("recovery")
}

impl Session {
    pub fn load() -> Session {
        std::fs::read(session_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Write on a background thread.
    pub fn save_async(&self) {
        let s = self.clone();
        std::thread::spawn(move || s.save_blocking());
    }

    pub fn save_blocking(&self) {
        let _ = std::fs::create_dir_all(state_dir());
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = peekmd_core::document::write_atomic(&session_path(), &b);
        }
    }

    pub fn remember_view(&mut self, p: PathBuf, v: crate::settings::PreviewMode) {
        self.file_views.retain(|(q, _)| q != &p);
        self.file_views.insert(0, (p, v));
        self.file_views.truncate(500);
    }

    /// Remember a file's zoom; 100% is the default, so it just forgets the file.
    pub fn remember_zoom(&mut self, p: PathBuf, z: f32) {
        self.file_zooms.retain(|(q, _)| !crate::workspace::same_path(q, &p));
        if (z - 1.0).abs() > 0.001 {
            self.file_zooms.insert(0, (p, z));
            self.file_zooms.truncate(500);
        }
    }

    pub fn zoom_for(&self, p: &std::path::Path) -> f32 {
        self.file_zooms.iter().find(|(q, _)| crate::workspace::same_path(q, p)).map_or(1.0, |(_, z)| z.clamp(0.5, 3.0))
    }

    pub fn push_recent(&mut self, p: PathBuf) {
        self.recent.retain(|r| r != &p);
        self.recent.insert(0, p);
        self.recent.truncate(12);
    }
}

pub fn new_recovery_id() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{:x}-{:x}", t.as_millis(), std::process::id())
}

pub fn write_recovery(id: String, text: String) {
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(recovery_dir());
        let _ = peekmd_core::document::write_atomic(&recovery_dir().join(format!("{id}.txt")), text.as_bytes());
    });
}

pub fn read_recovery(id: &str) -> Option<String> {
    std::fs::read_to_string(recovery_dir().join(format!("{id}.txt"))).ok()
}

pub fn remove_recovery(id: &str) {
    let p = recovery_dir().join(format!("{id}.txt"));
    std::thread::spawn(move || {
        let _ = std::fs::remove_file(p);
    });
}
