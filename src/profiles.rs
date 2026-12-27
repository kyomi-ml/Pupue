//! Local, named dashboard presets. Credentials and runtime flags never enter
//! presets; only appearance, capture-zone and binding fields do.
//!
//! Port of `core/profiles/__init__.py`. The file is a sibling
//! `.<profile>.profiles.json`; older 2.5/3.0 preset documents are upgraded
//! in memory (never rewritten until the user edits them).

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::config::{self, ConfigError};
use crate::{hotkeys, profile_history};

/// Ordered preset fields with their Russian UI labels (the Python `FIELDS`
/// insertion order, which is also the serialized snapshot order).
pub const FIELDS: &[(&str, &str)] = &[
    ("ui_compact", "Компактный вид"),
    ("ui_shimmer", "Анимация"),
    ("monitor", "Монитор"),
    ("gate_button", "Удержание"),
    ("toggle_key", "Контроллер"),
    ("zone", "Сторона зоны"),
    ("zone_width", "Ширина"),
    ("zone_height", "Высота"),
    ("zone_offset_x", "Сдвиг по X"),
    ("zone_offset_y", "Сдвиг по Y"),
    ("ui_mini", "Мини"),
    ("ui_resources", "Ресурсы ПК"),
    ("ui_eco", "Экономия"),
    ("ui_theme", "Палитра"),
    ("ui_speed", "Скорость полос"),
    ("ui_order", "Верхняя строка"),
    ("ui_color", "Свой цвет"),
    ("ui_stripe_width", "Ширина полос"),
    ("ui_glow", "Свечение"),
    ("ui_motion", "Шлейф"),
    ("ui_density", "Плотность"),
    ("ui_intro", "Заставка"),
    ("capture_fps", "Лимит FPS"),
];

/// Just the field names in snapshot order (23 entries).
pub const FIELD_NAMES: [&str; FIELDS.len()] = {
    let mut names = [""; FIELDS.len()];
    let mut i = 0;
    while i < FIELDS.len() {
        names[i] = FIELDS[i].0;
        i += 1;
    }
    names
};

/// A saved preset from before 3.1.9 also carries the removed `ai_key`.
pub const RETIRED_PRESET_KEYS: [&str; 1] = ["ai_key"];

pub const MAX_PRESETS: usize = 9;
pub const LOCAL_KEYS: &str = "ptadcgfrbmwvshku";

/// The complete oldest preset schema (10 fields + `ai_key`), in memory only.
pub static LEGACY_KEYS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    FIELD_NAMES[..10]
        .iter()
        .copied()
        .chain(RETIRED_PRESET_KEYS.iter().copied())
        .collect()
});

/// The complete v2.5 preset schema (16 fields + `ai_key`), in memory only.
pub static V25_KEYS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    FIELD_NAMES[..16]
        .iter()
        .copied()
        .chain(RETIRED_PRESET_KEYS.iter().copied())
        .collect()
});

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\w][\w .-]{0,23}$").expect("static preset-name regex"));

static RESERVED: LazyLock<BTreeSet<u16>> = LazyLock::new(|| {
    let mut codes: BTreeSet<u16> = LOCAL_KEYS
        .chars()
        .filter_map(|c| hotkeys::vk_code(&c.to_string()))
        .map(u16::from)
        .collect();
    for code in [0x1Bu16, 0x0D, 0x08, 0x25, 0x26, 0x27, 0x28] {
        codes.insert(code);
    }
    codes
});

/// Python `str.casefold()` for the characters that matter for file names.
/// (Unicode-full case folding is not in std; these are the common widening
/// cases; every other character uses the standard lowercase mapping.)
pub fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'ς' => out.push('σ'),
            'µ' => out.push('μ'),
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            'ŉ' => out.push_str("ʼn"),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// How a gate value resolves. `Invalid` is the Python `("invalid", None)`
/// default: a typo must never silently remove the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateInfo {
    Mouse(u8),
    Key(&'static str),
    None,
    Invalid,
}

