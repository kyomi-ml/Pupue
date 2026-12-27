//! Regression tests for signed release manifest schema 2: the manifest must
//! cover the executable, its sidecar, SBOM, MSI, ZIP and their sidecars.

use std::fs;
use std::path::Path;

use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const TEST_SEED: [u8; 32] = [7u8; 32];
const TEST_KEY_ID: &str = "test-key";
const VERSION: &str = "4.1.0";
const EXE: &str = "pupue.exe";
const EXE_SHA: &str = "pupue.exe.sha256";
const SBOM: &str = "pupue.sbom.json";
const MSI: &str = "pupue-4.1.0-windows-x64.msi";
const MSI_SHA: &str = "pupue-4.1.0-windows-x64.msi.sha256";
const ZIP: &str = "pupue-4.1.0-windows-x64.zip";
const ZIP_SHA: &str = "pupue-4.1.0-windows-x64.zip.sha256";
const ALL_V2: [&str; 7] = [EXE, EXE_SHA, SBOM, MSI, MSI_SHA, ZIP, ZIP_SHA];

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn test_public_hex() -> String {
    let signing = SigningKey::from_bytes(&TEST_SEED);
    hex::encode(signing.verifying_key().to_bytes())
}

fn sign(manifest: &mut Value) {
    let object = manifest.as_object().unwrap();
    let mut unsigned = object.clone();
    unsigned.remove("signature");
    let payload = pupue::integrity::canonical_json(&Value::Object(unsigned));
    let signing = SigningKey::from_bytes(&TEST_SEED);
    let signature = signing.sign(payload.as_bytes());
    manifest.as_object_mut().unwrap().insert(
        "signature".into(),
        json!({"scheme": "ed25519", "key_id": TEST_KEY_ID, "value": hex::encode(signature.to_bytes())}),
    );
}

fn verify(dir: &Path) -> Result<Value, String> {
    pupue::release::verify_release_with_key(
        dir,
        Some(VERSION),
        Some("pupue"),
        &test_public_hex(),
        TEST_KEY_ID,
    )
}

fn write_sidecar(dir: &Path, artifact: &str) {
    let bytes = fs::read(dir.join(artifact)).unwrap();
    fs::write(
        dir.join(format!("{artifact}.sha256")),
        format!("{}  {artifact}\n", sha256(&bytes)),
    )
    .unwrap();
}

fn write_payload(dir: &Path) {
    fs::write(dir.join(EXE), b"native-exe-bytes").unwrap();
    fs::write(dir.join(SBOM), b"{\"bomFormat\":\"CycloneDX\"}\n").unwrap();
    fs::write(dir.join(MSI), b"msi-bytes-after-signing").unwrap();
    fs::write(dir.join(ZIP), b"zip-bytes-after-packaging").unwrap();
    for artifact in [EXE, MSI, ZIP] {
        write_sidecar(dir, artifact);
    }
}

fn manifest_v2_for(dir: &Path, names: &[&str]) -> Value {
    let mut files = Map::new();
    for name in names {
        let bytes = fs::read(dir.join(name)).unwrap();
        files.insert((*name).to_string(), json!(sha256(&bytes)));
    }
    json!({
        "schema_version": 2,
        "product": "Pupue",
        "platform": "windows-x64",
        "version": VERSION,
        "variant": "pupue",
        "files": Value::Object(files),
        "build_inputs": {"app.ico": "0".repeat(64)}
    })
}

