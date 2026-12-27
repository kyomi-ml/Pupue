//! Public, platform-independent interface for editing the 36 Control Center
//! fields. Never expose a raw Config or arbitrary profile keys to a renderer.

use super::{FieldSpec, Kind, FIELDS};
use crate::config::{self, Config};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditConflict {
    pub key: String,
    pub base: Value,
    pub disk: Value,
    pub draft: Value,
}

/// The value the user actually compared. A later change invalidates the choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditResolution {
    pub key: String,
    pub disk: Value,
    pub use_draft: bool,
}

pub enum EditOutcome {
    Saved(Config),
    Conflicts(Vec<EditConflict>),
}

impl FieldSpec {
    fn schema(&self) -> Value {
        let (kind, choices) = match self.kind {
            Kind::Check => ("bool", json!([])),
            Kind::Int => ("int", json!([])),
            Kind::Float => ("float", json!([])),
            Kind::Text => ("text", json!([])),
            Kind::Rgb => ("rgb", json!([])),
            Kind::Hsv => ("hsv", json!([])),
            Kind::Choice(items) => ("choice", json!(items)),
            Kind::IntChoice(items) => ("int_choice", json!(items)),
        };
        let (min, max) = config::setting_range(self.key).unwrap_or_default();
        json!({
            "key": self.key,
            "label": self.label,
            "hint": self.hint,
            "kind": kind,
            "choices": choices,
            "min": min,
            "max": max,
            "unit": match self.key {
                "capture_fps" | "aim_max_fps" => "FPS",
                "trigger_ttl_ms" | "hold_click_interval_ms" => "мс",
                "zone_width" | "zone_height" | "zone_offset_x" | "zone_offset_y"
                    | "aim_fov_x" | "aim_fov_y" | "aim_capture_fov_x" | "aim_capture_fov_y"
                    | "aim_screen_center_offset" => "px",
                _ => "",
            },
            "portable": crate::profiles_transfer::KEYS.contains(&self.key),
            "default": config::DEFAULTS[self.key],
        })
    }

    /// Check the JSON type before the more permissive legacy config decoder.
    fn parse(&self, value: &Value) -> Result<Value, String> {
        let parsed = match self.kind {
            Kind::Check => value.as_bool().map(Value::from),
            Kind::Int => value.as_i64().map(Value::from),
            Kind::Float => value.as_f64().filter(|v| v.is_finite()).map(Value::from),
            Kind::Text => value
                .as_str()
                .map(str::trim)
                .filter(|s| s.encode_utf16().count() <= 128 && !s.chars().any(char::is_control))
                .map(Value::from),
            Kind::Choice(items) => value
                .as_str()
                .filter(|s| {
                    items.contains(s)
                        || (self.key == "gate_button"
                            && s.len() <= 32
                            && crate::profiles::gate_info(s) != crate::profiles::GateInfo::Invalid)
                })
                .map(Value::from),
            Kind::IntChoice(items) => value
                .as_i64()
                .filter(|n| items.contains(n))
                .map(Value::from),
            Kind::Rgb | Kind::Hsv => value
                .as_array()
                .filter(|v| v.len() == 3 && v.iter().all(|n| n.as_i64().is_some()))
                .map(|_| value.clone()),
        };
        parsed.ok_or_else(|| format!("{} · недопустимое значение", self.label))
    }
}

/// Display metadata and constraints from the same fields used in the native UI.
pub fn editor_schema() -> Value {
    Value::Array(FIELDS.iter().map(FieldSpec::schema).collect())
}

/// Only explicitly editable data, suitable for serializing to the UI.
pub fn editor_values(cfg: &Config) -> Map<String, Value> {
    FIELDS
        .iter()
        .map(|spec| {
            let value = cfg.get(spec.key).unwrap_or(&config::DEFAULTS[spec.key]);
            (spec.key.to_string(), value.clone())
        })
        .collect()
}

