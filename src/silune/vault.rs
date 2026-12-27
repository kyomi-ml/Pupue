//! Desktop checkpoints and portable preset collections. All host paths are
//! derived from the active profile. No path or credential crosses the bridge.
use super::upgrade;
use crate::{
    config::{self, Config, ProfileLock},
    control_center::editor_values,
    privacy, profiles, profiles_transfer, safeio,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

const ARCHIVE: &str = "silune.presets";
const LIMIT: usize = 65_536;
const INVALID: &str = "invalid";
const CHANGED: &str = "changed";

fn directory(cfg: &Config) -> Result<PathBuf, String> {
    let base = cfg.path.parent().ok_or(INVALID)?;
    let dir = base.join(upgrade::ROOT);
    if safeio::has_reparse_component(&dir) {
        return Err(INVALID.into());
    }
    Ok(dir)
}

fn allowed(name: &str) -> bool {
    name.len() <= 68
        && (name.starts_with("before-v") || name.starts_with("manual-"))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}

fn describe(path: &Path, id: &str) -> Value {
    let mut total = 0;
    let mut files = Vec::new();
    for file in upgrade::FILES {
        if let Ok(stat) = fs::symlink_metadata(path.join(file)) {
            if stat.is_file() {
                total += stat.len();
                files.push(file);
            }
        }
    }
    let presets = path.join(upgrade::PRESETS);
    let count = if presets.exists() {
        safeio::read_limited(&presets, LIMIT as u64, false)
            .ok()
            .and_then(|bytes| profiles::decode_presets(&bytes).ok())
            .map(|v| v.len())
    } else {
        Some(0)
    };
    let time = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .map(chrono::DateTime::<chrono::Utc>::from);
    let status = if !path.join(upgrade::SUMS).exists() {
        "legacy"
    } else if count.is_some() && upgrade::verified(path).is_ok() {
        "verified"
    } else {
        "invalid"
    };
    json!({"id":id,"time":time,"files":files,"bytes":total,"presets":count,"status":status})
}

fn list(cfg: &Config) -> Result<Value, String> {
    let dir = directory(cfg)?;
    let mut copies = Vec::new();
    if dir.try_exists().map_err(|_| INVALID)? {
        for entry in fs::read_dir(dir).map_err(|_| INVALID)?.take(256).flatten() {
            let id = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if allowed(&id) && !safeio::has_reparse_component(&path) && path.is_dir() {
                copies.push(describe(&path, &id));
            }
        }
        copies.sort_by(|a, b| b["time"].as_str().cmp(&a["time"].as_str()));
    }
    Ok(json!({"copies":copies}))
}

fn capture(cfg: &Config) -> Result<Value, String> {
    let dir = directory(cfg)?;
    let _lock = ProfileLock::acquire(&cfg.path).map_err(|_| CHANGED)?;
    safeio::regular_file(&cfg.path, false).map_err(|_| INVALID)?;
    let current = config::load(&cfg.path, &mut |_| {});
    if !current.source_ok || !current.seal_ok || current.profile_restricted {
        return Err(INVALID.into());
    }
    if !dir.exists() {
        fs::create_dir(&dir).map_err(|_| INVALID)?;
        privacy::restrict_acl(&dir).map_err(|_| INVALID)?;
    }
    let id = format!("manual-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f"));
    upgrade::publish(&current, &dir, &dir.join(id), true).map_err(|_| INVALID)?;
    list(cfg)
}

