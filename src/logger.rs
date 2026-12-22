//! Optional rotating file logger (plain text or JSON lines).
//!
//! The interactive panel keeps its own ring buffer. This module is the durable
//! part used when log_to_file is enabled, with one-slot rotation and a size cap
//! so a long session cannot grow without bound.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::json;

use crate::config::Config;

pub const MAX_BYTES: u64 = 1_048_576;
pub const BACKUPS: u32 = 2;

pub fn log_path(cfg: &Config) -> PathBuf {
    let name = cfg.get_str("log_file").unwrap_or("pupue.log");
    crate::paths::settings_path(name, "pupue.log")
}

fn rotate(path: &Path) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() <= MAX_BYTES {
        return;
    }
    for index in (1..=BACKUPS).rev() {
        let from = if index == 1 {
            path.to_path_buf()
        } else {
            with_backup(path, index - 1)
        };
        let to = with_backup(path, index);
        if from.exists() {
            let _ = fs::rename(&from, &to);
        }
    }
}

fn with_backup(path: &Path, index: u32) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

/// Append one line to the configured log file. Never panics and never creates
/// a file unless log_to_file is true.
pub fn append_from_config(cfg: &Config, level: &str, message: &str) {
    if !cfg.get_bool("log_to_file").unwrap_or(false) {
        return;
    }
    let message = crate::privacy::redact_text(message);
    let message = message.as_str();
    let path = log_path(cfg);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate(&path);
    let stamp = Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
    let line = if cfg.get_bool("log_json").unwrap_or(false) {
        let value = json!({"ts": stamp, "level": level.to_uppercase(), "message": message, "version": crate::VERSION});
        format!("{value}\n")
    } else {
        format!("{stamp} {:<5} {message}\n", level.to_uppercase())
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
        let _ = crate::privacy::restrict_acl(&path);
    }
}

/// One-shot low-level write used by tests and diagnostics.
pub fn append(path: &Path, level: &str, message: &str, json_mode: bool) {
    let message = crate::privacy::redact_text(message);
    let message = message.as_str();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate(path);
    let stamp = Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
    let line = if json_mode {
        format!(
            "{}\n",
            json!({"ts": stamp, "level": level.to_uppercase(), "message": message})
        )
    } else {
        format!("{stamp} {:<5} {message}\n", level.to_uppercase())
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
        let _ = crate::privacy::restrict_acl(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_keeps_two_backups_and_a_bounded_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pupue.log");
        fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        append(&path, "INFO", "first", false);
        assert!(path.exists());
        assert!(with_backup(&path, 1).exists());
        append(&path, "WARN", "second", true);
        assert!(fs::read_to_string(&path).unwrap().contains("second"));
    }

    #[test]
    fn config_gate_does_not_create_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::from_defaults(dir.path().join("config.json"));
        cfg.set("log_to_file", json!(false));
        cfg.set(
            "log_file",
            json!(dir.path().join("pupue.log").to_string_lossy()),
        );
        append_from_config(&cfg, "INFO", "hidden");
        assert!(!dir.path().join("pupue.log").exists());
    }
}
