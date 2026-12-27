//! Bounded local history for valid profile revisions.
//!
//! Every successful profile write rotates the previous valid bytes into
//! `.<name>.history/<UTC stamp>-<sha256>.json` (at most HISTORY_LIMIT files).
//! A revision can only be addressed by its full id, is re-hashed before use
//! and is re-validated (including its seal) before it may replace the profile.

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use chrono::{DateTime, NaiveDateTime, TimeDelta, Utc};
use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::config::{self, ConfigError};
use crate::integrity;

pub const HISTORY_LIMIT: usize = 20;

/// Fields whose value is never printed in a rollback preview.
pub const PRIVATE_KEYS: [&str; 3] = ["auth_key", "hid_serial", "log_file"];

// `(\d{8}T\d{12}Z)-([0-9a-f]{64})\.json` — Python's `%Y%m%dT%H%M%S%fZ` stamp
// uses exactly six fractional digits (microseconds) and a lowercase sha256.
// Early Rust builds inserted a decimal point before the fractional digits.
static REVISION_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9]{8}T[0-9]{6}\.?[0-9]{6}Z)-([0-9a-f]{64})\.json$")
        .expect("static revision regex")
});

/// One archived profile revision. `id` is the file stem; `saved_at` is UTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub id: String,
    pub saved_at: DateTime<Utc>,
    pub digest: String,
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Absolute, symlink-resolved path, also for files that do not exist yet.
///
/// Python's `Path.resolve()` (strict=False) resolves the longest existing
/// prefix and keeps the missing tail. `std::fs::canonicalize` alone fails on
/// absent profiles, so resolve the deepest existing ancestor instead.
pub fn resolve_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let absolute = lexical_normalize(&absolute);
    if let Ok(canonical) = fs::canonicalize(&absolute) {
        return strip_verbatim(canonical);
    }
    let mut ancestor = absolute.clone();
    let mut tail: Vec<OsString> = Vec::new();
    while let Some(name) = ancestor.file_name().map(|n| n.to_os_string()) {
        tail.push(name);
        if !ancestor.pop() {
            break;
        }
        if let Ok(canonical) = fs::canonicalize(&ancestor) {
            let mut out = strip_verbatim(canonical);
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
    }
    absolute
}

/// `.{profile_name}.history` next to the resolved profile path.
pub fn folder(path: &Path) -> PathBuf {
    let resolved = resolve_path(path);
    let name = resolved
        .file_name()
        .map(|n| {
            let mut value = OsString::from(".");
            value.push(n);
            value.push(".history");
            value
        })
        .unwrap_or_else(|| OsString::from(".history"));
    resolved.with_file_name(name)
}

/// True when `a` and `b` denote the same path. Windows paths compare
/// case-insensitively like `os.path.normcase`.
pub fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(windows)]
    {
        let left = a.to_string_lossy().replace('/', "\\");
        let right = b.to_string_lossy().replace('/', "\\");
        left.to_lowercase() == right.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Python equality for JSON values (1 == 1.0 == True, dict order ignored).
pub fn py_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Bool(x), Value::Number(n)) | (Value::Number(n), Value::Bool(x)) => {
            number_as_f64(n).is_some_and(|value| value == if *x { 1.0 } else { 0.0 })
        }
        (Value::Number(x), Value::Number(y)) => numbers_equal(x, y),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| py_equal(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, value)| y.get(key).is_some_and(|other| py_equal(value, other)))
        }
        _ => false,
    }
}

fn number_as_f64(number: &serde_json::Number) -> Option<f64> {
    number.as_f64().filter(|value| value.is_finite())
}

#[allow(dead_code)]
fn integer_as_f64(number: &serde_json::Number) -> Option<f64> {
    if let Some(value) = number.as_i64() {
        Some(value as f64)
    } else {
        number.as_u64().map(|value| value as f64)
    }
}

