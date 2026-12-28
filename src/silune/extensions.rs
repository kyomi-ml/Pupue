//! Small, bounded editor records. The profile itself is only written by the profile editor.
use crate::{
    config::{self, Config},
    control_center::editor_values,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Label {
    name: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    icon: u8,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    used_at: u64,
    #[serde(default)]
    uses: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    base: BTreeMap<String, Value>,
    edits: BTreeMap<String, Value>,
}

const MAX: u64 = 32768;

/// Read old drafts without resurrecting retired edits or discarding unrelated
/// changes. New writes always go through strict validation.
pub(super) fn loaded(cfg: &Config, key: &str, mut record: Value) -> Result<Value, String> {
    if key == "draft" {
        for field in ["base", "edits"] {
            if let Some(fields) = record.get_mut(field).and_then(Value::as_object_mut) {
                crate::integrity::strip_legacy_settings(fields);
            }
        }
    }
    let result = validated(cfg, key, &record)?;
    if key == "draft"
        && result["edits"]
            .as_object()
            .is_some_and(|fields| fields.is_empty())
    {
        return Ok(Value::Null);
    }
    Ok(result)
}

fn validated(cfg: &Config, key: &str, record: &Value) -> Result<Value, String> {
    if record.is_null() {
        return Ok(Value::Null);
    }
    let invalid = "Invalid editor record";
    match key {
        "library" => {
            let entries: Vec<Label> =
                serde_json::from_value(record.clone()).map_err(|_| invalid)?;
            if entries.len() > 32
                || entries.iter().any(|e| {
                    e.name.trim().is_empty()
                        || e.name.chars().count() > 64
                        || e.tags.chars().count() > 120
                        || e.note.chars().count() > 256
                        || e.folder.chars().count() > 48
                        || e.folder.chars().any(char::is_control)
                        || e.used_at > 8_640_000_000_000_000
                        || e.icon > 5
                })
            {
                return Err(invalid.into());
            }
            Ok(json!(entries))
        }
        "draft" => {
            let draft: Draft = serde_json::from_value(record.clone()).map_err(|_| invalid)?;
            let allowed = editor_values(cfg);
            if draft.base.len() != draft.edits.len()
                || draft.edits.iter().any(|(field, value)| {
                    !allowed.contains_key(field)
                        || !draft.base.contains_key(field)
                        || [value, &draft.base[field]].iter().any(|v| {
                            v.is_object()
                                || v.to_string().len() > 1024
                                || v.as_array().is_some_and(|a| {
                                    a.iter().any(|x| x.is_object() || x.is_array())
                                })
                        })
                })
            {
                return Err(invalid.into());
            }
            Ok(json!(draft))
        }
        _ => Err(invalid.into()),
    }
}
pub(super) fn handle(base: &Config, data: &Value) -> Result<Value, String> {
    let save = match data["action"].as_str() {
        Some("workspaceSave") => true,
        Some("workspaceLoad") => false,
        _ => return Err("Неизвестная команда.".into()),
    };
    let key = data["key"].as_str().ok_or("Missing key")?;
    let file = match key {
        "library" => "silune-library.json",
        "draft" => "silune-draft.json",
        _ => return Err("Invalid record type".into()),
    };
    let path = base.path.with_file_name(file);
    if save {
        let record = validated(base, key, data.get("record").ok_or("Missing record")?)?;
        let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX {
            return Err("Record too large".into());
        }
        config::replace_file(&path, &bytes).map_err(|e| e.to_string())?;
        return Ok(json!({"saved":true}));
    }
    let mut bytes = Vec::new();
    match std::fs::File::open(&path) {
        Ok(f) => {
            f.take(MAX + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Value::Null),
        Err(e) => return Err(e.to_string()),
    }
    if bytes.len() as u64 > MAX {
        return Err("Record too large".into());
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    loaded(base, key, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drafts_are_scoped_and_exclude_protected_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = Config::from_defaults(tmp.path().join("config.json"));
        let get = json!({"action":"workspaceLoad","key":"draft"});
        assert_eq!(handle(&cfg, &get).unwrap(), Value::Null);
        let draft = json!({"base":{"monitor":1},"edits":{"monitor":2}});
        let save = |record: Value| {
            handle(
                &cfg,
                &json!({"action":"workspaceSave","key":"draft","record":record}),
            )
        };
        save(draft.clone()).unwrap();
        for bad in [
            json!({"edits":{"monitor":2},"base":{}}),
            json!({"edits":{"monitor":{}},"base":{"monitor":0}}),
            json!({"edits":{"hid_vid":2},"base":{"hid_vid":1}}),
            json!({"edits":{"aim_enabled":true},"base":{"aim_enabled":false}}),
        ] {
            assert!(save(bad).is_err());
        }
        assert_eq!(handle(&cfg, &get).unwrap(), draft);
        save(Value::Null).unwrap();
        assert_eq!(handle(&cfg, &get).unwrap(), Value::Null);
        assert!(!cfg.path.exists());
        assert!(handle(&cfg, &json!({"action":"workspaceLoad","key":"../config"})).is_err());
    }

    #[test]
    fn older_drafts_retain_trigger_edits_without_rewriting_the_source() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = Config::from_defaults(tmp.path().join("config.json"));
        let path = tmp.path().join("silune-draft.json");
        let read = || handle(&cfg, &json!({"action":"workspaceLoad","key":"draft"}));
        let legacy = json!({
            "base": {"aim_speed":1.0, "capture_fps":60},
            "edits": {"aim_speed":1.5, "capture_fps":90}
        })
        .to_string();
        std::fs::write(&path, &legacy).unwrap();
        assert_eq!(
            read().unwrap(),
            json!({"base":{"capture_fps":60},"edits":{"capture_fps":90}})
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
        std::fs::write(
            &path,
            br#"{"base":{"aim_enabled":false},"edits":{"aim_enabled":true}}"#,
        )
        .unwrap();
        assert_eq!(read().unwrap(), Value::Null);
        std::fs::write(&path, br#"{"base":{"aim_enabled":false,"hid_vid":2},"edits":{"aim_enabled":true,"hid_vid":3}}"#).unwrap();
        assert!(read().is_err());
    }

    #[test]
    fn library_names_and_notes_are_bounded() {
        let cfg = Config::from_defaults("offline.json");
        assert!(validated(
            &cfg,
            "library",
            &json!([{"name":"Набор","tags":"desk","icon":5}])
        )
        .is_ok());
        for v in [
            json!({"name":"   "}),
            json!({"name":"S","note":"n".repeat(257)}),
            json!({"name":"S","icon":6}),
        ] {
            assert!(validated(&cfg, "library", &json!([v])).is_err());
        }
    }
}
