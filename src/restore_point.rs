//! Local restore sets (port of core/restore_point.py).
//!
//! A point bundles a verified release, a protected profile copy, the firmware
//! manifest/image and a DPAPI-protected index with hashes. Restoring copies to
//! a new directory only; it never runs an EXE, never writes a board and never
//! changes the active installation.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::cli::Cli;
use crate::config;
use crate::firmware_update;
use crate::image_info;
use crate::integrity;
use crate::profile_secrets;
use crate::release;

fn id_re() -> Regex {
    Regex::new(r"^[0-9]{8}-[0-9]{6}-[0-9]{6}$").expect("static regex")
}

pub fn home() -> PathBuf {
    crate::paths::app_data_dir().join("restore-points")
}

/// List verified restore point IDs, newest first.
pub fn available() -> Result<Vec<String>, String> {
    let folder = home();
    let Ok(entries) = fs::read_dir(&folder) else {
        return Ok(Vec::new());
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            entry
                .file_type()
                .map(|t| t.is_dir() && !t.is_symlink())
                .unwrap_or(false)
                && entry
                    .file_name()
                    .to_string_lossy()
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '-')
                && id_re().is_match(&entry.file_name().to_string_lossy())
                && path.join("index.dpapi").is_file()
        })
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    out.sort();
    out.reverse();
    Ok(out)
}

fn sha256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn copy_tree_files(source: &Path, target: &Path, names: &[String]) -> Result<(), String> {
    for name in names {
        if !crate::safeio::simple_name(name) {
            return Err(format!("Unsafe restore entry name: {name}"));
        }
        let from = source.join(name);
        let to = target.join(name);
        crate::safeio::regular_file(&from, false)?;
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&from, &to).map_err(|e| format!("Cannot copy {name}: {e}"))?;
    }
    Ok(())
}

fn release_files(root: &Path) -> Result<(Value, Vec<String>), String> {
    let info = release::verify_release(root, Some(crate::VERSION), None)?;
    let files: Vec<String> = info
        .get("files")
        .and_then(Value::as_object)
        .ok_or("Incomplete package")?
        .keys()
        .cloned()
        .collect();
    Ok((info, files))
}

fn read_protected_profile(path: &Path) -> Result<Vec<u8>, String> {
    let content = crate::safeio::read_limited(path, 8 * 1024 * 1024, false)
        .map_err(|e| format!("Cannot read profile: {e}"))?;
    if !config::is_protected(&content) {
        return Err("Use a verified DPAPI profile before making a restore point.".to_string());
    }
    let decoded = config::decode_config(&content, false).map_err(|e| e.to_string())?;
    let mut data = config::defaults();
    data.extend(decoded);
    if !config::validate(&mut data).is_empty() || !integrity::check(&data).0 {
        return Err("Profile is not sealed or has validation warnings.".to_string());
    }
    Ok(content)
}

fn firmware_parts() -> Result<(Vec<u8>, Vec<u8>), String> {
    let (source, files, _app) = firmware_update::bundle_manifest().map_err(|e| e.to_string())?;
    let image =
        firmware_update::asset_bytes(&source, &files, "leonardo.hex").map_err(|e| e.to_string())?;
    let manifest = crate::safeio::read_limited(&source.join("manifest.json"), 65536, false)
        .map_err(|e| e.to_string())?;
    firmware_update::decode_application_hex(&image).map_err(|e| e.to_string())?;
    Ok((image, manifest))
}

