//! Static release verification and local archive restore (port of core/release.py).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn sha256_file(path: &Path, limit: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|_| "Package entry missing".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > limit {
        return Err("External package entry".to_string());
    }
    let mut file = fs::File::open(path).map_err(|_| "Package entry unreadable".to_string())?;
    let mut hasher = Sha256::new();
    let mut block = [0u8; 128 * 1024];
    loop {
        let read = file
            .read(&mut block)
            .map_err(|_| "Package read failed".to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&block[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Verify only static distribution files. Local profiles are never packaged.
pub fn verify_release(
    root: &Path,
    version: Option<&str>,
    variant: Option<&str>,
) -> Result<Value, String> {
    let root = fs::canonicalize(root).map_err(|_| "Installation folder unavailable".to_string())?;
    let manifest_path = root.join("pupue.release.json");
    let meta = fs::symlink_metadata(&manifest_path).map_err(|_| "Invalid manifest".to_string())?;
    if meta.file_type().is_symlink() || meta.len() > 65536 {
        return Err("Invalid manifest".to_string());
    }
    let data: Value = serde_json::from_slice(
        &fs::read(&manifest_path).map_err(|_| "Invalid manifest".to_string())?,
    )
    .map_err(|_| "Invalid manifest".to_string())?;
    let object = data.as_object().ok_or("Unexpected release metadata")?;
    if object.get("schema_version").and_then(Value::as_i64) != Some(1)
        || object.get("product").and_then(Value::as_str) != Some("Pupue")
        || object.get("platform").and_then(Value::as_str) != Some("windows-x64")
    {
        return Err("Unexpected release metadata".to_string());
    }
    let release_version = object
        .get("version")
        .and_then(Value::as_str)
        .ok_or("Unexpected release metadata")?;
    let version_re = Regex::new(r"^\d+\.\d+\.\d+$").expect("static regex");
    if !version_re.is_match(release_version)
        || version.is_some_and(|expected| expected != release_version)
        || variant
            .is_some_and(|expected| Some(expected) != object.get("variant").and_then(Value::as_str))
    {
        return Err("Unexpected release metadata".to_string());
    }
    let major: u64 = release_version
        .split('.')
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let allowed: &[&str] = if major >= 3 {
        &["pupue"]
    } else {
        &["lite", "full"]
    };
    if !allowed.contains(&object.get("variant").and_then(Value::as_str).unwrap_or("")) {
        return Err("Unexpected release metadata".to_string());
    }
    let files = object
        .get("files")
        .and_then(Value::as_object)
        .ok_or("Incomplete package")?;
    if files.len() > 64
        || !files.contains_key("pupue.exe")
        || !files.contains_key("pupue.exe.sha256")
    {
        return Err("Incomplete package".to_string());
    }
    let digest_re = Regex::new(r"^[a-f0-9]{64}$").expect("static regex");
    if !files
        .values()
        .all(|v| v.as_str().is_some_and(|s| digest_re.is_match(s)))
    {
        return Err("Invalid checksum".to_string());
    }
    for (name, expected) in files {
        let expected = expected.as_str().unwrap_or("");
        let allowed_name = Regex::new(r"^pupue\.exe(?:\.sha256)?$").expect("static regex");
        if !allowed_name.is_match(name) {
            return Err("Unexpected package entry".to_string());
        }
        let path = root.join(name);
        let resolved = fs::canonicalize(&path).map_err(|_| "External package entry".to_string())?;
        if !resolved.starts_with(&root) {
            return Err("External package entry".to_string());
        }
        if name == "pupue.exe.sha256" {
            let raw = fs::read(&path).map_err(|_| "External package entry".to_string())?;
            if raw.len() > 512 {
                return Err("External package entry".to_string());
            }
            let text = String::from_utf8(raw.clone())
                .map_err(|_| "Incorrect checksum sidecar".to_string())?;
            let exe_expected = files.get("pupue.exe").and_then(Value::as_str).unwrap_or("");
            if text.trim() != format!("{exe_expected}  pupue.exe") {
                return Err("Incorrect checksum sidecar".to_string());
            }
            let digest = hex::encode(Sha256::digest(&raw));
            if &digest != expected {
                return Err(format!("Package checksum mismatch: {name}"));
            }
        } else {
            let digest = sha256_file(&path, 256 * 1024 * 1024)?;
            if &digest != expected {
                return Err(format!("Package checksum mismatch: {name}"));
            }
        }
    }
    Ok(data)
}

fn archive_roots() -> Vec<PathBuf> {
    let app = crate::paths::app_dir();
    let name = app.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "dist" || name == "release" {
        if let Some(parent) = app.parent() {
            return vec![
                parent.join("build").join("releases"),
                parent.join("releases"),
            ];
        }
    }
    vec![app.join("releases"), app.join("build").join("releases")]
}

pub fn archived_versions() -> Vec<String> {
    let mut versions = Vec::new();
    for root in archive_roots() {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if Regex::new(r"^\d{1,5}\.\d{1,5}\.\d{1,5}$")
                .expect("static regex")
                .is_match(name)
                && path.join(".pupue-managed-v1").is_file()
                && !versions.contains(&name.to_string())
            {
                versions.push(name.to_string());
            }
        }
    }
    versions.sort_by_key(|v| {
        v.split('.')
            .filter_map(|p| p.parse::<u64>().ok())
            .collect::<Vec<_>>()
    });
    versions.reverse();
    versions
}

/// Restore a verified local archive into a new directory. Never starts it,
/// never copies a private profile and never overwrites an existing folder.
pub fn restore_app(version: &str, destination: &Path) -> Result<(), String> {
    if !archived_versions().iter().any(|v| v == version) {
        return Err("Choose a local archive.".to_string());
    }
    let dest = if destination.is_absolute() {
        destination.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(destination)
    };
    if dest.exists()
        || fs::canonicalize(dest.parent().unwrap_or_else(|| Path::new(".")))
            .ok()
            .zip(dest.file_name())
            .is_some_and(|(parent, name)| parent.join(name).exists())
    {
        return Err("Choose an unused directory.".to_string());
    }
    let major: u64 = version
        .split('.')
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let variant = if major < 3 { "full" } else { "pupue" };
    let mut source = None;
    for root in archive_roots() {
        let candidate = root.join(version).join(variant);
        if candidate.is_dir() {
            source = Some(candidate);
            break;
        }
    }
    let source = source.ok_or_else(|| "Choose a local archive.".to_string())?;
    let info = verify_release(&source, Some(version), None)?;
    let files = info
        .get("files")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    for name in files
        .keys()
        .chain(std::iter::once(&"pupue.release.json".to_string()))
    {
        let from = source.join(name);
        let to = dest.join(name);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&from, &to).map_err(|e| format!("Cannot copy {name}: {e}"))?;
    }
    verify_release(&dest, Some(version), None).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write_dist(dir: &Path, exe: &[u8], sidecar: Option<&str>) -> (String, String) {
        let sha = |bytes: &[u8]| hex::encode(sha2::Sha256::digest(bytes));
        fs::write(dir.join("pupue.exe"), exe).unwrap();
        let exe_sha = sha(exe);
        let sidecar_text = sidecar
            .map(str::to_string)
            .unwrap_or_else(|| format!("{exe_sha}  pupue.exe\n"));
        fs::write(dir.join("pupue.exe.sha256"), &sidecar_text).unwrap();
        let sidecar_sha = sha(sidecar_text.as_bytes());
        let manifest = json!({
            "schema_version": 1, "product": "Pupue", "platform": "windows-x64",
            "version": "4.0.0", "variant": "pupue",
            "files": {"pupue.exe": exe_sha, "pupue.exe.sha256": sidecar_sha}
        });
        fs::write(
            dir.join("pupue.release.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        (exe_sha, sidecar_sha)
    }

    #[test]
    fn verifies_checksum_sidecar_against_exe_hash() {
        let dir = tempfile::tempdir().unwrap();
        write_dist(dir.path(), b"native-exe-bytes", None);
        let verified = verify_release(dir.path(), Some("4.0.0"), Some("pupue")).unwrap();
        assert_eq!(verified["version"], "4.0.0");
        // A sidecar that is self-consistent but names a different exe hash is
        // rejected (regression: compare against files["pupue.exe"], not against
        // the sidecar's own digest).
        write_dist(
            dir.path(),
            b"native-exe-bytes",
            Some(&format!("{}  pupue.exe\n", "0".repeat(64))),
        );
        assert!(verify_release(dir.path(), Some("4.0.0"), Some("pupue")).is_err());
        write_dist(dir.path(), b"native-exe-bytes", None);
        fs::write(dir.path().join("pupue.exe"), b"changed-exe-bytes").unwrap();
        assert!(verify_release(dir.path(), Some("4.0.0"), Some("pupue")).is_err());
    }
}