fn gate_button_bit(key: &str) -> Option<u8> {
    Some(match key {
        "left" | "lmb" | "0x01" => 0,
        "right" | "rmb" | "0x02" => 1,
        "middle" | "mmb" | "wheel" | "0x04" => 2,
        "xbutton1" | "m4" | "back" | "0x05" => 3,
        "xbutton2" | "m5" | "forward" | "0x06" => 4,
        "none" => 0xFF,
        _ => return None,
    })
}

fn gate_key_name(key: &str) -> Option<&'static str> {
    Some(match key {
        "lalt" | "leftalt" | "left_alt" | "0xa4" => "lalt",
        "ralt" | "rightalt" | "right_alt" | "0xa5" => "ralt",
        "alt" | "0x12" => "alt",
        "lctrl" | "0xa2" => "lctrl",
        "rctrl" | "0xa3" => "rctrl",
        "ctrl" | "control" | "0x11" => "ctrl",
        "lshift" | "0xa0" => "lshift",
        "rshift" | "0xa1" => "rshift",
        "shift" | "0x10" => "shift",
        _ => return None,
    })
}

/// Python `codec.gate_kind(name, default=("invalid", None))`.
pub(crate) fn gate_info(name: &str) -> GateInfo {
    let key = name.trim().to_lowercase();
    if matches!(key.as_str(), "none" | "off" | "disabled") {
        return GateInfo::None;
    }
    if let Some(bit) = gate_button_bit(&key) {
        return if bit == 0xFF {
            GateInfo::None
        } else {
            GateInfo::Mouse(bit)
        };
    }
    if let Some(key_name) = gate_key_name(&key) {
        return GateInfo::Key(key_name);
    }
    let parsed: Option<i64> = if let Some(hex) = key.strip_prefix("0x") {
        i64::from_str_radix(hex, 16).ok()
    } else {
        key.parse::<i64>().ok()
    };
    if let Some(code) = parsed {
        let numeric = format!("0x{code:02x}");
        if let Some(bit) = gate_button_bit(&numeric) {
            return if bit == 0xFF {
                GateInfo::None
            } else {
                GateInfo::Mouse(bit)
            };
        }
        if let Some(key_name) = gate_key_name(&numeric) {
            return GateInfo::Key(key_name);
        }
    }
    GateInfo::Invalid
}

fn gate_hotkey_name(info: GateInfo) -> Option<&'static str> {
    match info {
        GateInfo::Mouse(0) => Some("left"),
        GateInfo::Mouse(1) => Some("right"),
        GateInfo::Mouse(2) => Some("middle"),
        GateInfo::Mouse(3) => Some("xbutton1"),
        GateInfo::Mouse(4) => Some("xbutton2"),
        GateInfo::Key(key) => Some(key),
        GateInfo::Mouse(_) | GateInfo::None | GateInfo::Invalid => None,
    }
}

fn py_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => number.to_string(),
        other => crate::integrity::py_repr(Some(other)),
    }
}

fn overlap(first: u16, second: u16) -> bool {
    if first == second {
        return true;
    }
    // A generic modifier also receives either side-specific physical press.
    for (parent, sides) in [
        (0x10u16, [0xA0u16, 0xA1u16]),
        (0x11, [0xA2, 0xA3]),
        (0x12, [0xA4, 0xA5]),
    ] {
        if (first == parent && sides.contains(&second))
            || (second == parent && sides.contains(&first))
        {
            return true;
        }
    }
    false
}

