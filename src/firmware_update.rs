//! Firmware update support over the Caterina bootloader (port of core/firmware_update.py).
//!
//! This module deliberately treats the bundled firmware manifest as the root
//! of trust: assets are verified by SHA-256, the Intel HEX application region
//! is validated and padded to 0x7000, and backups are checksummed JSON files.
//! Hardware paths require an attached Leonardo and AVRDUDE; pure formats are
//! unit-tested below and with tests/fixtures.

mod progress;
pub(crate) use progress::Progress;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::config::{Config, DEFAULT_AUTH_KEY};
use crate::hidlink::RawHidLink;
use crate::integrity;

pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_CANCELLED: i32 = 2;
pub const BOOTLOADER_ADDRESS: usize = 0x7000;
pub const FLASH_SIZE: usize = 0x8000;
pub const EEPROM_SIZE: usize = 1024;
pub const BOARD_ID_ADDRESS: usize = 64;
pub const BOARD_ID_HEADER: &[u8] = b"PI\x01";
pub const BOARD_ID_COMMIT: u8 = 0xA5;
pub const DISCOVERY_TIMEOUT_S: f64 = 90.0;
pub const UPLOAD_TIMEOUT_S: f64 = 60.0;
pub const BUNDLED_USB: (u16, u16) = (0x1038, 0x1820);
pub const BACKUP_LIMIT: usize = 65536;
pub const BUNDLED_ASSETS: [&str; 5] = [
    "avrdude.exe",
    "avrdude.conf",
    "leonardo.hex",
    "LICENSE.avrdude.txt",
    "THIRD-PARTY-NOTICES.txt",
];
pub const MANIFEST_SHA256: &str =
    "7cf5c91a2fe63e07cdbdcdf81cd8e57de57e2880c065a5b91089f1a32eb284b3";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareUpdateError(pub String);

