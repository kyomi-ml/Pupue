//! Settings integrity: seal config.json and notice when it changes.
//!
//! The seal is tamper *evidence* keyed with the auth key string. It reproduces
//! the Python canonical JSON byte layout (sorted keys, default separators,
//! ensure_ascii) so existing v2/v3/v4 profiles keep verifying after the rewrite.
//! New seals are v5 and cover every key in `config::DEFAULTS`.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub const SEAL_FIELD: &str = "config_seal";

pub const SEALED_KEYS: [&str; 24] = [
    "auth_key",
    "hid_vid",
    "hid_pid",
    "hid_serial",
    "color",
    "color_tolerance",
    "zone",
    "zone_width",
    "zone_height",
    "monitor",
    "zone_offset_x",
    "zone_offset_y",
    "trigger_mode",
    "always_enabled",
    "board_trigger",
    "gate_button",
    "target_process",
    "max_clicks_per_sec",
    "dry_run",
    "delay_min_ms",
    "delay_max_ms",
    "hold_min_ms",
    "hold_max_ms",
    "mouse_report_len",
];

pub const EXTRA_KEYS: [&str; 6] = [
    "expected_build",
    "disarm_on_focus_loss",
    "toggle_key",
    "trigger_ttl_ms",
    "hold_click_interval_ms",
    "interval_jitter_ms",
];

pub const CONFIG_FIELDS: [&str; 10] = [
    "poll_ms",
    "noise_enabled",
    "disarm_on_resolution_change",
    "log_file",
    "log_to_file",
    "log_json",
    "watchdog_enabled",
    "max_frame_age_ms",
    "profile_name",
    "schema_version",
];

const PREFIX: &str = "v5:";
const LEGACY_PREFIXES: [&str; 3] = ["v2:", "v3:", "v4:"];

/// HMAC-SHA256 (RFC 2104). The key is the literal auth_key string, not its
/// four little-endian bytes.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        block[..32].copy_from_slice(&digest);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    let ipad: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    inner.update(&ipad);
    inner.update(message);
    let inner_digest = inner.finalize();
    let mut outer = Sha256::new();
    let opad: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();
    outer.update(&opad);
    outer.update(inner_digest);
    outer.finalize().into()
}

/// Python's str() for the value shapes the seal can see.
fn py_str(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Null) => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                format_py_float(n.as_f64().unwrap_or(0.0))
            }
        }
        Some(Value::String(s)) => s.clone(),
        Some(other) => py_repr(Some(other)),
    }
}

fn format_py_float(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    // ryu (used by serde_json) is shortest-roundtrip; fix the exponent form
    // Python adds a plus sign and at least two exponent digits.
    let raw = serde_json::Number::from_f64(v)
        .map(|n| n.to_string())
        .unwrap_or_else(|| v.to_string());
    if let Some((mantissa, exp)) = raw.split_once('e') {
        let exp_num: i32 = exp.parse().unwrap_or(0);
        if exp_num == 0 {
            raw
        } else {
            format!("{mantissa}e{exp_num:+03}")
        }
    } else if !raw.contains('.') && !raw.contains('e') {
        format!("{raw}.0")
    } else {
        raw
    }
}

/// Python repr() for the values that can appear in sealed config fields.
pub fn py_repr(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Null) => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                format_py_float(n.as_f64().unwrap_or(0.0))
            }
        }
        Some(Value::String(s)) => py_repr_string(s),
        Some(Value::Array(items)) => {
            let body = items
                .iter()
                .map(|v| py_repr(Some(v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{body}]")
        }
        Some(Value::Object(map)) => {
            let body = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr_string(k), py_repr(Some(v))))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{body}}}")
        }
    }
}

