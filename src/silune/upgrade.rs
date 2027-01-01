//! Preserve the portable settings and optional desktop records once per
//! release. The original profile, keys and runtime data never enter this folder.
use super::{extensions, placement::Placement, preferences::Preferences};
use crate::{
    config,
    config::{Config, ProfileLock},
    integrity, privacy, profiles, profiles_transfer, safeio,
};
use silune_studio::ui::checkpoint;
use std::{fs, io::Write, path::Path};

pub(super) const ROOT: &str = "upgrade-backups";
const BEFORE: &str = concat!("before-v", env!("CARGO_PKG_VERSION_MAJOR"));
const CHECKPOINT: &str = concat!(
    "before-v",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    ".",
    env!("CARGO_PKG_VERSION_PATCH")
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
            let record = extensions::loaded(cfg, key, raw)?;
            bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
            if bytes.len() as u64 > limit {
                return Err("Desktop record too large".into());
            }
        }
        _ => return Err("Invalid desktop settings".into()),
    }
    write_verified(stage, name, &bytes)
}

fn copy_studio(source: &Path, stage: &Path, restoring: bool) -> Result<(), String> {
    for (name, limit) in checkpoint::SETTINGS {
        let path = source.join(name);
        if path.try_exists().map_err(|e| e.to_string())? {
            write_verified(stage, name, &safeio::read_limited(&path, limit, false)?)?;
        }
    }
    checkpoint::check_settings(stage).map_err(|e| e.to_string())?;
    let db = source.join(checkpoint::DATABASE);
    if !db.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let destination = stage.join(checkpoint::DATABASE);
    if restoring {
        let mut copy = fs::File::create_new(&destination).map_err(|e| e.to_string())?;
        privacy::restrict_acl(&destination)?;
        stream_database(&db, &mut copy)?;
        copy.sync_all().map_err(|e| e.to_string())?;
        drop(copy);
        // Only the staged bytes will be interpreted, after manifest verification.
    } else {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let path = source.join(format!("{}{suffix}", checkpoint::DATABASE));
            if path.try_exists().map_err(|e| e.to_string())? {
                safeio::regular_file(&path, false)?;
            }
        }
        checkpoint::copy_catalog(&db, &destination).map_err(|e| e.to_string())?;
        privacy::restrict_acl(&destination)?;
    }
    Ok(())
}

fn stream_database(path: &Path, out: &mut impl Write) -> Result<(), String> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    let input = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|e| e.to_string())?;
    let size = safeio::regular_file(path, false)?.len();
    if size == 0 || size > checkpoint::MAX_DB_BYTES {
        return Err("Invalid media catalog backup size".into());
    }
    let bytes = std::io::copy(&mut input.take(size + 1), out).map_err(|e| e.to_string())?;
    if bytes != size {
        return Err("Media catalog changed while reading".into());
    }
    Ok(())
}

pub(super) const FILES: [&str; 10] = [
    profiles_transfer::FILENAME,
    UI,
    WINDOW,
    LIBRARY,
    DRAFT,
    PRESETS,
    checkpoint::SETTINGS[0].0,
    checkpoint::SETTINGS[1].0,
    checkpoint::SETTINGS[2].0,
    checkpoint::DATABASE,
];
pub(super) const PRESETS: &str = "presets.json";
pub(super) const SUMS: &str = "SHA256SUMS.txt";

/// Use only the known filenames, never a path supplied by a manifest.
fn inventory(dir: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut sums = String::new();
    for name in FILES {
        let path = dir.join(name);
        if name != profiles_transfer::FILENAME && !path.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let mut sha = Sha256::new();
        if name == checkpoint::DATABASE {
            stream_database(&path, &mut sha)?;
        } else {
            let limit = checkpoint::SETTINGS
                .iter()
                .find(|(key, _)| *key == name)
                .map_or(if name == PRESETS { 65536 } else { 32768 }, |(_, limit)| {
                    *limit
                });
            sha.update(safeio::read_limited(&path, limit, false)?);
        }
        sums.push_str(&format!("{}  {name}\n", hex::encode(sha.finalize())));
    }
    Ok(sums)
}

pub(super) fn verified(dir: &Path) -> Result<(), String> {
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

pub(super) fn publish(
    cfg: &Config,
    root: &Path,
    target: &Path,
    with_sums: bool,
) -> Result<(), String> {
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
        let path = profiles::presets_path(&cfg.path).map_err(|e| e.to_string())?;
        let _presets_lock = ProfileLock::acquire(&path).map_err(|e| e.to_string())?;
        if path.try_exists().map_err(|e| e.to_string())? {
            let raw = safeio::read_limited(&path, 65536, false)?;
            let clean = profiles::portable_presets(&raw).map_err(|e| e.to_string())?;
            write_verified(stage.path(), PRESETS, &clean)?;
        }
        copy_studio(
            cfg.path.parent().ok_or("Missing profile path")?,
            stage.path(),
            false,
        )?;
        let sums = inventory(stage.path())?;
        write_verified(stage.path(), SUMS, sums.as_bytes())?;
        verified(stage.path())?;
    }
    fs::rename(stage.path(), target).map_err(|e| e.to_string())
}

