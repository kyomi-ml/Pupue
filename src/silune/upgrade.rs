//! Preserve the portable settings and optional desktop records once per minor
//! release. The original profile, keys and runtime data never enter this folder.
use super::{extensions, placement::Placement, preferences::Preferences};
use crate::{
    config::{Config, ProfileLock},
    privacy, profiles_transfer, safeio,
};
use std::{fs, io::Write, path::Path};

const ROOT: &str = "upgrade-backups";
const BEFORE: &str = concat!("before-v", env!("CARGO_PKG_VERSION_MAJOR"));
const CHECKPOINT: &str = concat!(
    "before-v",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);
const UI: &str = "silune-ui.json";
const WINDOW: &str = "silune-window.json";
const LIBRARY: &str = "silune-library.json";
const DRAFT: &str = "silune-draft.json";

fn write_verified(stage: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let path = stage.join(name);
    let mut file = fs::File::create_new(&path).map_err(|e| e.to_string())?;
    privacy::restrict_acl(&path)?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    if safeio::read_limited(&path, bytes.len() as u64, false)? != bytes {
        return Err("Snapshot verification failed".into());
    }
    Ok(())
}

fn copy_optional(cfg: &Config, stage: &Path, name: &str) -> Result<(), String> {
    let path = cfg.path.with_file_name(name);
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let limit = if matches!(name, UI | WINDOW) {
        8192
    } else {
        32768
    };
    let mut bytes = safeio::read_limited(&path, limit, false)?;
    match name {
        UI if serde_json::from_slice::<Preferences>(&bytes).is_ok_and(|prefs| prefs.valid()) => {}
        WINDOW if serde_json::from_slice::<Placement>(&bytes).is_ok_and(|p| p.rect().is_some()) => {
        }
        LIBRARY | DRAFT => {
            let key = if name == LIBRARY { "library" } else { "draft" };
            let raw = serde_json::from_slice(&bytes).map_err(|_| "Invalid desktop record")?;
            let record = extensions::validated(cfg, key, &raw)?;
            bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
            if bytes.len() as u64 > limit {
                return Err("Desktop record too large".into());
            }
        }
        _ => return Err("Invalid desktop settings".into()),
    }
    write_verified(stage, name, &bytes)
}

const SUMS: &str = "SHA256SUMS.txt";

/// Use only the known filenames, never a path supplied by a manifest.
fn inventory(dir: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut sums = String::new();
    for name in [profiles_transfer::FILENAME, UI, WINDOW, LIBRARY, DRAFT] {
        let path = dir.join(name);
        if name != profiles_transfer::FILENAME && !path.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let bytes = safeio::read_limited(&path, 32768, false)?;
        sums.push_str(&format!("{:x}  {name}\n", Sha256::digest(&bytes)));
    }
    Ok(sums)
}

fn verified(dir: &Path) -> Result<(), String> {
    profiles_transfer::read(&dir.join("config.json"))?;
    let expected = safeio::read_limited(&dir.join(SUMS), 1024, false)?;
    if inventory(dir)?.as_bytes() != expected {
        return Err("Incomplete desktop checkpoint".into());
    }
    Ok(())
}

/// Keep the original major backup for older versions. Make an independent
/// checkpoint per minor version, preserving corrupt copies for manual recovery.
pub fn snapshot(cfg: &Config) -> Result<(), String> {
    if !cfg.source_ok || !cfg.seal_ok || cfg.profile_restricted {
        return Err("Cannot snapshot this profile".into());
    }
    let base = cfg.path.parent().ok_or("Missing profile directory")?;
    let root = base.join(ROOT);
    let _lock = ProfileLock::acquire(&cfg.path).map_err(|e| e.to_string())?;
    if safeio::has_reparse_component(&root) {
        return Err("Unsafe backup directory".into());
    }
    safeio::regular_file(&cfg.path, false)?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    safeio::canonical_under(&root, base)?;
    let major = root.join(BEFORE);
    if !safeio::has_reparse_component(&major) && !major.try_exists().map_err(|e| e.to_string())? {
        publish(cfg, &root, &major, false)?;
    }
    for target in [
        root.join(CHECKPOINT),
        root.join(format!("{CHECKPOINT}.recovered")),
    ] {
        if safeio::has_reparse_component(&target) {
            return Err("Unsafe backup directory".into());
        }
        if !target.try_exists().map_err(|e| e.to_string())? {
            return publish(cfg, &root, &target, true);
        }
        if verified(&target).is_ok() {
            return Ok(());
        }
    }
    Err("Both desktop checkpoints are damaged. Preserve them before retrying.".into())
}

