//! Recovery of sealed profiles and verified local application archives.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{json, Value};

use crate::config;
use crate::integrity;
use crate::profile_history;
use crate::release;

fn is_protected_valid(content: &[u8]) -> bool {
    if !config::is_protected(content) {
        return false;
    }
    let Ok(map) = config::decode_config(content, false) else {
        return false;
    };
    let mut data = config::defaults();
    data.extend(map);
    let warnings = config::validate(&mut data);
    if !warnings.is_empty() {
        return false;
    }
    match data.get(integrity::SEAL_FIELD).and_then(Value::as_str) {
        Some(seal)
            if ["v3:", "v4:", "v5:", "v6:"]
                .iter()
                .any(|prefix| seal.starts_with(prefix)) =>
        {
            integrity::check(&data).0
        }
        _ => false,
    }
}

fn candidate_content(path: &Path) -> Option<Vec<u8>> {
    let suffix_last_good =
        path.with_file_name(format!("{}.last-good", path.file_name()?.to_string_lossy()));
    let suffix_bak = path.with_file_name(format!("{}.bak", path.file_name()?.to_string_lossy()));
    for file in [suffix_last_good, suffix_bak] {
        if let Ok(meta) = fs::symlink_metadata(&file) {
            if !meta.file_type().is_symlink() && meta.len() <= 1024 * 1024 {
                if let Ok(bytes) = config::read_file(&file) {
                    if is_protected_valid(&bytes) {
                        return Some(bytes);
                    }
                }
            }
        }
    }
    for revision in profile_history::revisions(path)
        .into_iter()
        .take(profile_history::HISTORY_LIMIT)
    {
        if let Ok((bytes, _)) = profile_history::selected(path, &revision.id) {
            if is_protected_valid(&bytes) {
                return Some(bytes);
            }
        }
    }
    None
}

/// Keep the original encrypted bytes, including when .bak predates v3.
pub fn remember(profile: &Path) -> bool {
    let path = profile.to_path_buf();
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return false;
    }
    let Ok(_lock) = config::ProfileLock::acquire(&path) else {
        return false;
    };
    let Ok(content) = config::read_file(&path) else {
        return false;
    };
    if !is_protected_valid(&content) {
        return false;
    }
    let backup = path.with_file_name(format!(
        "{}.last-good",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    if let Ok(meta) = fs::symlink_metadata(&backup) {
        if meta.file_type().is_symlink() {
            return false;
        }
    }
    let already = config::read_file(&backup).ok().as_deref() == Some(content.as_slice());
    if !already {
        if config::replace_private(&backup, &content).is_err() {
            return false;
        }
        if config::read_file(&backup).ok().as_deref() != Some(content.as_slice()) {
            return false;
        }
    }
    true
}

/// Preserve the exact bytes under a private, non-overwriting name before any repair.
pub(crate) fn archive_damaged(path: &Path, original: &[u8]) -> Result<(), config::ConfigError> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| config::ConfigError::Invalid("No profile filename.".into()))?;
    let prefix = format!(
        "{}.damaged-{}-",
        name.to_string_lossy(),
        Local::now().format("%Y%m%d-%H%M%S")
    );
    let mut file = tempfile::Builder::new()
        .prefix(&prefix)
        .tempfile_in(parent)?;
    crate::privacy::restrict_acl(file.path()).map_err(config::ConfigError::Invalid)?;
    file.write_all(original)?;
    file.as_file().sync_all()?;
    if config::read_file(file.path())? != original {
        return Err(config::ConfigError::Invalid(
            "Could not verify the recovery copy.".into(),
        ));
    }
    file.keep().map_err(|e| e.error)?;
    Ok(())
}