fn find_release_root() -> Result<PathBuf, String> {
    let app = crate::paths::app_dir();
    let mut candidates = vec![app.clone(), app.join("dist"), app.join("release")];
    if let Some(parent) = app.parent() {
        candidates.push(parent.to_path_buf());
    }
    let mut last = "No verified release manifest found.".to_string();
    for root in candidates {
        if !root.join("pupue.release.json").is_file() {
            continue;
        }
        match release::verify_release(&root, Some(crate::VERSION), None) {
            Ok(_) => return Ok(root),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn build_index(
    token: &str,
    app_root: &Path,
    info: &Value,
    release_files: &[String],
    profile: &[u8],
    manifest: &[u8],
    image: &[u8],
) -> Result<Map<String, Value>, String> {
    let firmware_manifest: Value =
        serde_json::from_slice(manifest).map_err(|_| "Invalid firmware manifest.")?;
    if firmware_manifest.get("board").and_then(Value::as_str) != Some("arduino-leonardo") {
        return Err("Firmware manifest board mismatch.".to_string());
    }
    let version = info
        .get("version")
        .and_then(Value::as_str)
        .ok_or("Unexpected release metadata")?;
    let firmware = firmware_manifest
        .get("application")
        .and_then(|a| a.get("firmware"))
        .and_then(Value::as_u64);
    let mut hashes = Map::new();
    for name in release_files {
        let bytes = fs::read(app_root.join(name)).map_err(|e| e.to_string())?;
        hashes.insert(name.clone(), json!(sha256(&bytes)));
    }
    let build_inputs = info
        .get("build_inputs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let manifest_sha = sha256(manifest);
    if let Some(expected) = build_inputs
        .get("firmware-manifest.json")
        .and_then(Value::as_str)
    {
        if expected != manifest_sha {
            return Err("Firmware and application do not belong to the same release.".to_string());
        }
    }
    if let Some(expected) = firmware_manifest
        .get("files")
        .and_then(|f| f.get("leonardo.hex"))
        .and_then(Value::as_str)
    {
        if expected != sha256(image) {
            return Err("Firmware image hash does not match its manifest.".to_string());
        }
    }
    let info_sha = sha256(integrity::canonical_json(info).as_bytes());
    let mut index = Map::new();
    index.insert("schema".into(), json!(1));
    index.insert("id".into(), json!(token));
    index.insert("version".into(), json!(version));
    index.insert("firmware".into(), json!(firmware));
    index.insert("package".into(), json!(info_sha));
    index.insert("profile".into(), json!(sha256(profile)));
    index.insert("manifest".into(), json!(manifest_sha));
    index.insert("image".into(), json!(sha256(image)));
    index.insert("files".into(), Value::Object(hashes));
    Ok(index)
}

/// Verified restore-point content: release metadata, profile bytes, index and firmware image.
type RestoreSet = (Value, Vec<u8>, Map<String, Value>, Vec<u8>);

fn check_set(root: &Path, token: &str) -> Result<RestoreSet, String> {
    if !id_re().is_match(token) {
        return Err("Choose an ID from --list-points.".to_string());
    }
    let index_token = String::from_utf8(
        crate::safeio::read_limited(&root.join("index.dpapi"), 131_072, false)
            .map_err(|_| "Invalid restore point.")?,
    )
    .map_err(|_| "Invalid restore point.")?;
    let raw = profile_secrets::unprotect_bytes(index_token.trim())
        .map_err(|_| "Invalid restore point.")?;
    let index: Map<String, Value> = serde_json::from_slice::<Value>(&raw)
        .map_err(|_| "Invalid restore point.")?
        .as_object()
        .cloned()
        .ok_or("Invalid restore point.")?;
    if index.get("id").and_then(Value::as_str) != Some(token)
        || index.get("schema").and_then(Value::as_i64) != Some(1)
    {
        return Err("Invalid restore point.".to_string());
    }
    let app = root.join("app");
    let version = index
        .get("version")
        .and_then(Value::as_str)
        .ok_or("Invalid restore point.")?;
    let info = release::verify_release(&app, Some(version), None)?;
    let profile = crate::safeio::read_small(&app.join("config.json"))
        .map_err(|_| "Restore point profile missing.")?;
    if !config::is_protected(&profile) {
        return Err("Restore point profile is not protected.".to_string());
    }
    let image = crate::safeio::read_limited(&root.join("leonardo.hex"), 32 * 1024 * 1024, false)
        .map_err(|_| "Restore point image missing.")?;
    let manifest = crate::safeio::read_limited(&root.join("manifest.json"), 65536, false)
        .map_err(|_| "Restore point manifest missing.")?;
    let mut names: Vec<String> = info
        .get("files")
        .and_then(Value::as_object)
        .map(|f| f.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    let expected = build_index(token, &app, &info, &names, &profile, &manifest, &image)?;
    let mut actual = index.clone();
    actual.remove("package");
    let mut expected_cmp = expected.clone();
    expected_cmp.remove("package");
    if actual != expected_cmp {
        return Err("Restore point content changed.".to_string());
    }
    Ok((info, profile, index, image))
}

pub fn create(profile: &Path) -> Result<String, String> {
    let release_root = find_release_root()?;
    let (info, files) = release_files(&release_root)?;
    let content = read_protected_profile(profile)?;
    let (image, manifest) = firmware_parts()?;
    let token = Local::now().format("%Y%m%d-%H%M%S-%6f").to_string();
    let root = home();
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let stage = root.join(format!(".stage-{token}"));
    if stage.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    let outcome = (|| -> Result<(), String> {
        let app = stage.join("app");
        fs::create_dir_all(&app).map_err(|e| e.to_string())?;
        let mut names = files.clone();
        names.push("pupue.release.json".to_string());
        copy_tree_files(&release_root, &app, &names)?;
        fs::write(app.join("config.json"), &content).map_err(|e| e.to_string())?;
        fs::write(stage.join("manifest.json"), &manifest).map_err(|e| e.to_string())?;
        fs::write(stage.join("leonardo.hex"), &image).map_err(|e| e.to_string())?;
        let _ = crate::privacy::restrict_acl(&app.join("config.json"));
        let _ = crate::privacy::restrict_acl(&stage.join("manifest.json"));
        let _ = crate::privacy::restrict_acl(&stage.join("leonardo.hex"));
        let index = build_index(&token, &app, &info, &files, &content, &manifest, &image)?;
        let encoded = profile_secrets::protect_bytes(
            integrity::canonical_json(&Value::Object(index)).as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        fs::write(stage.join("index.dpapi"), encoded.as_bytes()).map_err(|e| e.to_string())?;
        let _ = crate::privacy::restrict_acl(&stage.join("index.dpapi"));
        check_set(&stage, &token)?;
        Ok(())
    })();
    if let Err(error) = outcome {
        let _ = fs::remove_dir_all(&stage);
        return Err(error);
    }
    let target = root.join(&token);
    fs::rename(&stage, &target).map_err(|e| e.to_string())?;
    Ok(token)
}

pub fn inspect(
    token: &str,
    current: Option<&Path>,
    destination: Option<&Path>,
) -> Result<Value, String> {
    if !id_re().is_match(token) {
        return Err("Choose an ID from --list-points.".to_string());
    }
    let root = home().join(token);
    let (info, profile, index, image) = check_set(&root, token)?;
    let digest = image_info::application_sha256(&image).map_err(|e| e.to_string())?;
    let mut result = json!({
        "id": token,
        "version": info.get("version").cloned().unwrap_or(Value::Null),
        "bundled_firmware": index.get("firmware").cloned().unwrap_or(Value::Null),
        "application_sha256": digest,
        "image_id": &digest[..digest.len().min(12)],
        "verified": true,
        "profile_changed": Value::Null,
        "board_written": false,
    });
    if let Some(current) = current {
        if let (Ok(old), Ok(now)) = (
            config::decode_config(&profile, false),
            crate::safeio::read_small(current)
                .map_err(|e| e.to_string())
                .and_then(|b| config::decode_config(&b, false).map_err(|e| e.to_string())),
        ) {
            let mut changed: Vec<String> = config::defaults()
                .keys()
                .filter(|k| {
                    let default = &config::defaults()[*k];
                    let a = old.get(*k).unwrap_or(default);
                    let b = now.get(*k).unwrap_or(default);
                    a != b
                })
                .cloned()
                .collect();
            changed.sort();
            result["profile_changed"] = json!(changed);
        }
    }
    if let Some(destination) = destination {
        let dest = if destination.is_absolute() {
            destination.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_default()
                .join(destination)
        };
        if dest.exists() {
            return Err("Choose a new folder outside the archive.".to_string());
        }
        if dest.starts_with(home())
            || fs::canonicalize(home())
                .ok()
                .is_some_and(|h| dest.starts_with(h))
        {
            return Err("Choose a new folder outside the archive.".to_string());
        }
        let app_root = root.join("app");
        let info = release::verify_release(&app_root, None, None)?;
        let files: Vec<String> = info
            .get("files")
            .and_then(Value::as_object)
            .map(|f| f.keys().cloned().collect())
            .unwrap_or_default();
        fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        let outcome = (|| -> Result<(), String> {
            let mut names = files.clone();
            names.push("pupue.release.json".to_string());
            copy_tree_files(&app_root, &dest, &names)?;
            fs::write(dest.join("config.json"), &profile).map_err(|e| e.to_string())?;
            release::verify_release(&dest, None, None)?;
            Ok(())
        })();
        if let Err(error) = outcome {
            let _ = fs::remove_dir_all(&dest);
            return Err(error);
        }
        result["restored_to"] = json!(dest.display().to_string());
    }
    Ok(result)
}

/// --create-point, --list-points, --inspect-point ID, --restore-point ID FOLDER.
pub fn command(args: &Cli, profile: &Path) -> i32 {
    let outcome: Result<Value, String> = if args.list_points {
        available().map(|points| json!({"points": points}))
    } else if args.create_point {
        create(profile).map(|id| json!({"created": id}))
    } else if let Some(token) = &args.inspect_point {
        inspect(token, Some(profile), None)
    } else if let Some(values) = &args.restore_point {
        if values.len() == 2 {
            inspect(&values[0], Some(profile), Some(Path::new(&values[1])))
        } else {
            Err("--restore-point needs ID and NEW_FOLDER.".to_string())
        }
    } else {
        Err("Choose --list-points, --create-point, --inspect-point or --restore-point.".to_string())
    };
    match outcome {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
            );
            0
        }
        Err(_) => {
            println!("Restore point unavailable (verification failed). Check --recovery, profile and destination.");
            1
        }
    }
}
