//! Lightweight durable session journal and the --history / --replay commands.
//!
//! Each run that reaches startup writes one aggregate JSON document under
//! reports/sessions. No screenshots, window titles or key presses are stored.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::safeio;
use chrono::Local;
use serde_json::{json, Map, Value};

mod retention;
pub use retention::{retention_preview, set_pinned, RetentionPlan};

pub const KIND: &str = "pupue-session-1";

pub fn folder() -> PathBuf {
    crate::diagnostics::report_folder().join("sessions")
}

fn stamp_name() -> String {
    Local::now().format("%Y%m%d-%H%M%S-%6f").to_string()
}

fn json_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    if safeio::has_reparse_component(folder) {
        return Err("Session folder redirects to another location".into());
    }
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut files: Vec<PathBuf> = entries
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("session-") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    files.reverse();
    Ok(files)
}

/// Persist a completed (or interrupted) session summary. Returns the path.
pub fn save_summary(snapshot: &Value) -> Option<PathBuf> {
    save_at(&folder(), snapshot)
}

// Keep historical files intact while suppressing retired telemetry in replay,
// the dashboard and any new copy of an earlier summary.
fn current_session(mut doc: Value) -> Value {
    if let Some(fields) = doc.as_object_mut() {
        fields.shift_remove("aim");
    }
    doc
}