fn numbers_equal(a: &serde_json::Number, b: &serde_json::Number) -> bool {
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return x == y;
    }
    if let (Some(x), Some(y)) = (a.as_u64(), b.as_u64()) {
        return x == y;
    }
    if a.is_f64() || b.is_f64() {
        // Python compares int and float by value (1 == 1.0).
        return match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        };
    }
    false
}

/// Python truthiness of a JSON value.
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number_as_f64(number).map(|n| n != 0.0).unwrap_or(true),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn parse_stamp(stamp: &str) -> Option<DateTime<Utc>> {
    let bytes = stamp.as_bytes();
    if bytes.len() != 22 || bytes[8] != b'T' || bytes[21] != b'Z' {
        return None;
    }
    if !bytes[..8].iter().all(u8::is_ascii_digit) || !bytes[9..21].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let naive = NaiveDateTime::parse_from_str(&stamp[..15], "%Y%m%dT%H%M%S").ok()?;
    let micros: i64 = stamp[15..21].parse().ok()?;
    let utc = DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc);
    Some(utc + TimeDelta::microseconds(micros))
}

/// Archived revisions of the profile, newest first. Broken names are ignored.
pub fn revisions(path: &Path) -> Vec<Revision> {
    let directory = folder(path);
    if crate::safeio::has_reparse_component(&directory) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(captures) = REVISION_NAME.captures(name) else {
            continue;
        };
        let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let kind = metadata.file_type();
        if kind.is_symlink() || !kind.is_file() {
            continue;
        }
        let Some(saved_at) = parse_stamp(&captures[1].replace('.', "")) else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        records.push(Revision {
            id: id.to_string(),
            saved_at,
            digest: captures[2].to_string(),
        });
    }
    records.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then_with(|| b.id.cmp(&a.id)));
    records
}

/// Decode, validate and (when present) verify a profile document.
pub fn validated(content: &[u8]) -> Result<Map<String, Value>, ConfigError> {
    let data = config::decode_config(content, false)?;
    let mut normalized = config::defaults();
    normalized.extend(data.clone());
    let _ = config::validate(&mut normalized);
    if data.contains_key(integrity::SEAL_FIELD) && !integrity::check(&normalized).0 {
        return Err(ConfigError::Invalid(
            "The profile revision has an invalid seal.".to_string(),
        ));
    }
    Ok(normalized)
}

/// Record the previous valid profile while the caller owns the profile lock.
pub fn archive(path: &Path, content: &[u8]) -> Result<(), ConfigError> {
    archive_with_limit(path, content, HISTORY_LIMIT)
}

/// Same as [`archive`] with an explicit retention limit (for tests/services).
pub fn archive_with_limit(path: &Path, content: &[u8], limit: usize) -> Result<(), ConfigError> {
    let _ = validated(content)?;
    let directory = folder(path);
    if crate::safeio::has_reparse_component(&directory) {
        return Err(ConfigError::Invalid(
            "Invalid profile history directory.".into(),
        ));
    }
    fs::create_dir_all(&directory)?;
    let existing = revisions(path);
    let digest = hex::encode(Sha256::digest(content));
    if existing
        .first()
        .is_some_and(|revision| revision.digest == digest)
    {
        return Ok(());
    }
    let stamp = Utc::now().format("%Y%m%dT%H%M%S%6fZ").to_string();
    let filename = directory.join(format!("{stamp}-{digest}.json"));
    config::replace_private(&filename, content)?;
    // Keep `limit - 1` of the newest existing files, plus the one just written.
    let keep_existing = limit.saturating_sub(1);
    for old in existing.iter().skip(keep_existing) {
        // A filename alone does not establish ownership. Leave unrelated or
        // damaged documents intact when rotating older history entries.
        if selected(path, &old.id).is_ok() {
            let _ = fs::remove_file(directory.join(format!("{}.json", old.id)));
        }
    }
    Ok(())
}

