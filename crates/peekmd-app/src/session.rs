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
    /// viewer scroll position as a fractional source line (Markdown tabs)
    #[serde(default)]
    pub view_line: Option<f64>,
    /// the other end of the editor selection (`cursor` is where the caret is)
    #[serde(default)]
    pub anchor: Option<usize>,
    /// the viewer's text selection
    #[serde(default)]
    pub view_sel: Option<ViewSel>,
}

/// A text selection in the viewer: (block, unit, byte) for its anchor and its head.
pub type ViewSel = [usize; 6];

/// Where the reader was in a file, so it reopens at the same spot.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FilePlace {
    pub path: PathBuf,
    pub cursor: usize,
    pub top_line: usize,
    pub view_line: Option<f64>,
    /// selected text: the editor selection's other end, and the viewer selection
    pub anchor: Option<usize>,
    pub view_sel: Option<ViewSel>,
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
    /// update version the user chose "Later" for; it is not offered again
    pub skipped_update: Option<String>,
    pub tabs: Vec<TabState>,
    pub active: usize,
    pub recent: Vec<PathBuf>,
    pub ui: UiState,
    pub window: Option<WindowState>,
    /// view (editor / split / viewer) last used for each file, most recent first
    pub file_views: Vec<(PathBuf, crate::settings::PreviewMode)>,
    /// zoom of each file that is not at 100%, most recent first
    pub file_zooms: Vec<(PathBuf, f32)>,
    /// editor share of the split view for each file not at 50%, most recent first
    pub file_splits: Vec<(PathBuf, f32)>,
    /// caret and scroll position of each file, most recent first
    pub file_places: Vec<FilePlace>,
    /// word wrap set for a file, most recent first
    pub file_wraps: Vec<(PathBuf, bool)>,
    /// sidebar shown or hidden for a file, most recent first
    pub file_sidebars: Vec<(PathBuf, bool)>,
}

/// Set a per-file on/off choice (one entry per file, most recent first).
pub fn remember_flag(list: &mut Vec<(PathBuf, bool)>, p: PathBuf, on: bool) {
    list.retain(|(q, _)| !crate::workspace::same_path(q, &p));
    list.insert(0, (p, on));
    list.truncate(500);
}

/// A file's on/off choice, if it has one.
pub fn flag_for(list: &[(PathBuf, bool)], p: &std::path::Path) -> Option<bool> {
    list.iter().find(|(q, _)| crate::workspace::same_path(q, p)).map(|(_, on)| *on)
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

    /// Remember a file's split (editor share of the width); 50% is the default.
    pub fn remember_split(&mut self, p: PathBuf, r: f32) {
        self.file_splits.retain(|(q, _)| !crate::workspace::same_path(q, &p));
        if (r - 0.5).abs() > 0.005 {
            self.file_splits.insert(0, (p, r));
            self.file_splits.truncate(500);
        }
    }

    pub fn split_for(&self, p: &std::path::Path) -> f32 {
        self.file_splits.iter().find(|(q, _)| crate::workspace::same_path(q, p)).map_or(0.5, |(_, r)| r.clamp(0.2, 0.8))
    }

    pub fn remember_place(&mut self, place: FilePlace) {
        self.file_places.retain(|q| !crate::workspace::same_path(&q.path, &place.path));
        self.file_places.insert(0, place);
        self.file_places.truncate(500);
    }

    pub fn place_for(&self, p: &std::path::Path) -> Option<&FilePlace> {
        self.file_places.iter().find(|q| crate::workspace::same_path(&q.path, p))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_file_memory() {
        let mut s = Session::default();
        let a = PathBuf::from(r"C:\Docs\A.md");
        let a_other_case = PathBuf::from(r"c:\docs\a.md");
        let b = PathBuf::from(r"C:\Docs\B.md");

        // zoom and split: only non-default values are stored, per file, case-insensitively
        s.remember_zoom(a.clone(), 1.3);
        assert_eq!(s.zoom_for(&a_other_case), 1.3);
        assert_eq!(s.zoom_for(&b), 1.0);
        s.remember_zoom(a.clone(), 1.0);
        assert!(s.file_zooms.is_empty());
        s.remember_split(a.clone(), 0.3);
        assert_eq!(s.split_for(&a), 0.3);
        assert_eq!(s.split_for(&b), 0.5);
        s.remember_split(a.clone(), 0.5);
        assert!(s.file_splits.is_empty());

        // place: one entry per file, most recent first
        s.remember_place(FilePlace { path: a.clone(), cursor: 5, top_line: 2, view_line: Some(40.5), anchor: None, view_sel: None });
        s.remember_place(FilePlace { path: b.clone(), cursor: 1, top_line: 0, view_line: None, anchor: None, view_sel: None });
        s.remember_place(FilePlace { path: a_other_case.clone(), cursor: 9, top_line: 3, view_line: Some(41.0), anchor: None, view_sel: None });
        assert_eq!(s.file_places.len(), 2);
        assert_eq!(s.place_for(&a).map(|p| p.cursor), Some(9));
        assert!(same_path_test(&s.file_places[0].path, &a));

        // survives a save/load round trip, and old sessions without the fields still load
        let json = serde_json::to_string(&s).unwrap();
        let back: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(back.place_for(&a).and_then(|p| p.view_line), Some(41.0));
        let old: Session = serde_json::from_str(r#"{"tabs":[{"path":null,"recovery":null,"cursor":0,"top_line":0}]}"#).unwrap();
        assert!(old.file_places.is_empty() && old.tabs[0].view_line.is_none());

        // word wrap and sidebar: one choice per file
        remember_flag(&mut s.file_wraps, a.clone(), false);
        remember_flag(&mut s.file_wraps, a_other_case.clone(), true);
        assert_eq!(s.file_wraps.len(), 1);
        assert_eq!(flag_for(&s.file_wraps, &a), Some(true));
        assert_eq!(flag_for(&s.file_wraps, &b), None);
    }

    fn same_path_test(x: &std::path::Path, y: &std::path::Path) -> bool {
        crate::workspace::same_path(x, y)
    }
}