/// Binding conflicts for a preset/settings map, as user-facing Russian lines.
/// An empty vector means the bindings are safe.
pub fn binding_conflicts(data: &Map<String, Value>) -> Vec<String> {
    let mut issues: Vec<String> = Vec::new();
    let mut seen: Vec<(&'static str, u16)> = Vec::new();
    let gate_label = field_label("gate_button").unwrap_or("Удержание");
    let toggle_label = field_label("toggle_key").unwrap_or("Контроллер");

    let always = data
        .get("always_enabled")
        .is_some_and(profile_history::py_truthy);
    if !always {
        let gate_value = data.get("gate_button").cloned().unwrap_or_else(|| {
            config::DEFAULTS
                .get("gate_button")
                .cloned()
                .unwrap_or(Value::Null)
        });
        // Python gate_kind(None) treats a JSON null as an empty string.
        let gate_name = if gate_value.is_null() {
            String::new()
        } else {
            py_str(&gate_value)
        };
        match gate_info(&gate_name) {
            GateInfo::Invalid => issues.push("Неизвестная кнопка удержания".to_string()),
            info => {
                if let Some(button) = gate_hotkey_name(info) {
                    if let Some(code) = hotkeys::vk_code(button) {
                        seen.push((gate_label, u16::from(code)));
                    }
                }
            }
        }
    }

    let toggle_value = data.get("toggle_key").cloned().unwrap_or_else(|| {
        config::DEFAULTS
            .get("toggle_key")
            .cloned()
            .unwrap_or(Value::Null)
    });
    let key = if profile_history::py_truthy(&toggle_value) {
        py_str(&toggle_value).trim().to_string()
    } else {
        String::new()
    };
    if !key.is_empty() {
        match hotkeys::vk_code(&key) {
            None => issues.push(format!("{toggle_label} · неизвестная клавиша")),
            Some(code) => {
                let code = u16::from(code);
                if RESERVED.contains(&code) {
                    issues.push(format!(
                        "{toggle_label} · {} занята панелью",
                        key.to_uppercase()
                    ));
                } else {
                    for (other, previous) in &seen {
                        if overlap(*previous, code) {
                            issues.push(format!(
                                "{toggle_label} и «{other}» используют одну клавишу"
                            ));
                        }
                    }
                    seen.push((toggle_label, code));
                }
            }
        }
    }
    issues
}

/// Ordered list of preset field names.
pub fn field_names() -> &'static [&'static str] {
    &FIELD_NAMES
}

/// Russian display label for a preset field.
pub fn field_label(field: &str) -> Option<&'static str> {
    FIELDS
        .iter()
        .find(|(name, _)| *name == field)
        .map(|(_, label)| *label)
}

/// `{field: data.get(field, DEFAULTS[field]) for field in FIELDS}`.
pub fn snapshot(data: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for field in FIELD_NAMES {
        let value = data
            .get(field)
            .cloned()
            .unwrap_or_else(|| config::DEFAULTS.get(field).cloned().unwrap_or(Value::Null));
        out.insert(field.to_string(), value);
    }
    out
}

fn exact_keys(fields: &Map<String, Value>, expected: &BTreeSet<&'static str>) -> bool {
    fields.len() == expected.len() && fields.keys().all(|key| expected.contains(key.as_str()))
}