/// Take one bounded copy of each known record before checking checksums.
/// Only the isolated copy is consumed. Never restore credentials or modify
/// a live installation, even when validation fails part way through.
pub fn restore(source: &Path, destination: &Path) -> Result<(), String> {
    let destination = std::path::absolute(destination).map_err(|e| e.to_string())?;
    let parent = destination.parent().ok_or("Missing destination parent")?;
    if safeio::has_reparse_component(source)
        || safeio::has_reparse_component(&destination)
        || destination.try_exists().map_err(|e| e.to_string())?
        || !parent.is_dir()
    {
        return Err("Choose a new folder in an existing local directory".into());
    }
    let stage = tempfile::Builder::new()
        .prefix(".restore-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    privacy::restrict_acl(stage.path())?;
    for name in [
        profiles_transfer::FILENAME,
        UI,
        WINDOW,
        LIBRARY,
        DRAFT,
        PRESETS,
        SUMS,
    ] {
        let src = source.join(name);
        if src.try_exists().map_err(|e| e.to_string())? {
            let bytes =
                safeio::read_limited(&src, if name == PRESETS { 65536 } else { 32768 }, false)?;
            write_verified(stage.path(), name, &bytes)?;
        }
    }
    copy_studio(source, stage.path(), true)?;
    verified(stage.path())?;
    let db = stage.path().join(checkpoint::DATABASE);
    if db.try_exists().map_err(|e| e.to_string())? {
        checkpoint::validate_catalog(&db).map_err(|e| e.to_string())?;
    }
    let path = stage.path().join("config.json");
    let mut settings = config::defaults();
    settings.extend(profiles_transfer::read(&path)?);
    let sealed = integrity::seal(&settings);
    let bytes = config::encode_config(&sealed, true).map_err(|e| e.to_string())?;
    write_verified(stage.path(), "config.json", &bytes)?;
    let cfg = config::load(&path, &mut |_| {});
    if !cfg.source_ok || !cfg.seal_ok {
        return Err("Restored profile failed verification".into());
    }
    let presets = stage.path().join(PRESETS);
    if presets.try_exists().map_err(|e| e.to_string())? {
        let bytes = safeio::read_limited(&presets, 65536, false)?;
        let clean = profiles::portable_presets(&bytes).map_err(|e| e.to_string())?;
        write_verified(stage.path(), ".config.json.profiles.json", &clean)?;
        fs::remove_file(presets).map_err(|e| e.to_string())?;
    }
    // Validate all optional records using the exact same schema as capture.
    let check = tempfile::tempdir_in(stage.path()).map_err(|e| e.to_string())?;
    for name in [UI, WINDOW, LIBRARY, DRAFT] {
        copy_optional(&cfg, check.path(), name)?;
        if check.path().join(name).exists() {
            fs::rename(check.path().join(name), stage.path().join(name))
                .map_err(|e| e.to_string())?;
        }
    }
    check.close().map_err(|e| e.to_string())?;
    for name in [profiles_transfer::FILENAME, SUMS] {
        fs::remove_file(stage.path().join(name)).map_err(|e| e.to_string())?;
    }
    fs::rename(stage.path(), destination).map_err(|e| e.to_string())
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
    fn restore_keeps_studio_but_excludes_live_credentials() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let cfg = fixture(dir);
        fs::write(dir.join("capture-v1.json"), br#"{"cursor":true}"#).unwrap();
        fs::write(dir.join("recording-rules-v1.json"), br#"{"rules":[]}"#).unwrap();
        fs::write(dir.join("youtube-v1.dpapi"), "excluded").unwrap();
        fs::write(dir.join("twitch-v1.dpapi"), "excluded").unwrap();
        snapshot(&cfg).unwrap();
        let src = dir.join(ROOT).join(CHECKPOINT);
        let copy = dir.join("restored");
        restore(&src, &copy).unwrap();
        for name in ["capture-v1.json", "recording-rules-v1.json"] {
            assert_eq!(
                fs::read(dir.join(name)).unwrap(),
                fs::read(copy.join(name)).unwrap()
            );
        }
        for name in ["youtube-v1.dpapi", "twitch-v1.dpapi"] {
            assert!(!copy.join(name).exists() && !src.join(name).exists());
        }
        fs::write(src.join("capture-v1.json"), "{}").unwrap();
        assert!(restore(&src, &dir.join("corrupted")).is_err());
    }

    #[test]
    fn old_checkpoint_restores_only_supported_draft_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = fixture(tmp.path());
        let old = br#"{"base":{"monitor":1,"aim_enabled":true,"aim_recoil_enabled":true},"edits":{"monitor":2,"aim_enabled":false,"aim_recoil_enabled":false}}"#;
        fs::write(tmp.path().join(DRAFT), old).unwrap();
        // Simulate the checkpoint created by 7.0.2, before the next minor
        // version reads the same mixed draft.
        let root = tmp.path().join(ROOT);
        fs::create_dir(&root).unwrap();
        let previous = root.join("before-v7.0");
        publish(&cfg, &root, &previous, true).unwrap();
        fs::write(previous.join(DRAFT), old).unwrap();
        let sums = inventory(&previous).unwrap();
        fs::write(previous.join(SUMS), &sums).unwrap();
        verified(&previous).unwrap();

        snapshot(&cfg).unwrap();
        let current = root.join(CHECKPOINT);
        assert_ne!(current, previous);
        verified(&current).unwrap();
        let read = |folder: &Path| {
            serde_json::from_slice::<serde_json::Value>(&fs::read(folder.join(DRAFT)).unwrap())
                .unwrap()
        };
        let expected = json!({"base":{"monitor":1},"edits":{"monitor":2}});
        assert_eq!(read(&current), expected);
        assert_eq!(fs::read(tmp.path().join(DRAFT)).unwrap(), old);

        let target = tmp.path().join("restored");
        restore(&previous, &target).unwrap();
        assert_eq!(read(&target), expected);
        assert_eq!(fs::read(previous.join(DRAFT)).unwrap(), old);
        assert_eq!(fs::read_to_string(previous.join(SUMS)).unwrap(), sums);
        verified(&previous).unwrap();
    }

    #[test]
    fn desktop_restore_is_validated_private_and_non_destructive() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = fixture(tmp.path());
        let mut settings = cfg.data.clone();
        for (name, fps) in [("Desk", 60), ("Travel", 120)] {
            settings.insert("capture_fps".to_owned(), json!(fps));
            profiles::edit(&cfg.path, name, Some(&settings), None).unwrap();
        }
        let raw = fs::read(profiles::presets_path(&cfg.path).unwrap()).unwrap();
        fs::write(
            tmp.path().join(LIBRARY),
            br#"[{"name":"Desk","starred":true}]"#,
        )
        .unwrap();
        snapshot(&cfg).unwrap();
        let src = tmp.path().join(ROOT).join(CHECKPOINT);
        assert_eq!(fs::read(src.join(PRESETS)).unwrap(), raw);
        let dest = tmp.path().join("restored");
        restore(&src, &dest).unwrap();
        let restored = dest.join("config.json");
        let data = config::load(&restored, &mut |_| {});
        assert!(data.source_ok && data.seal_ok);
        assert_ne!(data.data["auth_key"], "private-local-key");
        assert_eq!(
            fs::read(profiles::presets_path(&restored).unwrap()).unwrap(),
            raw
        );
        assert_eq!(
            profiles::presets(&restored).unwrap()["Travel"]["capture_fps"],
            120
        );
        assert_eq!(
            fs::read(dest.join(LIBRARY)).unwrap(),
            fs::read(src.join(LIBRARY)).unwrap()
        );
        assert!(restore(&src, &dest).is_err());
        fs::write(src.join(PRESETS), "{}").unwrap();
        let second = tmp.path().join("second");
        assert!(restore(&src, &second).is_err());
        assert!(!second.exists());
        fs::write(src.join(PRESETS), br#"{"Desk":{"auth_key":"wrong"}}"#).unwrap();
        fs::write(src.join(SUMS), inventory(&src).unwrap()).unwrap();
        assert!(restore(&src, &second).is_err());
        assert!(!second.exists());
    }

    #[test]
    fn patch_upgrade_keeps_earlier_minor_checkpoint_and_captures_current_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let cfg = fixture(base);
        let prior = base.join(ROOT).join("before-v1.0");
        fs::create_dir_all(&prior).unwrap();
        fs::write(prior.join("old.txt"), b"preserve").unwrap();
        let json=br#"{"video":{"width":1280,"height":720,"fps":30,"kbps":5000,"encoder":"software"},"cursor":true}"#;
        fs::write(base.join("capture-v1.json"), json).unwrap();
        snapshot(&cfg).unwrap();
        let current = base.join(ROOT).join(CHECKPOINT);
        assert_ne!(prior, current);
        verified(&current).unwrap();
        assert_eq!(fs::read(current.join("capture-v1.json")).unwrap(), json);
        assert_eq!(fs::read(prior.join("old.txt")).unwrap(), b"preserve");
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
