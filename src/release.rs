//! Static release verification and local archive restore (port of core/release.py).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Ed25519 key pinned in the binary. The private seed lives only outside the
/// repository (see docs/engineering/RELEASE-SECURITY.md).
pub const RELEASE_KEY_ID: &str = "pupue-release-1";
pub const RELEASE_PUBLIC_KEY_HEX: &str =
    "a3899d413e6fddccf0a44f6ea44c4667582b9e7786d3385b6fe85b99e03a1e0f";

fn verify_manifest_signature(
    object: &serde_json::Map<String, Value>,
    public_key_hex: &str,
    key_id: &str,
) -> Result<(), String> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let signature = object
        .get("signature")
        .and_then(Value::as_object)
        .ok_or("Release signature missing")?;
    if signature.get("scheme").and_then(Value::as_str) != Some("ed25519")
        || signature.get("key_id").and_then(Value::as_str) != Some(key_id)
    {
        return Err("Unsupported release signature".to_string());
    }
    let signature_hex = signature
        .get("value")
        .and_then(Value::as_str)
        .ok_or("Malformed release signature")?;
    let signature_bytes =
        hex::decode(signature_hex).map_err(|_| "Malformed release signature".to_string())?;
    if signature_bytes.len() != 64 {
        return Err("Malformed release signature".to_string());
    }
    let key_bytes: [u8; 32] = hex::decode(public_key_hex)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or("Invalid pinned release key")?;
    let verifying_key =
        VerifyingKey::from_bytes(&key_bytes).map_err(|_| "Invalid pinned release key")?;
    let mut unsigned = object.clone();
    unsigned.remove("signature");
    let payload = crate::integrity::canonical_json(&Value::Object(unsigned));
    let signature = Signature::from_slice(&signature_bytes)
        .map_err(|_| "Malformed release signature".to_string())?;
    verifying_key
        .verify_strict(payload.as_bytes(), &signature)
        .map_err(|_| "Release signature verification failed".to_string())
}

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
    verify_release_with_key(
        root,
        version,
        variant,
        RELEASE_PUBLIC_KEY_HEX,
        RELEASE_KEY_ID,
    )
}

