//! In-app journal (structured log lines) and persistent operation history.

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use crate::config::config_dir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Debug,
    Info,
    Ok,
    Warn,
    Error,
}

impl Level {
    pub fn tag(self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Ok => "OK",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }

    /// Lower number = less severe; used by the `log_level` filter.
    pub fn rank(self) -> u8 {
        match self {
            Level::Debug => 0,
            Level::Info => 1,
            Level::Ok => 1,
            Level::Warn => 2,
            Level::Error => 3,
        }
    }

    pub fn from_name(name: &str) -> Level {
        match name.to_ascii_lowercase().as_str() {
            "debug" => Level::Debug,
            "warn" | "warning" => Level::Warn,
            "error" => Level::Error,
            _ => Level::Info,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub ts: DateTime<Local>,
    pub level: Level,
    pub source: String,
    pub msg: String,
}

/// Ring buffer of journal entries mirrored to a log file on disk.
pub struct Journal {
    #[allow(dead_code)]
    entries: VecDeque<Entry>,
    file: Option<std::fs::File>,
    #[allow(dead_code)]
    path: PathBuf,
    min_level: Level,
    #[allow(dead_code)]
    cap: usize,
}

impl Journal {
    pub fn new() -> Self {
        let dir = config_dir().join("logs");
        let _ = fs::create_dir_all(&dir);
        let stamp = Local::now().format("%Y%m%d-%H%M%S");
        let path = dir.join(format!("session-{stamp}.log"));
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self {
            entries: VecDeque::with_capacity(256),
            file,
            path,
            min_level: Level::Info,
            cap: 5_000,
        }
    }

    pub fn set_min_level(&mut self, level: Level) {
        self.min_level = level;
    }

    pub fn log(&mut self, level: Level, source: &str, msg: impl Into<String>) {
        if level.rank() < self.min_level.rank() {
            return;
        }
        let entry = Entry {
            ts: Local::now(),
            level,
            source: source.to_string(),
            msg: msg.into(),
        };
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(
                f,
                "{} [{:<5}] [{}] {}",
                entry.ts.format("%Y-%m-%d %H:%M:%S%.3f"),
                entry.level.tag(),
                entry.source,
                entry.msg
            );
            let _ = f.flush();
        }
        if self.entries.len() >= self.cap {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    pub fn info(&mut self, source: &str, msg: impl Into<String>) {
        self.log(Level::Info, source, msg);
    }
    pub fn ok(&mut self, source: &str, msg: impl Into<String>) {
        self.log(Level::Ok, source, msg);
    }
    pub fn warn(&mut self, source: &str, msg: impl Into<String>) {
        self.log(Level::Warn, source, msg);
    }
    pub fn error(&mut self, source: &str, msg: impl Into<String>) {
        self.log(Level::Error, source, msg);
    }

    #[allow(dead_code)]
    pub fn debug(&mut self, source: &str, msg: impl Into<String>) {
        self.log(Level::Debug, source, msg);
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> + ExactSizeIterator {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

// --- operation history ----------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistItem {
    pub ts: DateTime<Local>,
    pub action: String,
    pub details: String,
    pub ok: bool,
}

/// Persisted list of past operations (JSON on disk).
pub struct History {
    items: Vec<HistItem>,
    path: PathBuf,
    #[allow(dead_code)]
    cap: usize,
}

impl History {
    pub fn load() -> Self {
        let path = config_dir().join("history.json");
        let items = fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            items,
            path,
            cap: 500,
        }
    }

    #[allow(dead_code)]
    pub fn push(&mut self, action: impl Into<String>, details: impl Into<String>, ok: bool) {
        if self.items.len() >= self.cap {
            self.items.remove(0);
        }
        self.items.push(HistItem {
            ts: Local::now(),
            action: action.into(),
            details: details.into(),
            ok,
        });
        self.save();
    }

    pub fn items(&self) -> &[HistItem] {
        &self.items
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.items) {
            let _ = fs::write(&self.path, text);
        }
    }
}

impl Default for History {
    fn default() -> Self {
        Self::load()
    }
}
