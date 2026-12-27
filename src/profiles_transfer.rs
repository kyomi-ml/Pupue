//! Versioned portable settings exchange (port of core/profiles/transfer.py).
//! No paths, hardware identity or runtime flags are shared.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::{codec, config, hotkeys, profiles};

pub const FILENAME: &str = "Silune.settings.json";
const LEGACY_FILENAME: &str = "Pupue.settings.json";
pub const LIMIT: usize = 16 * 1024;
pub const FORMAT: &str = "pupue.settings";
pub const VERSION: i64 = 2;

pub const KEYS: [&str; 23] = [
    "ui_compact",
    "ui_mini",
    "ui_shimmer",
    "ui_resources",
    "ui_eco",
    "ui_theme",
    "ui_speed",
    "ui_order",
    "ui_color",
    "ui_stripe_width",
    "ui_glow",
    "ui_motion",
    "ui_density",
    "ui_intro",
    "monitor",
    "capture_fps",
    "zone",
    "zone_width",
    "zone_height",
    "zone_offset_x",
    "zone_offset_y",
    "gate_button",
    "toggle_key",
];

fn validate(fields: &Map<String, Value>) -> Result<(), String> {
    if fields.len() != KEYS.len() || !KEYS.iter().all(|k| fields.contains_key(*k)) {
        return Err("Unexpected portable settings".to_string());
    }
    profiles::check_fields(fields).map_err(|e| e.to_string())?;
    if fields.get("ui_mini").and_then(Value::as_bool) == Some(true)
        && fields.get("ui_compact").and_then(Value::as_bool) == Some(true)
    {
        return Err("Ambiguous display mode".to_string());
    }
    let binding = regex::Regex::new(r"^[a-zA-Z0-9_]*$").expect("static regex");
    for key in ["gate_button", "toggle_key"] {
        let text = fields
            .get(key)
            .and_then(Value::as_str)
            .ok_or("Invalid binding")?;
        if !binding.is_match(text) {
            return Err("Invalid binding".to_string());
        }
        if key == "toggle_key" && !text.is_empty() && hotkeys::vk_code(text).is_none() {
            return Err("Unsupported virtual key".to_string());
        }
    }
    if matches!(
        codec::gate_kind(
            fields
                .get("gate_button")
                .and_then(Value::as_str)
                .unwrap_or(""),
            codec::GateKind::Mouse(4)
        ),
        codec::GateKind::None
    ) {
        return Err("Disabled gate cannot be shared".to_string());
    }
    Ok(())
}

fn digest(fields: &Map<String, Value>) -> String {
    // json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    let sorted: BTreeMap<&String, &Value> = fields.iter().collect();
    let text = serde_json::to_string(&sorted).unwrap_or_else(|_| "{}".into());
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

/// Extract the portable subset and validate it.
pub fn portable(data: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut fields = Map::new();
    for key in KEYS {
        fields.insert(
            key.to_string(),
            data.get(key)
                .cloned()
                .unwrap_or_else(|| config::DEFAULTS.get(key).cloned().unwrap_or(Value::Null)),
        );
    }
    validate(&fields)?;
    Ok(fields)
}

fn exchange_file(path: &Path, filename: &str) -> Result<PathBuf, String> {
    let primary = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let file = primary
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(filename);
    if primary
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new(filename)))
    {
        return Err("Settings exchange file conflicts with the active profile".to_string());
    }
    Ok(file)
}

/// Read a portable settings document next to the active profile.
pub fn read(path: &Path) -> Result<Map<String, Value>, String> {
    existing(path)?.ok_or_else(|| "No portable settings file found".to_string())
}

fn read_file(file: &Path, meta: fs::Metadata) -> Result<Map<String, Value>, String> {
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Expected a regular local settings file".to_string());
    }
    if meta.len() > LIMIT as u64 {
        return Err("Oversize settings file".to_string());
    }
    let raw = crate::safeio::read_limited(file, LIMIT as u64, false)?;
    let text = String::from_utf8(raw).map_err(|_| "Unexpected settings format".to_string())?;
    decode_text(&text)
}