/// Verify a revision id and return its exact bytes plus normalized settings.
///
/// The id must be one of our `<stamp>-<sha256>` names (no path traversal), the
/// file must not be a symlink, its bytes must match the digest in the name and
/// the document must validate (including its seal when it has one).
pub fn selected(
    path: &Path,
    revision_id: &str,
) -> Result<(Vec<u8>, Map<String, Value>), ConfigError> {
    let name = format!("{revision_id}.json");
    let Some(captures) = REVISION_NAME.captures(&name) else {
        return Err(ConfigError::Invalid(
            "Use a revision ID from --profile-history.".to_string(),
        ));
    };
    let file = folder(path).join(&name);
    if crate::safeio::has_reparse_component(&file) {
        return Err(ConfigError::Invalid(
            "The revision is outside the profile history.".to_string(),
        ));
    }
    let content = config::read_file(&file)?;
    let digest = hex::encode(Sha256::digest(&content));
    if digest != captures[2] {
        return Err(ConfigError::Invalid(
            "The revision failed its SHA-256 integrity check.".to_string(),
        ));
    }
    let checked = validated(&content)?;
    Ok((content, checked))
}

/// Describe a rollback without displaying credentials or local file paths.
///
/// Direction is current → revision (the values the user would get back),
/// e.g. `("zone", "9 → 5", None)`.
pub fn changed_settings(
    path: &Path,
    revision_id: &str,
) -> Result<Vec<(String, String, Option<String>)>, ConfigError> {
    let (_, previous) = selected(path, revision_id)?;
    let current = validated(&config::read_file(path)?)?;
    let mut changes = Vec::new();
    let mut names: Vec<&String> = config::DEFAULTS.keys().collect();
    names.sort();
    let null = Value::Null;
    for name in names {
        let before = current.get(name).unwrap_or(&null);
        let after = previous.get(name).unwrap_or(&null);
        if py_equal(before, after) {
            continue;
        }
        if PRIVATE_KEYS.contains(&name.as_str()) {
            changes.push((name.clone(), "Changed (private value)".to_string(), None));
        } else {
            let before_text = integrity::py_repr(Some(before));
            let after_text = integrity::py_repr(Some(after));
            changes.push((name.clone(), format!("{before_text} → {after_text}"), None));
        }
    }
    Ok(changes)
}

