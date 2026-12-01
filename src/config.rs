//! Persistent user settings + recent files/folders, stored as JSON in the
//! platform config dir (see `config_path`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_RECENT: usize = 15;
pub const DEFAULT_FONT_SIZE: f32 = 16.0;
pub const MIN_FONT_SIZE: f32 = 9.0;
pub const MAX_FONT_SIZE: f32 = 40.0;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
}

/// A system font picked by the user. We remember the file path so we don't
/// have to scan all system fonts on every startup.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct FontChoice {
    pub family: String,
    pub path: PathBuf,
    pub index: u32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct RecentEntry {
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeChoice,
    pub font_size: f32,
    pub body_font: Option<FontChoice>,
    pub mono_font: Option<FontChoice>,
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub show_hidden: bool,
    /// Rendered markdown fills the window width (true) or uses `reading_width`.
    pub fit_width: bool,
    /// Max width of rendered markdown (px) when `fit_width` is off.
    pub reading_width: f32,
    /// Wrap long lines in the editor/plain-text view and text in table cells.
    pub word_wrap: bool,
    pub recent: Vec<RecentEntry>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Dark,
            font_size: DEFAULT_FONT_SIZE,
            body_font: None,
            mono_font: None,
            sidebar_visible: true,
            sidebar_width: 240.0,
            show_hidden: false,
            fit_width: true,
            reading_width: 860.0,
            word_wrap: true,
            recent: Vec::new(),
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "mdview").map(|d| d.config_dir().join("config.json"))
}

/// Panic reports are appended here (see `main.rs`).
pub fn crash_log_path() -> Option<PathBuf> {
    config_path().map(|p| p.with_file_name("crash.log"))
}

/// Where settings lived before the app was renamed from "mdviewer" to "mdview".
fn legacy_config_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "mdviewer").map(|d| d.config_dir().join("config.json"))
}

impl Config {
    /// Load settings. The second value is a warning for the user, set when the
    /// config file was unreadable (it is moved aside, not overwritten).
    pub fn load() -> (Self, Option<String>) {
        let Some(path) = config_path() else {
            return (Self::default(), None);
        };
        // One-time migration: fall back to the pre-rename config file.
        let path = match legacy_config_path() {
            Some(old) if !path.exists() && old.exists() => old,
            _ => path,
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return (Self::default(), None);
        };
        match serde_json::from_str(&text) {
            Ok(cfg) => (cfg, None),
            Err(e) => {
                // Keep the broken file for inspection instead of letting the next
                // save overwrite it with defaults.
                let backup = path.with_extension("json.bad");
                let _ = std::fs::rename(&path, &backup);
                eprintln!("mdview: bad config at {}: {e}; moved to {}", path.display(), backup.display());
                (
                    Self::default(),
                    Some(format!("Settings file was corrupt and has been reset (old copy: {})", backup.display())),
                )
            }
        }
    }

    pub fn save(&self) {
        let Some(path) = config_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match serde_json::to_string_pretty(self) {
            Ok(s) => {
                // Atomic write, so a crash never leaves a half-written config.
                if let Err(e) = crate::util::atomic_write(&path, s.as_bytes()) {
                    eprintln!("mdview: could not save config: {e}");
                }
            }
            Err(e) => eprintln!("mdview: could not serialize config: {e}"),
        }
    }

    pub fn push_recent(&mut self, path: &Path, is_dir: bool) {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path = crate::util::clean_path(path);
        self.recent.retain(|r| r.path != path);
        self.recent.insert(0, RecentEntry { path, is_dir });
        self.recent.truncate(MAX_RECENT);
    }
}