fn write_signed(dir: &Path, mut manifest: Value) -> Value {
    sign(&mut manifest);
    fs::write(
        dir.join("pupue.release.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    manifest
}

fn full_dist() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_payload(dir.path());
    let manifest = manifest_v2_for(dir.path(), &ALL_V2);
    write_signed(dir.path(), manifest);
    dir
}

fn remove_container_pair(dir: &Path, artifact: &str, sidecar: &str) {
    fs::remove_file(dir.join(artifact)).unwrap();
    fs::remove_file(dir.join(sidecar)).unwrap();
}

#[test]
fn v2_manifest_covers_and_verifies_all_release_artifacts() {
    let dir = full_dist();
    let checked = verify(dir.path()).unwrap();
    assert_eq!(checked["schema_version"], 2);
    let files = checked["files"].as_object().unwrap();
    assert_eq!(files.len(), ALL_V2.len());
    for name in ALL_V2 {
        assert!(files.contains_key(name), "manifest does not cover {name}");
    }
}

#[test]
fn tampered_exe_sbom_msi_or_zip_is_rejected() {
    for target in [EXE, SBOM, MSI, ZIP] {
        let dir = full_dist();
        let mut bytes = fs::read(dir.path().join(target)).unwrap();
        bytes.extend_from_slice(b"-tampered");
        fs::write(dir.path().join(target), bytes).unwrap();
        let error = verify(dir.path()).unwrap_err();
        assert!(
            error.contains("checksum") || error.contains("sidecar"),
            "{target}: {error}"
        );
    }
}

#[test]
fn tampered_sidecar_is_rejected_even_when_artifact_bytes_are_intact() {
    for target in [EXE_SHA, MSI_SHA, ZIP_SHA] {
        let dir = full_dist();
        let path = dir.path().join(target);
        let text = fs::read_to_string(&path).unwrap();
        let first = if text.starts_with('0') { '1' } else { '0' };
        fs::write(&path, format!("{first}{}", &text[1..])).unwrap();
        let error = verify(dir.path()).unwrap_err();
        assert!(
            error.contains("sidecar") || error.contains("checksum"),
            "{target}: {error}"
        );
    }
}

#[test]
fn installed_folder_may_omit_msi_and_zip_but_exe_and_sidecar_are_always_required() {
    let dir = full_dist();
    remove_container_pair(dir.path(), MSI, MSI_SHA);
    remove_container_pair(dir.path(), ZIP, ZIP_SHA);
    verify(dir.path()).unwrap();

    let missing_exe = full_dist();
    fs::remove_file(missing_exe.path().join(EXE)).unwrap();
    let error = verify(missing_exe.path()).unwrap_err();
    assert!(error.contains("missing"), "{error}");

    let missing_sidecar = full_dist();
    fs::remove_file(missing_sidecar.path().join(EXE_SHA)).unwrap();
    let error = verify(missing_sidecar.path()).unwrap_err();
    assert!(error.contains("missing"), "{error}");

    // The SBOM is optional at rest, but is checked whenever present and listed.
    let missing_sbom = full_dist();
    fs::remove_file(missing_sbom.path().join(SBOM)).unwrap();
    verify(missing_sbom.path()).unwrap();
}

#[test]
fn v2_manifest_rejects_present_artifacts_it_does_not_cover() {
    for omitted in [&[SBOM][..], &[MSI, MSI_SHA][..], &[ZIP, ZIP_SHA][..]] {
        let dir = full_dist();
        let names: Vec<&str> = ALL_V2
            .iter()
            .copied()
            .filter(|name| !omitted.contains(name))
            .collect();
        let manifest = manifest_v2_for(dir.path(), &names);
        write_signed(dir.path(), manifest);
        let error = verify(dir.path()).unwrap_err();
        assert!(error.contains("not covered"), "{omitted:?}: {error}");
        assert!(error.contains(omitted[0]), "{omitted:?}: {error}");
    }
}

#[test]
fn v2_manifest_requires_exe_and_sidecar_keys_and_rejects_unknown_entries() {
    // Omitting either required key must fail even when the signature is valid.
    for omitted in [EXE, EXE_SHA] {
        let dir = tempfile::tempdir().unwrap();
        write_payload(dir.path());
        let names: Vec<&str> = ALL_V2
            .iter()
            .copied()
            .filter(|name| *name != omitted)
            .collect();
        let manifest = manifest_v2_for(dir.path(), &names);
        write_signed(dir.path(), manifest);
        let error = verify(dir.path()).unwrap_err();
        assert!(error.contains("Incomplete package"), "{omitted}: {error}");
    }

    // An arbitrary extra entry is not part of the signed release shape.
    let dir = full_dist();
    fs::write(dir.path().join("notes.txt"), b"extra").unwrap();
    let mut names = ALL_V2.to_vec();
    names.push("notes.txt");
    let manifest = manifest_v2_for(dir.path(), &names);
    write_signed(dir.path(), manifest);
    let error = verify(dir.path()).unwrap_err();
    assert!(error.contains("Unexpected package entry"), "{error}");
}

#[test]
fn v2_container_names_are_bound_to_the_signed_version() {
    let dir = full_dist();
    let other = "pupue-3.9.9-windows-x64.msi";
    fs::write(dir.path().join(other), b"wrong-version-msi").unwrap();
    let mut names = ALL_V2.to_vec();
    names.push(other);
    let manifest = manifest_v2_for(dir.path(), &names);
    write_signed(dir.path(), manifest);
    let error = verify(dir.path()).unwrap_err();
    assert!(error.contains("Unexpected package entry"), "{error}");
}

#[test]
fn v2_sidecar_must_name_its_own_artifact_and_match_the_manifest_hash() {
    let dir = full_dist();
    let exe_hash = sha256(&fs::read(dir.path().join(EXE)).unwrap());
    fs::write(
        dir.path().join(EXE_SHA),
        format!("{exe_hash}  pupue-tray.exe\n"),
    )
    .unwrap();
    // Re-sign the manifest over the changed sidecar bytes: the sidecar/artifact
    // binding must still reject the misleading filename and missing exe digest.
    let manifest = manifest_v2_for(dir.path(), &ALL_V2);
    write_signed(dir.path(), manifest);
    let error = verify(dir.path()).unwrap_err();
    assert!(error.contains("Incorrect checksum sidecar"), "{error}");
}

#[test]
fn legacy_schema1_manifest_is_still_accepted_for_existing_installs() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(EXE), b"native-exe-bytes").unwrap();
    write_sidecar(dir.path(), EXE);
    let mut files = Map::new();
    for name in [EXE, EXE_SHA] {
        let bytes = fs::read(dir.path().join(name)).unwrap();
        files.insert(name.to_string(), json!(sha256(&bytes)));
    }
    let manifest = json!({
        "schema_version": 1,
        "product": "Pupue",
        "platform": "windows-x64",
        "version": VERSION,
        "variant": "pupue",
        "files": Value::Object(files)
    });
    write_signed(dir.path(), manifest);
    let checked = verify(dir.path()).unwrap();
    assert_eq!(checked["schema_version"], 1);
}