/// Apply a sparse JSON patch against the revision shown when editing started.
/// Conflicts are returned without writing any files or retaining the writer
/// lock. Resubmit the same base and patch with choices for conflicting fields.
pub fn save_edits(
    base: &Config,
    edits: &Map<String, Value>,
    resolutions: &[EditResolution],
) -> Result<EditOutcome, String> {
    if edits.len() > FIELDS.len() || resolutions.len() > edits.len() {
        return Err("Слишком много изменений профиля.".into());
    }
    // Normalize only values belonging to a known field. JSON.stringify(2.0)
    // emits 2, which must still denote the same floating-point field value.
    let mut decisions = Map::new();
    for answer in resolutions {
        let field = FIELDS
            .iter()
            .find(|f| f.key == answer.key && edits.contains_key(f.key))
            .ok_or("Недоступный параметр в разрешении конфликта.")?;
        let normalized = field.parse(&answer.disk)?;
        if decisions.insert(answer.key.clone(), normalized).is_some() {
            return Err("Повторное разрешение одного параметра.".into());
        }
    }
    let mut changes = Map::new();
    for (key, value) in edits {
        let spec = FIELDS
            .iter()
            .find(|f| f.key == key)
            .ok_or("Параметр недоступен для изменения в редакторе.")?;
        let parsed = spec.parse(value)?;
        if Some(&parsed) != base.get(key) {
            changes.insert(key.clone(), parsed);
        }
    }

    let tx = config::ProfileEdit::begin(base).map_err(|e| e.to_string())?;
    let mut merged = tx.data().clone();
    let mut conflicts = Vec::new();
    for (key, draft) in &changes {
        let original = base.get(key).unwrap_or(&config::DEFAULTS[key]);
        let disk = tx.data().get(key).unwrap_or(&config::DEFAULTS[key]);
        if disk == draft {
            continue;
        }
        let choice = resolutions.iter().find(|r| r.key == *key);
        match choice {
            Some(r) if decisions.get(key) == Some(disk) => {
                if !r.use_draft {
                    continue;
                }
            }
            None if disk == original => {}
            _ => {
                conflicts.push(EditConflict {
                    key: key.clone(),
                    base: original.clone(),
                    disk: disk.clone(),
                    draft: draft.clone(),
                });
                continue;
            }
        }
        merged.insert(key.clone(), draft.clone());
    }
    if !conflicts.is_empty() {
        return Ok(EditOutcome::Conflicts(conflicts));
    }
    if ["gate_button", "always_enabled"]
        .iter()
        .any(|key| merged.get(*key) != tx.data().get(*key))
    {
        if let Some(message) = crate::profiles::binding_conflicts(&merged)
            .into_iter()
            .next()
        {
            return Err(message);
        }
    }

    // Reject silent clamping of edits in the typed API. The native editor
    // already confirms and supplies any proposed normalized values.
    let mut normalized = merged.clone();
    let _ = config::validate(&mut normalized);
    for key in ["aim_toggle_key", "aim_hold_keys"] {
        if merged.get(key) != tx.data().get(key)
            && !config::invalid_hotkeys(&normalized, key).is_empty()
        {
            return Err(format!("Проверьте сочетание клавиш в поле {key}."));
        }
    }
    for spec in FIELDS {
        if changes.contains_key(spec.key) && normalized.get(spec.key) != merged.get(spec.key) {
            return Err(format!("{} · проверьте диапазон значений", spec.label));
        }
    }
    tx.commit(merged)
        .map(EditOutcome::Saved)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{integrity, profile_history};
    use std::fs;

    fn setup() -> (tempfile::TempDir, Config) {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::new(
            dir.path().join("config.json"),
            integrity::seal(&config::defaults()),
        );
        cfg.save().unwrap();
        (dir, cfg)
    }

    fn patch(key: &str, value: Value) -> Map<String, Value> {
        Map::from_iter([(key.to_owned(), value)])
    }

    #[test]
    fn schema_and_snapshot_are_complete_and_do_not_disclose_other_keys() {
        let mut cfg = Config::from_defaults("unused.json");
        cfg.set("custom_future", json!("not for display"));
        let values = editor_values(&cfg);
        assert_eq!(values.len(), 36);
        assert!(!values.contains_key("auth_key"));
        assert!(!values.contains_key("custom_future"));
        let rows = editor_schema();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), values.len());
        for row in rows {
            let key = row["key"].as_str().unwrap();
            assert_eq!(values[key], row["default"]);
            if matches!(row["kind"].as_str(), Some("int" | "float")) {
                let initial = values[key].as_f64().unwrap();
                assert!(row["min"].as_f64().unwrap() <= initial);
                assert!(initial <= row["max"].as_f64().unwrap());
            }
            if matches!(row["kind"].as_str(), Some("choice" | "int_choice")) {
                assert!(row["choices"].as_array().unwrap().contains(&values[key]));
            }
        }
    }

    #[test]
    fn invalid_patches_never_change_a_valid_file() {
        let (_dir, cfg) = setup();
        let original = fs::read(&cfg.path).unwrap();
        for (key, value) in [
            ("auth_key", json!("untrusted")),
            ("profile_name", json!("not editable here")),
            ("trigger_mode", json!("bad")),
            ("monitor", json!(-1)),
            ("monitor", json!("2")),
            ("capture_fps", json!(99)),
            ("color", json!([1, 0, 256])),
            ("aim_lower_color", json!([182, 0, 0])),
            ("aim_upper_color", json!([0, 0])),
            ("aim_speed", json!(false)),
            ("gate_button", json!("bad")),
            ("aim_toggle_key", json!("unknown-key")),
            ("aim_hold_keys", json!("x".repeat(129))),
        ] {
            assert!(save_edits(&cfg, &patch(key, value), &[]).is_err(), "{key}");
        }
        assert_eq!(fs::read(&cfg.path).unwrap(), original);
        assert!(!cfg.backup_path().exists());
    }

    #[test]
    fn gate_aliases_survive_import_and_conflicts_are_checked_against_disk() {
        let (_dir, cfg) = setup();
        let EditOutcome::Saved(next) =
            save_edits(&cfg, &patch("gate_button", json!("m4")), &[]).unwrap()
        else {
            panic!("valid legacy binding")
        };
        assert_eq!(next.data["gate_button"], "m4");
        config::update_profile_field(&cfg.path, "toggle_key", json!("xbutton2")).unwrap();
        assert!(save_edits(&next, &patch("gate_button", json!("m5")), &[]).is_err());
        assert_eq!(
            config::load(&cfg.path, &mut |_| {}).data["gate_button"],
            "m4"
        );
    }

    #[test]
    fn identical_edits_do_not_rotate_backups_or_append_history() {
        let (_dir, cfg) = setup();
        config::update_profile_field(&cfg.path, "monitor", json!(2)).unwrap();
        let backup = fs::read(cfg.backup_path()).unwrap();
        let current = fs::read(&cfg.path).unwrap();
        let count = profile_history::revisions(&cfg.path).len();
        let EditOutcome::Saved(saved) = save_edits(&cfg, &patch("monitor", json!(2)), &[]).unwrap()
        else {
            panic!("matching edits cannot conflict")
        };
        assert_eq!(saved.data["monitor"], 2);
        assert_eq!(fs::read(&cfg.path).unwrap(), current);
        assert_eq!(fs::read(cfg.backup_path()).unwrap(), backup);
        assert_eq!(profile_history::revisions(&cfg.path).len(), count);
    }

    #[test]
    fn concurrent_disappearance_corruption_and_downgrade_are_not_repaired() {
        let (_dir, cfg) = setup();
        let edits = patch("monitor", json!(2));
        fs::remove_file(&cfg.path).unwrap();
        assert!(save_edits(&cfg, &edits, &[]).is_err());
        assert!(!cfg.path.exists());
        let mut invalid = cfg.data.clone();
        invalid.insert("monitor".to_string(), json!(3));
        for bytes in [
            b"{".to_vec(),
            config::encode_config(&invalid, false).unwrap(),
            config::encode_config(&config::defaults(), false).unwrap(),
        ] {
            fs::write(&cfg.path, &bytes).unwrap();
            assert!(save_edits(&cfg, &edits, &[]).is_err());
            assert_eq!(fs::read(&cfg.path).unwrap(), bytes);
        }
        assert!(!cfg.backup_path().exists());
    }

    #[test]
    fn failed_backup_preserves_primary() {
        let (_dir, cfg) = setup();
        let initial = fs::read(&cfg.path).unwrap();
        fs::create_dir(cfg.backup_path()).unwrap();
        assert!(save_edits(&cfg, &patch("monitor", json!(2)), &[]).is_err());
        assert_eq!(fs::read(&cfg.path).unwrap(), initial);
    }

    #[cfg(windows)]
    #[test]
    fn concurrent_protection_is_preserved_in_primary_backup_and_history() {
        let (_dir, cfg) = setup();
        config::protect_profile(&cfg.path).unwrap();
        let prior = fs::read(&cfg.path).unwrap();
        let EditOutcome::Saved(saved) = save_edits(&cfg, &patch("monitor", json!(2)), &[]).unwrap()
        else {
            panic!("unrelated protection must not conflict")
        };
        assert!(saved.protected && saved.seal_ok);
        let fresh = config::load(&cfg.path, &mut |_| {});
        assert!(fresh.protected && fresh.seal_ok);
        assert_eq!(fresh.data["monitor"], 2);
        assert_eq!(fs::read(cfg.backup_path()).unwrap(), prior);
        let revisions = profile_history::revisions(&cfg.path);
        let (history, _) = profile_history::selected(&cfg.path, &revisions[0].id).unwrap();
        assert_eq!(history, prior);
    }
}
