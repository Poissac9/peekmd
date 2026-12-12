//! `%APPDATA%\PeekMD\settings.toml` — one file, hot-reloaded while the app runs.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSetting {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PreviewMode {
    Editor,
    #[default]
    Split,
    Preview,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeSetting,
    pub font_family: String,
    pub font_size: f32,
    pub ui_font_family: String,
    pub word_wrap: bool,
    pub line_numbers: bool,
    pub tab_size: u8,
    pub insert_spaces: bool,
    /// How Markdown files open: "editor", "split" or "preview".
    pub markdown_view: PreviewMode,
    pub sync_scroll: bool,
    pub sidebar: bool,
    /// Files this big (MB) or bigger open as a memory-mapped, read-mostly view.
    pub large_file_mb: u64,
    /// Seconds between crash-recovery snapshots of unsaved buffers.
    pub recovery_interval_secs: u64,
    /// Also write changes to the file itself after this many seconds idle (0 = off).
    pub autosave_secs: u64,
    pub restore_session: bool,
    /// Keep the process alive (no windows) after the last window closes so the next open is
    /// instant. Off by default.
    pub stay_resident: bool,
    pub single_instance: bool,
    /// Show images that Markdown files link on the web (fetched once, cached on disk). This
    /// is PeekMD's only network use; false keeps it fully offline.
    pub remote_images: bool,
    /// Look for a new PeekMD on GitHub 30 s after start and every 2 hours, download it in the
    /// background and offer a restart. false = never contact GitHub.
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeSetting::System,
            font_family: "Cascadia Mono".into(),
            font_size: 15.0,
            ui_font_family: "Segoe UI Variable Text".into(),
            word_wrap: true,
            line_numbers: false,
            tab_size: 4,
            insert_spaces: true,
            markdown_view: PreviewMode::Preview,
            sync_scroll: true,
            sidebar: false,
            large_file_mb: 64,
            recovery_interval_secs: 3,
            autosave_secs: 0,
            restore_session: true,
            stay_resident: false,
            single_instance: true,
            remote_images: true,
            auto_update: true,
        }
    }
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("PeekMD")
}

pub fn state_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("PeekMD")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.toml")
}

impl Settings {
    /// Read settings; missing file → defaults (the file is written lazily, never on startup).
    pub fn load() -> (Settings, Option<String>) {
        match std::fs::read_to_string(settings_path()) {
            Ok(s) => match toml::from_str::<Settings>(&s) {
                Ok(st) => (st.sanitized(), None),
                Err(e) => (Settings::default(), Some(format!("settings.toml: {e}"))),
            },
            Err(_) => (Settings::default(), None),
        }
    }

    fn sanitized(mut self) -> Self {
        self.font_size = self.font_size.clamp(6.0, 72.0);
        self.tab_size = self.tab_size.clamp(1, 16);
        self.large_file_mb = self.large_file_mb.max(1);
        self.recovery_interval_secs = self.recovery_interval_secs.max(1);
        self
    }

    /// Create the settings file with documented defaults if it doesn't exist yet.
    pub fn ensure_file() -> std::io::Result<PathBuf> {
        let p = settings_path();
        if !p.exists() {
            std::fs::create_dir_all(config_dir())?;
            let body = toml::to_string_pretty(&Settings::default()).unwrap_or_default();
            let header = "# PeekMD settings. Changes apply as soon as you save this file.\n\
                          # theme = \"system\" | \"dark\" | \"light\"; markdown_view = \"editor\" | \"split\" | \"preview\"\n\n";
            std::fs::write(&p, format!("{header}{body}"))?;
        }
        Ok(p)
    }

    pub fn save(&self) {
        let s = self.clone();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(config_dir());
            if let Ok(body) = toml::to_string_pretty(&s) {
                let _ = peekmd_core::document::write_atomic(&settings_path(), body.as_bytes());
            }
        });
    }
}