impl FirmwareUpdateError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for FirmwareUpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FirmwareUpdateError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bootloader {
    pub instance_id: String,
    pub port: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Application {
    pub usb_vid: u16,
    pub usb_pid: u16,
    pub usb_product: String,
    pub protocol: Option<u8>,
    pub firmware: Option<u8>,
}

impl Application {
    pub fn from_metadata(data: &Value) -> Result<Self, FirmwareUpdateError> {
        let bad = || FirmwareUpdateError::new("invalid USB or firmware metadata");
        let obj = data.as_object().ok_or_else(bad)?;
        let vid = obj.get("usb_vid").and_then(Value::as_u64).ok_or_else(bad)?;
        let pid = obj.get("usb_pid").and_then(Value::as_u64).ok_or_else(bad)?;
        if !(1..=65535).contains(&vid) || !(1..=65535).contains(&pid) {
            return Err(bad());
        }
        let product = obj
            .get("usb_product")
            .and_then(Value::as_str)
            .ok_or_else(bad)?;
        if product.is_empty()
            || product.chars().count() > 80
            || !product.chars().all(|c| !c.is_control())
        {
            return Err(bad());
        }
        let parse_version = |name: &str| -> Result<Option<u8>, FirmwareUpdateError> {
            match obj.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Number(n)) => {
                    let v = n.as_u64().ok_or_else(bad)?;
                    if (1..=255).contains(&v) {
                        Ok(Some(v as u8))
                    } else {
                        Err(bad())
                    }
                }
                Some(_) => Err(bad()),
            }
        };
        let protocol = parse_version("protocol")?;
        let firmware = parse_version("firmware")?;
        Ok(Self {
            usb_vid: vid as u16,
            usb_pid: pid as u16,
            usb_product: product.to_string(),
            protocol,
            firmware,
        })
    }

    pub fn metadata(&self) -> Value {
        json!({
            "usb_vid": self.usb_vid,
            "usb_pid": self.usb_pid,
            "usb_product": self.usb_product,
            "protocol": self.protocol,
            "firmware": self.firmware,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub target: Bootloader,
    pub image: Vec<u8>,
    pub application: Option<Application>,
    pub board_id: Option<String>,
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn crc_hqx(data: &[u8], mut crc: u16) -> u16 {
    for byte in data {
        crc ^= (*byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Decode Intel HEX into exactly the 0x7000-byte application region, with
/// erased bytes (0xFF) after the last record.
pub fn decode_application_hex(image: &[u8]) -> Result<Vec<u8>, FirmwareUpdateError> {
    let bad = || FirmwareUpdateError::new("The bundled Leonardo application image is invalid.");
    let mut application = vec![0xFFu8; BOOTLOADER_ADDRESS];
    let mut base: usize = 0;
    let mut end: usize = 0;
    let mut ended = false;
    let text = std::str::from_utf8(image).map_err(|_| bad())?;
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if ended {
            return Err(bad());
        }
        if line.is_empty()
            || !line.starts_with(':')
            || line.len() < 3
            || !line[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(bad());
        }
        let record = hex::decode(&line[1..]).map_err(|_| bad())?;
        if record.len() < 5
            || record[0] as usize != record.len() - 5
            || record.iter().map(|b| *b as u32).sum::<u32>() & 0xFF != 0
        {
            return Err(bad());
        }
        let size = record[0] as usize;
        let address = ((record[1] as usize) << 8) | record[2] as usize;
        let kind = record[3];
        if kind == 0 && size > 0 && address + size <= 0x10000 {
            let start = base.checked_add(address).ok_or_else(bad)?;
            if (end == 0 && start != 0) || start < end || start + size > BOOTLOADER_ADDRESS {
                return Err(bad());
            }
            application[start..start + size].copy_from_slice(&record[4..4 + size]);
            end = start + size;
        } else if (kind == 2 || kind == 4) && size == 2 && address == 0 {
            let word = ((record[4] as usize) << 8) | record[5] as usize;
            base = word << (4 * (if kind == 2 { 1 } else { 3 }));
        } else if kind == 1 && size == 0 && address == 0 {
            ended = true;
        } else {
            return Err(bad());
        }
    }
    if end == 0 || !ended {
        return Err(bad());
    }
    Ok(application)
}

pub fn hex_record(address: u16, block: &[u8]) -> String {
    let mut record = Vec::with_capacity(block.len() + 5);
    record.push(block.len() as u8);
    record.push((address >> 8) as u8);
    record.push(address as u8);
    record.push(0);
    record.extend_from_slice(block);
    let sum: u32 = record.iter().map(|b| *b as u32).sum();
    record.push(((-(sum as i32)) & 0xFF) as u8);
    format!(":{}", hex::encode_upper(record))
}

/// Encode the full 0x7000-byte application region as Intel HEX, so restoring
/// also replaces erased pages instead of leaving old bytes behind.
pub fn encode_application_hex(application: &[u8]) -> Vec<u8> {
    let mut text = String::new();
    for address in (0..BOOTLOADER_ADDRESS).step_by(32) {
        let block = &application[address..(address + 32).min(application.len())];
        text.push_str(&hex_record(address as u16, block));
        text.push('\n');
    }
    text.push_str(":00000001FF\n");
    text.into_bytes()
}

pub fn board_record(board_id: &str) -> Result<Vec<u8>, FirmwareUpdateError> {
    let value = hex::decode(board_id)
        .map_err(|_| FirmwareUpdateError::new("invalid Silune board identifier"))?;
    if board_id.len() != 32 || !crate::codec::valid_board_id(&value) {
        return Err(FirmwareUpdateError::new("invalid Silune board identifier"));
    }
    let mut body = BOARD_ID_HEADER.to_vec();
    body.extend_from_slice(&value);
    let checksum = crc_hqx(&body, 0xFFFF).to_le_bytes();
    body.extend_from_slice(&checksum);
    body.push(BOARD_ID_COMMIT);
    Ok(body)
}

pub fn read_board_id(eeprom: &[u8]) -> Option<String> {
    let record_len = BOARD_ID_HEADER.len() + crate::codec::BOARD_ID_SIZE + 3;
    let record = eeprom.get(BOARD_ID_ADDRESS..BOARD_ID_ADDRESS + record_len)?;
    if !record.starts_with(BOARD_ID_HEADER) {
        return None;
    }
    let value = &record[BOARD_ID_HEADER.len()..record.len() - 3];
    let board_id = hex::encode(value);
    if crate::codec::valid_board_id(value)
        && board_record(&board_id).ok().as_deref() == Some(record)
    {
        Some(board_id)
    } else {
        None
    }
}

/// Materialize the embedded firmware bundle into %LOCALAPPDATA%\Pupue\firmware_update
/// on a release build. This makes the single exe self-contained: --usb-info,
/// --licenses, --flash and restore points all work without adjacent files.
fn ensure_embedded_bundle() -> Result<PathBuf, FirmwareUpdateError> {
    if cfg!(debug_assertions) {
        return Err(FirmwareUpdateError::new(
            "embedded firmware bundle is only materialized in release builds",
        ));
    }
    let dir = crate::paths::app_data_dir().join("firmware_update");
    let manifest_path = dir.join("manifest.json");
    let matches = fs::read(&manifest_path)
        .map(|bytes| bytes == crate::embedded::FIRMWARE_MANIFEST)
        .unwrap_or(false)
        && crate::embedded::FIRMWARE_ASSETS.iter().all(|(name, data)| {
            fs::read(dir.join(name))
                .map(|bytes| bytes == *data)
                .unwrap_or(false)
        });
    if matches {
        return Ok(dir);
    }
    fs::create_dir_all(&dir).map_err(|_| {
        FirmwareUpdateError::new("The embedded firmware bundle could not be unpacked to AppData.")
    })?;
    for (name, data) in crate::embedded::FIRMWARE_ASSETS {
        let target = dir.join(name);
        let already = fs::read(&target)
            .map(|bytes| bytes == *data)
            .unwrap_or(false);
        if already {
            continue;
        }
        let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        fs::write(&temp, data)
            .and_then(|_| fs::rename(&temp, &target))
            .map_err(|_| {
                FirmwareUpdateError::new(
                    "The embedded firmware bundle could not be unpacked to AppData.",
                )
            })?;
    }
    fs::write(&manifest_path, crate::embedded::FIRMWARE_MANIFEST).map_err(|_| {
        FirmwareUpdateError::new("The embedded firmware bundle could not be unpacked to AppData.")
    })?;
    Ok(dir)
}

fn default_bundle_roots() -> Vec<PathBuf> {
    let root = crate::paths::bundle_dir();
    let mut candidates = Vec::new();
    if let Some(override_dir) = std::env::var_os("PUPUE_FIRMWARE_BUNDLE") {
        candidates.push(PathBuf::from(override_dir));
    }
    if !cfg!(debug_assertions) {
        candidates.push(crate::paths::app_data_dir().join("firmware_update"));
    }
    if cfg!(debug_assertions) {
        candidates.push(root.join("build").join("firmware_update"));
        candidates.push(root.join("firmware_update"));
    } else {
        candidates.push(root.join("firmware_update"));
        candidates.push(root.join("build").join("firmware_update"));
    }
    candidates.push(crate::paths::app_dir().join("firmware_update"));
    candidates.push(
        crate::paths::app_dir()
            .join("build")
            .join("firmware_update"),
    );
    candidates
}

/// Honest outcome of searching for a firmware update bundle. The UI uses this
/// to distinguish a missing bundle from a corrupt one and to disable flashing
/// with an actionable reason instead of a generic failure.
#[derive(Debug, Clone)]
pub enum BundleStatus {
    Verified {
        source: PathBuf,
    },
    Missing {
        searched: Vec<PathBuf>,
    },
    Invalid {
        searched: Vec<PathBuf>,
        error: String,
    },
}

impl BundleStatus {
    pub fn is_verified(&self) -> bool {
        matches!(self, BundleStatus::Verified { .. })
    }

    pub fn summary(&self) -> String {
        match self {
            BundleStatus::Verified { source } => format!("verified: {}", source.display()),
            BundleStatus::Missing { searched } => format!(
                "unavailable (bundle not found; checked: {}; set PUPUE_FIRMWARE_BUNDLE)",
                searched
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            BundleStatus::Invalid { searched, error } => format!(
                "INVALID ({error}; checked: {})",
                searched
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
        }
    }
}

pub fn bundle_status() -> BundleStatus {
    let _ = ensure_embedded_bundle();
    let mut searched: Vec<PathBuf> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in default_bundle_roots() {
        let key = root.to_string_lossy().to_ascii_lowercase();
        if seen.insert(key) {
            searched.push(root);
        }
    }
    let mut last_error: Option<String> = None;
    for root in &searched {
        if !root.join("manifest.json").is_file() {
            continue;
        }
        match bundle_manifest_from(root, MANIFEST_SHA256) {
            Ok(_) => {
                return BundleStatus::Verified {
                    source: root.clone(),
                }
            }
            Err(error) => last_error = Some(error.to_string()),
        }
    }
    match last_error {
        Some(error) => BundleStatus::Invalid { searched, error },
        None => BundleStatus::Missing { searched },
    }
}

/// Parse and hash-check a bundle manifest in an explicit directory.
/// The full five-asset rule is enforced for the pinned release hash; a custom
/// manifest hash (used by tests and staging) must at least name leonardo.hex.
pub fn bundle_manifest_from(
    source: &Path,
    manifest_sha256: &str,
) -> Result<(PathBuf, BTreeMap<String, String>, Application), FirmwareUpdateError> {
    let manifest_bytes =
        crate::safeio::read_limited(&source.join("manifest.json"), 1_048_576, false).map_err(
            |_| {
                FirmwareUpdateError::new("The verified Leonardo update manifest could not be read.")
            },
        )?;
    if sha256_hex(&manifest_bytes) != manifest_sha256 {
        return Err(FirmwareUpdateError::new(
            "The bundled firmware manifest did not pass verification.",
        ));
    }
    let manifest: Value = serde_json::from_slice(&manifest_bytes).map_err(|_| {
        FirmwareUpdateError::new("The verified Leonardo update manifest could not be read.")
    })?;
    let obj = manifest.as_object().ok_or_else(|| {
        FirmwareUpdateError::new("The verified Leonardo update manifest could not be read.")
    })?;
    let files_obj = obj.get("files").and_then(Value::as_object).ok_or_else(|| {
        FirmwareUpdateError::new("The bundle does not describe the fixed Leonardo update.")
    })?;
    let strict = manifest_sha256 == MANIFEST_SHA256;
    let keys: Vec<&str> = files_obj.keys().map(String::as_str).collect();
    let complete = BUNDLED_ASSETS
        .iter()
        .all(|name| files_obj.contains_key(*name))
        && keys.len() == BUNDLED_ASSETS.len();
    if obj.get("schema_version").and_then(Value::as_i64) != Some(2)
        || obj.get("board").and_then(Value::as_str) != Some("arduino-leonardo")
        || (strict && !complete)
        || !files_obj.contains_key("leonardo.hex")
    {
        return Err(FirmwareUpdateError::new(
            "The bundle does not describe the fixed Leonardo update.",
        ));
    }
    let mut files = BTreeMap::new();
    for (name, digest) in files_obj {
        if !crate::safeio::simple_name(name) {
            return Err(FirmwareUpdateError::new(
                "The bundle does not describe the fixed Leonardo update.",
            ));
        }
        let digest = digest.as_str().ok_or_else(|| {
            FirmwareUpdateError::new("The bundle does not describe the fixed Leonardo update.")
        })?;
        files.insert(name.clone(), digest.to_string());
    }
    let app_value = obj.get("application").ok_or_else(|| {
        FirmwareUpdateError::new("The bundle does not describe the fixed Leonardo update.")
    })?;
    let application = Application::from_metadata(app_value)?;
    if (application.usb_vid, application.usb_pid) != BUNDLED_USB
        || application.usb_product != "Rival 3"
        || application.protocol.is_none()
        || application.firmware.is_none()
    {
        return Err(FirmwareUpdateError::new(
            "The bundle does not describe the fixed Leonardo application.",
        ));
    }
    Ok((source.to_path_buf(), files, application))
}

pub fn bundle_manifest(
) -> Result<(PathBuf, BTreeMap<String, String>, Application), FirmwareUpdateError> {
    let _ = ensure_embedded_bundle();
    let mut last = None;
    for root in default_bundle_roots() {
        if !root.join("manifest.json").is_file() {
            continue;
        }
        match bundle_manifest_from(&root, MANIFEST_SHA256) {
            Ok(found) => return Ok(found),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| {
        FirmwareUpdateError::new("The verified Leonardo update manifest could not be read.")
    }))
}

pub fn asset_bytes(
    source: &Path,
    files: &BTreeMap<String, String>,
    name: &str,
) -> Result<Vec<u8>, FirmwareUpdateError> {
    let path = source.join(name);
    let content = crate::safeio::read_limited(&path, 32 * 1024 * 1024, false).map_err(|error| {
        FirmwareUpdateError::new(if error.contains("limit") {
            "A firmware bundle asset exceeds the expected size.".to_string()
        } else {
            format!("The firmware bundle asset {name} could not be read.")
        })
    })?;
    let expected = files.get(name).ok_or_else(|| {
        FirmwareUpdateError::new(format!("Firmware bundle verification failed for {name}."))
    })?;
    if &sha256_hex(&content) != expected {
        return Err(FirmwareUpdateError::new(format!(
            "Firmware bundle verification failed for {name}."
        )));
    }
    Ok(content)
}

/// Verify every bundled asset and verify the application HEX parses.
pub fn verify_bundle() -> Result<Application, FirmwareUpdateError> {
    let (source, files, application) = bundle_manifest()?;
    for name in BUNDLED_ASSETS {
        let content = asset_bytes(&source, &files, name)?;
        if name == "leonardo.hex" {
            decode_application_hex(&content)?;
        }
    }
    Ok(application)
}

pub fn notices_text() -> Result<String, FirmwareUpdateError> {
    match bundle_manifest() {
        Ok((source, files, _)) => {
            let mut notices = Vec::new();
            for name in ["THIRD-PARTY-NOTICES.txt", "LICENSE.avrdude.txt"] {
                let bytes = asset_bytes(&source, &files, name)?;
                let text = String::from_utf8_lossy(&bytes);
                notices.push(text.trim_start_matches('\u{feff}').trim_end().to_string());
            }
            Ok(notices.join("\n\n"))
        }
        Err(error) => {
            // Source builds do not contain the ignored firmware bundle. Keep
            // the notice available from packaging/ so licenses remain readable.
            for candidate in [
                crate::paths::bundle_dir()
                    .join("packaging")
                    .join("firmware_update_notices.txt"),
                crate::paths::bundle_dir().join("firmware_update_notices.txt"),
            ] {
                if let Ok(bytes) = fs::read(&candidate) {
                    let text = String::from_utf8_lossy(&bytes);
                    return Ok(format!(
                        "{}\n\n[Источник: {} · проверенный комплект не найден: {error}]",
                        text.trim_start_matches('\u{feff}').trim_end(),
                        candidate.display()
                    ));
                }
            }
            Err(error)
        }
    }
}

pub fn show_notices() -> i32 {
    match notices_text() {
        Ok(text) => {
            println!("{text}");
            EXIT_OK
        }
        Err(error) => {
            println!("Firmware notices unavailable. {error}");
            EXIT_FAIL
        }
    }
}

pub fn usb_summary() -> Result<String, FirmwareUpdateError> {
    match bundle_manifest() {
        Ok((_, _, candidate)) => Ok(format!(
            "Windows · {} · USB {:04X}:{:04X}\nРабочий режим · одно USB-устройство, одна HID-мышь и служебный HID Silune, без COM-порта.\nRESET · загрузчик Caterina временно открывает отдельный COM-порт.\nБез Silune мышь работает самостоятельно.",
            candidate.usb_product, candidate.usb_vid, candidate.usb_pid
        )),
        Err(error) => {
            // The USB identity is a compile-time contract shared with the
            // firmware; the source tree simply lacks the ignored release
            // bundle. Report it as unverified rather than pretending.
            let (vid, pid) = BUNDLED_USB;
            Ok(format!(
                "Windows · Rival 3 · USB {vid:04X}:{pid:04X}\nРабочий режим · одно USB-устройство, одна HID-мышь и служебный HID Silune, без COM-порта.\nRESET · загрузчик Caterina временно открывает отдельный COM-порт.\nБез Silune мышь работает самостоятельно.\nПроверенный комплект прошивки не найден: {error}"
            ))
        }
    }
}

pub fn show_usb() -> i32 {
    match usb_summary() {
        Ok(text) => {
            println!("{text}");
            EXIT_OK
        }
        Err(error) => {
            eprintln!("{error}");
            EXIT_FAIL
        }
    }
}

pub fn backup_folder() -> PathBuf {
    crate::paths::app_data_dir().join("firmware-backups")
}

fn pyjson(map: &Map<String, Value>) -> String {
    integrity::canonical_json(&Value::Object(map.clone()))
}

pub fn save_backup(backup: &Backup) -> Result<PathBuf, FirmwareUpdateError> {
    let folder = backup_folder();
    fs::create_dir_all(&folder).map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
    let now = chrono::Local::now();
    let mut rng_bytes = [0u8; 4];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut rng_bytes);
    let file = folder.join(format!(
        "leonardo-{}-{}.pupue-fw.json",
        now.format("%Y%m%d-%H%M%S"),
        hex::encode(rng_bytes)
    ));
    let mut package = Map::new();
    package.insert("schema_version".into(), json!(2));
    package.insert("board".into(), json!("arduino-leonardo"));
    package.insert("instance_id".into(), json!(backup.target.instance_id));
    package.insert("port".into(), json!(backup.target.port));
    package.insert("image".into(), json!(hex::encode(&backup.image)));
    package.insert(
        "application".into(),
        backup
            .application
            .as_ref()
            .map(Application::metadata)
            .unwrap_or(Value::Null),
    );
    package.insert(
        "board_id".into(),
        backup
            .board_id
            .as_ref()
            .map(|v| json!(v))
            .unwrap_or(Value::Null),
    );
    let digest = sha256_hex(pyjson(&package).as_bytes());
    package.insert("sha256".into(), json!(digest));
    let mut content = pyjson(&package).into_bytes();
    content.push(b'\n');
    crate::config::replace_file(&file, &content)
        .map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
    let _ = crate::privacy::restrict_acl(&file);
    Ok(file)
}

pub fn load_backup(backup: &Path) -> Result<Backup, FirmwareUpdateError> {
    let bad = || {
        FirmwareUpdateError::new(
            "Restore requires a valid application-only backup from the local Silune backup folder.",
        )
    };
    crate::safeio::regular_file(backup, false).map_err(|_| bad())?;
    let file = fs::canonicalize(backup).map_err(|_| bad())?;
    let folder = fs::canonicalize(backup_folder()).map_err(|_| bad())?;
    if file.parent() != Some(folder.as_path())
        || !file
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.ends_with(".pupue-fw.json"))
            .unwrap_or(false)
    {
        return Err(bad());
    }
    let content =
        crate::safeio::read_limited(&file, BACKUP_LIMIT as u64, false).map_err(|_| bad())?;
    let mut package: Map<String, Value> = serde_json::from_slice::<Value>(&content)
        .map_err(|_| bad())?
        .as_object()
        .cloned()
        .ok_or_else(bad)?;
    let digest = package
        .remove("sha256")
        .and_then(|v| v.as_str().map(str::to_string))
        .ok_or_else(bad)?;
    if sha256_hex(pyjson(&package).as_bytes()) != digest {
        return Err(FirmwareUpdateError::new(
            "saved backup checksum did not match",
        ));
    }
    let schema = package
        .get("schema_version")
        .and_then(Value::as_i64)
        .ok_or_else(bad)?;
    if (schema != 1 && schema != 2)
        || package.get("board").and_then(Value::as_str) != Some("arduino-leonardo")
    {
        return Err(bad());
    }
    let instance_id = package
        .get("instance_id")
        .and_then(Value::as_str)
        .ok_or_else(bad)?
        .to_string();
    let port = package
        .get("port")
        .and_then(Value::as_str)
        .ok_or_else(bad)?
        .to_string();
    let boot_re = Regex::new(r"(?i)^USB\\VID_(2341|2A03)&PID_0036(?:&MI_00)?\\[^\\]+$")
        .expect("static regex");
    let port_re = Regex::new(r"^COM[1-9][0-9]{0,3}$").expect("static regex");
    if !boot_re.is_match(&instance_id) || !port_re.is_match(&port) {
        return Err(bad());
    }
    let image = hex::decode(
        package
            .get("image")
            .and_then(Value::as_str)
            .ok_or_else(bad)?,
    )
    .map_err(|_| bad())?;
    if image.len() != BOOTLOADER_ADDRESS
        || image.iter().all(|b| *b == 0xff)
        || image.iter().all(|b| *b == 0)
    {
        return Err(bad());
    }
    let application = match package.get("application") {
        None | Some(Value::Null) => None,
        Some(value) => Some(Application::from_metadata(value).map_err(|_| bad())?),
    };
    let board_id = match package.get("board_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => {
            board_record(value).map_err(|_| bad())?;
            Some(value.clone())
        }
        Some(_) => return Err(bad()),
    };
    Ok(Backup {
        target: Bootloader {
            instance_id,
            port: Some(port),
        },
        image,
        application,
        board_id,
    })
}

fn bundled_profile() -> Config {
    let mut cfg = Config::from_defaults("");
    cfg.set("hid_vid", json!(format!("0x{:04X}", BUNDLED_USB.0)));
    cfg.set("hid_pid", json!(format!("0x{:04X}", BUNDLED_USB.1)));
    cfg.set("auth_key", json!(format!("0x{DEFAULT_AUTH_KEY:08X}")));
    cfg
}

#[cfg(windows)]
fn query_dos_device(port: &str) -> bool {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let wide: Vec<u16> = port.encode_utf16().chain(std::iter::once(0)).collect();
    let mut target = vec![0u16; 1024];
    unsafe { QueryDosDeviceW(wide.as_ptr(), target.as_mut_ptr(), target.len() as u32) != 0 }
}

#[cfg(not(windows))]
fn query_dos_device(_port: &str) -> bool {
    false
}

/// Enumerate present Leonardo-family bootloader instances from the Windows
/// device registry. Returns entries even before their COM port exists.
pub fn scan_bootloaders() -> Result<Vec<Bootloader>, FirmwareUpdateError> {
    let boot_re = Regex::new(r"(?i)^USB\\VID_(2341|2A03)&PID_0036(?:&MI_00)?\\[^\\]+$")
        .expect("static regex");
    let port_re = Regex::new(r"^COM[1-9][0-9]{0,3}$").expect("static regex");
    let mut found = Vec::new();
    let usb = match winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Enum\USB")
    {
        Ok(key) => key,
        Err(_) => {
            return Err(FirmwareUpdateError::new(
                "Windows could not enumerate the present USB devices.",
            ))
        }
    };
    for model in usb.enum_keys().flatten() {
        let Ok(model_key) = usb.open_subkey(&model) else {
            continue;
        };
        for instance in model_key.enum_keys().flatten() {
            let id = format!("USB\\{model}\\{instance}");
            if !boot_re.is_match(&id) {
                continue;
            }
            let mut port = None;
            if let Ok(params) = model_key.open_subkey(format!("{instance}\\Device Parameters")) {
                if let Ok(name) = params.get_value::<String, _>("PortName") {
                    let upper = name.to_uppercase();
                    if port_re.is_match(&upper) && query_dos_device(&upper) {
                        port = Some(upper);
                    }
                }
            }
            // Registry keeps historical Caterina instances after the board is
            // unplugged. Only entries with a live DOS device (COMx) are
            // present bootloaders; stale entries must not count as boards.
            if port.is_some() {
                found.push(Bootloader {
                    instance_id: id.to_uppercase(),
                    port,
                });
            }
        }
    }
    found.sort_by(|a, b| a.instance_id.cmp(&b.instance_id));
    Ok(found)
}

fn single_bootloader(
    found: Vec<Bootloader>,
    expected: Option<&Bootloader>,
) -> Result<Option<Bootloader>, FirmwareUpdateError> {
    if found.len() > 1 {
        return Err(FirmwareUpdateError::new(
            "Multiple Leonardo bootloaders appeared. Start with one board.",
        ));
    }
    let Some(candidate) = found.into_iter().next() else {
        return Ok(None);
    };
    if let Some(expected) = expected {
        if candidate.instance_id != expected.instance_id
            || (candidate.port.is_some() && candidate.port != expected.port)
        {
            return Err(FirmwareUpdateError::new(
                "A different bootloader or COM port appeared. Restart the wizard.",
            ));
        }
    }
    Ok(Some(candidate))
}

fn wait_for_bootloader(expected: Option<&Bootloader>) -> Result<Bootloader, FirmwareUpdateError> {
    wait_for_bootloader_observed(expected, None)
}
fn wait_for_bootloader_observed(
    expected: Option<&Bootloader>,
    progress: Option<&Progress>,
) -> Result<Bootloader, FirmwareUpdateError> {
    let deadline = Instant::now() + Duration::from_secs_f64(DISCOVERY_TIMEOUT_S);
    while Instant::now() < deadline {
        if let Some(ui) = progress {
            ui.check()?;
        }
        if let Some(candidate) = single_bootloader(scan_bootloaders()?, expected)? {
            if candidate.port.is_some() {
                return Ok(candidate);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(FirmwareUpdateError::new(
        "No fresh Leonardo bootloader port appeared before the timeout.",
    ))
}

fn programmer(stage: &Path, port: &str, options: &[String]) -> Result<i32, FirmwareUpdateError> {
    if !Regex::new(r"^COM[1-9][0-9]{0,3}$")
        .expect("static regex")
        .is_match(port)
    {
        return Err(FirmwareUpdateError::new(
            "The selected COM port is invalid.",
        ));
    }
    let mut command = Command::new(stage.join("avrdude.exe"));
    command
        .arg("-N")
        .arg("-C")
        .arg("avrdude.conf")
        .arg("-p")
        .arg("m32u4")
        .arg("-c")
        .arg("avr109")
        .arg("-P")
        .arg(port)
        .arg("-b")
        .arg("57600")
        .args(options)
        .current_dir(stage)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .spawn()
        .map_err(|e| FirmwareUpdateError::new(format!("AVRDUDE could not be started: {e}")))?;
    let deadline = Instant::now() + Duration::from_secs_f64(UPLOAD_TIMEOUT_S);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code().unwrap_or(-1)),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(FirmwareUpdateError::new("Programming did not finish in time. The board may have an incomplete sketch."));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(FirmwareUpdateError::new(format!("AVRDUDE failed: {error}"))),
        }
    }
}

fn run_avrdude(
    stage: &Path,
    port: &str,
    board_id: Option<&str>,
) -> Result<(), FirmwareUpdateError> {
    let image = fs::read(stage.join("leonardo.hex"))
        .map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
    decode_application_hex(&image)?;
    let mut options = vec!["-D".to_string(), "-A".to_string()];
    if let Some(board_id) = board_id {
        let record = hex_record(BOARD_ID_ADDRESS as u16, &board_record(board_id)?);
        fs::write(
            stage.join("board-id.hex"),
            format!("{record}\n:00000001FF\n"),
        )
        .map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
        options.extend(["-U".to_string(), "eeprom:v:board-id.hex:i".to_string()]);
    }
    options.extend(["-U".to_string(), "flash:w:leonardo.hex:i".to_string()]);
    let code = programmer(stage, port, &options)?;
    if code != 0 {
        return Err(FirmwareUpdateError::new(format!(
            "AVRDUDE ended with code {code}. The firmware write or verification may be incomplete."
        )));
    }
    Ok(())
}

fn read_previous(
    stage: &Path,
    port: &str,
) -> Result<(Vec<u8>, Option<String>), FirmwareUpdateError> {
    let path = stage.join("previous.bin");
    let tag_path = stage.join("previous-eeprom.bin");
    let options = vec![
        "-A".into(),
        "-U".into(),
        "flash:r:previous.bin:r".into(),
        "-U".into(),
        "eeprom:r:previous-eeprom.bin:r".into(),
    ];
    let code = programmer(stage, port, &options)?;
    let data = fs::read(&path).unwrap_or_default();
    let eeprom = fs::read(&tag_path).unwrap_or_default();
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&tag_path);
    if code != 0 {
        return Err(FirmwareUpdateError::new(format!(
            "AVRDUDE could not read the application and board identifier (code {code})."
        )));
    }
    if data.len() != FLASH_SIZE && data.len() != BOOTLOADER_ADDRESS {
        return Err(FirmwareUpdateError::new(
            "The previous application readback was incomplete.",
        ));
    }
    let image = data[..BOOTLOADER_ADDRESS].to_vec();
    if image.iter().all(|b| *b == 0) {
        return Err(FirmwareUpdateError::new(
            "The previous application readback contained no verifiable data.",
        ));
    }
    if eeprom.len() != EEPROM_SIZE {
        return Err(FirmwareUpdateError::new(
            "The EEPROM readback was incomplete. No PC-side write was started.",
        ));
    }
    Ok((image, read_board_id(&eeprom)))
}

fn probe_current(cfg: Option<&Config>) -> (Option<Application>, Option<String>) {
    let Some(cfg) = cfg else {
        return (None, None);
    };
    let bundled = bundled_profile();
    let profiles: Vec<&Config> = if (cfg.vid(), cfg.pid()) == BUNDLED_USB {
        vec![cfg]
    } else {
        vec![cfg, &bundled]
    };
    for profile in profiles {
        let link = RawHidLink::new(profile);
        if !link.connect() {
            continue;
        }
        let report = link.handshake();
        let product = link
            .identity()
            .product
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect::<String>();
        let app = Application {
            usb_vid: profile.vid(),
            usb_pid: profile.pid(),
            usb_product: if product.is_empty() {
                "Leonardo application".to_string()
            } else {
                product
            },
            protocol: if report.ok { report.proto } else { None },
            firmware: if report.ok { report.firmware } else { None },
        };
        let board_id = if report.ok {
            report.board_id.clone()
        } else {
            None
        };
        link.close();
        return (Some(app), board_id);
    }
    (None, None)
}

fn write_preflight(
    cfg: Option<&Config>,
    current: Option<&Application>,
    candidate: Option<&Application>,
    restoring: bool,
) {
    if !restoring && candidate.is_some_and(|c| (c.usb_vid, c.usb_pid) == BUNDLED_USB) {
        println!("Windows: one SteelSeries Rival 3 USB device with one HID mouse and the Silune control HID.");
        println!("During RESET the Caterina bootloader exposes a temporary COM port.");
    }
    for (label, application) in [
        ("Current application", current),
        ("Candidate application", candidate),
    ] {
        match application {
            None => println!("{label}: USB identity and versions unavailable."),
            Some(app) => println!(
                "{label}: {} ({:04X}:{:04X}), protocol {}, firmware {}.",
                app.usb_product,
                app.usb_vid,
                app.usb_pid,
                app.protocol
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "unknown".into()),
                app.firmware
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "unknown".into())
            ),
        }
    }
    if let Some(cfg) = cfg {
        println!(
            "Profile expects USB {:04X}:{:04X}, protocol {}, firmware {}.",
            cfg.vid(),
            cfg.pid(),
            crate::codec::PROTO_VERSION,
            crate::codec::FIRMWARE_VERSION
        );
    }
    match (candidate, cfg) {
        (None, _) | (_, None) => {
            println!("Candidate compatibility with the current profile could not be verified.")
        }
        (Some(candidate), Some(cfg)) => {
            if (cfg.vid(), cfg.pid()) != (candidate.usb_vid, candidate.usb_pid)
                || candidate.protocol != Some(crate::codec::PROTO_VERSION)
                || candidate.firmware != Some(crate::codec::FIRMWARE_VERSION)
                || (!restoring && cfg.auth_key() != DEFAULT_AUTH_KEY)
            {
                println!("The candidate may require different client profile settings.");
            } else if restoring {
                println!("The candidate USB identity and versions match the profile. The saved controller key was not checked.");
            } else {
                println!(
                    "The bundled USB identity, versions and controller key match the profile."
                );
            }
        }
    }
}

fn stage_bundle(stage: &Path) -> Result<Application, FirmwareUpdateError> {
    let (source, files, application) = bundle_manifest()?;
    for name in BUNDLED_ASSETS {
        let content = asset_bytes(&source, &files, name)?;
        if name == "leonardo.hex" {
            decode_application_hex(&content)?;
        }
        fs::write(stage.join(name), content)
            .map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
    }
    Ok(application)
}

fn read_prompt(prompt: &str) -> io::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn wait_for_restart(target: &Bootloader) -> Result<Bootloader, FirmwareUpdateError> {
    wait_for_restart_observed(target, None)
}
fn wait_for_restart_observed(
    target: &Bootloader,
    progress: Option<&Progress>,
) -> Result<Bootloader, FirmwareUpdateError> {
    let deadline = Instant::now() + Duration::from_secs_f64(DISCOVERY_TIMEOUT_S);
    // The registry scan only returns live COM ports. Require the Caterina
    // instance to disappear and come back: writing immediately after the
    // readback (before the user presses RESET) makes AVRDUDE fail with code 1.
    let mut offline = false;
    while Instant::now() < deadline {
        if let Some(ui) = progress {
            ui.check()?;
        }
        let present = single_bootloader(scan_bootloaders()?, Some(target))?;
        match present {
            None => offline = true,
            Some(candidate) if offline && candidate.port.is_some() => return Ok(candidate),
            Some(_) => {}
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(FirmwareUpdateError::new(
        "The confirmed bootloader did not reopen after reset. No PC-side write was started.",
    ))
}

fn verify_restart(
    profile: &Config,
    expected_id: Option<&str>,
    candidate: &Application,
) -> Result<Value, FirmwareUpdateError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let link = RawHidLink::new(profile);
        if link.connect() {
            let info = link.handshake();
            if info.ok {
                if expected_id.is_some_and(|id| info.board_id.as_deref() != Some(id)) {
                    link.close();
                    return Err(FirmwareUpdateError::new(
                        "A different board replied after programming.",
                    ));
                }
                if (info.firmware, info.proto) != (candidate.firmware, candidate.protocol) {
                    link.close();
                    return Err(FirmwareUpdateError::new(
                        "Unexpected running firmware after programming.",
                    ));
                }
                if let Some(test) = link.read_selftest(500) {
                    if test.rawhid
                        && test.usb_ready
                        && (Some(test.firmware), Some(test.proto))
                            == (candidate.firmware, candidate.protocol)
                    {
                        link.close();
                        return Ok(crate::hidlink::selftest_to_json(&test));
                    }
                }
            }
            link.close();
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(FirmwareUpdateError::new("Flash contents verified, but the running board could not be verified. Check the USB connection and Host Shield. No second write attempted."))
}

/// Update or restore a user-confirmed board after runtime has stopped.
pub fn run_wizard(cfg: Option<&Config>, rollback: Option<&Path>) -> i32 {
    let temp = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(error) => {
            println!("Firmware update failed: {error}");
            return EXIT_FAIL;
        }
    };
    let stage = temp.path();
    let result: Result<(String, String), FirmwareUpdateError> = (|| {
        let bundled = stage_bundle(stage)?;
        let backup = match rollback {
            Some(path) => Some(load_backup(path)?),
            None => None,
        };
        let (current, current_id) = probe_current(cfg);
        write_preflight(
            cfg,
            current.as_ref(),
            backup
                .as_ref()
                .and_then(|b| b.application.as_ref())
                .or(Some(&bundled)),
            backup.is_some(),
        );
        println!("The wizard saves the previous application before writing. Caterina and EEPROM stay on the board.");
        if let Some(id) = &current_id {
            println!("Current Silune board identifier: {id}");
        }
        if let Some(backup) = &backup {
            if let Some(id) = &backup.board_id {
                println!("Required Silune board identifier for this backup: {id}");
                if current_id.as_deref().is_some_and(|cur| cur != id) {
                    return Err(FirmwareUpdateError::new(
                        "The running board identifier does not match the saved backup.",
                    ));
                }
            } else {
                println!("This legacy backup uses Windows USB and COM identity. Keep the original board in the same USB port.");
            }
        } else if current_id.is_none() {
            println!("The running board identifier is unavailable. The wizard will check EEPROM when Caterina opens.");
        }
        let confirmation = if backup.is_some() {
            "RESTORE"
        } else {
            "LEONARDO"
        };
        let answer = read_prompt(&format!(
            "Type {confirmation} to continue, or press Enter to cancel: "
        ))
        .unwrap_or_default();
        if answer != confirmation {
            println!("Firmware update canceled.");
            return Ok((String::new(), String::new()));
        }
        if !scan_bootloaders()?.is_empty() {
            return Err(FirmwareUpdateError::new("A Leonardo bootloader is already present. Let it exit before starting the wizard again."));
        }
        println!(
            "Press RESET on the Leonardo now. Waiting up to {DISCOVERY_TIMEOUT_S:.0} seconds."
        );
        let target = wait_for_bootloader(backup.as_ref().map(|b| &b.target))?;
        let port = target.port.clone().unwrap_or_default();
        let answer = read_prompt(&format!(
            "Detected {port}. Type {port} to program this port: "
        ))
        .unwrap_or_default();
        if answer != port {
            println!("Firmware update canceled.");
            return Ok((String::new(), String::new()));
        }
        let (previous, observed_id) = read_previous(stage, &port)?;
        if [
            current_id.as_deref(),
            backup.as_ref().and_then(|b| b.board_id.as_deref()),
        ]
        .into_iter()
        .flatten()
        .any(|expected| Some(expected) != observed_id.as_deref())
        {
            return Err(FirmwareUpdateError::new(
                "The bootloader board identifier does not match. No PC-side write was started.",
            ));
        }
        if let Some(id) = &observed_id {
            println!("Silune board identifier verified through Caterina: {id}");
        }
        if previous.iter().all(|b| *b == 0xff) {
            println!("The application region is empty. There is no previous application to save.");
        } else {
            let original = Backup {
                target: target.clone(),
                image: previous,
                application: current.clone(),
                board_id: observed_id.clone(),
            };
            let saved = save_backup(&original)?;
            let verified = load_backup(&saved)?;
            if verified != original {
                return Err(FirmwareUpdateError::new(
                    "The saved backup could not be verified. No PC-side write was started.",
                ));
            }
            println!("Verified backup saved to {}", saved.display());
        }
        let image = backup
            .as_ref()
            .map(|b| b.image.clone())
            .unwrap_or(decode_application_hex(
                &fs::read(stage.join("leonardo.hex"))
                    .map_err(|e| FirmwareUpdateError::new(e.to_string()))?,
            )?);
        fs::write(stage.join("leonardo.hex"), encode_application_hex(&image))
            .map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
        println!("Press RESET on the same board to reopen {port} for writing.");
        wait_for_restart(&target)?;
        run_avrdude(stage, &port, observed_id.as_deref())?;
        let candidate = backup
            .as_ref()
            .and_then(|b| b.application.clone())
            .unwrap_or(bundled);
        let profile = if backup.is_some() {
            cfg
        } else {
            Some(&bundled_profile())
        };
        if let Some(profile) = profile {
            if (profile.vid(), profile.pid()) == (candidate.usb_vid, candidate.usb_pid)
                && (candidate.firmware, candidate.protocol)
                    == (
                        Some(crate::codec::FIRMWARE_VERSION),
                        Some(crate::codec::PROTO_VERSION),
                    )
            {
                let test = verify_restart(profile, observed_id.as_deref(), &candidate)?;
                println!("Running firmware and USB Host Shield verified.");
                println!(
                    "{}",
                    if observed_id.is_some() {
                        "Board identity verified."
                    } else {
                        "Board identity unavailable."
                    }
                );
                if test
                    .get("eeprom_ok")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    println!("EEPROM policy verified.");
                } else {
                    println!(
                        "EEPROM policy absent or invalid. A fresh board may have no saved policy."
                    );
                }
            } else {
                println!("Only flash contents could be verified for this rollback. Runtime check unavailable.");
            }
        }
        Ok((
            port,
            if backup.is_some() {
                "restore".into()
            } else {
                "update".into()
            },
        ))
    })();
    match result {
        Ok((port, kind)) if !port.is_empty() => {
            if kind == "restore" {
                println!("The saved application was restored and verified on {port}.");
            } else {
                println!("Firmware written and verified on {port}. Launch Silune normally on the next run.");
            }
            EXIT_OK
        }
        Ok(_) => EXIT_CANCELLED,
        Err(error) => {
            eprintln!("{error}");
            EXIT_FAIL
        }
    }
}

/// Tray-driven firmware update: no console prompts. Progress goes through
/// notification-area balloons; the user's only manual step is pressing RESET
/// on the board when asked. The caller must have stopped/closes the HID link
/// and the tray icon must still be alive.
pub fn run_wizard_tray(cfg: &Config) -> i32 {
    run_wizard_observed(cfg, None)
}

pub(crate) fn run_wizard_observed(cfg: &Config, progress: Option<&Progress>) -> i32 {
    let step = |stage: &'static str, text: &str| -> Result<(), FirmwareUpdateError> {
        if let Some(ui) = progress {
            ui.transition(stage, text)?;
        }
        Ok(())
    };
    let _ = ensure_embedded_bundle();
    let log_path = crate::paths::app_data_dir().join("flash.log");
    let flog = |message: &str| {
        crate::logger::append(&log_path, "INFO", message, false);
    };
    let notify = |title: &str, body: &str, level: &str| {
        flog(&format!("[notify] {title}: {body}"));
        if let Some(ui) = progress {
            if level == "ERROR" {
                ui.finish(false, body);
            }
        }
        let _ = crate::tray::notify_global(title, body, level);
    };
    flog("run_wizard_tray: start");
    let temp = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(error) => {
            notify("Silune — ошибка прошивки", &error.to_string(), "ERROR");
            if progress.is_none() {
                std::thread::sleep(Duration::from_secs(5));
            }
            return EXIT_FAIL;
        }
    };
    let stage = temp.path();
    let mut programming = false;
    let result: Result<String, FirmwareUpdateError> = (|| {
        step("prepare", "Проверяем комплект и совместимость платы…")?;
        let bundled = stage_bundle(stage)?;
        flog("bundle staged");
        let (_current, current_id) = probe_current(Some(cfg));
        flog(&format!("probe_current id={current_id:?}"));
        if (cfg.vid(), cfg.pid()) != (bundled.usb_vid, bundled.usb_pid)
            || cfg.auth_key() != DEFAULT_AUTH_KEY
        {
            notify(
                "Silune — внимание",
                "Профиль отличается от встроенной прошивки (USB identity или auth_key). После прошивки клиент может не подключиться — проверьте config.json.",
                "WARN",
            );
            std::thread::sleep(Duration::from_millis(1200));
        }
        // If an earlier attempt left the board in Caterina, use that bootloader
        // instead of forcing another RESET.
        let mut target = single_bootloader(scan_bootloaders()?, None)?;
        let has_ready_bootloader = target
            .as_ref()
            .is_some_and(|candidate| candidate.port.is_some());
        if has_ready_bootloader {
            notify(
                "Silune — прошивка Leonardo",
                "Bootloader уже открыт — продолжаю прошивку без RESET.",
                "INFO",
            );
        } else {
            notify(
                "Silune — прошивка Leonardo",
                &format!(
                    "Подготовка завершена. Нажмите физическую кнопку RESET на плате и держите USB подключённым. Жду до {DISCOVERY_TIMEOUT_S:.0} секунд…"
                ),
                "INFO",
            );
            flog("waiting for bootloader (RESET #1)");
            step(
                "reset",
                "Нажмите RESET на плате. Оставьте USB подключённым.",
            )?;
            target = Some(wait_for_bootloader_observed(None, progress)?);
        }
        let target = target.ok_or_else(|| {
            FirmwareUpdateError::new("The Leonardo bootloader did not expose a COM port.")
        })?;
        let port = target.port.clone().unwrap_or_default();
        flog(&format!("bootloader detected port={port}"));
        if port.is_empty() {
            return Err(FirmwareUpdateError::new(
                "The bootloader appeared without a COM port.",
            ));
        }
        step(
            "backup",
            "Читаем текущую прошивку и проверяем резервную копию…",
        )?;
        let (previous, observed_id) = read_previous(stage, &port)?;
        flog(&format!(
            "previous read len={} observed_id={observed_id:?}",
            previous.len()
        ));
        if current_id
            .as_deref()
            .is_some_and(|expected| Some(expected) != observed_id.as_deref())
        {
            return Err(FirmwareUpdateError::new(
                "The bootloader board identifier does not match. No PC-side write was started.",
            ));
        }
        let backup_status = if previous.iter().all(|b| *b == 0xff) {
            "плата пустая, резервная копия не создавалась"
        } else {
            let original = Backup {
                target: target.clone(),
                image: previous,
                application: _current.clone(),
                board_id: observed_id.clone(),
            };
            let saved = save_backup(&original)?;
            let verified = load_backup(&saved)?;
            if verified != original {
                return Err(FirmwareUpdateError::new(
                    "The saved backup could not be verified. No PC-side write was started.",
                ));
            }
            "резервная копия сохранена и проверена"
        };
        let image = decode_application_hex(
            &fs::read(stage.join("leonardo.hex"))
                .map_err(|e| FirmwareUpdateError::new(e.to_string()))?,
        )?;
        fs::write(stage.join("leonardo.hex"), encode_application_hex(&image))
            .map_err(|e| FirmwareUpdateError::new(e.to_string()))?;
        if let Some(ui) = progress {
            step("confirm", backup_status)?;
            let deadline = Instant::now() + Duration::from_secs(120);
            while !ui.confirmed() {
                ui.check()?;
                if Instant::now() >= deadline {
                    return Err(FirmwareUpdateError::new(
                        "Время подтверждения истекло. Запись не начата.",
                    ));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        step("second", "Нажмите RESET ещё раз на той же плате.")?;
        notify(
            "Silune — прошивка Leonardo",
            &format!(
                "Bootloader {port} подтверждён, {backup_status}. Нажмите RESET на той же плате ещё раз — жду до 90 секунд…"
            ),
            "INFO",
        );
        flog("waiting for restart (RESET #2)");
        wait_for_restart_observed(&target, progress)?;
        flog("bootloader reopened after RESET #2");
        step("writing", "Идёт запись. Не отключайте USB.")?;
        programming = true;
        flog("run_avrdude");
        run_avrdude(stage, &port, observed_id.as_deref())?;
        flog("run_avrdude returned ok");
        step("verify", "Проверяем запись и повторное подключение…")?;
        let profile = bundled_profile();
        if (profile.vid(), profile.pid()) == (bundled.usb_vid, bundled.usb_pid)
            && (bundled.firmware, bundled.protocol)
                == (
                    Some(crate::codec::FIRMWARE_VERSION),
                    Some(crate::codec::PROTO_VERSION),
                )
        {
            let _ = verify_restart(&profile, observed_id.as_deref(), &bundled)?;
            flog("verify_restart ok");
            if let Some(ui) = progress {
                ui.finish(
                    true,
                    &format!(
                        "Проверена прошивка v{}. Для запуска сеанса заново откройте приложение.",
                        crate::codec::FIRMWARE_VERSION
                    ),
                );
            }
        } else if let Some(ui) = progress {
            ui.finish(
                true,
                "Запись проверена. Версия работающей платы не подтверждена.",
            );
        }
        Ok(port)
    })();
    if let Some(ui) = progress {
        if ui.check().is_err() {
            ui.finish(
                false,
                "Отменено до начала записи. Запустите приложение заново.",
            );
            return EXIT_OK;
        }
    }
    match result {
        Ok(port) => {
            flog(&format!("result ok port={port}"));
            notify(
                "Silune — прошивка завершена",
                &format!(
                    "Прошивка записана и проверена на {port}. После закрытия значка в трее запустите Silune заново."
                ),
                "INFO",
            );
            crate::sounds::play(crate::sounds::Sound::Success);
            if progress.is_none() {
                std::thread::sleep(Duration::from_secs(5));
            }
            EXIT_OK
        }
        Err(error) => {
            flog(&format!("result error programming={programming}: {error}"));
            let raw = error.to_string();
            let human = if raw.contains("No fresh Leonardo bootloader port appeared") {
                format!(
                    "Плата не вошла в режим прошивки за {DISCOVERY_TIMEOUT_S:.0} с. Нажмите RESET на плате и повторите."
                )
            } else if raw.contains("did not reopen after reset") {
                "После второго RESET плата не появилась. Нажмите RESET ещё раз и повторите."
                    .to_string()
            } else if raw.contains("did not expose a COM port") {
                "Bootloader открыт, но COM-порт не найден. Переподключите USB и повторите."
                    .to_string()
            } else if raw.contains("board identifier does not match") {
                "ID платы не совпадает с текущим профилем. Прошивка не начата.".to_string()
            } else if raw.contains("AVRDUDE could not read") {
                "AVRDUDE не смог прочитать старую прошивку/ID платы. Проверьте кабель и повторите."
                    .to_string()
            } else {
                raw
            };
            let prefix = if programming {
                "Ошибка после начала записи. "
            } else {
                ""
            };
            notify(
                "Silune — ошибка прошивки",
                &format!("{prefix}{human}"),
                "ERROR",
            );
            if progress.is_none() {
                std::thread::sleep(Duration::from_secs(3));
            }
            EXIT_FAIL
        }
    }
}

/// Assign a stable, project-owned identifier to a supported Silune board.
pub fn register_board() -> i32 {
    let link = RawHidLink::new(&bundled_profile());
    let result: Result<i32, FirmwareUpdateError> = (|| {
        if !link.connect() {
            return Err(FirmwareUpdateError::new(
                "Connect exactly one board running the bundled Silune application.",
            ));
        }
        let report = link.handshake();
        if !report.ok || report.capabilities & crate::codec::CAP_BOARD_ID == 0 {
            return Err(FirmwareUpdateError::new(
                "This application does not support Silune board identification.",
            ));
        }
        if let Some(existing) = &report.board_id {
            println!("Silune board identifier: {existing}");
            return Ok(EXIT_OK);
        }
        let stats = link.read_stats(400);
        if stats
            .as_ref()
            .map(|s| s.trigger_on || s.state != 0)
            .unwrap_or(true)
        {
            return Err(FirmwareUpdateError::new(
                "The board must report that it is disarmed and idle before registration.",
            ));
        }
        println!("Registration writes an installation identifier to EEPROM. It leaves the USB identity and settings intact.");
        let answer =
            read_prompt("Type REGISTER to finish, or press Enter to cancel: ").unwrap_or_default();
        if answer != "REGISTER" {
            println!("Board registration canceled.");
            return Ok(EXIT_CANCELLED);
        }
        let mut value = [0u8; 16];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut value);
        if !link.register_board(&value)
            || link.handshake().board_id.as_deref() != Some(hex::encode(value).as_str())
        {
            return Err(FirmwareUpdateError::new("Registration could not be verified. Reopen this command to check the stored identifier."));
        }
        println!(
            "Silune board identifier saved and verified: {}",
            hex::encode(value)
        );
        Ok(EXIT_OK)
    })();
    link.close();
    match result {
        Ok(code) => code,
        Err(error) => {
            println!("{error}");
            EXIT_FAIL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_record_for_test(address: u16, block: &[u8]) -> String {
        let mut record = vec![block.len() as u8, (address >> 8) as u8, address as u8, 0];
        record.extend_from_slice(block);
        let sum: u32 = record.iter().map(|b| *b as u32).sum();
        record.push((-(sum as i32) & 0xff) as u8);
        format!(":{}", hex::encode_upper(record))
    }

    #[test]
    fn application_hex_round_trip() {
        let mut image = vec![0xFFu8; BOOTLOADER_ADDRESS];
        image[..3].copy_from_slice(&[1, 2, 3]);
        let encoded = encode_application_hex(&image);
        let decoded = decode_application_hex(&encoded).unwrap();
        assert_eq!(decoded, image);
        assert_eq!(sha256_hex(&decoded), sha256_hex(&image));
        assert!(decode_application_hex(b":00000001FF\n").is_err());
        assert!(decode_application_hex(b"not hex").is_err());
        assert!(decode_application_hex(hex_record_for_test(0, &[1, 2, 3]).as_bytes()).is_err());
    }

    #[test]
    fn board_record_and_crc() {
        let id = "0102030405060708090a0b0c0d0e0f10";
        let record = board_record(id).unwrap();
        assert_eq!(record.len(), 22);
        assert!(record.starts_with(BOARD_ID_HEADER));
        assert_eq!(record[21], BOARD_ID_COMMIT);
        let mut eeprom = vec![0u8; EEPROM_SIZE];
        eeprom[BOARD_ID_ADDRESS..BOARD_ID_ADDRESS + 22].copy_from_slice(&record);
        assert_eq!(read_board_id(&eeprom).as_deref(), Some(id));
        eeprom[BOARD_ID_ADDRESS + 5] ^= 1;
        assert_eq!(read_board_id(&eeprom), None);
    }

    #[test]
    fn manifest_and_assets_validate() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path();
        let app = Application {
            usb_vid: BUNDLED_USB.0,
            usb_pid: BUNDLED_USB.1,
            usb_product: "Rival 3".into(),
            protocol: Some(5),
            firmware: Some(7),
        };
        let mut image = vec![0xFFu8; BOOTLOADER_ADDRESS];
        image[..3].copy_from_slice(&[1, 2, 3]);
        let hex_text = encode_application_hex(&image);
        fs::write(source.join("leonardo.hex"), &hex_text).unwrap();
        let mut files = Map::new();
        files.insert("leonardo.hex".into(), json!(sha256_hex(&hex_text)));
        let manifest = json!({"schema_version": 2, "board": "arduino-leonardo", "application": app.metadata(), "files": files});
        let bytes = serde_json::to_vec(&manifest).unwrap();
        fs::write(source.join("manifest.json"), &bytes).unwrap();
        let digest = sha256_hex(&bytes);
        let (path, files, parsed) = bundle_manifest_from(source, &digest).unwrap();
        assert_eq!(path, source);
        assert_eq!(parsed, app);
        assert_eq!(
            asset_bytes(&path, &files, "leonardo.hex").unwrap(),
            hex_text
        );
        assert!(asset_bytes(&path, &files, "missing").is_err());
    }

    #[test]
    fn backup_package_round_trip_checks_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let old_data = std::env::var_os("PUPUE_DATA_DIR");
        std::env::set_var("PUPUE_DATA_DIR", dir.path());
        let target = Bootloader {
            instance_id: "USB\\VID_2341&PID_0036\\1234".into(),
            port: Some("COM5".into()),
        };
        let backup = Backup {
            target,
            image: vec![1u8; BOOTLOADER_ADDRESS],
            application: None,
            board_id: None,
        };
        let path = save_backup(&backup).unwrap();
        let loaded = load_backup(&path).unwrap();
        assert_eq!(loaded, backup);
        let mut text = fs::read_to_string(&path).unwrap();
        text = text.replace("COM5", "COM6");
        fs::write(&path, text).unwrap();
        assert!(load_backup(&path).is_err());
        match old_data {
            Some(v) => std::env::set_var("PUPUE_DATA_DIR", v),
            None => std::env::remove_var("PUPUE_DATA_DIR"),
        }
    }
}