/// Validate a complete preset field map (exact keys+types, canonical values,
/// no binding conflicts). Port of `profiles._check`.
pub fn check_fields(fields: &Map<String, Value>) -> Result<(), ConfigError> {
    if fields.len() != FIELD_NAMES.len()
        || !FIELD_NAMES.iter().all(|field| fields.contains_key(*field))
    {
        return Err(ConfigError::Invalid("Invalid preset fields".to_string()));
    }
    for field in FIELD_NAMES {
        let Some(value) = fields.get(field) else {
            return Err(ConfigError::Invalid("Invalid preset fields".to_string()));
        };
        let Some(default) = config::DEFAULTS.get(field) else {
            return Err(ConfigError::Invalid("Invalid preset fields".to_string()));
        };
        // `type(value) is type(DEFAULTS[field])`: bool is not an int, 60.0 is
        // not an int, a numeric string is not an int.
        let type_ok = match (default, value) {
            (Value::Bool(_), Value::Bool(_)) => true,
            (Value::Number(def), Value::Number(actual)) => {
                def.as_i64().is_some() && actual.as_i64().is_some()
            }
            (Value::String(_), Value::String(text)) => text.chars().count() <= 32,
            _ => false,
        };
        if !type_ok {
            return Err(ConfigError::Invalid("Invalid preset data".to_string()));
        }
    }
    let mut normalized = config::defaults();
    for (key, value) in fields {
        normalized.insert(key.clone(), value.clone());
    }
    let _ = config::validate(&mut normalized);
    let expected = snapshot(&normalized);
    if !profile_history::py_equal(&Value::Object(expected), &Value::Object(fields.clone())) {
        return Err(ConfigError::Invalid("Invalid preset data".to_string()));
    }
    if let Some(issue) = binding_conflicts(fields).into_iter().next() {
        return Err(ConfigError::Invalid(issue));
    }
    Ok(())
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

/// `.<profile>.profiles.json` next to the resolved profile; refuses symlinks.
pub fn presets_path(path: &Path) -> Result<PathBuf, ConfigError> {
    let resolved = profile_history::resolve_path(path);
    let file_name = resolved
        .file_name()
        .map(|name| {
            let mut value = std::ffi::OsString::from(".");
            value.push(name);
            value.push(".profiles.json");
            value
        })
        .unwrap_or_else(|| std::ffi::OsString::from(".profiles.json"));
    let preset_file = resolved.with_file_name(file_name);
    if is_symlink(&preset_file) {
        return Err(ConfigError::Invalid("Invalid preset path".to_string()));
    }
    Ok(preset_file)
}

/// Load named presets; missing file is an empty map. Legacy schemas are
/// upgraded in memory only (the file is not rewritten by a read).
pub fn presets(path: &Path) -> Result<Map<String, Value>, ConfigError> {
    let file = presets_path(path)?;
    let mut source = match fs::File::open(&file) {
        Ok(source) => source,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(ConfigError::Io(error)),
    };
    let mut raw = Vec::new();
    source.by_ref().take(65_537).read_to_end(&mut raw)?;
    decode_presets(&raw)
}

pub(crate) fn decode_presets(raw: &[u8]) -> Result<Map<String, Value>, ConfigError> {
    if raw.len() > 65_536 {
        return Err(ConfigError::Invalid("Oversize preset list".to_string()));
    }
    // Top-level keys are user-chosen preset names, not profile fields, so
    // the encrypted (no DPAPI unwrap) decode path is intentional.
    let mut items = config::decode_config(raw, true)?;
    if items.len() > MAX_PRESETS {
        return Err(ConfigError::Invalid("Invalid preset list".to_string()));
    }
    let mut seen: HashSet<String> = HashSet::new();
    for name in items.keys() {
        if !seen.insert(casefold(name)) {
            return Err(ConfigError::Invalid("Invalid preset list".to_string()));
        }
    }
    let names: Vec<String> = items.keys().cloned().collect();
    for name in names {
        if !NAME.is_match(&name) || name.trim() != name {
            return Err(ConfigError::Invalid("Invalid preset name".to_string()));
        }
        let fields = match items.get(&name) {
            Some(Value::Object(fields)) => fields.clone(),
            _ => return Err(ConfigError::Invalid("Invalid preset fields".to_string())),
        };
        // Migrate only the complete previous schema, never an arbitrary subset.
        let migrated = if exact_keys(&fields, &LEGACY_KEYS) || exact_keys(&fields, &V25_KEYS) {
            let filtered: Map<String, Value> = fields
                .iter()
                .filter(|(key, _)| key.as_str() != "ai_key")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Some(snapshot(&filtered))
        } else {
            None
        };
        let fields = migrated.unwrap_or(fields);
        check_fields(&fields)?;
        items.insert(name, Value::Object(fields));
    }
    Ok(items)
}

pub(crate) fn matching_name(cfg: &config::Config) -> Option<String> {
    let fields = Value::Object(snapshot(&cfg.data));
    let items = presets(&cfg.path).ok()?;
    let mut names = items
        .iter()
        .filter(|(_, v)| profile_history::py_equal(v, &fields));
    let name = names.next()?.0;
    names.next().is_none().then(|| name.clone())
}

/// Validated current-format data can be backed up byte-for-byte. Legacy
/// records are rewritten from normalized fields to omit retired keys.
pub(crate) fn portable_presets(raw: &[u8]) -> Result<Vec<u8>, ConfigError> {
    let valid = decode_presets(raw)?;
    if config::decode_config(raw, true)? == valid {
        Ok(raw.to_vec())
    } else {
        pretty_json(&valid)
    }
}

fn pretty_json(data: &Map<String, Value>) -> Result<Vec<u8>, ConfigError> {
    let mut buffer = Vec::new();
    {
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"  ");
        let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
        data.serialize(&mut serializer)
            .map_err(|error| ConfigError::Invalid(format!("cannot encode presets: {error}")))?;
    }
    buffer.push(b'\n');
    Ok(buffer)
}