fn restore(cfg: &Config, id: &str) -> Result<Value, String> {
    if !allowed(id) {
        return Err(INVALID.into());
    }
    let dir = directory(cfg)?;
    let name = format!(
        "restored-{}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")
    );
    let dest = dir.join(&name);
    upgrade::restore(&dir.join(id), &dest).map_err(|_| INVALID)?;
    let path = dest.join("config.json");
    let restored = config::load(&path, &mut |_| {});
    let mut edits = editor_values(&restored);
    edits.retain(|key, _| profiles_transfer::KEYS.contains(&key.as_str()));
    Ok(json!({"folder":name,"edits":edits}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Collection {
    format: String,
    version: u8,
    presets: Map<String, Value>,
}

fn collection(data: &Value) -> Result<Map<String, Value>, String> {
    let content = data["content"]
        .as_str()
        .filter(|s| s.len() <= LIMIT)
        .ok_or(INVALID)?;
    let input: Collection = serde_json::from_str(content).map_err(|_| INVALID)?;
    if input.format != ARCHIVE || input.version != 1 || input.presets.is_empty() {
        return Err(INVALID.into());
    }
    let raw = serde_json::to_vec(&input.presets).map_err(|_| INVALID)?;
    profiles::decode_presets(&raw).map_err(|_| INVALID.into())
}

fn share(cfg: &Config, data: &Value, op: &str) -> Result<Value, String> {
    let file = profiles::presets_path(&cfg.path).map_err(|_| INVALID)?;
    let _lock = ProfileLock::acquire(&file).map_err(|_| CHANGED)?;
    let mut items = profiles::presets(&cfg.path).map_err(|_| INVALID)?;
    if op == "export" {
        if items.is_empty() {
            return Err("empty".into());
        }
        let content = json!({"format":ARCHIVE,"version":1,"presets":items}).to_string();
        if content.len() > LIMIT {
            return Err(INVALID.into());
        }
        return Ok(json!({"content":content,"names":items.keys().collect::<Vec<_>>()}));
    }
    let batch = collection(data)?;
    let mut available = Vec::new();
    let mut conflicts = Vec::new();
    for name in batch.keys() {
        if items
            .keys()
            .any(|key| profiles::casefold(key) == profiles::casefold(name))
        {
            conflicts.push(name);
        } else {
            available.push(name);
        }
    }
    let room = profiles::MAX_PRESETS.saturating_sub(items.len());
    if op == "preview" {
        let visible = editor_values(cfg);
        let mut fields = Map::new();
        for (name, values) in &batch {
            let mut editable = values.as_object().ok_or(INVALID)?.clone();
            editable.retain(|key, _| visible.contains_key(key));
            fields.insert(name.clone(), Value::Object(editable));
        }
        return Ok(json!({"names":available,"conflicts":conflicts,"room":room,"fields":fields}));
    }
    let chosen = data["names"].as_array().ok_or(INVALID)?;
    if chosen.is_empty() || chosen.len() > room {
        return Err(CHANGED.into());
    }
    for key in chosen {
        let key = key.as_str().ok_or(INVALID)?;
        if !available.iter().any(|n| n.as_str() == key) || items.contains_key(key) {
            return Err(CHANGED.into());
        }
        items.insert(key.to_owned(), batch[key].clone());
    }
    let bytes = serde_json::to_vec_pretty(&items).map_err(|_| INVALID)?;
    profiles::decode_presets(&bytes).map_err(|_| INVALID)?;
    config::replace_private(&file, &bytes).map_err(|_| INVALID)?;
    Ok(json!({"imported":chosen.len()}))
}

pub(super) fn execute(cfg: &Config, data: &Value) -> Result<Value, String> {
    let op = data["operation"].as_str().ok_or(INVALID)?;
    match op {
        "list" => list(cfg),
        "create" if data["confirmed"] == true => capture(cfg),
        "restore" if data["confirmed"] == true => restore(cfg, data["id"].as_str().ok_or(INVALID)?),
        "export" | "preview" => share(cfg, data, op),
        "import" if data["confirmed"] == true => share(cfg, data, op),
        _ => Err(INVALID.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkpoints_are_local_and_only_restore_to_new_directories() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::new(
            dir.path().join("config.json"),
            crate::integrity::seal(&config::defaults()),
        );
        cfg.save().unwrap();
        let original = fs::read(&cfg.path).unwrap();
        let result = execute(&cfg, &json!({"operation":"create","confirmed":true})).unwrap();
        let first = &result["copies"][0];
        assert_eq!(first["status"], "verified");
        let preview = restore(&cfg, first["id"].as_str().unwrap()).unwrap();
        assert!(preview["edits"].get("auth_key").is_none());
        assert!(directory(&cfg)
            .unwrap()
            .join(preview["folder"].as_str().unwrap())
            .join("config.json")
            .is_file());
        assert!(restore(&cfg, "manual-../../data").is_err());
        assert_eq!(fs::read(&cfg.path).unwrap(), original);
    }
    #[test]
    fn preset_collection_is_atomic_and_does_not_replace_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let source = Config::from_defaults(dir.path().join("source.json"));
        let dest = Config::from_defaults(dir.path().join("destination.json"));
        for name in ["Desk", "Travel"] {
            profiles::edit(&source.path, name, Some(&source.data), None).unwrap();
        }
        let out = share(&source, &Value::Null, "export").unwrap();
        assert!(!out["content"].as_str().unwrap().contains("auth_key"));
        assert_eq!(
            share(&dest, &out, "preview").unwrap()["names"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        profiles::edit(&dest.path, "desk", Some(&dest.data), None).unwrap();
        let mut request = json!({"operation":"import","content":out["content"],"names":["Travel","Desk"],"confirmed":true});
        assert!(execute(&dest, &request).is_err());
        assert_eq!(profiles::presets(&dest.path).unwrap().len(), 1);
        request["names"] = json!(["Travel"]);
        assert_eq!(execute(&dest, &request).unwrap()["imported"], 1);
        assert!(execute(&dest, &request).is_err());
        request["content"] =
            json!(r#"{"format":"silune.presets","version":1,"presets":{"Oops":{"auth_key":1}}}"#);
        assert!(share(&dest, &request, "preview").is_err());
    }
}