fn publish(cfg: &Config, root: &Path, target: &Path, with_sums: bool) -> Result<(), String> {
    let settings = profiles_transfer::portable(&cfg.data)?;
    let content = profiles_transfer::encode_text(&settings)?;
    let stage = tempfile::Builder::new()
        .prefix(".partial-")
        .tempdir_in(root)
        .map_err(|e| e.to_string())?;
    privacy::restrict_acl(stage.path())?;
    write_verified(
        stage.path(),
        profiles_transfer::FILENAME,
        content.as_bytes(),
    )?;
    for name in [UI, WINDOW, LIBRARY, DRAFT] {
        copy_optional(cfg, stage.path(), name)?;
    }
    if with_sums {
        let sums = inventory(stage.path())?;
        write_verified(stage.path(), SUMS, sums.as_bytes())?;
        verified(stage.path())?;
    }
    fs::rename(stage.path(), target).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(dir: &Path) -> Config {
        let mut cfg = Config::from_defaults(dir.join("config.json"));
        cfg.set("hid_serial", json!("private-local-identifier"));
        cfg.set("auth_key", json!("private-local-key"));
        fs::write(&cfg.path, serde_json::to_vec(&cfg.data).unwrap()).unwrap();
        cfg
    }

    #[test]
    fn preserves_legacy_settings_once_without_private_or_runtime_data() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let cfg = fixture(dir);
        let profile = fs::read(&cfg.path).unwrap();
        let prefs = br#"{"still":true,"opaque":true,"scale":90,"pauseWave":true}"#;
        fs::write(dir.join(UI), prefs).unwrap();
        fs::write(dir.join(WINDOW), br#"{"rect":[40,40,928,616],"dpi":96}"#).unwrap();
        fs::write(dir.join(LIBRARY), br#"[{"name":"old","starred":true}]"#).unwrap();
        fs::write(dir.join(DRAFT), br#"{"base":{},"edits":{}}"#).unwrap();
        fs::write(dir.join("lab-reports.json"), "private-local-data").unwrap();
        snapshot(&cfg).unwrap();
        let target = dir.join(ROOT).join(BEFORE);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 5);
        for name in [UI, WINDOW, LIBRARY, DRAFT, profiles_transfer::FILENAME] {
            let text = fs::read_to_string(target.join(name)).unwrap();
            assert!(!text.contains("private-local-") && !text.contains("auth_key"));
        }
        assert_eq!(
            profiles_transfer::read(&target.join("config.json")).unwrap(),
            profiles_transfer::portable(&cfg.data).unwrap()
        );
        fs::write(dir.join(UI), br#"{"still":false,"opaque":false}"#).unwrap();
        snapshot(&cfg).unwrap();
        assert_eq!(fs::read(target.join(UI)).unwrap(), prefs);
        assert_eq!(fs::read(cfg.path).unwrap(), profile);
    }

    #[test]
    fn incomplete_snapshot_is_not_published_and_can_be_retried() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let cfg = fixture(dir);
        let root = dir.join(ROOT);
        for bad in [
            br#"{"base":{"auth_key":0},"edits":{"auth_key":1}}"#.to_vec(),
            vec![b' '; 32769],
        ] {
            fs::write(dir.join(DRAFT), bad).unwrap();
            assert!(snapshot(&cfg).is_err());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
        fs::remove_file(dir.join(DRAFT)).unwrap();
        let orphan = root.join(".partial-interrupted");
        fs::create_dir(&orphan).unwrap();
        snapshot(&cfg).unwrap();
        assert!(root
            .join(BEFORE)
            .join(profiles_transfer::FILENAME)
            .is_file());
        assert!(orphan.is_dir());
    }

    #[test]
    fn corrupted_checkpoint_is_kept_and_recovered_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = fixture(tmp.path());
        let root = tmp.path().join(ROOT);
        let target = root.join(CHECKPOINT);
        let ui = tmp.path().join(UI);
        let prefs = br#"{"still":true,"opaque":true}"#;
        fs::write(&ui, prefs).unwrap();
        snapshot(&cfg).unwrap();
        assert_eq!(fs::read(target.join(UI)).unwrap(), prefs);
        fs::remove_file(target.join(UI)).unwrap();
        fs::write(&ui, br#"{"still":false,"opaque":false}"#).unwrap();
        snapshot(&cfg).unwrap();
        let recovered = root.join(format!("{CHECKPOINT}.recovered"));
        let saved = fs::read(recovered.join(UI)).unwrap();
        assert_eq!(saved, fs::read(&ui).unwrap());
        assert!(!target.join(UI).exists());
        assert_eq!(fs::read(root.join(BEFORE).join(UI)).unwrap(), prefs);
        fs::write(&ui, prefs).unwrap();
        snapshot(&cfg).unwrap();
        assert_eq!(fs::read(recovered.join(UI)).unwrap(), saved);
        let portable = recovered.join(profiles_transfer::FILENAME);
        fs::write(&portable, b"{").unwrap();
        assert!(snapshot(&cfg).is_err());
        assert_eq!(fs::read(portable).unwrap(), b"{");
    }

    #[test]
    fn partial_major_backup_is_preserved_and_minor_checkpoint_is_valid() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = fixture(tmp.path());
        let original = fs::read(&cfg.path).unwrap();
        let root = tmp.path().join(ROOT);
        let old = root.join(BEFORE).join(profiles_transfer::FILENAME);
        fs::create_dir_all(root.join(BEFORE)).unwrap();
        fs::write(&old, b"partial").unwrap();
        snapshot(&cfg).unwrap();
        assert_eq!(fs::read(old).unwrap(), b"partial");
        assert_eq!(
            profiles_transfer::read(&root.join(CHECKPOINT).join("config.json")).unwrap(),
            profiles_transfer::portable(&cfg.data).unwrap()
        );
        assert_eq!(fs::read(cfg.path).unwrap(), original);
    }

    #[test]
    fn invalid_or_recovered_profiles_cannot_replace_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = fixture(tmp.path());
        cfg.source_ok = false;
        assert!(snapshot(&cfg).is_err());
        cfg.source_ok = true;
        cfg.seal_ok = false;
        assert!(snapshot(&cfg).is_err());
        assert!(!tmp.path().join(ROOT).exists());
    }
}
