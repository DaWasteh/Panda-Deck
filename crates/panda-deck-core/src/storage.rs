use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::model::{AppConfig, Profile};
use crate::preset::create_default_config;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Resolves the Panda Deck configuration directory (`PANDA_DECK_CONFIG_DIR` or `~/.config/panda-deck`).
pub fn resolve_config_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("PANDA_DECK_CONFIG_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("panda-deck");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".config").join("panda-deck");
        }
    }
    PathBuf::from(".panda-deck-config")
}

pub fn load_or_init_config(config_dir: &Path) -> Result<AppConfig, StorageError> {
    fs::create_dir_all(config_dir)?;
    let cfg_path = config_dir.join("config.json");
    if cfg_path.is_file() {
        let raw = fs::read_to_string(&cfg_path)?;
        let cfg: AppConfig = serde_json::from_str(&raw)?;
        return Ok(cfg);
    }
    let cfg = create_default_config();
    save_config(config_dir, &cfg)?;
    Ok(cfg)
}

pub fn save_config(config_dir: &Path, cfg: &AppConfig) -> Result<(), StorageError> {
    fs::create_dir_all(config_dir)?;
    let cfg_path = config_dir.join("config.json");
    let raw = serde_json::to_string_pretty(cfg)?;
    fs::write(cfg_path, raw)?;
    Ok(())
}

pub fn export_profile_json(profile: &Profile, target_path: &Path) -> Result<(), StorageError> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let raw = serde_json::to_string_pretty(profile)?;
    fs::write(target_path, raw)?;
    Ok(())
}

pub fn import_profile_json(source_path: &Path) -> Result<Profile, StorageError> {
    let raw = fs::read_to_string(source_path)?;
    let profile: Profile = serde_json::from_str(&raw)?;
    Ok(profile)
}
