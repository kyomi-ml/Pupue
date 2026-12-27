//! Identify the bundled application without reading the controller's flash.
//!
//! Port of core/image_info.py.

use crate::firmware_update as fw;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
#[cfg(not(feature = "desktop-only"))]
use std::fs;
#[cfg(not(feature = "desktop-only"))]
use std::path::Path;

pub const FLASH_LIMIT: u32 = fw::BOOTLOADER_ADDRESS as u32; // 0x7000
pub const STATIC_RAM_LIMIT: u32 = 2560;

/// A three-tuple row as used by the doctor / diagnostics screens.
pub type Row = (String, String, Option<&'static str>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BundledImage {
    pub application_sha256: String,
    pub short_id: String,
    pub hex_sha256: String,
    pub firmware: Option<u8>,
    pub protocol: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flash_bytes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub static_ram_bytes: Option<u32>,
}

/// Hash the same padded bytes that the backup reader returns.
#[cfg(not(feature = "desktop-only"))]
pub fn application_sha256(hex_bytes: &[u8]) -> Result<String, fw::FirmwareUpdateError> {
    let image = fw::decode_application_hex(hex_bytes)?;
    Ok(fw::sha256_hex(&image))
}

fn size_key(value: &Value, key: &str, limit: u32) -> Option<u32> {
    let v = value.get(key)?;
    // Strict JSON integer (serde_json bool/float is not as_u64).
    let number = v.as_u64()?;
    if number > 0 && number <= limit as u64 {
        Some(number as u32)
    } else {
        None
    }
}

fn sizes(values: &Value) -> BTreeMap<&'static str, u32> {
    let mut out = BTreeMap::new();
    if !values.is_object() {
        return out;
    }
    if let Some(v) = size_key(values, "flash_bytes", FLASH_LIMIT) {
        out.insert("flash_bytes", v);
    }
    if let Some(v) = size_key(values, "static_ram_bytes", STATIC_RAM_LIMIT) {
        out.insert("static_ram_bytes", v);
    }
    out
}

#[cfg(not(feature = "desktop-only"))]
fn metrics(path: &Path, hex_sha256: &str) -> BTreeMap<&'static str, u32> {
    // A missing or stale optional build report must never be treated as evidence.
    let Ok(meta) = fs::symlink_metadata(path) else {
        return BTreeMap::new();
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return BTreeMap::new();
    }
    let Ok(file) = fs::File::open(path) else {
        return BTreeMap::new();
    };
    let mut data = Vec::new();
    if std::io::Read::read_to_end(&mut std::io::Read::take(file, 8193), &mut data).is_err() {
        return BTreeMap::new();
    }
    if data.len() > 8192 {
        return BTreeMap::new();
    }
    let Ok(values) = serde_json::from_slice::<Value>(&data) else {
        return BTreeMap::new();
    };
    if !values.is_object() {
        return BTreeMap::new();
    }
    let manifest_ok =
        values.get("manifest_sha256").and_then(Value::as_str) == Some(fw::MANIFEST_SHA256);
    let app_ok = values.get("application_sha256").and_then(Value::as_str) == Some(hex_sha256);
    if !(manifest_ok && app_ok) {
        return BTreeMap::new();
    }
    let found = sizes(&values);
    if found.len() == 2 {
        found
    } else {
        BTreeMap::new()
    }
}

#[cfg(not(feature = "desktop-only"))]
fn bundled_impl(
    source: &Path,
    files: &BTreeMap<String, String>,
    app: &fw::Application,
) -> Result<BundledImage, fw::FirmwareUpdateError> {
    let image = fw::asset_bytes(source, files, "leonardo.hex")?;
    let padded = fw::decode_application_hex(&image)?;
    let digest = fw::sha256_hex(&padded);
    let hex_digest = files.get("leonardo.hex").cloned().unwrap_or_default();
    let mut image_out = BundledImage {
        application_sha256: digest.clone(),
        short_id: digest.chars().take(12).collect(),
        hex_sha256: hex_digest.clone(),
        firmware: app.firmware,
        protocol: app.protocol,
        flash_bytes: None,
        static_ram_bytes: None,
    };
    let m = metrics(
        &source
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join("firmware-resources.json"),
        &hex_digest,
    );
    image_out.flash_bytes = m.get("flash_bytes").copied();
    image_out.static_ram_bytes = m.get("static_ram_bytes").copied();
    Ok(image_out)
}