fn py_repr_string(s: &str) -> String {
    let has_single = s.contains('\'');
    let has_double = s.contains('"');
    let quote = if has_single && !has_double { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if !c.is_ascii() => {
                // Python repr keeps printable non-ASCII; non-printable gets
                // \x, \u or \U escapes.
                let code = c as u32;
                if c.is_control() || (code < 0xA0) {
                    if code <= 0xFF {
                        out.push_str(&format!("\\x{code:02x}"));
                    } else if code <= 0xFFFF {
                        out.push_str(&format!("\\u{code:04x}"));
                    } else {
                        out.push_str(&format!("\\U{code:08x}"));
                    }
                } else {
                    out.push(c);
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// JSON string escaping equivalent to Python json.dumps(..., ensure_ascii=True).
fn py_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii() && (c as u32) >= 0x20 && (c as u32) < 0x7f => out.push(c),
            c => {
                let code = c as u32;
                if code <= 0xFFFF {
                    out.push_str(&format!("\\u{code:04x}"));
                } else {
                    let n = code - 0x10000;
                    let hi = 0xD800 + (n >> 10);
                    let lo = 0xDC00 + (n & 0x3FF);
                    out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// Public wrapper for Python-compatible canonical JSON (sorted keys, default
/// separators, ensure_ascii=True), used by backup checksums and tests.
pub fn canonical_json(value: &Value) -> String {
    py_json(value)
}

/// Python json.dumps(value, sort_keys=True, ensure_ascii=True) with default
/// separators. Only the subset of JSON that serde_json can hold is possible.
fn py_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                format_py_float(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => py_json_string(s),
        Value::Array(items) => {
            let body = items.iter().map(py_json).collect::<Vec<_>>().join(", ");
            format!("[{body}]")
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let body = keys
                .iter()
                .map(|k| format!("{}: {}", py_json_string(k), py_json(map.get(*k).unwrap())))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{body}}}")
        }
    }
}

/// Digest of the sealed fields (keyed with the raw auth_key string). This is
/// the legacy, unversioned format kept for old profiles.
pub fn digest(data: &Map<String, Value>) -> String {
    let key = py_str(data.get("auth_key"));
    let empty = Value::String(String::new());
    let parts: Vec<String> = SEALED_KEYS
        .iter()
        .map(|name| {
            format!(
                "{name}={}",
                py_repr(Some(data.get(*name).unwrap_or(&empty)))
            )
        })
        .collect();
    let blob = parts.join("|");
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher.update([0u8]);
    hasher.update(blob.as_bytes());
    let hex = hex::encode(hasher.finalize());
    hex[..32].to_string()
}

fn signature(data: &Map<String, Value>, prefix: &str) -> String {
    let fields: Vec<String> = if prefix == PREFIX {
        // v5 covers every shipped setting (including aim_*) so a new default
        // cannot silently fall outside the seal. config_seal itself is
        // deliberately excluded.
        crate::config::DEFAULTS
            .keys()
            .filter(|name| name.as_str() != SEAL_FIELD)
            .cloned()
            .collect()
    } else {
        let mut fields: Vec<String> = SEALED_KEYS.iter().map(|s| s.to_string()).collect();
        fields.extend(EXTRA_KEYS.iter().map(|s| s.to_string()));
        if prefix == "v3:" {
            fields.extend(data.keys().filter(|k| k.starts_with("ai_")).cloned());
        }
        if prefix == "v3:" || prefix == "v4:" {
            fields.extend(CONFIG_FIELDS.iter().map(|s| s.to_string()));
        }
        fields
    };
    let mut object = Map::new();
    for name in fields {
        object.insert(
            name.clone(),
            data.get(&name).cloned().unwrap_or(Value::Null),
        );
    }
    let content = py_json(&Value::Object(object));
    let key = py_str(data.get("auth_key"));
    let mac = hmac_sha256(key.as_bytes(), content.as_bytes());
    format!("{prefix}{}", hex::encode(mac))
}

/// Return a new map with a v5 config_seal set; the input is not modified.
pub fn seal(data: &Map<String, Value>) -> Map<String, Value> {
    let mut out = data.clone();
    let value = signature(data, PREFIX);
    out.insert(SEAL_FIELD.to_string(), Value::String(value));
    out
}

/// Return (ok, reason). The reason is always a human sentence.
pub fn check(data: &Map<String, Value>) -> (bool, String) {
    let stored = match data.get(SEAL_FIELD) {
        Some(Value::String(s)) if !s.is_empty() => s,
        Some(Value::Bool(false)) | Some(Value::Null) | None => {
            return (
                false,
                "config.json is not sealed yet - run 'python pupue.py --seal-config' to lock the current settings in".to_string(),
            );
        }
        Some(other) => {
            // Non-string stored seal can never match; report the tampered text.
            let _ = other;
            return (
                false,
                "the security-relevant settings changed since the seal (auth_key / colour / zone / limits). If you changed them yourself, re-seal with '--seal-config'".to_string(),
            );
        }
    };
    let prefix: String = stored.chars().take(3).collect();
    let expected = if LEGACY_PREFIXES.contains(&prefix.as_str()) || prefix == PREFIX {
        signature(data, &prefix)
    } else {
        digest(data)
    };
    if stored.as_bytes() != expected.as_bytes() {
        return (
            false,
            "the security-relevant settings changed since the seal (auth_key / colour / zone / limits). If you changed them yourself, re-seal with '--seal-config'".to_string(),
        );
    }
    (true, "settings match the seal".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    const V4_GOLDEN: &str = "v4:cd36ca8d6fe5b205c717c955f05eeea3a0ef959bc08f7a1890841c1911df2a65";

    #[test]
    fn python_reference_vectors() {
        let base = config::defaults();
        assert_eq!(digest(&base), "9317847059d968e79ece8f80820472c8");
        let mut legacy = base.clone();
        legacy.insert("color".into(), serde_json::json!([1, 2, 3]));
        assert_eq!(digest(&legacy), "9c60bcf2c333869696b81afa0836432b");
        // The v4 golden vector is kept verbatim and still verifies.
        assert_eq!(signature(&base, "v4:"), V4_GOLDEN);
        let sealed = seal(&base);
        assert_eq!(
            sealed.get(SEAL_FIELD).and_then(Value::as_str),
            Some("v5:021c29e3cd3bdf6974ce8b0f817bb2ddfa0214bcea4a03df927ec3e39e43e51e")
        );
        assert!(check(&sealed).0);
        assert!(!base.contains_key(SEAL_FIELD));
        let mut tampered = sealed.clone();
        tampered.insert("auth_key".into(), serde_json::json!("0xDEADBEEF"));
        assert!(!check(&tampered).0);
        let (ok, reason) = check(&base);
        assert!(!ok);
        assert!(reason.contains("--seal-config"));
        // v5 covers log_level and every other default now.
        let mut covered = sealed.clone();
        covered.insert("log_level".into(), serde_json::json!("DEBUG"));
        assert!(!check(&covered).0);
        for field in [
            "log_file",
            "disarm_on_resolution_change",
            "poll_ms",
            "noise_enabled",
        ] {
            let mut changed = sealed.clone();
            changed.insert(field.into(), serde_json::json!("changed"));
            assert!(!check(&changed).0, "field {field} must be covered by v5");
        }
    }

    #[test]
    fn old_v4_profile_still_verifies_and_seals_to_v5() {
        let base = config::defaults();
        let mut v4 = base.clone();
        v4.insert(SEAL_FIELD.into(), Value::String(V4_GOLDEN.into()));
        assert!(check(&v4).0, "the golden v4 profile must stay valid");
        // v4 never covered log_level; that legacy profile stays accepted.
        let mut legacy_covered = v4.clone();
        legacy_covered.insert("log_level".into(), serde_json::json!("DEBUG"));
        assert!(check(&legacy_covered).0);
        // Re-sealing the same data produces v5 and then log_level matters.
        let upgraded = seal(&v4);
        let stored = upgraded[SEAL_FIELD].as_str().unwrap();
        assert!(stored.starts_with("v5:"), "{stored}");
        assert!(check(&upgraded).0);
        let mut changed = upgraded.clone();
        changed.insert("log_level".into(), serde_json::json!("DEBUG"));
        assert!(!check(&changed).0);
    }

    #[test]
    fn v5_covers_every_default_key() {
        let base = config::defaults();
        let sealed = seal(&base);
        assert!(check(&sealed).0);
        let mut keys: Vec<&String> = config::DEFAULTS.keys().collect();
        keys.sort();
        assert!(keys.iter().any(|key| key.starts_with("aim_")));
        assert!(!config::DEFAULTS.contains_key(SEAL_FIELD));
        let mut with_stored_seal = base.clone();
        with_stored_seal.insert(SEAL_FIELD.into(), serde_json::json!("stored"));
        assert_eq!(
            signature(&with_stored_seal, PREFIX),
            signature(&base, PREFIX),
            "config_seal must stay outside the v5 HMAC content"
        );
        for key in keys {
            let original = config::DEFAULTS.get(key).unwrap();
            let mut changed = sealed.clone();
            changed.insert(key.clone(), mutated(original));
            assert!(
                !check(&changed).0,
                "changing DEFAULTS key {key} must invalidate the v5 seal"
            );
        }
    }

    fn mutated(value: &Value) -> Value {
        match value {
            Value::Null => serde_json::json!("changed"),
            Value::Bool(flag) => serde_json::json!(!flag),
            Value::Number(number) => match number.as_i64() {
                Some(integer) => serde_json::json!(integer + 1),
                None => serde_json::json!(number.as_f64().unwrap_or(0.0) + 1.0),
            },
            Value::String(text) => serde_json::json!(format!("{text}-changed")),
            Value::Array(items) => {
                let mut items = items.clone();
                items.push(serde_json::json!(true));
                Value::Array(items)
            }
            Value::Object(map) => {
                let mut map = map.clone();
                map.insert("changed".into(), serde_json::json!(true));
                Value::Object(map)
            }
        }
    }

    #[test]
    fn legacy_v2_v3_and_unversioned_are_accepted() {
        let base = config::defaults();
        let mut v2 = base.clone();
        v2.insert(
            SEAL_FIELD.into(),
            Value::String(
                "v2:42db6137b3dcc3325d8fc98a3e99c84f678f9e49304071aa8bccc20532610888".into(),
            ),
        );
        assert!(check(&v2).0);
        let mut v3 = base.clone();
        v3.insert(
            SEAL_FIELD.into(),
            Value::String(
                "v3:cd36ca8d6fe5b205c717c955f05eeea3a0ef959bc08f7a1890841c1911df2a65".into(),
            ),
        );
        assert!(check(&v3).0);
        let mut legacy = base.clone();
        legacy.insert(SEAL_FIELD.into(), Value::String(digest(&base)));
        assert!(check(&legacy).0);
        let mut ai = base.clone();
        ai.insert("ai_model_sha256".into(), Value::String("old-model".into()));
        ai.insert(SEAL_FIELD.into(), Value::String(signature(&ai, "v3:")));
        assert!(check(&ai).0);
    }
}
