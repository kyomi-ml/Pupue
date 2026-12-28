//! Profile commands for the desktop shell. The host chooses the active path.
//! Reading a preset, an import or a history entry is a preview only. Applying
//! the resulting editor patch uses the same conflict checks as manual edits.

use super::{editor_values, FIELDS};
use crate::config::{Config, ConfigError};
use crate::{profile_history, profiles, profiles_transfer};
use serde_json::{json, Map, Value};

fn preset_error(error: ConfigError) -> String {
    match error {
        ConfigError::Invalid(reason) => match reason.as_str() {
            "Invalid preset name" => {
                "Для названия нужны 1–24 символа. Начните с буквы или цифры.".into()
            }
            "Invalid preset fields" | "Invalid preset data" | "Invalid preset list" => {
                "Неверный формат локального набора настроек.".into()
            }
            "Preset changed" | "Preset name unavailable" => {
                "Название уже занято, набор изменился или достигнут лимит в 9 наборов.".into()
            }
            "No such preset" => "Набор не найден. Обновите список.".into(),
            _ => "Проверьте содержимое набора и сочетания клавиш.".into(),
        },
        _ => "Не удалось открыть или сохранить наборы настроек.".into(),
    }
}

fn name<'a>(message: &'a Value, field: &str) -> Result<&'a str, String> {
    message[field]
        .as_str()
        .filter(|s| !s.is_empty() && s.chars().count() <= 24)
        .ok_or_else(|| "Введите название от 1 до 24 символов.".into())
}

fn list(base: &Config, items: &Map<String, Value>) -> Value {
    let revisions: Vec<_> = profile_history::revisions(&base.path)
        .into_iter()
        .take(profile_history::HISTORY_LIMIT)
        .map(|r| json!({"id": r.id, "stamp": r.saved_at.to_rfc3339()}))
        .collect();
    json!({
        "profileName":profiles::matching_name(base),
        "presets": items.keys().collect::<Vec<_>>(),
        "revisions": revisions,
        "limit": profiles::MAX_PRESETS,
    })
}

fn lookup(base: &Config, name: &str) -> Result<Map<String, Value>, String> {
    profiles::presets(&base.path)
        .map_err(preset_error)?
        .remove(name)
        .and_then(|v| match v {
            Value::Object(fields) => Some(fields),
            _ => None,
        })
        .ok_or_else(|| "Набор не найден. Обновите список.".into())
}

fn preview(base: &Config, fields: &Map<String, Value>) -> Value {
    let mut edits = Map::new();
    let mut changes = Vec::new();
    let visible = editor_values(base);
    for spec in FIELDS {
        if let Some(after) = fields.get(spec.key) {
            let before = &visible[spec.key];
            edits.insert(spec.key.to_owned(), after.clone());
            if before != after {
                changes.push(json!({"key": spec.key, "before": before, "after": after}));
            }
        }
    }
    // Never return arbitrary revision keys or details of secret fields.
    let skipped: Vec<_> = profiles::FIELD_NAMES
        .into_iter()
        .filter(|key| fields.contains_key(*key) && !edits.contains_key(*key))
        .collect();
    json!({"edits": edits, "changes": changes, "skipped": skipped})
}

fn create(base: &Config, name: &str, fields: &Map<String, Value>) -> Result<Value, String> {
    let items = profiles::edit(&base.path, name, Some(fields), None).map_err(preset_error)?;
    Ok(list(base, &items))
}