/// Validate exactly the same document when supplied by the UI or a file.
pub(crate) fn decode_text(text: &str) -> Result<Map<String, Value>, String> {
    if text.len() > LIMIT {
        return Err("Oversize settings file".to_string());
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value =
        serde_json::from_str(text).map_err(|_| "Unexpected settings format".to_string())?;
    let doc = value.as_object().ok_or("Unexpected settings format")?;
    let expected: std::collections::BTreeSet<&str> = ["format", "version", "settings", "sha256"]
        .into_iter()
        .collect();
    if doc.len() != 4
        || !doc.keys().all(|k| expected.contains(k.as_str()))
        || doc.get("format").and_then(Value::as_str) != Some(FORMAT)
    {
        return Err("Unexpected settings format".to_string());
    }
    let version = doc
        .get("version")
        .and_then(Value::as_i64)
        .ok_or("Unexpected settings format")?;
    if version != 1 && version != VERSION {
        return Err("Unexpected settings format".to_string());
    }
    let mut fields = doc
        .get("settings")
        .and_then(Value::as_object)
        .cloned()
        .ok_or("Unexpected settings format")?;
    if version == 1 && (fields.len() != KEYS.len() + 1 || !fields.contains_key("ai_key")) {
        return Err("Unexpected settings format".into());
    }
    let stored = doc
        .get("sha256")
        .and_then(Value::as_str)
        .ok_or("Settings checksum mismatch")?;
    if digest(&fields) != stored {
        return Err("Settings checksum mismatch".to_string());
    }
    if version == 1 {
        fields.remove("ai_key");
    }
    validate(&fields)?;
    Ok(fields)
}

/// Like read, but a missing file returns None.
pub fn existing(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    // Only absence allows fallback. Never mask a corrupt or inaccessible new export.
    for name in [FILENAME, LEGACY_FILENAME] {
        let file = exchange_file(path, name)?;
        match fs::symlink_metadata(&file) {
            Ok(meta) => return read_file(&file, meta).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(None)
}

/// Encode only the portable subset. The UI never chooses a path on the host.
pub(crate) fn encode_text(fields: &Map<String, Value>) -> Result<String, String> {
    validate(fields)?;
    let doc = json!({
        "format": FORMAT,
        "version": VERSION,
        "settings": Value::Object(fields.clone()),
        "sha256": digest(fields),
    });
    Ok(serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n")
}

/// Commit only the payload and destination version shown in the preview.
pub fn write(
    path: &Path,
    fields: &Map<String, Value>,
    previous: Option<&Map<String, Value>>,
) -> Result<(), String> {
    let raw = encode_text(fields)?.into_bytes();
    let file = exchange_file(path, FILENAME)?;
    let _lock = config::ProfileLock::acquire(&file).map_err(|e| e.to_string())?;
    let now = existing(path)?;
    if now.as_ref() != previous {
        return Err("Export destination changed".to_string());
    }
    config::replace_file(&file, &raw).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_checks_all_fields_before_removing_retired_key() {
        let v2 = portable(&config::defaults()).unwrap();
        let mut fields = v2.clone();
        fields.insert("ai_key".into(), json!(""));
        let mut doc =
            json!({"format":FORMAT,"version":1,"settings":fields,"sha256":digest(&fields)});
        assert_eq!(decode_text(&doc.to_string()).unwrap(), v2);
        doc["settings"]["ai_key"] = json!("edited");
        assert!(decode_text(&doc.to_string()).is_err());
        assert_eq!(decode_text(&encode_text(&v2).unwrap()).unwrap(), v2);
        let mut keys = KEYS;
        let mut names = profiles::FIELD_NAMES;
        names.sort_unstable();
        keys.sort_unstable();
        assert_eq!(keys, names);
    }

    #[test]
    fn new_exports_preserve_and_outweigh_legacy_settings() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("config.json");
        let legacy = dir.path().join(LEGACY_FILENAME);
        let current = dir.path().join(FILENAME);
        let fields = portable(&config::defaults()).unwrap();
        let legacy_body = encode_text(&fields).unwrap();
        assert_eq!(existing(&profile).unwrap(), None);
        fs::write(&legacy, &legacy_body).unwrap();
        assert_eq!(read(&profile).unwrap(), fields);
        let mut next = fields.clone();
        next.insert("monitor".to_string(), json!(2));
        write(&profile, &next, Some(&fields)).unwrap();
        assert_eq!(read(&profile).unwrap(), next);
        assert!(write(&profile, &next, Some(&fields)).is_err());
        assert_eq!(fs::read_to_string(&legacy).unwrap(), legacy_body);
        fs::write(&current, "{}").unwrap();
        assert!(read(&profile).is_err());
        assert!(write(&current, &fields, None).is_err());
    }
}