/// Only explicit recovery may replace a damaged profile. Preserve a healthy
/// primary and never interpret a failed DPAPI read as local corruption.
pub fn repair(path: &Path, explicit: bool) -> Option<String> {
    if !explicit || crate::safeio::has_reparse_component(path) {
        return None;
    }
    let _lock = config::ProfileLock::acquire(path).ok()?;
    let old = config::read_existing(path).ok()?;
    if let Some(raw) = &old {
        if config::is_protected(raw) && config::decode_config(raw, false).is_err() {
            return None;
        }
        if profile_history::validated(raw).is_ok() {
            return None;
        }
    }
    let backup = candidate_content(path)?;
    if let Some(raw) = &old {
        archive_damaged(path, raw).ok()?;
    }
    if config::read_existing(path).ok()? != old {
        return None;
    }
    config::replace_private(path, &backup).ok()?;
    Some("Restored protected profile from a verified local copy.".to_string())
}

fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let mut parts = value.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn updates(source: &str) -> Result<(&'static str, Option<String>), String> {
    let folder = if source.is_empty() {
        crate::paths::app_dir().join("updates")
    } else {
        PathBuf::from(source)
    };
    if source.is_empty() && !folder.exists() {
        return Ok(("empty", None));
    }
    let info = release::verify_release(&folder, None, None)?;
    let version = info
        .get("version")
        .and_then(Value::as_str)
        .ok_or("Unexpected release metadata")?
        .to_string();
    let now = parse_version(crate::VERSION).unwrap_or((0, 0, 0));
    let candidate = parse_version(&version).ok_or("Unexpected release metadata")?;
    let state = if candidate > now { "new" } else { "current" };
    Ok((state, Some(version)))
}

/// --check-update [SOURCE]. A JSON line is printed, mirroring core/recovery.py.
pub fn check_update(source: &str) -> i32 {
    match updates(source) {
        Ok((state, version)) => {
            println!(
                "{}",
                json!({"installed": crate::VERSION, "status": state, "verified_version": version})
            );
            0
        }
        Err(error) => {
            eprintln!("Release verification failed: {error}. Nothing was installed.");
            1
        }
    }
}