/// Operate on local named presets and verified revisions. No user-supplied
/// filenames cross this boundary. Portable JSON retains its existing schema
/// and never includes credentials, runtime flags or hardware identifiers.
pub fn profile_command(base: &Config, message: &Value) -> Result<Value, String> {
    let path = &base.path;
    let action = message["action"]
        .as_str()
        .ok_or("Не указано действие для профиля.")?;
    match action {
        "profiles" => Ok(list(base, &profiles::presets(path).map_err(preset_error)?)),
        "presetRead" => Ok(preview(base, &lookup(base, name(message, "name")?)?)),
        "revisionRead" => {
            let id = message["id"]
                .as_str()
                .filter(|id| id.len() <= 88)
                .ok_or("Выберите запись из истории.")?;
            let (_, checked) = profile_history::selected(path, id)
                .map_err(|_| "Ревизия недоступна или не прошла проверку целостности.")?;
            Ok(preview(base, &checked))
        }
        "presetSave" => create(base, name(message, "name")?, &base.data),
        "presetRename" | "presetDuplicate" => {
            let items = profiles::copy_named(
                path,
                name(message, "name")?,
                name(message, "newName")?,
                action == "presetRename",
            )
            .map_err(preset_error)?;
            Ok(list(base, &items))
        }
        "presetDelete" => {
            let target = name(message, "name")?;
            let previous = lookup(base, target)?;
            let items =
                profiles::edit(path, target, None, Some(&previous)).map_err(preset_error)?;
            Ok(list(base, &items))
        }
        "presetExport" => {
            let fields = if message.get("name").is_some() {
                lookup(base, name(message, "name")?)?
            } else {
                profiles::snapshot(&base.data)
            };
            let content = profiles_transfer::encode_text(&fields).map_err(|_| {
                "Набор нельзя экспортировать. Проверьте сочетания клавиш и режим отображения."
            })?;
            Ok(json!({"filename": profiles_transfer::FILENAME, "content": content}))
        }
        "presetImport" => {
            let content = message["content"]
                .as_str()
                .ok_or("Выберите файл с настройками.")?;
            if content.len() > profiles_transfer::LIMIT {
                return Err("Размер набора превышает 16 КиБ.".into());
            }
            let fields = profiles_transfer::decode_text(content)
                .map_err(|_| "Проверьте формат, контрольную сумму и сочетания клавиш набора.")?;
            if message.get("name").is_some() {
                create(base, name(message, "name")?, &fields)
            } else {
                Ok(preview(base, &fields))
            }
        }
        _ => Err("Неизвестное действие для профиля.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config, integrity};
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

    #[test]
    fn create_duplicate_rename_delete_and_limit_leave_active_profile_alone() {
        let (_dir, cfg) = setup();
        let original = fs::read(&cfg.path).unwrap();
        let command = |v| profile_command(&cfg, &v);
        assert_eq!(
            command(json!({"action":"profiles"})).unwrap()["presets"],
            json!([])
        );
        command(json!({"action":"presetSave", "name":"Игры"})).unwrap();
        command(json!({"action":"presetDuplicate", "name":"Игры", "newName":"Копия"})).unwrap();
        let file = profiles::presets_path(&cfg.path).unwrap();
        let before = fs::read(&file).unwrap();
        for invalid in [
            "игры",
            "../external",
            " имя",
            "",
            "0123456789012345678901234",
        ] {
            assert!(
                command(json!({"action":"presetRename","name":"Копия","newName":invalid})).is_err()
            );
            assert_eq!(fs::read(&file).unwrap(), before);
        }
        for i in 3..=profiles::MAX_PRESETS {
            command(json!({"action":"presetSave","name":format!("n{i}")})).unwrap();
        }
        assert!(command(json!({"action":"presetSave","name":"Лишний"})).is_err());
        let renamed =
            command(json!({"action":"presetRename","name":"Копия","newName":"Второй"})).unwrap();
        assert_eq!(
            renamed["presets"].as_array().unwrap().len(),
            profiles::MAX_PRESETS
        );
        let deleted = command(json!({"action":"presetDelete","name":"Второй"})).unwrap();
        assert_eq!(
            deleted["presets"].as_array().unwrap().len(),
            profiles::MAX_PRESETS - 1
        );
        let read = command(json!({"action":"presetRead","name":"Игры"})).unwrap();
        assert_eq!(read["edits"].as_object().unwrap().len(), 7);
        assert_eq!(read["skipped"].as_array().unwrap().len(), 16);
        assert_eq!(read["changes"], json!([]));
        assert_eq!(fs::read(&cfg.path).unwrap(), original);
    }

    #[test]
    fn export_import_preview_cannot_inject_secret_fields_or_write_active_profile() {
        let (_dir, mut cfg) = setup();
        cfg.set("monitor", json!(5));
        cfg.set("hid_serial", json!("sensitive-canary"));
        cfg.save().unwrap();
        let result = profile_command(&cfg, &json!({"action":"presetExport"})).unwrap();
        let content = result["content"].as_str().unwrap();
        assert!(!content.contains("sensitive-canary"));
        assert!(!content.contains("auth_key"));
        let mut value: Value = serde_json::from_str(content).unwrap();
        cfg.set("monitor", json!(3));
        cfg.save().unwrap();
        let original = fs::read(&cfg.path).unwrap();
        let import = |content: &str| {
            profile_command(&cfg, &json!({"action":"presetImport","content":content}))
        };
        let preview = import(content).unwrap();
        assert_eq!(
            preview["changes"],
            json!([{"key":"monitor","before":3,"after":5}])
        );
        assert_eq!(preview["edits"].as_object().unwrap().len(), 7);
        value["settings"]["monitor"] = json!(4);
        assert!(import(&value.to_string()).is_err());
        value["settings"]["monitor"] = json!(5);
        value["settings"]["auth_key"] = json!("sensitive-canary");
        assert!(import(&value.to_string()).is_err());
        assert!(import(&" ".repeat(profiles_transfer::LIMIT + 1)).is_err());
        assert!(!profiles::presets_path(&cfg.path).unwrap().exists());
        let saved = profile_command(
            &cfg,
            &json!({"action":"presetImport","content":content,"name":"Стенд"}),
        )
        .unwrap();
        assert_eq!(saved["presets"], json!(["Стенд"]));
        let exported =
            profile_command(&cfg, &json!({"action":"presetExport","name":"Стенд"})).unwrap();
        assert_eq!(
            profiles_transfer::decode_text(exported["content"].as_str().unwrap()).unwrap()
                ["monitor"],
            5
        );
        assert_eq!(fs::read(&cfg.path).unwrap(), original);
        assert!(!cfg
            .path
            .with_file_name(profiles_transfer::FILENAME)
            .exists());
    }

    #[test]
    fn history_preview_filters_credentials_and_checks_integrity_without_restoring() {
        let (_dir, mut cfg) = setup();
        cfg.set("hid_serial", json!("sensitive-canary"));
        cfg.set("capture_fps", json!(120));
        cfg.save().unwrap();
        cfg.set("capture_fps", json!(75));
        cfg.save().unwrap();
        let original = fs::read(&cfg.path).unwrap();
        let entries = profile_command(&cfg, &json!({"action":"profiles"})).unwrap();
        let first = &entries["revisions"][0];
        assert!(first["stamp"].as_str().is_some());
        let id = first["id"].as_str().unwrap();
        let preview = |id: &str| profile_command(&cfg, &json!({"action":"revisionRead","id":id}));
        let result = preview(id).unwrap();
        let edits = result["edits"].as_object().unwrap();
        assert_eq!(edits.len(), FIELDS.len());
        assert!(edits.keys().all(|key| !key.starts_with("aim_")));
        assert_eq!(
            result["changes"],
            json!([{"key":"capture_fps","before":75,"after":120}])
        );
        assert!(!result.to_string().contains("auth_key"));
        assert!(!result.to_string().contains("sensitive-canary"));
        assert!(preview("../../config").is_err());
        fs::write(
            profile_history::folder(&cfg.path).join(format!("{id}.json")),
            b"{}",
        )
        .unwrap();
        assert!(preview(id).is_err());
        assert_eq!(fs::read(&cfg.path).unwrap(), original);
    }
}