/// Verify all image inputs afresh. Call on the startup worker or explicit export.
#[cfg(not(feature = "desktop-only"))]
pub fn bundled() -> Result<BundledImage, fw::FirmwareUpdateError> {
    let (source, files, app) = fw::bundle_manifest()?;
    bundled_impl(&source, &files, &app)
}

/// Testable variant with an explicit bundle root and expected manifest SHA-256.
#[cfg(not(feature = "desktop-only"))]
pub fn bundled_from(
    source: &Path,
    manifest_sha256: &str,
) -> Result<BundledImage, fw::FirmwareUpdateError> {
    let (source, files, app) = fw::bundle_manifest_from(source, manifest_sha256)?;
    bundled_impl(&source, &files, &app)
}

/// Resource sizes can disprove a match but cannot authenticate device code.
#[cfg(feature = "desktop-only")]
pub fn bundled() -> Result<BundledImage, &'static str> {
    Err(fw::UNAVAILABLE)
}

pub fn resource_comparison(image: &BundledImage, observation: &Value) -> &'static str {
    let mut expected: BTreeMap<&'static str, u32> = BTreeMap::new();
    if let Some(v) = image.flash_bytes {
        expected.insert("flash_bytes", v);
    }
    if let Some(v) = image.static_ram_bytes {
        expected.insert("static_ram_bytes", v);
    }
    let observed = sizes(observation);
    if expected
        .keys()
        .any(|k| observed.get(k).is_some_and(|v| v != &expected[k]))
    {
        return "mismatch";
    }
    if !observed.is_empty() && expected.len() == 2 && observed.len() == 2 {
        return "match";
    }
    "unavailable"
}

/// Generic variant when only the expected/observed maps exist.
pub fn resource_comparison_maps(
    expected: &BTreeMap<&'static str, u32>,
    observation: &Value,
) -> &'static str {
    let observed = sizes(observation);
    if expected
        .keys()
        .any(|k| observed.get(k).is_some_and(|v| v != &expected[k]))
    {
        return "mismatch";
    }
    if !observed.is_empty() && expected.len() == 2 && observed.len() == 2 {
        return "match";
    }
    "unavailable"
}

pub fn board_build(post: &Value) -> Option<u16> {
    let value = post.get("build")?;
    let n = value.as_u64()?;
    if n <= 65535 {
        Some(n as u16)
    } else {
        None
    }
}

/// Rows describing the board build and observed memory sizes.
pub fn board_rows(
    image: Option<&BundledImage>,
    observation: &Value,
    post: Option<&Value>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(post) = post {
        if let Some(build) = board_build(post) {
            rows.push((
                "Сборка платы".to_string(),
                format!("{build} · номер может повторяться"),
                Some("muted"),
            ));
        }
    }
    if let Some(image) = image {
        match resource_comparison(image, observation) {
            "mismatch" => rows.push((
                "Память платы".to_string(),
                "Размеры отличаются от образа в Silune".to_string(),
                Some("warn"),
            )),
            "match" => rows.push((
                "Память платы".to_string(),
                "Размеры совпадают · хеш платы не считан".to_string(),
                Some("muted"),
            )),
            _ => {}
        }
    }
    rows
}