/// --recovery / --rollback-app. Recovering an archive never starts it or
/// changes the running folder.
pub fn inventory(profile: &Path, rollback: Option<&[String]>) -> i32 {
    if let Some(args) = rollback {
        if args.len() != 2 {
            eprintln!("--rollback-app needs VERSION and NEW_FOLDER.");
            return 1;
        }
        match release::restore_app(&args[0], Path::new(&args[1])) {
            Ok(()) => {
                println!("Verified application restored to a new folder. Profile unchanged.");
                return 0;
            }
            Err(error) => {
                eprintln!("Recovery verification failed. No active files changed. {error}");
                return 1;
            }
        }
    }
    let cfg = config::load(profile, &mut |_| {});
    let profile_verified = cfg.source_ok && integrity::check(&cfg.data).0;
    let protected_copy = candidate_content(Path::new(profile)).is_some() || remember(profile);
    #[cfg(feature = "desktop-only")]
    let bundled_version: Option<u8> = None;
    #[cfg(not(feature = "desktop-only"))]
    let bundled_version = crate::firmware_update::bundle_manifest()
        .ok()
        .and_then(|(_, _, app)| app.firmware);
    let image = crate::image_info::bundled().ok();
    #[cfg(feature = "desktop-only")]
    let backups = Vec::<serde_json::Value>::new();
    #[cfg(not(feature = "desktop-only"))]
    let backups = {
        let mut backups = Vec::new();
        let folder = crate::firmware_update::backup_folder();
        if let Ok(entries) = fs::read_dir(&folder) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".pupue-fw.json"))
                })
                .collect();
            files.sort();
            files.reverse();
            for candidate in files.into_iter().take(50) {
                if let Ok(record) = crate::firmware_update::load_backup(&candidate) {
                    let digest = crate::firmware_update::sha256_hex(&record.image);
                    backups.push(json!({
                    "file": candidate.display().to_string(),
                    "board_bound": record.board_id.is_some(),
                    "application_sha256": digest,
                    "short_id": &digest[..digest.len().min(12)],
                    "matches_bundle": image.as_ref().is_some_and(|img| img.application_sha256 == digest),
                }));
                }
            }
        }
        backups
    };
    #[cfg(not(feature = "desktop-only"))]
    let points = crate::restore_point::available().unwrap_or_default();
    #[cfg(feature = "desktop-only")]
    let points = Vec::<String>::new();
    let result = json!({
        "version": crate::VERSION,
        "profile_verified": profile_verified,
        "protected_copy": protected_copy,
        "bundled_image": image.as_ref().map(|img| json!({
            "application_sha256": img.application_sha256,
            "short_id": img.short_id,
            "hex_sha256": img.hex_sha256,
            "firmware": img.firmware,
            "protocol": img.protocol,
        })),
        "firmware_bundle": bundled_version,
        "stock_profile": (cfg.vid(), cfg.pid()) == crate::firmware_update::BUNDLED_USB
            && cfg.auth_key_is_default() && cfg.expected_build() == 0 && cfg.get_str("hid_serial").unwrap_or("").is_empty(),
        "firmware_backups": backups,
        "app_archives": release::archived_versions(),
        "commands": if cfg!(feature="desktop-only"){json!(["--repair-profile","--profile-history","--restore-profile REVISION","--rollback-app VERSION NEW_FOLDER","--restore-desktop BACKUP NEW_FOLDER"])}else{json!(["--repair-profile", "--profile-history", "--restore-profile REVISION", "--rollback-app VERSION NEW_FOLDER", "--rollback-firmware BACKUP"])},
        "restore_points": points,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".into())
    );
    0
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::integrity;
    use std::fs;

    #[test]
    fn protected_v6_profile_is_a_recovery_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, serde_json::to_vec(&config::defaults()).unwrap()).unwrap();
        config::protect_profile(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        let data = config::decode_config(&bytes, false).unwrap();
        let seal = data[integrity::SEAL_FIELD].as_str().unwrap();
        assert!(
            seal.starts_with("v6:"),
            "protect_profile must seal v6: {seal}"
        );
        assert!(is_protected_valid(&bytes));
        fs::write(format!("{}.bak", path.display()), &bytes).unwrap();
        assert_eq!(candidate_content(&path), Some(bytes));
    }

    #[test]
    fn repair_keeps_unreadable_primary_and_archives_invalid_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("profile.json");
        let good = config::encode_config(&integrity::seal(&config::defaults()), true).unwrap();
        fs::write(tmp.path().join("profile.json.last-good"), &good).unwrap();
        let oversized = vec![0; crate::safeio::SMALL_READ_LIMIT as usize + 1];
        fs::write(&file, &oversized).unwrap();
        assert!(repair(&file, true).is_none());
        assert_eq!(fs::metadata(&file).unwrap().len(), oversized.len() as u64);
        fs::write(&file, b"{invalid").unwrap();
        assert!(repair(&file, false).is_none());
        assert!(repair(&file, true).is_some());
        assert_eq!(fs::read(&file).unwrap(), good);
        let archived = fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().contains(".damaged-"))
            .unwrap();
        assert_eq!(fs::read(archived.path()).unwrap(), b"{invalid");
        assert!(repair(&file, true).is_none());
        fs::remove_file(&file).unwrap();
        assert!(repair(&file, true).is_some());
        assert_eq!(fs::read(file).unwrap(), good);
    }

    #[test]
    fn protected_v4_profile_is_still_a_recovery_candidate() {
        let mut data = config::defaults();
        data.insert(
            integrity::SEAL_FIELD.into(),
            serde_json::json!(
                "v4:cd36ca8d6fe5b205c717c955f05eeea3a0ef959bc08f7a1890841c1911df2a65"
            ),
        );
        let bytes = config::encode_config(&data, true).unwrap();
        assert!(is_protected_valid(&bytes));
    }
}