/// Verify a release with an explicit pinned key. Used by tests and by tools
/// that audit a future key rotation before switching the embedded constant.
pub fn verify_release_with_key(
    root: &Path,
    version: Option<&str>,
    variant: Option<&str>,
    public_key_hex: &str,
    key_id: &str,
) -> Result<Value, String> {
    let root = fs::canonicalize(root).map_err(|_| "Installation folder unavailable".to_string())?;
    let manifest_path = root.join("pupue.release.json");
    let raw =
        crate::safeio::read_small(&manifest_path).map_err(|_| "Invalid manifest".to_string())?;
    if raw.len() > 65536 {
        return Err("Invalid manifest".to_string());
    }
    let data: Value = serde_json::from_slice(&raw).map_err(|_| "Invalid manifest".to_string())?;
    let object = data.as_object().ok_or("Unexpected release metadata")?;
    let schema_version = object.get("schema_version").and_then(Value::as_i64);
    if !matches!(schema_version, Some(1..=3))
        || object.get("product").and_then(Value::as_str) != Some("Pupue")
        || object.get("platform").and_then(Value::as_str) != Some("windows-x64")
    {
        return Err("Unexpected release metadata".to_string());
    }
    // The manifest signature is checked before any file hash is trusted.
    verify_manifest_signature(object, public_key_hex, key_id)?;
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
    let studio = schema_version == Some(3);
    if studio {
        let windows = crate::product_version::windows_version(release_version)
            .ok_or("Unknown installer generation")?;
        let channel = if major == 0 { "preview" } else { "stable" };
        if object.get("windows_version").and_then(Value::as_str) != Some(windows.as_str())
            || object.get("release_channel").and_then(Value::as_str) != Some(channel)
        {
            return Err("Unexpected installer version or release channel".to_string());
        }
    }
    let allowed: &[&str] = if major >= 3 || studio {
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
    // Schema 3 preserves the schema 2 file contract. A new-generation
    // package always uses the Silune name, even after the version reset.
    let schema_v2 = matches!(schema_version, Some(2 | 3));
    let branded = studio || (schema_v2 && major >= 6 && files.contains_key("Silune.exe"));
    let (prefix, other) = if branded {
        ("Silune", "pupue")
    } else {
        ("pupue", "Silune")
    };
    let exe = format!("{prefix}.exe");
    let sidecar = format!("{exe}.sha256");
    if files.len() > 64 || !files.contains_key(&exe) || !files.contains_key(&sidecar) {
        return Err("Incomplete package".to_string());
    }
    let digest_re = Regex::new(r"^[a-f0-9]{64}$").expect("static regex");
    if !files
        .values()
        .all(|v| v.as_str().is_some_and(|s| digest_re.is_match(s)))
    {
        return Err("Invalid checksum".to_string());
    }
    // Schema 1 is the legacy two-file manifest (exe + sidecar). Schema 2 also
    // covers the SBOM and the MSI/ZIP containers with their sidecars. Names for
    // containers are bound to the signed version, not accepted as arbitrary files.
    let schema2_names: Vec<String> = if schema_v2 {
        let base = format!("{prefix}-{release_version}-windows-x64");
        vec![
            exe.clone(),
            sidecar.clone(),
            "pupue.sbom.json".to_string(),
            format!("{base}.msi"),
            format!("{base}.msi.sha256"),
            format!("{base}.zip"),
            format!("{base}.zip.sha256"),
        ]
    } else {
        Vec::new()
    };
    let legacy_name = Regex::new(r"^pupue(?:-tray)?\.exe(?:\.sha256)?$").expect("static regex");
    for (name, expected) in files {
        let expected = expected.as_str().unwrap_or("");
        let allowed = if schema_v2 {
            schema2_names.iter().any(|candidate| candidate == name)
        } else {
            legacy_name.is_match(name)
        };
        if !allowed {
            return Err("Unexpected package entry".to_string());
        }
        let path = root.join(name);
        // Schema 2 allows an installed folder to omit the MSI/ZIP containers
        // (they are never installed), but every listed file that is present is
        // verified, and the executable plus its sidecar are always required.
        let present = match fs::symlink_metadata(&path) {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err("External package entry".to_string()),
        };
        if !present {
            let required = name == &exe || name == &sidecar;
            if schema_v2 && !required {
                continue;
            }
            return Err("Package entry missing".to_string());
        }
        let resolved = fs::canonicalize(&path).map_err(|_| "External package entry".to_string())?;
        if !resolved.starts_with(&root) {
            return Err("External package entry".to_string());
        }
        crate::safeio::regular_file(&path, false)
            .map_err(|_| "External package entry".to_string())?;
        if name == &sidecar || (schema_v2 && name.ends_with(".sha256")) {
            let raw = crate::safeio::read_limited(&path, 512, false)
                .map_err(|_| "External package entry".to_string())?;
            let text = String::from_utf8(raw.clone())
                .map_err(|_| "Incorrect checksum sidecar".to_string())?;
            let artifact_name = name.strip_suffix(".sha256").unwrap_or("");
            let artifact_expected = files
                .get(artifact_name)
                .and_then(Value::as_str)
                .unwrap_or("");
            if artifact_expected.is_empty()
                || text.trim() != format!("{artifact_expected}  {artifact_name}")
            {
                return Err("Incorrect checksum sidecar".to_string());
            }
            let digest = hex::encode(Sha256::digest(&raw));
            if digest != expected {
                return Err(format!("Package checksum mismatch: {name}"));
            }
        } else {
            let digest = sha256_file(&path, 256 * 1024 * 1024)?;
            if digest != expected {
                return Err(format!("Package checksum mismatch: {name}"));
            }
        }
    }
    if schema_v2 {
        // A container or SBOM sitting next to the manifest must be covered by it,
        // otherwise --check-update could bless a release while silently ignoring
        // an unlisted MSI/ZIP/SBOM in the same folder.
        let alternate = format!("{other}-{release_version}-windows-x64");
        let other_names = [
            format!("{other}.exe"),
            format!("{other}.exe.sha256"),
            format!("{alternate}.msi"),
            format!("{alternate}.msi.sha256"),
            format!("{alternate}.zip"),
            format!("{alternate}.zip.sha256"),
        ];
        for name in schema2_names.iter().skip(2).chain(&other_names) {
            if files.contains_key(name) {
                continue;
            }
            if fs::symlink_metadata(root.join(name)).is_ok() {
                return Err(format!("Artifact not covered by release manifest: {name}"));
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
    let version_re = Regex::new(r"^\d{1,5}\.\d{1,5}\.\d{1,5}$").expect("static regex");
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
            if version_re.is_match(name)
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
    let variant = if major < 3 && crate::product_version::windows_version(version).is_none() {
        "full"
    } else {
        "pupue"
    };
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
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;

    const TEST_SEED: [u8; 32] = [7u8; 32];
    const TEST_KEY_ID: &str = "test-key";

    fn test_public_hex() -> String {
        let signing = SigningKey::from_bytes(&TEST_SEED);
        hex::encode(signing.verifying_key().to_bytes())
    }

    fn sign_manifest(manifest: &mut Value) {
        let object = manifest.as_object().unwrap();
        let mut unsigned = object.clone();
        unsigned.remove("signature");
        let payload = crate::integrity::canonical_json(&Value::Object(unsigned));
        let signing = SigningKey::from_bytes(&TEST_SEED);
        let signature = signing.sign(payload.as_bytes());
        manifest.as_object_mut().unwrap().insert(
            "signature".into(),
            json!({"scheme": "ed25519", "key_id": TEST_KEY_ID, "value": hex::encode(signature.to_bytes())}),
        );
    }

    fn write_dist(dir: &Path, exe: &[u8], sidecar: Option<&str>, signed: bool) -> (String, String) {
        let sha = |bytes: &[u8]| hex::encode(sha2::Sha256::digest(bytes));
        fs::write(dir.join("pupue.exe"), exe).unwrap();
        let exe_sha = sha(exe);
        let sidecar_text = sidecar
            .map(str::to_string)
            .unwrap_or_else(|| format!("{exe_sha}  pupue.exe\n"));
        fs::write(dir.join("pupue.exe.sha256"), &sidecar_text).unwrap();
        let sidecar_sha = sha(sidecar_text.as_bytes());
        let mut manifest = json!({
            "schema_version": 1, "product": "Pupue", "platform": "windows-x64",
            "version": "4.0.0", "variant": "pupue",
            "files": {"pupue.exe": exe_sha, "pupue.exe.sha256": sidecar_sha}
        });
        if signed {
            sign_manifest(&mut manifest);
        }
        fs::write(
            dir.join("pupue.release.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        (exe_sha, sidecar_sha)
    }

    fn verified(dir: &Path) -> Result<Value, String> {
        verify_release_with_key(
            dir,
            Some("4.0.0"),
            Some("pupue"),
            &test_public_hex(),
            TEST_KEY_ID,
        )
    }

    #[test]
    fn signed_studio_metadata_must_match_windows_and_public_versions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut files = serde_json::Map::new();
        let exe = b"fixture";
        let digest = hex::encode(sha2::Sha256::digest(exe));
        let sidecar = format!("{digest}  Silune.exe\n");
        for (name, data) in [
            ("Silune.exe", exe.as_slice()),
            ("Silune.exe.sha256", sidecar.as_bytes()),
            ("pupue.sbom.json", b"{}".as_slice()),
        ] {
            fs::write(root.join(name), data).unwrap();
            files.insert(name.into(), json!(hex::encode(sha2::Sha256::digest(data))));
        }
        for (schema, windows, channel, valid) in [
            (3, "8.0.0", "preview", true),
            (3, "8.1.0", "preview", false),
            (3, "8.0.0", "stable", false),
            (2, "8.0.0", "preview", false),
        ] {
            let mut manifest = json!({
                "schema_version":schema,"product":"Pupue","platform":"windows-x64",
                "version":"0.8.0","variant":"pupue","files":files,
                "windows_version":windows,"release_channel":channel
            });
            sign_manifest(&mut manifest);
            fs::write(
                root.join("pupue.release.json"),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
            let result = verify_release_with_key(
                root,
                Some("0.8.0"),
                Some("pupue"),
                &test_public_hex(),
                TEST_KEY_ID,
            );
            assert_eq!(result.is_ok(), valid, "{result:?}");
        }
    }

    #[test]
    fn verifies_signed_manifest_and_checksum_sidecar_against_exe_hash() {
        let dir = tempfile::tempdir().unwrap();
        write_dist(dir.path(), b"native-exe-bytes", None, true);
        let checked = verified(dir.path()).unwrap();
        assert_eq!(checked["version"], "4.0.0");
        assert_eq!(checked["signature"]["scheme"], "ed25519");

        // A sidecar that is self-consistent but names a different exe hash is
        // rejected (compare against files["pupue.exe"], not the sidecar digest).
        write_dist(
            dir.path(),
            b"native-exe-bytes",
            Some(&format!("{}  pupue.exe\n", "0".repeat(64))),
            true,
        );
        assert!(verified(dir.path()).is_err());

        // Tampering with the executable after signing is rejected by SHA-256.
        write_dist(dir.path(), b"native-exe-bytes", None, true);
        fs::write(dir.path().join("pupue.exe"), b"changed-exe-bytes").unwrap();
        assert!(verified(dir.path()).is_err());
    }

    #[test]
    fn unsigned_or_tampered_manifests_and_wrong_keys_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        write_dist(dir.path(), b"native-exe-bytes", None, false);
        let error = verified(dir.path()).unwrap_err();
        assert!(error.contains("signature"), "{error}");

        write_dist(dir.path(), b"native-exe-bytes", None, true);
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(dir.path().join("pupue.release.json")).unwrap())
                .unwrap();
        manifest
            .as_object_mut()
            .unwrap()
            .insert("build_inputs".into(), json!({"tampered": "yes"}));
        fs::write(
            dir.path().join("pupue.release.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        assert!(verified(dir.path()).unwrap_err().contains("signature"));

        write_dist(dir.path(), b"native-exe-bytes", None, true);
        let other_public = hex::encode(
            SigningKey::from_bytes(&[9u8; 32])
                .verifying_key()
                .to_bytes(),
        );
        assert!(verify_release_with_key(
            dir.path(),
            Some("4.0.0"),
            Some("pupue"),
            &other_public,
            TEST_KEY_ID
        )
        .is_err());
    }

    #[test]
    fn embedded_release_key_is_valid_ed25519() {
        let bytes: [u8; 32] = hex::decode(RELEASE_PUBLIC_KEY_HEX)
            .unwrap()
            .try_into()
            .unwrap();
        assert!(ed25519_dalek::VerifyingKey::from_bytes(&bytes).is_ok());
        assert_eq!(RELEASE_KEY_ID, "pupue-release-1");
    }
}