#[cfg(all(test, not(feature = "desktop-only")))]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn hex_record(address: u16, block: &[u8]) -> String {
        let mut record = vec![block.len() as u8, (address >> 8) as u8, address as u8, 0];
        record.extend_from_slice(block);
        let sum: u32 = record.iter().map(|b| *b as u32).sum();
        record.push((-(sum as i32) & 0xff) as u8);
        format!(":{}", hex::encode_upper(record))
    }

    fn fixture() -> (tempfile::TempDir, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("firmware_update");
        fs::create_dir(&source).unwrap();
        let region = b"\x01\x02\x03";
        let hex_text = format!("{}\r\n:00000001FF\r\n", hex_record(0, region));
        let hex_digest = {
            let mut h = Sha256::new();
            h.update(hex_text.as_bytes());
            hex::encode(h.finalize())
        };
        fs::write(source.join("leonardo.hex"), &hex_text).unwrap();
        let app = fw::Application {
            usb_vid: 0x1038,
            usb_pid: 0x1820,
            usb_product: "Rival 3".to_string(),
            protocol: Some(5),
            firmware: Some(7),
        };
        let files = serde_json::json!({ "leonardo.hex": hex_digest });
        let manifest = serde_json::json!({
            "schema_version": 2,
            "board": "arduino-leonardo",
            "application": app.metadata(),
            "files": files,
        });
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let manifest_sha = {
            let mut h = Sha256::new();
            h.update(&manifest_bytes);
            hex::encode(h.finalize())
        };
        fs::write(source.join("manifest.json"), &manifest_bytes).unwrap();
        (dir, manifest_sha, hex_digest)
    }

    #[test]
    fn application_hash_includes_erased_tail() {
        let mut expected_region = vec![0xFFu8; 0x7000];
        expected_region[..3].copy_from_slice(&[1, 2, 3]);
        let expected = {
            let mut h = Sha256::new();
            h.update(&expected_region);
            hex::encode(h.finalize())
        };
        let short = format!("{}\r\n:00000001FF\r\n", hex_record(0, &[1, 2, 3]));
        assert_eq!(application_sha256(short.as_bytes()).unwrap(), expected);
        let changed = format!("{}\r\n:00000001FF\r\n", hex_record(0, &[4, 2, 3]));
        assert_ne!(application_sha256(changed.as_bytes()).unwrap(), expected);
        let mut bad_checksum = short.clone().into_bytes();
        bad_checksum[9] = b'4';
        assert!(
            application_sha256(&bad_checksum).is_err(),
            "checksum-protected records are validated"
        );
        assert!(application_sha256(short.split("\r\n").next().unwrap().as_bytes()).is_err());
    }

    #[test]
    fn bundled_uses_validated_metrics_and_compares_sizes() {
        let (dir, manifest_sha, hex_digest) = fixture();
        let root = dir.path().join("firmware_update");
        let image = bundled_from(&root, &manifest_sha).unwrap();
        assert_eq!(image.hex_sha256, hex_digest);
        assert_eq!(image.short_id, image.application_sha256[..12]);
        assert_eq!(image.firmware, Some(7));
        assert_eq!(
            resource_comparison(&image, &serde_json::json!({})),
            "unavailable"
        );

        let metrics = serde_json::json!({
            "application_sha256": hex_digest,
            "manifest_sha256": fw::MANIFEST_SHA256,
            "flash_bytes": 15552,
            "static_ram_bytes": 1192,
        });
        let path = root.parent().unwrap().join("firmware-resources.json");
        for invalid in [
            serde_json::json!({"application_sha256": image.application_sha256}),
            serde_json::json!({"manifest_sha256": "wrong"}),
            serde_json::json!({"static_ram_bytes": true}),
            serde_json::json!({"flash_bytes": 32768}),
        ] {
            let mut m = metrics.clone();
            if let (Some(dst), Some(src)) = (m.as_object_mut(), invalid.as_object()) {
                for (k, v) in src {
                    dst.insert(k.clone(), v.clone());
                }
            }
            fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
            let image = bundled_from(&root, &manifest_sha).unwrap();
            assert!(image.flash_bytes.is_none() && image.static_ram_bytes.is_none());
        }
        fs::write(&path, vec![b'{'; 9000]).unwrap();
        let image = bundled_from(&root, &manifest_sha).unwrap();
        assert!(image.static_ram_bytes.is_none());
        fs::write(&path, serde_json::to_vec(&metrics).unwrap()).unwrap();
        let image = bundled_from(&root, &manifest_sha).unwrap();
        assert_eq!(image.flash_bytes, Some(15552));
        assert_eq!(resource_comparison(&image, &metrics), "match");
        assert_eq!(
            resource_comparison(&image, &serde_json::json!({"flash_bytes": 112})),
            "mismatch"
        );
        assert_eq!(
            resource_comparison(&image, &serde_json::json!({"static_ram_bytes": 1192})),
            "unavailable"
        );
        assert_eq!(
            resource_comparison(&image, &serde_json::json!({"flash_bytes": true})),
            "unavailable"
        );
    }

    #[test]
    fn board_rows_show_build_and_memory() {
        let image = BundledImage {
            application_sha256: "a".repeat(64),
            short_id: "a".repeat(12),
            hex_sha256: "b".repeat(64),
            firmware: Some(7),
            protocol: Some(5),
            flash_bytes: Some(15552),
            static_ram_bytes: Some(1192),
        };
        let rows = board_rows(
            Some(&image),
            &serde_json::json!({"flash_bytes": 15552, "static_ram_bytes": 1192}),
            Some(&serde_json::json!({"build": 26969})),
        );
        assert!(rows.iter().any(|r| r.1.contains("26969")));
        assert!(rows.iter().any(|r| r.1.contains("не считан")));
        assert_eq!(board_build(&serde_json::json!({"build": 70000})), None);
        assert_eq!(board_build(&serde_json::json!({"build": -1})), None);
    }
}