/// Atomically restore a checked revision and preserve the current good file.
pub fn restore(path: &Path, revision_id: &str) -> Result<(), ConfigError> {
    let path = resolve_path(path);
    let _lock = config::ProfileLock::acquire(&path)?;
    let (mut content, checked) = selected(&path, revision_id)?;
    let raw = config::read_existing(&path)?;
    if raw.as_deref() == Some(content.as_slice()) {
        return Ok(());
    }
    let mut protect = raw.as_deref().is_none_or(config::is_protected);
    let mut previous = raw.as_deref();
    if let Some(bytes) = previous {
        if protect {
            config::decode_config(bytes, false)?;
        }
        if validated(bytes).is_err() {
            // Damage can obscure the original protection mode. Fail closed.
            protect = true;
            crate::recovery::archive_damaged(&path, bytes)?;
            previous = None;
        }
    }
    if protect && !config::is_protected(&content) {
        content = config::encode_config(&checked, true)?;
        if config::decode_config(&content, false)? != checked {
            return Err(ConfigError::Invalid(
                "Could not verify protected revision.".into(),
            ));
        }
    }
    if config::read_existing(&path)? != raw {
        return Err(ConfigError::Invalid(
            "Profile changed during restore.".into(),
        ));
    }
    config::write_profile(&path, &content, previous)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restore_protects_key_even_if_primary_seal_is_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let old = crate::integrity::seal(&config::defaults());
        archive(&path, &config::encode_config(&old, false).unwrap()).unwrap();
        let id = revisions(&path)[0].id.clone();
        let mut current = old.clone();
        current.insert(crate::integrity::SEAL_FIELD.into(), json!("invalid"));
        fs::write(&path, config::encode_config(&current, true).unwrap()).unwrap();
        restore(&path, &id).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(config::is_protected(&bytes));
        assert_eq!(config::decode_config(&bytes, false).unwrap(), old);
    }

    #[test]
    fn revision_names_parse_and_sort_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("config.json");
        fs::write(&profile, b"{}").unwrap();
        let folder = folder(&profile);
        assert_eq!(
            folder,
            resolve_path(dir.path()).join(".config.json.history")
        );
        fs::create_dir_all(&folder).unwrap();
        let old = format!("20240101T010203000001Z-{}.json", "a".repeat(64));
        let new = format!("20240102T010203000001Z-{}.json", "b".repeat(64));
        fs::write(folder.join(&old), b"{}").unwrap();
        fs::write(folder.join(&new), b"{}").unwrap();
        fs::write(folder.join("not-a-revision.json"), b"{}").unwrap();
        let found = revisions(&profile);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].id, new.trim_end_matches(".json"));
        assert_eq!(found[1].id, old.trim_end_matches(".json"));
        assert_eq!(found[0].digest, "b".repeat(64));
        assert_eq!(
            found[0].saved_at.to_rfc3339(),
            "2024-01-02T01:02:03.000001+00:00"
        );
    }

    #[test]
    fn archive_reads_both_stamp_formats_and_rotates_new_writes() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("config.json");
        let folder = folder(&profile);
        fs::create_dir_all(&folder).unwrap();
        let raw = b"{}";
        let digest = hex::encode(Sha256::digest(raw));
        for stamp in ["20240101T010203000001Z", "20240101T010203.000002Z"] {
            fs::write(folder.join(format!("{stamp}-{digest}.json")), raw).unwrap();
        }
        let old = revisions(&profile);
        assert_eq!(old.len(), 2);
        assert!(old[0].saved_at > old[1].saved_at);
        assert_eq!(selected(&profile, &old[0].id).unwrap().0, raw);
        for i in 0..=HISTORY_LIMIT {
            let content = serde_json::to_vec(&json!({"zone": i + 1})).unwrap();
            archive(&profile, &content).unwrap();
        }
        let found = revisions(&profile);
        assert_eq!(found.len(), HISTORY_LIMIT);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), HISTORY_LIMIT);
        assert!(found.iter().all(|r| !r.id.contains('.')));
        assert_eq!(
            selected(&profile, &found[0].id).unwrap().1["zone"],
            HISTORY_LIMIT + 1
        );
    }

    #[test]
    fn rotation_ignores_forged_and_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("config.json");
        let folder = folder(&profile);
        fs::create_dir_all(&folder).unwrap();
        let forged = folder.join(format!("20240102T010203.000001Z-{}.json", "a".repeat(64)));
        let other = folder.join("notes.txt");
        fs::write(&forged, b"{}").unwrap();
        fs::write(&other, b"test").unwrap();
        archive_with_limit(&profile, b"{}", 1).unwrap();
        assert_eq!(fs::read(forged).unwrap(), b"{}");
        assert_eq!(fs::read(other).unwrap(), b"test");
    }

    #[test]
    fn resolve_path_handles_missing_tail_and_parent_components() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("a").join("b").join("config.json");
        let resolved = resolve_path(&missing);
        assert!(resolved.is_absolute());
        assert!(resolved.ends_with(Path::new("config.json")));
        assert!(!resolved.to_string_lossy().starts_with(r"\\?\"));
        let with_parent = dir.path().join("x").join("..").join("config.json");
        let resolved_parent = resolve_path(&with_parent);
        assert_eq!(
            resolved_parent.parent(),
            Some(resolve_path(dir.path()).as_path())
        );
    }

    #[test]
    fn python_equality_and_truthiness() {
        assert!(py_equal(&json!(1), &json!(1.0)));
        assert!(py_equal(&json!(true), &json!(1)));
        assert!(py_equal(&json!({"a": 1, "b": 2}), &json!({"b": 2, "a": 1})));
        assert!(!py_equal(&json!(1), &json!("1")));
        assert!(!py_truthy(&json!(0)));
        assert!(py_truthy(&json!("false")));
        assert!(!py_truthy(&json!("")));
    }
}
