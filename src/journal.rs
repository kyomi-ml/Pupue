//! Lightweight durable session journal and the --history / --replay commands.
//!
//! Each run that reaches startup writes one aggregate JSON document under
//! reports/sessions. No screenshots, window titles or key presses are stored.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{json, Map, Value};

pub const KIND: &str = "pupue-session-1";

pub fn folder() -> PathBuf {
    crate::diagnostics::report_folder().join("sessions")
}

fn stamp_name() -> String {
    Local::now().format("%Y%m%d-%H%M%S-%6f").to_string()
}

fn json_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("session-") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    files.reverse();
    files
}

/// Persist a completed (or interrupted) session summary. Returns the path.
pub fn save_summary(snapshot: &Value) -> Option<PathBuf> {
    let folder = folder();
    if fs::create_dir_all(&folder).is_err() {
        return None;
    }
    let mut doc = snapshot.as_object().cloned().unwrap_or_else(Map::new);
    doc.insert("kind".into(), json!(KIND));
    doc.insert(
        "saved_at".into(),
        json!(Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false)),
    );
    doc.insert("pupue_version".into(), json!(crate::VERSION));
    let file = folder.join(format!("session-{}.json", stamp_name()));
    let text = serde_json::to_string_pretty(&Value::Object(doc)).ok()? + "\n";
    fs::write(&file, text).ok()?;
    Some(file)
}

pub fn files() -> Vec<PathBuf> {
    json_files(&folder())
}

fn summary_line(file: &Path, doc: &Value) -> String {
    let saved = doc.get("saved_at").and_then(Value::as_str).unwrap_or("");
    let session = doc.get("session").and_then(Value::as_str).unwrap_or("—");
    let frames = doc.get("frames").and_then(Value::as_u64).unwrap_or(0);
    let errors = doc.get("errors").and_then(Value::as_u64).unwrap_or(0);
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("?");
    format!("{name} | {saved} | {session} | кадров {frames} | ошибок {errors}")
}

fn resolve(source: &str) -> Option<PathBuf> {
    let direct = Path::new(source);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let folder = folder();
    for candidate in [
        folder.join(source),
        folder.join(format!("session-{source}.json")),
        folder.join(format!("session-{source}")),
    ] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// --history (None) lists sessions; --replay prints the selected (or latest)
/// aggregate JSON. Returns the process exit code.
pub fn show(replay: Option<&str>) -> i32 {
    let files = files();
    match replay {
        None => {
            if files.is_empty() {
                println!("No recorded sessions yet.");
                return 0;
            }
            println!("Recorded sessions ({}):", files.len());
            for file in files.into_iter().take(50) {
                let doc = fs::read(&file)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .unwrap_or(Value::Null);
                println!("  {}", summary_line(&file, &doc));
            }
            0
        }
        Some(request) => {
            let path = if request == "latest" {
                files.first().cloned()
            } else {
                resolve(request)
            };
            let Some(path) = path else {
                eprintln!("Session not found: {request}");
                return 1;
            };
            match fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                Some(doc) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into())
                    );
                    0
                }
                None => {
                    eprintln!("Cannot read session: {}", path.display());
                    1
                }
            }
        }
    }
}

/// Latest aggregate snapshot for doctor use.
pub fn latest() -> Option<(PathBuf, Value)> {
    let path = files().into_iter().next()?;
    let doc = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())?;
    Some((path, doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_latest_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let old = std::env::var_os("PUPUE_DATA_DIR");
        std::env::set_var("PUPUE_DATA_DIR", dir.path());
        let path = save_summary(&json!({"session": "Активен", "frames": 3, "errors": 0})).unwrap();
        assert!(path.is_file());
        let (_p, doc) = latest().unwrap();
        assert_eq!(doc["kind"], KIND);
        match old {
            Some(v) => std::env::set_var("PUPUE_DATA_DIR", v),
            None => std::env::remove_var("PUPUE_DATA_DIR"),
        }
    }
}