/// Create, overwrite or delete after checking the version the user reviewed.
/// `previous` is the snapshot the caller showed; a concurrent edit fails with
/// `Preset changed`. `data = None` deletes the named preset.
pub fn edit(
    path: &Path,
    name: &str,
    data: Option<&Map<String, Value>>,
    previous: Option<&Map<String, Value>>,
) -> Result<Map<String, Value>, ConfigError> {
    let file = presets_path(path)?;
    if !NAME.is_match(name) || name.trim() != name {
        return Err(ConfigError::Invalid("Invalid preset name".to_string()));
    }
    let _lock = config::ProfileLock::acquire(&file)?;
    let mut items = presets(path)?;
    let unchanged = match (items.get(name), previous) {
        (None, None) => true,
        (Some(Value::Object(current)), Some(previous)) => profile_history::py_equal(
            &Value::Object(current.clone()),
            &Value::Object(previous.clone()),
        ),
        _ => false,
    };
    if !unchanged {
        return Err(ConfigError::Invalid("Preset changed".to_string()));
    }
    match data {
        None => {
            if items.remove(name).is_none() {
                return Err(ConfigError::Invalid("No such preset".to_string()));
            }
        }
        Some(fields) => {
            if !items.contains_key(name) {
                let candidate = casefold(name);
                if items.len() >= MAX_PRESETS
                    || items.keys().any(|existing| casefold(existing) == candidate)
                {
                    return Err(ConfigError::Invalid("Preset name unavailable".to_string()));
                }
            }
            let snap = snapshot(fields);
            check_fields(&snap)?;
            items.insert(name.to_string(), Value::Object(snap));
        }
    }
    let raw = pretty_json(&items)?;
    config::replace_file(&file, &raw)?;
    Ok(items)
}

/// Rename or duplicate in one transaction. Two sequential edits could lose
/// the source on failure and would prevent renaming the ninth preset.
pub(crate) fn copy_named(
    path: &Path,
    source: &str,
    target: &str,
    rename: bool,
) -> Result<Map<String, Value>, ConfigError> {
    if !NAME.is_match(target) || target.trim() != target {
        return Err(ConfigError::Invalid("Invalid preset name".into()));
    }
    let file = presets_path(path)?;
    let _lock = config::ProfileLock::acquire(&file)?;
    let mut items = presets(path)?;
    let value = items
        .get(source)
        .cloned()
        .ok_or_else(|| ConfigError::Invalid("No such preset".into()))?;
    if rename {
        if source == target {
            return Ok(items);
        }
        items.remove(source);
    }
    let candidate = casefold(target);
    if items.len() >= MAX_PRESETS || items.keys().any(|name| casefold(name) == candidate) {
        return Err(ConfigError::Invalid("Preset name unavailable".into()));
    }
    items.insert(target.to_owned(), value);
    config::replace_file(&file, &pretty_json(&items)?)?;
    Ok(items)
}

