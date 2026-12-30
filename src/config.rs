//! Application configuration: persisted settings (language, dump directory, tunables).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Supported interface languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    Ru,
    En,
    Fr,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
            Lang::Fr => "fr",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code.to_ascii_lowercase().as_str() {
            "ru" | "rus" | "ru-ru" => Some(Lang::Ru),
            "en" | "eng" | "en-us" | "en-gb" => Some(Lang::En),
            "fr" | "fra" | "fr-fr" => Some(Lang::Fr),
            _ => None,
        }
    }

    /// All languages in the order they are offered on first run.
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Ru, Lang::Fr];

    /// Native display name (never translated).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
            Lang::Fr => "Français",
        }
    }

    /// Short language badge. Plain ASCII on purpose: emoji flags render as
    /// question marks in many terminal fonts.
    pub fn flag(self) -> &'static str {
        match self {
            Lang::Ru => "RU",
            Lang::En => "EN",
            Lang::Fr => "FR",
        }
    }
}

/// Persisted user configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `null` until the user picks a language on first run.
    pub lang: Option<Lang>,
    /// Directory where `.mfdp` dumps are written by default.
    pub dump_dir: String,
    /// I/O chunk size (MiB) used when streaming memory.
    pub chunk_mb: u32,
    /// Maximum number of pattern matches kept in memory.
    pub max_matches: usize,
    /// Log level: `debug`, `info`, `warn`, `error`.
    pub log_level: String,
    /// Enable UI animations (spinners, transitions).
    pub animations: bool,
    /// Version of the config schema (for migrations).
    pub version: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: None,
            dump_dir: default_dump_dir().to_string_lossy().into_owned(),
            chunk_mb: 4,
            max_matches: 5_000,
            log_level: "info".into(),
            animations: true,
            version: 1,
        }
    }
}

/// Per-user configuration directory, cross-platform.
pub fn config_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
            .join("Library")
            .join("Application Support")
    } else {
        std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
            })
    };
    base.join("memforge")
}

/// Default directory for generated dumps.
pub fn default_dump_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("Documents")
    } else {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
    };
    base.join("MemForge Dumps")
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

impl Config {
    /// Load configuration from disk, falling back to defaults when missing/broken.
    pub fn load() -> Self {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Persist configuration; missing parent directories are created.
    pub fn save(&self) -> anyhow::Result<()> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        fs::write(&path, text)?;
        Ok(())
    }

    /// Ensure the dump directory exists.
    pub fn ensure_dump_dir(&self) -> std::io::Result<PathBuf> {
        let p = PathBuf::from(&self.dump_dir);
        fs::create_dir_all(&p)?;
        Ok(p)
    }

    pub fn chunk_bytes(&self) -> usize {
        self.chunk_mb.clamp(1, 64) as usize * 1024 * 1024
    }
}