fn save_at(folder: &Path, snapshot: &Value) -> Option<PathBuf> {
    if safeio::has_reparse_component(folder) || fs::create_dir_all(folder).is_err() {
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
    let sanitized = crate::privacy::redact_value(&current_session(Value::Object(doc)));
    let text = serde_json::to_string_pretty(&sanitized).ok()? + "\n";
    let mut pending = tempfile::NamedTempFile::new_in(folder).ok()?;
    pending.write_all(text.as_bytes()).ok()?;
    pending.as_file().sync_all().ok()?;
    pending.persist_noclobber(&file).ok()?;
    Some(file)
}

pub fn files() -> Vec<PathBuf> {
    json_files(&folder()).unwrap_or_default()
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
    [
        folder.join(source),
        folder.join(format!("session-{source}.json")),
        folder.join(format!("session-{source}")),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())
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
                let doc = safeio::read_small(&file)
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
            match safeio::read_small(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                Some(doc) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&current_session(doc))
                            .unwrap_or_else(|_| "{}".into())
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
    latest_checked().ok().flatten()
}

pub(crate) fn latest_checked() -> Result<Option<(PathBuf, Value)>, String> {
    latest_in(&folder())
}

fn read_session(path: &Path) -> Result<Value, String> {
    let bytes = safeio::read_small(path)?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if doc["kind"] != KIND {
        return Err("Unsupported session format".into());
    }
    Ok(current_session(doc))
}

fn latest_in(dir: &Path) -> Result<Option<(PathBuf, Value)>, String> {
    let Some(path) = json_files(dir)?.into_iter().next() else {
        return Ok(None);
    };
    let doc = read_session(&path)?;
    Ok(Some((path, doc)))
}

/// Dashboard commands accept only simple, internally minted record IDs. The
/// CLI's direct-file replay path is intentionally unavailable to the desktop.
fn session_view(dir: &Path, id: &str) -> Result<Value, String> {
    if !retention::session_name(id) || safeio::has_reparse_component(dir) {
        return Err("Invalid session ID".into());
    }
    let path = dir.join(id);
    let doc = read_session(&path)?;
    let metrics = crate::diagnostics::session_metrics(&doc);
    let stamp = doc["saved_at"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.to_rfc3339());
    let numeric_parts = |s: &str, sep: char, count: usize| {
        s.len() <= 32
            && s.split(sep).count() == count
            && s.split(sep)
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    let version = doc["pupue_version"]
        .as_str()
        .filter(|s| numeric_parts(s, '.', 3));
    let capture = doc["capture"].as_str().filter(|s| numeric_parts(s, '×', 2));
    let history = doc["fps_history"].as_array().map(|records| {
        records[records.len().saturating_sub(60)..]
            .iter()
            .map(Value::as_f64)
            .collect::<Vec<_>>()
    });
    Ok(json!({
        "id": id, "pinned": retention::pinned(&path), "saved_at": stamp,
        "version": version, "monitor": doc["monitor"].as_u64(), "capture": capture,
        "fps": doc["fps"].as_f64(), "frames": doc["frames"].as_u64(), "errors": doc["errors"].as_u64(),
        "frame_health": metrics["frame_health"], "quality": metrics["quality"],
        "fps_history": history,
        "issues": crate::diagnostics::session_issues(&doc, &metrics),
        "trend": doc.get("trend").filter(|v| crate::trend::valid(v)),
    }))
}

pub(crate) fn sessions_page(offset: usize) -> Result<Value, String> {
    sessions_in(&folder(), offset)
}

fn sessions_in(dir: &Path, offset: usize) -> Result<Value, String> {
    let files = json_files(dir)?;
    let mut skipped = 0;
    let sessions: Vec<_> = files
        .iter()
        .skip(offset)
        .take(100)
        .filter_map(|path| {
            let view = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|id| session_view(dir, id).ok());
            if view.is_none() {
                skipped += 1;
            }
            view
        })
        .collect();
    Ok(json!({"sessions": sessions, "total": files.len(), "skipped": skipped, "offset": offset}))
}

pub(crate) fn compare(id: &str, other: &str) -> Result<Value, String> {
    compare_in(&folder(), id, other)
}

fn compare_in(dir: &Path, id: &str, other: &str) -> Result<Value, String> {
    if id == other {
        return Err("Choose two different sessions".into());
    }
    let before = session_view(dir, id)?;
    let after = session_view(dir, other)?;
    let mut changed = Vec::new();
    let mut unknown = Vec::new();
    for key in ["version", "monitor", "capture"] {
        if before[key].is_null() || after[key].is_null() {
            unknown.push(key);
        } else if before[key] != after[key] {
            changed.push(key);
        }
    }
    Ok(json!({"before":before, "after":after, "changed":changed, "unknown":unknown}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_latest_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = save_at(
            dir.path(),
            &json!({"session": "Активен", "frames": 3, "errors": 0, "aim":{"frames": 11}}),
        )
        .unwrap();
        assert!(path.is_file());
        let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(written.get("aim").is_none());
        assert_eq!(written["frames"], 3);
        let (_p, doc) = latest_in(dir.path()).unwrap().unwrap();
        assert_eq!(doc["kind"], KIND);
        fs::write(&path, "broken").unwrap();
        assert!(latest_in(dir.path()).is_err());
    }

    #[test]
    fn sessions_and_comparison_validate_ids_and_show_missing_metrics() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(sessions_in(dir, 0).unwrap()["total"], 0);
        let a = "session-20261224-010101-000001.json";
        let b = "session-20261225-010101-000001.json";
        fs::write(
            dir.join(a),
            json!({
                "kind":KIND, "pupue_version":"4.1.0","capture":"5×8",
            "fps_history":[44,55,"private"],"quality":{"reconnect_attempts":2,"timeouts":7},
                "session":"private", "aim":{"frames":70,"last_error":"private"}
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(sessions_in(dir, 0).unwrap()["total"], 1);
        fs::write(
            dir.join(b),
            json!({
                "kind":KIND,"pupue_version":"4.1.1","monitor":2,"capture":"7×8","frames":0,
            })
            .to_string(),
        )
        .unwrap();
        let page = sessions_in(dir, 0).unwrap();
        assert_eq!(page["total"], 2);
        assert_eq!(page["sessions"][0]["id"], b);
        assert!(!page.to_string().contains("private"));
        let view = compare_in(dir, a, b).unwrap();
        assert_eq!(view["changed"], json!(["version", "capture"]));
        assert_eq!(view["unknown"], json!(["monitor"]));
        assert!(view["before"].get("aim").is_none());
        assert_eq!(view["before"]["issues"].as_array().unwrap().len(), 1);
        assert_eq!(view["before"]["issues"][0]["code"], "device.timeouts");
        assert_eq!(view["before"]["issues"][0]["count"], 7);
        assert!(view["before"]["frames"].is_null());
        assert_eq!(view["after"]["frames"], 0);
        assert!(compare_in(dir, a, a).is_err());
        assert!(compare_in(dir, a, "../file.json").is_err());
        fs::remove_file(dir.join(b)).unwrap();
        assert!(compare_in(dir, a, b).is_err());
    }
}
