//! Ustawienia programu (motyw, ostatnie ścieżki) – `%APPDATA%\XDeltaFolderPatcher\settings.json` (Linux/macOS: `~/.config/…`).
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    /// "dark" | "light" | "" (wg systemu – domyślnie ciemny)
    pub theme: String,
    pub last_patch: String,
    pub last_root: String,
    pub last_out: String,
    pub last_modified: String,
    pub last_original: String,
    pub last_build_out: String,
}

fn config_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("XDeltaFolderPatcher"))
}

fn file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.json"))
}

pub fn load() -> Settings {
    file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(s: &Settings) {
    if let Some(f) = file() {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_string_pretty(s) {
            let _ = std::fs::write(f, j);
        }
    }
}