/// Editable fields of an archived revision plus `profile_name` (after
/// verifying the archived bytes, digest and seal).
pub fn revision(path: &Path, revision_id: &str) -> Result<Map<String, Value>, ConfigError> {
    let (_, checked) = profile_history::selected(path, revision_id)?;
    let mut out = snapshot(&checked);
    out.insert(
        "profile_name".to_string(),
        checked
            .get("profile_name")
            .cloned()
            .unwrap_or_else(|| Value::String(String::new())),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base() -> Map<String, Value> {
        config::defaults()
    }

    #[test]
    fn field_table_is_consistent() {
        assert_eq!(FIELDS.len(), 23);
        assert_eq!(FIELD_NAMES.len(), FIELDS.len());
        for ((name, label), plain) in FIELDS.iter().zip(FIELD_NAMES.iter()) {
            assert_eq!(name, plain);
            assert!(!label.is_empty());
            assert!(config::DEFAULTS.contains_key(*name));
        }
        let snapshot = snapshot(&base());
        assert_eq!(
            snapshot.keys().cloned().collect::<Vec<_>>(),
            FIELD_NAMES.to_vec()
        );
        assert_eq!(LEGACY_KEYS.len(), 11);
        assert_eq!(V25_KEYS.len(), 17);
        assert!(LEGACY_KEYS.contains("ai_key"));
        assert!(V25_KEYS.contains("ui_mini"));
        assert!(!V25_KEYS.contains("ui_color"));
    }

    #[test]
    fn default_bindings_have_no_conflicts_but_every_reserved_key_does() {
        assert!(binding_conflicts(&base()).is_empty());
        for key in ["p", "S", "0x50", "0x1b", "0x28", "0x06", "not-a-key"] {
            let mut data = base();
            data.insert("toggle_key".into(), json!(key));
            assert!(!binding_conflicts(&data).is_empty(), "{key} should collide");
        }
        let mut data = base();
        data.insert("gate_button".into(), json!("m5"));
        data.insert("toggle_key".into(), json!("0x06"));
        assert!(!binding_conflicts(&data).is_empty());

        let mut data = base();
        data.insert("gate_button".into(), json!("leftalt"));
        data.insert("toggle_key".into(), json!("alt"));
        assert!(!binding_conflicts(&data).is_empty());

        let mut data = base();
        data.insert("gate_button".into(), json!("leftalt"));
        data.insert("toggle_key".into(), json!("ralt"));
        assert!(binding_conflicts(&data).is_empty());

        let mut data = base();
        data.insert("gate_button".into(), json!("??"));
        assert!(binding_conflicts(&data)
            .iter()
            .any(|line| line.contains("Неизвестная")));
    }

    #[test]
    fn snapshot_type_soundness_and_range_checks() {
        let mut fields = snapshot(&base());
        assert!(check_fields(&fields).is_ok());
        fields.insert("capture_fps".into(), json!(61));
        assert!(check_fields(&fields).is_err());
        fields.insert("capture_fps".into(), json!(60.0));
        assert!(check_fields(&fields).is_err());
        fields.insert("capture_fps".into(), json!(60));
        fields.insert("ui_intro".into(), json!(1));
        assert!(check_fields(&fields).is_err());
        fields.insert("ui_intro".into(), json!(true));
        fields.insert("ui_speed".into(), json!("FAST"));
        assert!(check_fields(&fields).is_err());
        fields.insert("ui_speed".into(), json!("fast"));
        fields.remove("monitor");
        assert!(check_fields(&fields).is_err());
    }

    #[test]
    fn edit_round_trip_and_legacy_migration() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("config.json");
        fs::write(&profile, b"{}").unwrap();
        let data = base();
        let empty = edit(&profile, "дом", Some(&data), None).unwrap();
        assert_eq!(empty.len(), 1);
        let loaded = presets(&profile).unwrap();
        assert_eq!(loaded, empty);
        assert!(edit(&profile, "Дом", Some(&data), None).is_err());
        assert!(edit(&profile, "../test", Some(&data), None).is_err());
        // stale previous
        let mut stale = snapshot(&data);
        stale.insert("zone".into(), json!(99));
        let other = Map::new();
        assert!(edit(&profile, "дом", Some(&data), Some(&other)).is_err());
        // delete only the named preset
        let before = presets(&profile).unwrap();
        let removed = edit(
            &profile,
            "дом",
            None,
            Some(before["дом"].as_object().unwrap()),
        )
        .unwrap();
        assert!(removed.is_empty());

        // 2.5 preset: 16 fields + ai_key -> upgraded in memory, file untouched
        let legacy_file = presets_path(&profile).unwrap();
        let mut legacy: Map<String, Value> = Map::new();
        for key in V25_KEYS.iter().filter(|key| **key != "ai_key") {
            legacy.insert(key.to_string(), config::DEFAULTS.get(*key).unwrap().clone());
        }
        legacy.insert("ai_key".into(), json!("rmb"));
        legacy.insert("ui_theme".into(), json!("mint"));
        let raw = serde_json::to_vec(&json!({"old": Value::Object(legacy.clone())})).unwrap();
        fs::write(&legacy_file, &raw).unwrap();
        let migrated = presets(&profile).unwrap();
        let upgraded = snapshot(&legacy);
        assert_eq!(migrated["old"], Value::Object(upgraded));
        assert_eq!(fs::read(&legacy_file).unwrap(), raw);
    }
}