#[test]
fn silune_six_accepts_its_signed_files_and_rejects_mixed_brands() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let names = [
        "Silune.exe",
        "Silune.exe.sha256",
        SBOM,
        "Silune-6.0.0-windows-x64.msi",
        "Silune-6.0.0-windows-x64.msi.sha256",
        "Silune-6.0.0-windows-x64.zip",
        "Silune-6.0.0-windows-x64.zip.sha256",
    ];
    for artifact in [names[0], names[3], names[5]] {
        fs::write(root.join(artifact), artifact.as_bytes()).unwrap();
        write_sidecar(root, artifact);
    }
    fs::write(root.join(SBOM), b"{}").unwrap();
    let mut m = manifest_v2_for(root, &names);
    m["version"] = json!("6.0.0");
    write_signed(root, m);
    let check = || {
        pupue::release::verify_release_with_key(
            root,
            Some("6.0.0"),
            Some("pupue"),
            &test_public_hex(),
            TEST_KEY_ID,
        )
    };
    check().unwrap();
    fs::write(root.join(EXE), b"unlisted legacy payload").unwrap();
    assert!(check().is_err());
    fs::remove_file(root.join(EXE)).unwrap();
    fs::write(root.join(names[0]), b"changed").unwrap();
    assert!(check().is_err());
}
