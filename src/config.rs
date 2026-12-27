//! Config: load / save / validate / hot-reload of config.json.
//!
//! The Rust port keeps the data as a serde_json::Map (with preserve_order)
//! instead of a strict struct: old profiles contain unknown and retired keys,
//! and the Python implementation deliberately preserves them. validate() is
//! the single decision point for legal values and never panics on fuzzed input.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::codec::{self, GateKind};
use crate::integrity;
use crate::profile_secrets;

pub const CONFIG_SCHEMA_VERSION: i64 = 1;
pub const CAPTURE_RATES: [i64; 7] = [30, 60, 75, 90, 120, 144, 240];
pub const DEFAULT_CAPTURE_FPS: i64 = 60;
pub const SIMPLE_CAPTURE_SIZE: (u32, u32) = (5, 10);
pub const DEFAULT_VID: u16 = 0x1038;
pub const DEFAULT_PID: u16 = 0x1820;
pub const DEFAULT_AUTH_KEY: u32 = 0xE21D_217E;
pub const STOCK_AUTH_KEY: u32 = 0x5EED_1234;
pub const LOG_LEVELS: [&str; 5] = ["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"];

pub const RETIRED_KEYS: [&str; 33] = [
    "target_process",
    "show_zone_marker",
    "overlay_enabled",
    "overlay_opacity",
    "tray_enabled",
    "ai_enabled",
    "ai_key",
    "ai_model",
    "ai_model_sha256",
    "ai_input_size",
    "ai_region",
    "ai_confidence",
    "ai_iou",
    "ai_max_detections",
    "ai_classes",
    "ai_yolo",
    "ai_fov",
    "ai_head_priority",
    "ai_aim_point",
    "ai_sensitivity",
    "ai_speed",
    "ai_smoothing",
    "ai_max_step_px",
    "ai_deadzone_px",
    "ai_prediction_ms",
    "ai_max_fps",
    "ai_max_frame_age_ms",
    "ai_cpu_affinity",
    "ai_show_preview",
    "ai_gpu",
    "ai_backend",
    "ai_fp16",
    "ai_benchmark_cache",
];

pub const INTERNAL_KEYS: [&str; 2] = ["config_seal", "schema_version"];

pub const BOOL_KEYS: [&str; 18] = [
    "always_enabled",
    "sound_enabled",
    "aim_enabled",
    "aim_recoil_enabled",
    "noise_enabled",
    "dry_run",
    "board_trigger",
    "log_to_file",
    "log_json",
    "ui_shimmer",
    "watchdog_enabled",
    "ui_compact",
    "ui_mini",
    "ui_eco",
    "ui_resources",
    "ui_intro",
    "disarm_on_focus_loss",
    "disarm_on_resolution_change",
];

pub const STR_KEYS: [&str; 3] = ["log_file", "gate_button", "app_name"];
pub const OPTIONAL_STR_KEYS: [&str; 6] = [
    "toggle_key",
    "expected_build",
    "profile_name",
    "hid_serial",
    "aim_hold_keys",
    "aim_toggle_key",
];
pub const TIMING_PAIRS: [(&str, &str); 2] = [
    ("delay_min_ms", "delay_max_ms"),
    ("hold_min_ms", "hold_max_ms"),
];

pub(crate) const TRIGGER_MODES: &[&str] = &["edge", "hold"];
pub(crate) const RECOIL_MODES: &[&str] = &["move", "offset"];
const ENUMS: [(&str, &[&str]); 9] = [
    (
        "ui_theme",
        &["aqua", "ice", "mint", "violet", "mono", "silver"],
    ),
    ("ui_speed", &["slow", "normal", "fast"]),
    ("ui_order", &["status", "capture", "controller"]),
    ("ui_density", &["normal", "air", "tight"]),
    ("ui_glow", &["off", "soft", "bright"]),
    ("ui_stripe_width", &["narrow", "normal", "wide"]),
    ("ui_motion", &["off", "soft", "strong"]),
    ("trigger_mode", TRIGGER_MODES),
    ("aim_recoil_mode", RECOIL_MODES),
];

// (key, low, high)
const RANGES: [(&str, i64, i64); 30] = [
    ("color_tolerance", 0, 255),
    ("zone", 1, 4096),
    ("zone_width", 0, 4096),
    ("zone_height", 0, 4096),
    ("monitor", 1, 16),
    ("zone_offset_x", -10000, 10000),
    ("zone_offset_y", -10000, 10000),
    ("hold_click_interval_ms", 0, 60000),
    ("interval_jitter_ms", 0, 60000),
    ("click_pause_extra_ms", 0, 60000),
    ("mouse_report_len", 0, 15),
    ("trigger_ttl_ms", 50, 5000),
    ("max_clicks_per_sec", 0, 40),
    ("noise_min_gap_ms", 1, 600000),
    ("noise_max_gap_ms", 1, 600000),
    ("delay_min_ms", 1, 254),
    ("delay_max_ms", 1, 254),
    ("hold_min_ms", 1, 254),
    ("hold_max_ms", 1, 254),
    ("max_frame_age_ms", 0, 1000),
    ("poll_ms", 1, 1000),
    ("aim_capture_fov_x", 32, 1024),
    ("aim_capture_fov_y", 32, 1024),
    ("aim_fov_x", 0, 2048),
    ("aim_fov_y", 0, 2048),
    ("aim_max_fps", 1, 240),
    ("aim_screen_center_offset", -10000, 10000),
    ("aim_group_x", 1, 15),
    ("aim_group_y", 1, 15),
    ("aim_recoil_max_offset", 0, 500),
];
const WATCHDOG_RANGE: (&str, i64, i64) = ("watchdog_timeout_ms", 500, 60000);
const FLOAT_RANGE: (&str, f64, f64) = ("click_pause_chance", 0.0, 1.0);
const AIM_FLOAT_RANGES: [(&str, f64, f64); 7] = [
    ("aim_speed", 0.05, 10.0),
    ("aim_smoothing_factor", 0.0, 1.0),
    ("aim_height", 0.0, 1.0),
    ("aim_y_speed_multiplier", 0.05, 10.0),
    ("aim_recoil_x", -5000.0, 5000.0),
    ("aim_recoil_y", -5000.0, 5000.0),
    ("aim_recoil_recover", 0.0, 5000.0),
];

/// Numeric bounds shared by validation and the settings editors.
pub(crate) fn setting_range(key: &str) -> Option<(Value, Value)> {
    RANGES
        .iter()
        .chain([&WATCHDOG_RANGE])
        .find(|(name, _, _)| *name == key)
        .map(|&(_, lo, hi)| (json!(lo), json!(hi)))
        .or_else(|| {
            AIM_FLOAT_RANGES
                .iter()
                .chain([&FLOAT_RANGE])
                .find(|(name, _, _)| *name == key)
                .map(|&(_, lo, hi)| (json!(lo), json!(hi)))
        })
}

pub static DEFAULTS: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    let value = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "ui_compact": false,
        "ui_mini": false,
        "ui_eco": false,
        "ui_resources": false,
        "ui_theme": "silver",
        "ui_speed": "normal",
        "ui_order": "status",
        "ui_intro": true,
        "ui_color": "",
        "ui_density": "normal",
        "ui_glow": "soft",
        "ui_stripe_width": "normal",
        "ui_motion": "soft",
        "capture_fps": DEFAULT_CAPTURE_FPS,
        "aim_enabled": false,
        "aim_hold_keys": "rmb",
        "aim_toggle_key": "f2",
        "aim_speed": 1.0,
        "aim_smoothing_factor": 0.0,
        "aim_y_speed_multiplier": 1.0,
        "aim_height": 0.5,
        "aim_capture_fov_x": 256,
        "aim_capture_fov_y": 256,
        "aim_fov_x": 256,
        "aim_fov_y": 256,
        "aim_max_fps": 60,
        "aim_screen_center_offset": 0,
        "aim_group_x": 3,
        "aim_group_y": 3,
        "aim_lower_color": [58, 210, 80],
        "aim_upper_color": [63, 255, 255],
        "aim_recoil_enabled": false,
        "aim_recoil_mode": "move",
        "aim_recoil_x": 0.0,
        "aim_recoil_y": 0.0,
        "aim_recoil_max_offset": 100,
        "aim_recoil_recover": 0.0,
        "profile_name": "",
        "watchdog_enabled": true,
        "sound_enabled": true,
        "watchdog_timeout_ms": 5000,
        "log_json": false,
        "ui_shimmer": true,
        "color": [250, 100, 250],
        "color_tolerance": 60,
        "zone": 5,
        "zone_width": 0,
        "zone_height": 0,
        "monitor": 1,
        "zone_offset_x": 0,
        "zone_offset_y": 0,
        "trigger_mode": "edge",
        "hold_click_interval_ms": 150,
        "always_enabled": false,
        "toggle_key": "",
        "max_clicks_per_sec": 12,
        "interval_jitter_ms": 20,
        "click_pause_chance": 0.06,
        "click_pause_extra_ms": 90,
        "mouse_report_len": 0,
        "board_trigger": false,
        "gate_button": "xbutton2",
        "trigger_ttl_ms": 400,
        "log_to_file": false,
        "disarm_on_focus_loss": false,
        "disarm_on_resolution_change": true,
        "app_name": "Pupue",
        "expected_build": "",
        "noise_enabled": true,
        "noise_min_gap_ms": 120,
        "noise_max_gap_ms": 600,
        "hid_vid": "0x1038",
        "hid_pid": "0x1820",
        "hid_serial": "",
        "auth_key": "0xE21D217E",
        "delay_min_ms": 1,
        "delay_max_ms": 3,
        "hold_min_ms": 16,
        "hold_max_ms": 25,
        "capture_backend": "mss",
        "poll_ms": 2,
        "max_frame_age_ms": 0,
        "dry_run": false,
        "log_file": "pupue.log",
        "log_level": "INFO"
    });
    match value {
        Value::Object(map) => map,
        _ => unreachable!("DEFAULTS is an object"),
    }
});

/// A fresh, deep copy of the defaults map in the original key order.
pub fn defaults() -> Map<String, Value> {
    DEFAULTS.clone()
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Permission(String),
    #[error("{0}")]
    Lock(String),
    #[error("{0}")]
    Secret(#[from] profile_secrets::SecretError),
}

#[derive(Debug, Clone)]
pub struct Config {
    pub path: PathBuf,
    pub data: Map<String, Value>,
    pub source_ok: bool,
    pub profile_restricted: bool,
    /// Preserve DPAPI protection across saves, even if the primary file was
    /// corrupt at load time (fix for the Python F-01 fallback downgrade).
    pub protected: bool,
    /// True when the profile is unsealed or its seal matched the loaded data.
    /// An invalid seal sets this to false so save() refuses to silently
    /// re-seal tampered settings; only an explicit --seal-config may repair it.
    pub seal_ok: bool,
    /// Distinguish an unsaved profile from one deleted while the editor was open.
    persisted: bool,
    /// Fingerprint of the bytes actually observed, even for an invalid primary.
    observed: Option<[u8; 32]>,
}

/// Unsealed profiles are allowed, and a seal counts as valid only when it
/// verifies against the data it was loaded with.
fn seal_status(data: &Map<String, Value>) -> bool {
    !data.contains_key(integrity::SEAL_FIELD) || integrity::check(data).0
}

impl Config {
    pub fn new(path: impl Into<PathBuf>, data: Map<String, Value>) -> Self {
        let seal_ok = seal_status(&data);
        Self {
            path: path.into(),
            data,
            source_ok: true,
            profile_restricted: false,
            protected: false,
            seal_ok,
            persisted: false,
            observed: None,
        }
    }

    pub fn from_defaults(path: impl Into<PathBuf>) -> Self {
        Self::new(path, defaults())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.data.get(key).and_then(Value::as_str)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.data.get(key).and_then(Value::as_bool)
    }

    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.data.get(key).and_then(Value::as_i64)
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.data.get(key).and_then(Value::as_f64)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.data.insert(key.to_string(), value);
    }

    pub fn vid(&self) -> u16 {
        hexint(self.data.get("hid_vid"), DEFAULT_VID as i64).clamp(0, 0xFFFF) as u16
    }

    pub fn pid(&self) -> u16 {
        hexint(self.data.get("hid_pid"), DEFAULT_PID as i64).clamp(0, 0xFFFF) as u16
    }

    pub fn auth_key(&self) -> u32 {
        let v = hexint(self.data.get("auth_key"), DEFAULT_AUTH_KEY as i64);
        if (0..=u32::MAX as i64).contains(&v) {
            v as u32
        } else {
            DEFAULT_AUTH_KEY
        }
    }

    pub fn auth_key_is_default(&self) -> bool {
        self.auth_key() == DEFAULT_AUTH_KEY
    }

    pub fn max_clicks_per_sec(&self) -> i64 {
        as_i64_py(self.data.get("max_clicks_per_sec")).unwrap_or(12)
    }

    pub fn zone(&self) -> i64 {
        as_i64_py(self.data.get("zone")).unwrap_or(5).max(1)
    }

    /// (width, height) of the scan box in pixels.
    pub fn zone_px(&self, simple: bool) -> (u32, u32) {
        let w = as_i64_py(self.data.get("zone_width"))
            .unwrap_or(0)
            .clamp(0, 4096);
        let h = as_i64_py(self.data.get("zone_height"))
            .unwrap_or(0)
            .clamp(0, 4096);
        if simple {
            (
                if w > 0 {
                    w as u32
                } else {
                    SIMPLE_CAPTURE_SIZE.0
                },
                if h > 0 {
                    h as u32
                } else {
                    SIMPLE_CAPTURE_SIZE.1
                },
            )
        } else {
            let side = 2 * self.zone();
            (
                w.max(if w > 0 { w } else { side }).clamp(1, 4096) as u32,
                h.max(if h > 0 { h } else { side }).clamp(1, 4096) as u32,
            )
        }
    }

    pub fn monitor(&self) -> u32 {
        as_i64_py(self.data.get("monitor")).unwrap_or(1).max(1) as u32
    }

    pub fn zone_offset(&self) -> (i32, i32) {
        (
            as_i64_py(self.data.get("zone_offset_x"))
                .unwrap_or(0)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            as_i64_py(self.data.get("zone_offset_y"))
                .unwrap_or(0)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        )
    }

    pub fn interval_s(&self) -> f64 {
        as_i64_py(self.data.get("hold_click_interval_ms"))
            .unwrap_or(150)
            .max(0) as f64
            / 1000.0
    }

    /// Human-like interval: base + gauss(0, jitter), optionally a pause.
    pub fn natural_interval_s(&self) -> f64 {
        use rand::Rng;
        let base = as_f64_py(self.data.get("hold_click_interval_ms")).unwrap_or(150.0);
        let jitter = as_f64_py(self.data.get("interval_jitter_ms"))
            .unwrap_or(0.0)
            .max(0.0);
        let mut rng = rand::thread_rng();
        let mut val = base + gaussian(&mut rng, jitter);
        let chance = as_f64_py(self.data.get("click_pause_chance"))
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        if chance > 0.0 && rng.gen::<f64>() < chance {
            val += as_f64_py(self.data.get("click_pause_extra_ms"))
                .unwrap_or(0.0)
                .max(0.0);
        }
        (val.max(0.0)) / 1000.0
    }

    pub fn mouse_report_len(&self) -> u8 {
        let value = as_i64_py(self.data.get("mouse_report_len")).unwrap_or(0);
        if (3..=15).contains(&value) {
            value as u8
        } else {
            0
        }
    }

    /// Button or key that gates the trigger, in canonical form.
    pub fn gate_button(&self) -> String {
        let raw = self.data.get("gate_button");
        let name = match raw {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_lowercase(),
            Some(Value::String(_)) | Some(Value::Null) | None => "xbutton2".to_string(),
            Some(other) => py_str_value(other).trim().to_lowercase(),
        };
        let name = if name.is_empty() {
            "xbutton2".to_string()
        } else {
            name
        };
        match codec::gate_kind(&name, GateKind::Mouse(4)) {
            GateKind::Key(key) => key.to_string(),
            GateKind::None => "none".to_string(),
            GateKind::Mouse(bit) => {
                if is_gate_alias(&name) {
                    name
                } else if name.chars().all(|c| c.is_ascii_digit()) || name.starts_with("0x") {
                    gate_vk(bit).unwrap_or("xbutton2").to_string()
                } else {
                    "xbutton2".to_string()
                }
            }
        }
    }

    pub fn trigger_ttl_ms(&self) -> i64 {
        as_i64_py(self.data.get("trigger_ttl_ms"))
            .unwrap_or(400)
            .clamp(50, 5000)
    }

    pub fn app_name(&self) -> String {
        // Preserve the sealed profile on disk, including the historical default name.
        let name = py_scalar_str(self.data.get("app_name")).unwrap_or_default();
        let trimmed = name.trim();
        let cut: String = trimmed.chars().take(40).collect();
        if cut.is_empty() || cut.eq_ignore_ascii_case("Pupue") {
            "Silune".to_string()
        } else {
            cut
        }
    }

    pub fn expected_build(&self) -> u16 {
        (hexint(self.data.get("expected_build"), 0) & 0xFFFF) as u16
    }

    pub fn noise_gap_s(&self) -> f64 {
        use rand::Rng;
        let mut lo = as_i64_py(self.data.get("noise_min_gap_ms")).unwrap_or(120);
        let mut hi = as_i64_py(self.data.get("noise_max_gap_ms")).unwrap_or(600);
        if hi < lo {
            std::mem::swap(&mut lo, &mut hi);
        }
        if hi == lo {
            return lo as f64 / 1000.0;
        }
        rand::thread_rng().gen_range(lo..=hi) as f64 / 1000.0
    }

    pub fn timing(&self) -> (i64, i64, i64, i64) {
        (
            as_i64_py(self.data.get("delay_min_ms")).unwrap_or(1),
            as_i64_py(self.data.get("delay_max_ms")).unwrap_or(3),
            as_i64_py(self.data.get("hold_min_ms")).unwrap_or(16),
            as_i64_py(self.data.get("hold_max_ms")).unwrap_or(25),
        )
    }

    pub fn normalize(&mut self) -> Vec<String> {
        validate(&mut self.data)
    }

    pub fn backup_path(&self) -> PathBuf {
        with_suffix(&self.path, ".bak")
    }

    /// Save while preserving the integrity seal and DPAPI protection.
    pub fn save(&mut self) -> Result<Option<PathBuf>, ConfigError> {
        self.save_checked(false)
    }

    /// The only path permitted to repair a readable, invalid seal. Recheck
    /// ownership of the exact source revision while holding the writer lock.
    pub fn reseal(&mut self) -> Result<Option<PathBuf>, ConfigError> {
        if !self.source_ok || !self.persisted {
            return Err(ConfigError::Invalid(
                "Review the current profile before sealing.".into(),
            ));
        }
        self.save_checked(true)
    }

    fn save_checked(&mut self, reseal: bool) -> Result<Option<PathBuf>, ConfigError> {
        let lock = ProfileLock::acquire(&self.path)?;
        let current = read_existing(&self.path)?;
        let digest = current
            .as_ref()
            .map(|raw| <[u8; 32]>::from(Sha256::digest(raw)));
        if self.persisted && self.observed != digest {
            return Err(ConfigError::Invalid(
                "Profile changed on disk. Reload before saving.".into(),
            ));
        }
        let previous = match current {
            Some(bytes) if decode_config(&bytes, false).is_err() => {
                if is_protected(&bytes) {
                    return Err(ConfigError::Invalid(
                        "Cannot open the protected profile.".into(),
                    ));
                }
                crate::recovery::archive_damaged(&self.path, &bytes)?;
                None
            }
            Some(bytes) if crate::profile_history::validated(&bytes).is_err() => {
                if !reseal {
                    return Err(ConfigError::Invalid(
                        "Invalid profile on disk. Review before --seal-config.".into(),
                    ));
                }
                crate::recovery::archive_damaged(&self.path, &bytes)?;
                None
            }
            previous => previous,
        };
        if reseal {
            self.data = integrity::seal(&self.data);
            self.seal_ok = true;
        }
        self.save_locked(&lock, previous.as_deref())
    }

    fn save_locked(
        &mut self,
        _lock: &ProfileLock,
        previous: Option<&[u8]>,
    ) -> Result<Option<PathBuf>, ConfigError> {
        if self.data.contains_key(integrity::SEAL_FIELD) && !self.seal_ok {
            return Err(ConfigError::Invalid(
                "the profile seal is invalid; refusing to overwrite it. Review the profile and run '--seal-config' to re-seal it explicitly".into(),
            ));
        }
        self.data
            .insert("schema_version".to_string(), json!(CONFIG_SCHEMA_VERSION));
        for key in RETIRED_KEYS {
            self.data.remove(key);
        }
        if self.data.contains_key(integrity::SEAL_FIELD) {
            self.data = integrity::seal(&self.data);
        }
        let protected = self.protected || previous.is_some_and(is_protected);
        let content = encode_config(&self.data, protected)?;
        write_profile(&self.path, &content, previous)?;
        self.protected = protected;
        self.seal_ok = true;
        self.persisted = true;
        self.observed = Some(Sha256::digest(&content).into());
        Ok(previous.map(|_| self.backup_path()))
    }
}

fn gaussian<R: rand::Rng + ?Sized>(rng: &mut R, sigma: f64) -> f64 {
    if sigma <= 0.0 {
        return 0.0;
    }
    // Box-Muller; random.gauss uses the polar method, the distribution matches.
    let u1: f64 = rng.gen_range(f64::MIN_POSITIVE..1.0);
    let u2: f64 = rng.gen::<f64>();
    sigma * (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

fn is_gate_alias(name: &str) -> bool {
    matches!(
        name,
        "left"
            | "lmb"
            | "0x01"
            | "right"
            | "rmb"
            | "0x02"
            | "middle"
            | "mmb"
            | "wheel"
            | "0x04"
            | "xbutton1"
            | "m4"
            | "back"
            | "0x05"
            | "xbutton2"
            | "m5"
            | "forward"
            | "0x06"
    )
}

fn gate_vk(bit: u8) -> Option<&'static str> {
    match bit {
        0 => Some("0x01"),
        1 => Some("0x02"),
        2 => Some("0x04"),
        3 => Some("0x05"),
        4 => Some("0x06"),
        _ => None,
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn py_scalar_str(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(if *b { "True".into() } else { "False".into() }),
        Some(Value::Null) | None => None,
        Some(other) => Some(other.to_string()),
    }
}

/// str(value) for enum checks and warning text.
fn py_str_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn as_i64_py(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                Some(u.min(i64::MAX as u64) as i64)
            } else {
                n.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.trunc() as i64)
            }
        }
        Value::Bool(b) => Some(i64::from(*b)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn as_f64_py(value: Option<&Value>) -> Option<f64> {
    let v = value?;
    let parsed = match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }?;
    if parsed.is_finite() {
        Some(parsed)
    } else {
        None
    }
}

fn as_bool_py(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()).map(|f| f != 0.0),
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "1" | "true" | "yes" | "on" | "y" => Some(true),
            "0" | "false" | "no" | "off" | "n" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn numeric_string(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i.to_string())
            } else if let Some(u) = n.as_u64() {
                Some(u.to_string())
            } else {
                let f = n.as_f64()?;
                if !f.is_finite() {
                    return None;
                }
                if f.fract() == 0.0 {
                    Some(format!("{f:.0}"))
                } else {
                    Some(f.to_string())
                }
            }
        }
        _ => None,
    }
}

/// Accept 0x1038, "0x1038", 4152, "4152"; anything else -> default.
fn hexint(value: Option<&Value>, default: i64) -> i64 {
    let parsed: Option<i128> = match value {
        Some(Value::String(s)) => {
            let t = s.trim().to_lowercase();
            if let Some(hex) = t.strip_prefix("0x") {
                i128::from_str_radix(hex, 16).ok()
            } else {
                t.parse::<i128>().ok()
            }
        }
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Some(i as i128)
            } else if let Some(u) = n.as_u64() {
                Some(u as i128)
            } else {
                n.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.trunc() as i128)
            }
        }
        Some(Value::Bool(b)) => Some(i128::from(*b)),
        _ => None,
    };
    match parsed {
        Some(v) if v < i64::MIN as i128 => i64::MIN,
        Some(v) if v > i64::MAX as i128 => i64::MAX,
        Some(v) => v as i64,
        None => default,
    }
}

fn parse_component(value: &Value) -> Option<i64> {
    let f = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        _ => return None,
    };
    if f.is_finite() {
        Some(f.trunc() as i64)
    } else {
        None
    }
}

/// [r,g,b] | "r,g,b" | "#rrggbb" -> [r,g,b] ints 0..255.
pub fn parse_color(value: Option<&Value>, default: [i64; 3]) -> [i64; 3] {
    let mut parsed: Option<[i64; 3]> = None;
    match value {
        Some(Value::Array(items)) if items.len() >= 3 => {
            if let (Some(r), Some(g), Some(b)) = (
                parse_component(&items[0]),
                parse_component(&items[1]),
                parse_component(&items[2]),
            ) {
                parsed = Some([r, g, b]);
            }
        }
        Some(Value::String(s)) => {
            let text = s.trim();
            if let Some(hex) = text.strip_prefix('#') {
                if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return default;
                }
                let expanded = if hex.len() == 3 {
                    Some(hex.chars().flat_map(|c| [c, c]).collect::<String>())
                } else if hex.len() == 6 {
                    Some(hex.to_string())
                } else {
                    None
                };
                if let Some(hex) = expanded {
                    if let Ok(r) = u8::from_str_radix(&hex[0..2], 16) {
                        if let Ok(g) = u8::from_str_radix(&hex[2..4], 16) {
                            if let Ok(b) = u8::from_str_radix(&hex[4..6], 16) {
                                parsed = Some([r as i64, g as i64, b as i64]);
                            }
                        }
                    }
                }
            } else if text.contains(',') {
                let parts: Vec<&str> = text.split(',').take(3).collect();
                if parts.len() == 3 {
                    let nums: Option<Vec<i64>> = parts
                        .iter()
                        .map(|p| {
                            p.trim()
                                .parse::<f64>()
                                .ok()
                                .filter(|f| f.is_finite())
                                .map(|f| f.trunc() as i64)
                        })
                        .collect();
                    if let Some(nums) = nums {
                        parsed = Some([nums[0], nums[1], nums[2]]);
                    }
                }
            }
        }
        _ => {}
    }
    match parsed {
        Some([r, g, b]) => [r.clamp(0, 255), g.clamp(0, 255), b.clamp(0, 255)],
        None => default,
    }
}

fn default_str(key: &str) -> String {
    DEFAULTS
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn default_bool(key: &str) -> bool {
    DEFAULTS.get(key).and_then(Value::as_bool).unwrap_or(false)
}

const AIM_HSV_DEFAULTS: [(&str, [i64; 3]); 2] = [
    ("aim_lower_color", [58, 210, 80]),
    ("aim_upper_color", [63, 255, 255]),
];

fn parse_aim_hsv(value: &Value) -> Option<[i64; 3]> {
    match value {
        Value::Array(items) if items.len() >= 3 => Some([
            parse_component(&items[0])?,
            parse_component(&items[1])?,
            parse_component(&items[2])?,
        ]),
        Value::String(text) => {
            let parts: Vec<&str> = text.split(',').map(str::trim).collect();
            if parts.len() != 3 {
                return None;
            }
            Some([
                parse_component(&Value::String(parts[0].to_string()))?,
                parse_component(&Value::String(parts[1].to_string()))?,
                parse_component(&Value::String(parts[2].to_string()))?,
            ])
        }
        _ => None,
    }
}

/// Aim colours use OpenCV HSV (H 0..179, S/V 0..255). Accept an array or an
/// 'H,S,V' string, clamp out-of-range channels and warn instead of silently
/// letting an invalid range disable detection.
fn normalize_aim_hsv(
    data: &mut Map<String, Value>,
    key: &str,
    default: [i64; 3],
    warn: &mut Vec<String>,
) {
    let Some(raw) = data.get(key).cloned() else {
        data.insert(key.to_string(), json!(default));
        return;
    };
    let Some(parsed) = parse_aim_hsv(&raw) else {
        warn.push(format!(
            "{key}={raw:?} is not an HSV triplet; using default {default:?}"
        ));
        data.insert(key.to_string(), json!(default));
        return;
    };
    let fixed = [
        parsed[0].clamp(0, 179),
        parsed[1].clamp(0, 255),
        parsed[2].clamp(0, 255),
    ];
    if fixed != parsed {
        warn.push(format!(
            "{key}={parsed:?} out of OpenCV HSV range; clamped to {fixed:?}"
        ));
    }
    data.insert(key.to_string(), json!(fixed));
}

pub(crate) fn invalid_hotkeys<'a>(data: &'a Map<String, Value>, key: &str) -> Vec<&'a str> {
    let raw = data
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("off") {
        return Vec::new();
    }
    let max_parts = if key == "aim_hold_keys" {
        usize::MAX
    } else {
        1
    };
    raw.splitn(max_parts, ',')
        .map(str::trim)
        .filter(|part| !part.is_empty() && crate::hotkeys::combo_codes(part).is_none())
        .collect()
}

fn validate_aim_hotkeys(data: &Map<String, Value>, warn: &mut Vec<String>) {
    for key in ["aim_hold_keys", "aim_toggle_key"] {
        let invalid = invalid_hotkeys(data, key);
        if !invalid.is_empty() {
            warn.push(format!(
                "{key}: unknown hotkey(s) {invalid:?}; they will be ignored"
            ));
        }
    }
}

/// Normalize data in place. Returns human-readable warnings; never panics.
pub fn validate(data: &mut Map<String, Value>) -> Vec<String> {
    let mut warn: Vec<String> = Vec::new();
    for key in ["kill_key", "panic_key", "exit_key"] {
        data.remove(key);
    }

    let version = as_i64_py(data.get("schema_version")).unwrap_or(CONFIG_SCHEMA_VERSION);
    if version > CONFIG_SCHEMA_VERSION {
        warn.push(format!(
            "config schema_version={version} is newer than this build ({CONFIG_SCHEMA_VERSION}); unknown keys are preserved"
        ));
    }
    data.insert(
        "schema_version".into(),
        json!(version.clamp(1, CONFIG_SCHEMA_VERSION)),
    );
    data.insert("capture_backend".into(), json!("mss"));

    for (key, allowed) in ENUMS {
        let raw_value = data
            .get(key)
            .cloned()
            .unwrap_or_else(|| DEFAULTS.get(key).cloned().unwrap_or(Value::Null));
        let raw = py_str_value(&raw_value).trim().to_lowercase();
        if !allowed.contains(&raw.as_str()) {
            warn.push(format!(
                "{key}={raw_value:?} is not one of {allowed:?} -> using {:?}",
                default_str(key)
            ));
            data.insert(key.to_string(), Value::String(default_str(key)));
        } else {
            data.insert(key.to_string(), Value::String(raw));
        }
    }

    let color_default = [250i64, 100, 250];
    let color = parse_color(data.get("color"), color_default);
    data.insert("color".into(), json!(color));

    let ui_ok = match data.get("ui_color") {
        Some(Value::String(s)) => {
            s.is_empty() || {
                let bytes = s.as_bytes();
                bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
            }
        }
        _ => false,
    };
    if !ui_ok {
        warn.push("ui_color should be #RRGGBB or empty. Using theme color.".into());
        data.insert("ui_color".into(), json!(""));
    }

    for (key, default) in AIM_HSV_DEFAULTS {
        normalize_aim_hsv(data, key, default, &mut warn);
    }
    if let (Some(lower), Some(upper)) = (
        data.get("aim_lower_color").and_then(Value::as_array),
        data.get("aim_upper_color").and_then(Value::as_array),
    ) {
        let inverted: Vec<&str> = ["H", "S", "V"]
            .into_iter()
            .zip(lower.iter().zip(upper.iter()))
            .filter(|(_, (lo, hi))| lo.as_i64().zip(hi.as_i64()).is_some_and(|(lo, hi)| lo > hi))
            .map(|(name, _)| name)
            .collect();
        if !inverted.is_empty() {
            warn.push(format!(
                "aim_lower_color exceeds aim_upper_color on {:?}; the HSV detector is non-wrapping and will not match those pixels",
                inverted
            ));
        }
    }

    let rate_value = data
        .get("capture_fps")
        .cloned()
        .unwrap_or(json!(DEFAULT_CAPTURE_FPS));
    let rate_ok = match &rate_value {
        Value::Number(n) => n.as_i64().filter(|i| CAPTURE_RATES.contains(i)).is_some(),
        _ => false,
    };
    if !rate_ok {
        warn.push(format!(
            "capture_fps must be one of {}. Using {DEFAULT_CAPTURE_FPS}.",
            CAPTURE_RATES
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ));
        data.insert("capture_fps".into(), json!(DEFAULT_CAPTURE_FPS));
    }

    for (key, lo, hi) in RANGES
        .iter()
        .copied()
        .chain(std::iter::once(WATCHDOG_RANGE))
    {
        let default = DEFAULTS.get(key).and_then(Value::as_i64).unwrap_or(lo);
        let raw = as_i64_py(data.get(key)).unwrap_or(default);
        let fixed = raw.clamp(lo, hi);
        if fixed != raw {
            warn.push(format!("{key}={raw} out of range {lo}..{hi} -> {fixed}"));
        }
        data.insert(key.to_string(), json!(fixed));
    }
    {
        let (key, lo, hi) = FLOAT_RANGE;
        let default = DEFAULTS.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let raw = as_f64_py(data.get(key)).unwrap_or(default);
        let fixed = raw.clamp(lo, hi);
        if (fixed - raw).abs() > f64::EPSILON {
            warn.push(format!("{key}={raw} out of range {lo}..{hi} -> {fixed}"));
        }
        data.insert(key.to_string(), Value::from(fixed));
    }
    for (key, lo, hi) in AIM_FLOAT_RANGES {
        let default = DEFAULTS.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let raw = as_f64_py(data.get(key)).unwrap_or(default);
        let fixed = raw.clamp(lo, hi);
        if (fixed - raw).abs() > f64::EPSILON {
            warn.push(format!("{key}={raw} out of range {lo}..{hi} -> {fixed}"));
        }
        data.insert(key.to_string(), Value::from(fixed));
    }

    if matches!(
        data.get("mouse_report_len").and_then(Value::as_i64),
        Some(1) | Some(2)
    ) {
        warn.push("mouse_report_len expects 0 or 3..15. Automatic detection selected.".into());
        data.insert("mouse_report_len".into(), json!(0));
    }

    for key in BOOL_KEYS {
        let present = data.contains_key(key);
        let value = data.get(key).and_then(as_bool_py);
        let bool_value = match value {
            Some(v) => v,
            None => {
                if key == "dry_run" && present {
                    warn.push("invalid dry_run value; controller output is disabled".into());
                    true
                } else {
                    default_bool(key)
                }
            }
        };
        data.insert(key.to_string(), Value::Bool(bool_value));
    }

    for key in STR_KEYS {
        let raw = data
            .get(key)
            .cloned()
            .unwrap_or_else(|| DEFAULTS.get(key).cloned().unwrap_or(Value::Null));
        let val = numeric_string(&raw).or_else(|| raw.as_str().map(str::to_string));
        let good = val.as_deref().map(str::trim).filter(|s| !s.is_empty());
        match good {
            Some(text) => {
                data.insert(key.to_string(), Value::String(text.to_string()));
            }
            None => {
                warn.push(format!(
                    "{key}={raw:?} is not a usable string -> using {:?}",
                    default_str(key)
                ));
                data.insert(key.to_string(), Value::String(default_str(key)));
            }
        }
    }

    for key in OPTIONAL_STR_KEYS {
        let raw = data
            .get(key)
            .cloned()
            .unwrap_or_else(|| DEFAULTS.get(key).cloned().unwrap_or(Value::Null));
        let val = numeric_string(&raw).or_else(|| raw.as_str().map(str::to_string));
        let out = val
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| default_str(key));
        data.insert(key.to_string(), Value::String(out));
    }
    validate_aim_hotkeys(data, &mut warn);

    let mut vid = hexint(data.get("hid_vid"), DEFAULT_VID as i64);
    let mut pid = hexint(data.get("hid_pid"), DEFAULT_PID as i64);
    if !(0..=0xFFFF).contains(&vid) {
        warn.push(format!(
            "hid_vid={:?} out of range -> 0x{DEFAULT_VID:04X}",
            data.get("hid_vid")
        ));
        vid = DEFAULT_VID as i64;
    }
    if !(0..=0xFFFF).contains(&pid) {
        warn.push(format!(
            "hid_pid={:?} out of range -> 0x{DEFAULT_PID:04X}",
            data.get("hid_pid")
        ));
        pid = DEFAULT_PID as i64;
    }
    data.insert("hid_vid".into(), json!(format!("0x{vid:04X}")));
    data.insert("hid_pid".into(), json!(format!("0x{pid:04X}")));

    let auth_missing = match data.get("auth_key") {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        _ => false,
    };
    if auth_missing {
        warn.push("auth_key missing -> using the default; it must match AUTH_KEY in firmware/platformio.ini (reflash if you change it)".into());
        data.insert(
            "auth_key".into(),
            json!(format!("0x{DEFAULT_AUTH_KEY:08X}")),
        );
    } else {
        let mut key = hexint(data.get("auth_key"), DEFAULT_AUTH_KEY as i64);
        if !(0..=0xFFFF_FFFF).contains(&key) {
            warn.push("auth_key out of range -> default".into());
            key = DEFAULT_AUTH_KEY as i64;
        }
        data.insert("auth_key".into(), json!(format!("0x{key:08X}")));
    }
    if data.contains_key("xor_key") {
        warn.push("xor_key is obsolete (protocol v2 uses auth_key) - the board must be reflashed with the v2 firmware".into());
        data.remove("xor_key");
    }

    let min_gap = data
        .get("noise_min_gap_ms")
        .and_then(Value::as_i64)
        .unwrap_or(120);
    let max_gap = data
        .get("noise_max_gap_ms")
        .and_then(Value::as_i64)
        .unwrap_or(600);
    if max_gap < min_gap {
        warn.push("noise_max_gap_ms < noise_min_gap_ms -> swapped".into());
        data.insert("noise_min_gap_ms".into(), json!(max_gap));
        data.insert("noise_max_gap_ms".into(), json!(min_gap));
    }

    for (lo_key, hi_key) in TIMING_PAIRS {
        let lo = data.get(lo_key).and_then(Value::as_i64).unwrap_or(1);
        let hi = data.get(hi_key).and_then(Value::as_i64).unwrap_or(1);
        if hi <= lo {
            warn.push(format!("{hi_key}={hi} <= {lo_key}={lo} -> {}", lo + 1));
            data.insert(hi_key.to_string(), json!(lo + 1));
        }
    }

    // Advisory safety warnings (values stay Python-compatible; the client
    // makes refresh safe for every legal TTL, but very short TTLs remain a
    // fragile choice and very small hold intervals can under-deliver).
    let ttl = data
        .get("trigger_ttl_ms")
        .and_then(Value::as_i64)
        .unwrap_or(400);
    if ttl < 150 {
        warn.push(format!(
            "trigger_ttl_ms={ttl} is short; refresh is capped below TTL/2 for safety, but 150+ ms is recommended"
        ));
    }
    let hold_interval = data
        .get("hold_click_interval_ms")
        .and_then(Value::as_i64)
        .unwrap_or(150);
    let jitter = data
        .get("interval_jitter_ms")
        .and_then(Value::as_i64)
        .unwrap_or(20)
        .max(0);
    // Config maxima are exclusive; add the board's 25 ms post-release cooldown.
    let lifecycle = (data
        .get("delay_max_ms")
        .and_then(Value::as_i64)
        .unwrap_or(3)
        - 1)
    .max(1)
        + (data
            .get("hold_max_ms")
            .and_then(Value::as_i64)
            .unwrap_or(25)
            - 1)
        .max(1)
        + 25;
    let effective_min = hold_interval - jitter;
    if hold_interval > 0 && effective_min < lifecycle {
        warn.push(format!(
            "hold_click_interval_ms={hold_interval} minus jitter {jitter} is below the click lifecycle (~{lifecycle} ms incl. cooldown); the firmware will clamp repeats to {lifecycle} ms"
        ));
    }

    let level = py_str_value(
        data.get("log_level")
            .unwrap_or(&json!(DEFAULTS["log_level"])),
    )
    .trim()
    .to_uppercase();
    let level = if LOG_LEVELS.contains(&level.as_str()) {
        level
    } else {
        warn.push(format!("log_level={:?} -> INFO", data.get("log_level")));
        "INFO".to_string()
    };
    data.insert("log_level".into(), Value::String(level));

    let keys: Vec<String> = data.keys().cloned().collect();
    for key in keys {
        if !DEFAULTS.contains_key(&key)
            && !INTERNAL_KEYS.contains(&key.as_str())
            && !RETIRED_KEYS.contains(&key.as_str())
        {
            warn.push(format!("unknown config key {key:?} (ignored)"));
        }
    }
    warn
}

/// Read bytes with the original short retry window for Windows sharing conflicts.
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut delays = [10, 20, 30, 40, 50].into_iter();
    loop {
        match crate::safeio::read_limited_io(path, crate::safeio::SMALL_READ_LIMIT, false) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                let Some(delay) = delays.next() else {
                    return Err(error);
                };
                std::thread::sleep(Duration::from_millis(delay));
            }
            result => return result,
        }
    }
}

/// Only a missing directory entry can be treated as an absent primary file.
pub(crate) fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, ConfigError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Some(read_file(path)?)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub fn decode_config(content: &[u8], encrypted: bool) -> Result<Map<String, Value>, ConfigError> {
    let text = std::str::from_utf8(content)
        .map_err(|e| ConfigError::Invalid(format!("invalid UTF-8: {e}")))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = serde_json::from_str(text)
        .map_err(|e| ConfigError::Invalid(format!("invalid JSON: {e}")))?;
    let mut map = match value {
        Value::Object(map) => map,
        _ => return Err(ConfigError::Invalid("top level is not an object".into())),
    };
    if !encrypted && map.contains_key(profile_secrets::FIELD) {
        if map.contains_key("auth_key") {
            return Err(ConfigError::Invalid("Conflicting controller keys.".into()));
        }
        let token_value = map.remove(profile_secrets::FIELD).unwrap();
        let token = token_value
            .as_str()
            .ok_or_else(|| ConfigError::Invalid("Invalid protected profile.".into()))?;
        let key = profile_secrets::unprotect(token)?;
        map.insert("auth_key".into(), Value::String(key));
    }
    Ok(map)
}

/// True when a JSON document has an auth_key_protected field (without unprotecting it).
pub fn is_protected(content: &[u8]) -> bool {
    decode_config(content, true)
        .map(|m| m.contains_key(profile_secrets::FIELD))
        .unwrap_or(false)
}

/// Encode config as Python json.dumps(indent=4, ensure_ascii=False) + newline.
pub fn encode_config(data: &Map<String, Value>, protected: bool) -> Result<Vec<u8>, ConfigError> {
    let mut out = data.clone();
    if protected {
        let key_value = out
            .remove("auth_key")
            .ok_or_else(|| ConfigError::Invalid("Missing controller key for protection.".into()))?;
        let key = key_value
            .as_str()
            .ok_or_else(|| ConfigError::Invalid("Invalid controller key.".into()))?;
        out.insert(
            profile_secrets::FIELD.into(),
            Value::String(profile_secrets::protect(key)?),
        );
    }
    let mut buffer = Vec::new();
    {
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
        out.serialize(&mut serializer)
            .map_err(|e| ConfigError::Invalid(format!("cannot encode profile: {e}")))?;
    }
    buffer.push(b'\n');
    Ok(buffer)
}

fn normalized_profile_path(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let resolved = match fs::canonicalize(&absolute) {
        Ok(p) => p,
        Err(_) => match (absolute.parent(), absolute.file_name()) {
            (Some(parent), Some(name)) => fs::canonicalize(parent)
                .unwrap_or_else(|_| parent.to_path_buf())
                .join(name),
            _ => absolute,
        },
    };
    let text = resolved.to_string_lossy();
    let text = text.strip_prefix("\\\\?\\").unwrap_or(&text);
    text.replace('/', "\\").to_lowercase()
}

/// One writer per profile path, cross-process on Windows (same name pattern as
/// the Python implementation so an old instance and the new one cooperate).
pub struct ProfileLock {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    _marker: (),
}

#[cfg(not(windows))]
use std::sync::Mutex;
#[cfg(not(windows))]
static FALLBACK_LOCK: Mutex<()> = Mutex::new(());

impl ProfileLock {
    pub fn acquire(path: &Path) -> Result<Self, ConfigError> {
        Self::acquire_for(path, 10_000)
    }

    fn acquire_for(path: &Path, wait_ms: u32) -> Result<Self, ConfigError> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
            let key = normalized_profile_path(path);
            let digest = hex::encode(Sha256::digest(key.as_bytes()));
            let name: Vec<u16> = format!("Global\\pupue-config-{digest}")
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if handle.is_null() {
                return Err(ConfigError::Lock(format!(
                    "cannot create profile lock for {}",
                    path.display()
                )));
            }
            let result = unsafe { WaitForSingleObject(handle, wait_ms) };
            if result == 0x102 {
                unsafe {
                    CloseHandle(handle);
                }
                return Err(ConfigError::Lock(format!(
                    "another writer still holds {}",
                    path.display()
                )));
            }
            if result != 0 && result != 0x80 {
                unsafe {
                    CloseHandle(handle);
                }
                return Err(ConfigError::Lock(format!(
                    "cannot wait for profile lock for {}",
                    path.display()
                )));
            }
            Ok(Self { handle })
        }
        #[cfg(not(windows))]
        {
            let _ = (path, wait_ms);
            Ok(Self { _marker: () })
        }
    }
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            ReleaseMutex(self.handle);
            CloseHandle(self.handle);
        }
    }
}

/// Atomically replace a file after fsyncing a same-directory temporary file.
pub fn replace_file(path: &Path, content: &[u8]) -> Result<(), ConfigError> {
    write_atomic(path, content, false)
}

pub(crate) fn replace_private(path: &Path, content: &[u8]) -> Result<(), ConfigError> {
    write_atomic(path, content, true)
}

fn write_atomic(path: &Path, content: &[u8], private: bool) -> Result<(), ConfigError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "profile".into());
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(".{file_name}.{}.{unique}.tmp", std::process::id()));
    let result = (|| -> Result<(), ConfigError> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        if private {
            crate::privacy::restrict_acl(&temp).map_err(ConfigError::Permission)?;
        }
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        for attempt in 0..6u64 {
            match fs::rename(&temp, path) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    let transient = error.kind() == io::ErrorKind::PermissionDenied
                        || matches!(error.raw_os_error(), Some(5 | 32 | 33));
                    if attempt == 5 || !transient {
                        return Err(ConfigError::Io(error));
                    }
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
                }
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn write_profile(
    path: &Path,
    content: &[u8],
    previous: Option<&[u8]>,
) -> Result<(), ConfigError> {
    if let Some(previous) = previous {
        replace_private(&with_suffix(path, ".bak"), previous)?;
        if previous != content {
            let _ = crate::profile_history::archive(path, previous);
        }
    }
    replace_private(path, content)
}

/// A short-lived transaction for a settings editor. Never hold one across a
/// user prompt. Reopening it also rechecks the state after conflict resolution.
pub(crate) struct ProfileEdit {
    lock: ProfileLock,
    previous: Option<Vec<u8>>,
    current: Config,
}

impl ProfileEdit {
    pub(crate) fn begin(base: &Config) -> Result<Self, ConfigError> {
        if !base.source_ok || !base.seal_ok || base.profile_restricted {
            return Err(ConfigError::Invalid(
                "Проверьте исходный профиль и его целостность перед сохранением.".into(),
            ));
        }
        let lock = ProfileLock::acquire(&base.path)?;
        if !base.persisted
            && matches!(fs::symlink_metadata(&base.path), Err(e) if e.kind() == io::ErrorKind::NotFound)
        {
            return Ok(Self {
                lock,
                previous: None,
                current: base.clone(),
            });
        }
        // Do not fall back to a backup or defaults when the actual file
        // disappears or becomes unreadable during editing.
        let previous = read_file(&base.path)?;
        let protected = is_protected(&previous);
        let mut data = defaults();
        data.extend(decode_config(&previous, false)?);
        if as_i64_py(data.get("schema_version")).is_some_and(|v| v > CONFIG_SCHEMA_VERSION) {
            return Err(ConfigError::Invalid(
                "Профиль записан более новой версией приложения.".into(),
            ));
        }
        let _ = validate(&mut data);
        if !seal_status(&data)
            || (base.data.contains_key(integrity::SEAL_FIELD)
                && !data.contains_key(integrity::SEAL_FIELD))
            || (base.protected && !protected)
        {
            return Err(ConfigError::Invalid(
                "Профиль на диске не прошёл проверку целостности или потерял защиту.".into(),
            ));
        }
        let mut current = base.clone();
        current.data = data;
        current.protected = protected;
        current.persisted = true;
        current.observed = Some(Sha256::digest(&previous).into());
        Ok(Self {
            lock,
            previous: Some(previous),
            current,
        })
    }

    pub(crate) fn data(&self) -> &Map<String, Value> {
        &self.current.data
    }

    pub(crate) fn commit(mut self, data: Map<String, Value>) -> Result<Config, ConfigError> {
        if self.previous.is_some() && self.current.data == data {
            // Same change made twice, or user chose the disk version.
            return Ok(self.current);
        }
        // Catch replacements made by editors that don't use ProfileLock
        // while the candidate was being prepared.
        let changed = match &self.previous {
            Some(bytes) => read_file(&self.current.path)? != *bytes,
            None => !matches!(
                fs::symlink_metadata(&self.current.path),
                Err(e) if e.kind() == io::ErrorKind::NotFound
            ),
        };
        if changed {
            return Err(ConfigError::Invalid(
                "Профиль снова изменился на диске. Повторите сохранение.".into(),
            ));
        }
        self.current.data = data;
        self.current
            .save_locked(&self.lock, self.previous.as_deref())?;
        Ok(self.current)
    }
}

/// Merge a partial edit with the current revision under one writer lock.
pub fn update_profile_fields(path: &Path, fields: &Map<String, Value>) -> Result<(), ConfigError> {
    update_checked(path, fields, None)
}

pub(crate) fn save_sound(
    path: &Path,
    on: bool,
    deadline: std::time::Instant,
) -> Result<(), ConfigError> {
    let mut fields = Map::new();
    fields.insert("sound_enabled".into(), json!(on));
    update_checked(path, &fields, Some(deadline))
}

fn update_checked(
    path: &Path,
    fields: &Map<String, Value>,
    deadline: Option<std::time::Instant>,
) -> Result<(), ConfigError> {
    if fields
        .keys()
        .any(|k| k == "schema_version" || !DEFAULTS.contains_key(k))
    {
        return Err(ConfigError::Invalid("Unsupported profile setting.".into()));
    }
    let _lock = if deadline.is_some() {
        ProfileLock::acquire_for(path, 250)?
    } else {
        ProfileLock::acquire(path)?
    };
    let previous = read_file(path)?;
    let stored = decode_config(&previous, false)?;
    let mut updated = stored.clone();
    for (key, value) in fields {
        updated.insert(key.clone(), value.clone());
    }
    if stored.contains_key(integrity::SEAL_FIELD) {
        let mut normalized = defaults();
        normalized.extend(stored.clone());
        let _ = validate(&mut normalized);
        if !integrity::check(&normalized).0 {
            return Err(ConfigError::Invalid("profile seal did not match".into()));
        }
        let mut next = normalized;
        for (k, v) in fields {
            next.insert(k.clone(), v.clone());
        }
        let _ = validate(&mut next);
        if let Some(Value::String(seal)) = integrity::seal(&next).get(integrity::SEAL_FIELD) {
            updated.insert(integrity::SEAL_FIELD.into(), Value::String(seal.clone()));
        }
    }
    if fields.iter().all(|(k, v)| stored.get(k) == Some(v)) {
        return Ok(());
    }
    let protected = is_protected(&previous);
    let content = encode_config(&updated, protected)?;
    if deadline.is_some_and(|end| std::time::Instant::now() + Duration::from_millis(400) >= end) {
        return Err(ConfigError::Lock("Срок сохранения истёк.".into()));
    }
    if read_file(path)? != previous {
        return Err(ConfigError::Invalid("Profile changed during edit.".into()));
    }
    write_profile(path, &content, Some(&previous))
}

pub fn update_profile_field(path: &Path, key: &str, value: Value) -> Result<(), ConfigError> {
    let mut fields = Map::new();
    fields.insert(key.to_string(), value);
    update_profile_fields(path, &fields)
}

/// Validate and migrate a profile to an integrity seal plus DPAPI protection.
pub fn protect_profile(path: &Path) -> Result<(), ConfigError> {
    let _lock = ProfileLock::acquire(path)?;
    let previous = read_file(path)?;
    let raw = decode_config(&previous, false)?;
    let mut data = defaults();
    data.extend(raw.clone());
    let warnings = validate(&mut data);
    if !warnings.is_empty()
        || (raw.contains_key(integrity::SEAL_FIELD) && !integrity::check(&data).0)
    {
        return Err(ConfigError::Invalid(
            "Review and validate the primary profile before migration.".into(),
        ));
    }
    let sealed = integrity::seal(&data);
    let content = encode_config(&sealed, true)?;
    if decode_config(&content, false)? != sealed {
        return Err(ConfigError::Invalid(
            "Profile encryption round trip failed.".into(),
        ));
    }
    let mut prior_data = raw;
    prior_data.insert(
        "auth_key".into(),
        data.get("auth_key").cloned().unwrap_or(Value::Null),
    );
    let prior = encode_config(&prior_data, true)?;
    write_profile(path, &content, Some(&prior))
}

/// Read + validate config; never raises: defaults on a broken file.
pub fn load(path: &Path, warn_cb: &mut dyn FnMut(&str)) -> Config {
    let mut data = defaults();
    let mut source_ok = false;
    let mut protected = false;
    let primary = read_file(path);
    match &primary {
        Ok(content) => {
            protected = is_protected(content);
            match decode_config(content, false) {
                Ok(obj) => {
                    data.extend(obj);
                    source_ok = true;
                }
                Err(error) => {
                    load_backup(
                        path,
                        &mut data,
                        &mut source_ok,
                        &mut protected,
                        &error.to_string(),
                        warn_cb,
                        true,
                    );
                }
            }
        }
        Err(error) => {
            load_backup(
                path,
                &mut data,
                &mut source_ok,
                &mut protected,
                &error.to_string(),
                warn_cb,
                error.kind() != io::ErrorKind::NotFound,
            );
        }
    }
    let mut cfg = Config {
        path: path.to_path_buf(),
        data,
        source_ok,
        profile_restricted: false,
        protected,
        seal_ok: false,
        persisted: true,
        observed: primary
            .as_ref()
            .ok()
            .map(|bytes| Sha256::digest(bytes).into()),
    };
    for warning in cfg.normalize() {
        warn_cb(&warning);
    }
    // Judge the seal against the normalized settings that will actually be
    // used. This is independent of source_ok: a valid .bak load stays savable.
    cfg.seal_ok = seal_status(&cfg.data);
    cfg
}

fn load_backup(
    path: &Path,
    data: &mut Map<String, Value>,
    source_ok: &mut bool,
    protected: &mut bool,
    main_error: &str,
    warn_cb: &mut dyn FnMut(&str),
    main_was_serious: bool,
) {
    let backup = with_suffix(path, ".bak");
    match read_file(&backup) {
        Ok(bytes) => {
            let prot = is_protected(&bytes);
            match decode_config(&bytes, false) {
                Ok(obj) => {
                    *protected |= prot;
                    data.extend(obj);
                    warn_cb(&format!(
                        "{}: {} -> loaded last-good backup",
                        path.display(),
                        main_error
                    ));
                }
                Err(error) => {
                    warn_cb(&format!(
                        "{}: {}; backup also failed: {} -> defaults used",
                        path.display(),
                        main_error,
                        error
                    ));
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if main_was_serious {
                warn_cb(&format!(
                    "{}: {} -> defaults used",
                    path.display(),
                    main_error
                ));
            }
        }
        Err(error) => {
            warn_cb(&format!(
                "{}: {}; backup also failed: {} -> defaults used",
                path.display(),
                main_error,
                error
            ));
        }
    }
    *source_ok = false;
}

/// Detect external modifications (mtime + size) for live profile reload.
pub struct ConfigWatch {
    path: PathBuf,
    stamp: (Option<SystemTime>, u64),
}

impl ConfigWatch {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let stamp = Self::read_stamp(&path);
        Self { path, stamp }
    }

    fn read_stamp(path: &Path) -> (Option<SystemTime>, u64) {
        match fs::metadata(path) {
            Ok(meta) => (meta.modified().ok(), meta.len()),
            Err(_) => (None, 0),
        }
    }

    pub fn changed(&self) -> bool {
        Self::read_stamp(&self.path) != self.stamp
    }

    pub fn ack(&mut self) {
        self.stamp = Self::read_stamp(&self.path);
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// One changed setting: its key, the previous value and the new value.
pub type ProfileChange = (String, Value, Value);

/// Result of applying a built-in profile: the updated config and its changes.
pub type AppliedProfile = (Map<String, Value>, Vec<ProfileChange>);

/// One-click stealth settings (board owns the gate and timing).
pub fn apply_profile(data: &Map<String, Value>, name: &str) -> Result<AppliedProfile, ConfigError> {
    if name != "stealth" {
        return Err(ConfigError::Invalid(format!("unknown profile {name:?}")));
    }
    let mut out = data.clone();
    let mut changed = Vec::new();
    for (key, value) in [
        ("board_trigger", json!(true)),
        ("trigger_ttl_ms", json!(300)),
        ("always_enabled", json!(false)),
        ("dry_run", json!(false)),
        ("max_clicks_per_sec", json!(20)),
        ("log_to_file", json!(false)),
        ("noise_enabled", json!(false)),
        ("disarm_on_resolution_change", json!(true)),
    ] {
        let old = out.get(key).cloned().unwrap_or(Value::Null);
        if old != value {
            changed.push((key.to_string(), old, value.clone()));
        }
        out.insert(key.to_string(), value);
    }
    Ok((out, changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn tmp_config(data: Option<Value>, raw: Option<&str>) -> (tempfile::TempDir, PathBuf) {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        if let Some(raw) = raw {
            fs::write(&path, raw).unwrap();
        } else if let Some(data) = data {
            fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        }
        (dir, path)
    }

    #[test]
    fn legacy_display_name_is_updated_without_touching_profile_or_custom_names() {
        let mut cfg = Config::from_defaults("offline.json");
        cfg.set("app_name", json!("Pupue"));
        let original = cfg.data.clone();
        assert_eq!(cfg.app_name(), "Silune");
        assert_eq!(cfg.data, original);
        cfg.set("app_name", json!("  Моя мышь  "));
        assert_eq!(cfg.app_name(), "Моя мышь");
    }

    #[test]
    fn defaults_are_stable_and_clean() {
        let mut data = defaults();
        assert_eq!(data.get("trigger_mode").unwrap(), "edge");
        assert_eq!(data.get("color").unwrap(), &json!([250, 100, 250]));
        let warnings = validate(&mut data);
        assert!(warnings.is_empty(), "defaults warn: {warnings:?}");
        let d1 = data.clone();
        data.get_mut("color").unwrap();
        assert_eq!(defaults()["color"], d1["color"]);
    }

    #[test]
    fn validate_clamps_and_normalizes() {
        let mut data = defaults();
        data.extend(json!({
            "trigger_mode": "HOLD", "capture_backend": "DXGI", "zone": 0, "poll_ms": 0,
            "auth_key": "0xDEADBEEF", "xor_key": 300, "max_clicks_per_sec": 9999,
            "click_pause_chance": 2.0, "color_tolerance": -5, "log_level": "nope",
            "hid_vid": 4152, "hid_pid": "bogus", "delay_min_ms": 30, "delay_max_ms": 10,
            "hold_min_ms": 0, "hold_max_ms": 0, "noise_min_gap_ms": 900, "noise_max_gap_ms": 100,
            "toggle_key": "   ", "always_enabled": "yes", "noise_enabled": "no", "dry_run": 1,
            "color": "250, 100, 250"
        }).as_object().unwrap().clone());
        let warnings = validate(&mut data);
        assert_eq!(data["trigger_mode"], "hold");
        assert_eq!(data["capture_backend"], "mss");
        assert_eq!(data["zone"], 1);
        assert_eq!(data["max_clicks_per_sec"], 40);
        assert_eq!(data["auth_key"], "0xDEADBEEF");
        assert!(!data.contains_key("xor_key"));
        assert_eq!(data["poll_ms"], 1);
        assert_eq!(data["click_pause_chance"], 1.0);
        assert_eq!(data["color_tolerance"], 0);
        assert_eq!(data["log_level"], "INFO");
        assert_eq!(data["hid_vid"], "0x1038");
        assert_eq!(data["hid_pid"], "0x1820");
        assert_eq!(data["delay_max_ms"], 31);
        assert_eq!(data["hold_min_ms"], 1);
        assert_eq!(data["hold_max_ms"], 2);
        assert_eq!(data["noise_min_gap_ms"], 100);
        assert_eq!(data["noise_max_gap_ms"], 900);
        assert_eq!(data["toggle_key"], "");
        assert_eq!(data["always_enabled"], true);
        assert_eq!(data["noise_enabled"], false);
        assert_eq!(data["dry_run"], true);
        assert_eq!(data["color"], json!([250, 100, 250]));
        assert!(warnings.len() >= 10, "{warnings:?}");
    }

    #[test]
    fn nonfinite_and_invalid_values_use_defaults() {
        let mut data = json!({"color": "inf,0,0", "click_pause_chance": "nan", "zone": 1e300, "log_to_file": null}).as_object().unwrap().clone();
        let _ = validate(&mut data);
        assert_eq!(data["color"], json!([250, 100, 250]));
        assert_eq!(data["click_pause_chance"], 0.06);
        assert_eq!(data["zone"], 4096);
        assert_eq!(data["log_to_file"], false);
    }

    #[test]
    fn parse_color_cases() {
        assert_eq!(parse_color(Some(&json!("#aбcde")), [1, 2, 3]), [1, 2, 3]);
        let d = [9, 9, 9];
        assert_eq!(parse_color(Some(&json!("#ff0080")), d), [255, 0, 128]);
        assert_eq!(parse_color(Some(&json!("#f0a")), d), [255, 0, 170]);
        assert_eq!(parse_color(Some(&json!([1, 2, 3])), d), [1, 2, 3]);
        assert_eq!(
            parse_color(Some(&json!(["4.9", "5.1", "6.0"])), d),
            [4, 5, 6]
        );
        assert_eq!(parse_color(Some(&json!([-5, 300, 7])), d), [0, 255, 7]);
        assert_eq!(parse_color(Some(&json!("nope")), d), d);
        assert_eq!(parse_color(Some(&json!([1, 2])), d), d);
    }

    #[test]
    fn aim_hsv_is_normalized_and_clamped_with_warnings() {
        let mut data = defaults();
        data.insert("aim_lower_color".into(), json!("175,210,80"));
        data.insert("aim_upper_color".into(), json!("170,300,80"));
        let warnings = validate(&mut data);
        assert_eq!(data["aim_lower_color"], json!([175, 210, 80]));
        assert_eq!(data["aim_upper_color"], json!([170, 255, 80]));
        assert!(
            warnings.iter().any(|w| w.contains("aim_upper_color")),
            "{warnings:?}"
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("aim_lower_color exceeds")),
            "{warnings:?}"
        );

        let mut bad = defaults();
        bad.insert("aim_lower_color".into(), json!("not-a-color"));
        let warnings = validate(&mut bad);
        assert_eq!(bad["aim_lower_color"], json!([58, 210, 80]));
        assert!(
            warnings.iter().any(|w| w.contains("not an HSV triplet")),
            "{warnings:?}"
        );
    }

    #[test]
    fn aim_hotkeys_warn_about_unknown_keys() {
        let mut data = defaults();
        data.insert("aim_hold_keys".into(), json!("rmb, ctrl+nope"));
        data.insert("aim_toggle_key".into(), json!("not-a-key"));
        let warnings = validate(&mut data);
        assert!(
            warnings.iter().any(|w| w.contains("ctrl+nope")),
            "{warnings:?}"
        );
        assert!(
            warnings.iter().any(|w| w.contains("not-a-key")),
            "{warnings:?}"
        );

        let mut ok = defaults();
        ok.insert("aim_hold_keys".into(), json!("rmb, ctrl+shift+x"));
        ok.insert("aim_toggle_key".into(), json!("off"));
        let warnings = validate(&mut ok);
        assert!(
            !warnings.iter().any(|w| w.contains("hotkey")),
            "{warnings:?}"
        );
    }

    #[test]
    fn gate_and_scalar_accessors() {
        let mk = |data: Value| Config::new("x", data.as_object().unwrap().clone());
        assert_eq!(mk(json!({"gate_button":"1"})).gate_button(), "0x01");
        assert_eq!(mk(json!({"gate_button":"6"})).gate_button(), "0x06");
        assert_eq!(mk(json!({"gate_button":"off"})).gate_button(), "none");
        assert_eq!(mk(json!({"gate_button":"disabled"})).gate_button(), "none");
        assert_eq!(mk(json!({"gate_button":"0x06"})).gate_button(), "0x06");
        assert_eq!(mk(json!({"gate_button":"lalt"})).gate_button(), "lalt");
        assert_eq!(mk(json!({"gate_button":"??"})).gate_button(), "xbutton2");
        assert_eq!(
            mk(json!({"expected_build":"0x1234"})).expected_build(),
            0x1234
        );
        assert_eq!(mk(json!({"expected_build":""})).expected_build(), 0);
        assert_eq!(mk(json!({})).monitor(), 1);
        assert_eq!(mk(json!({"monitor":"2"})).monitor(), 2);
        assert_eq!(
            mk(json!({"zone_offset_x":"12","zone_offset_y":"-4"})).zone_offset(),
            (12, -4)
        );
        assert_eq!(mk(json!({"auth_key":"nope"})).auth_key(), DEFAULT_AUTH_KEY);
        assert_eq!(mk(json!({})).max_clicks_per_sec(), 12);
        assert_eq!(
            mk(json!({"zone_width":5,"zone_height":8})).zone_px(true),
            (5, 8)
        );
        assert_eq!(mk(json!({})).zone_px(true), (5, 10));
        assert_eq!(mk(json!({"zone":5})).zone_px(false), (10, 10));
    }

    #[test]
    fn save_reload_and_backup_recovery() {
        let (_d, path) = tmp_config(Some(json!({"zone": 7})), None);
        let mut cfg = load(&path, &mut |_| {});
        cfg.data.insert("zone".into(), json!(11));
        cfg.data.insert("click_pause_chance".into(), json!(0.75));
        assert!(cfg.save().unwrap().is_some());
        assert!(!path.with_file_name("config.json.tmp").exists());
        let again = load(&path, &mut |_| {});
        assert_eq!(again.get_i64("zone"), Some(11));
        assert_eq!(again.get_f64("click_pause_chance"), Some(0.75));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("    \"zone\": 11"));

        let (_d2, p2) = tmp_config(None, Some("{ not json"));
        let mut warns = Vec::new();
        let cfg = load(&p2, &mut |w| warns.push(w.to_string()));
        assert_eq!(cfg.get_i64("zone"), Some(5));
        assert!(!warns.is_empty());
        assert!(!cfg.source_ok);

        // Primary missing, backup available.
        let dir = tempdir().unwrap();
        let p3 = dir.path().join("config.json");
        fs::write(
            dir.path().join("config.json.bak"),
            r#"{"zone":23,"dry_run":true}"#,
        )
        .unwrap();
        let cfg = load(&p3, &mut |_| {});
        assert_eq!(cfg.get_i64("zone"), Some(23));
        assert!(!cfg.source_ok);
    }

    #[test]
    fn sealed_config_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut data = defaults();
        data.insert("zone".into(), json!(9));
        data = integrity::seal(&data);
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let mut cfg = load(&path, &mut |_| {});
        assert!(cfg.source_ok);
        assert!(integrity::check(&cfg.data).0);
        cfg.data.insert("zone".into(), json!(7));
        cfg.save().unwrap();
        let on_disk = decode_config(&fs::read(&path).unwrap(), false).unwrap();
        assert!(integrity::check(&on_disk).0);
        assert_eq!(on_disk["zone"], 7);
        // External edit breaks the seal.
        let mut on_disk = on_disk;
        on_disk.insert("color".into(), json!([10, 20, 30]));
        fs::write(&path, serde_json::to_vec(&on_disk).unwrap()).unwrap();
        let reloaded = decode_config(&fs::read(&path).unwrap(), false).unwrap();
        assert!(!integrity::check(&reloaded).0);
    }

    #[test]
    fn expired_sound_save_never_changes_the_profile_or_its_backup() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::new(&path, integrity::seal(&defaults()));
        cfg.save().unwrap();
        let before = fs::read(&path).unwrap();
        assert!(save_sound(&path, false, std::time::Instant::now()).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!cfg.backup_path().exists());
    }

    #[test]
    fn stale_save_preserves_current_file_and_known_backup() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::new(&path, integrity::seal(&defaults()));
        cfg.save().unwrap();
        let good = fs::read(&path).unwrap();
        fs::write(cfg.backup_path(), &good).unwrap();
        let mut changed = cfg.data.clone();
        changed.insert("monitor".to_owned(), json!(2));
        for disk in [&changed, &integrity::seal(&changed)] {
            let raw = encode_config(disk, false).unwrap();
            fs::write(&path, &raw).unwrap();
            cfg.set("sound_enabled", json!(false));
            assert!(cfg.save().is_err());
            assert_eq!(fs::read(cfg.backup_path()).unwrap(), good);
            assert_eq!(fs::read(&path).unwrap(), raw);
        }
    }

    #[test]
    fn invalid_seal_blocks_save_and_leaves_file_untouched() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut data = defaults();
        data.insert("zone".into(), json!(9));
        data = integrity::seal(&data);
        data.insert("aim_enabled".into(), json!(true)); // tamper a v5-covered key
        let original = serde_json::to_vec_pretty(&data).unwrap();
        fs::write(&path, &original).unwrap();

        let mut cfg = load(&path, &mut |_| {});
        assert!(cfg.source_ok, "tampered JSON is still readable");
        assert!(
            !cfg.seal_ok,
            "the loaded seal must be remembered as invalid"
        );
        assert!(!integrity::check(&cfg.data).0);
        cfg.set("zone", json!(7));
        let error = cfg.save().unwrap_err();
        assert!(matches!(&error, ConfigError::Invalid(_)), "{error:?}");
        assert!(error.to_string().contains("--seal-config"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), original, "save wrote the file");
        assert!(
            !PathBuf::from(format!("{}.bak", path.display())).exists(),
            "save must not create a backup either"
        );
        assert!(!cfg.seal_ok);
    }

    #[test]
    fn valid_v4_profile_is_upgraded_to_v5_on_save() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut data = defaults();
        data.insert(
            integrity::SEAL_FIELD.into(),
            json!("v4:cd36ca8d6fe5b205c717c955f05eeea3a0ef959bc08f7a1890841c1911df2a65"),
        );
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();

        let mut cfg = load(&path, &mut |_| {});
        assert!(cfg.source_ok);
        assert!(cfg.seal_ok, "a valid v4 seal is accepted");
        assert!(integrity::check(&cfg.data).0);
        cfg.save().unwrap();

        let on_disk = decode_config(&fs::read(&path).unwrap(), false).unwrap();
        let seal = on_disk[integrity::SEAL_FIELD].as_str().unwrap();
        assert!(seal.starts_with("v5:"), "{seal}");
        assert!(integrity::check(&on_disk).0);
        let again = load(&path, &mut |_| {});
        assert!(again.seal_ok);
    }

    #[test]
    fn unsealed_profile_stays_unsealed_on_save() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::from_defaults(path.clone());
        assert!(cfg.seal_ok, "unsealed profiles are allowed");
        assert!(!cfg.data.contains_key(integrity::SEAL_FIELD));
        cfg.set("aim_enabled", json!(true));
        cfg.save().unwrap();
        let on_disk = decode_config(&fs::read(&path).unwrap(), false).unwrap();
        assert!(!on_disk.contains_key(integrity::SEAL_FIELD));
        assert_eq!(on_disk["aim_enabled"], true);
        assert!(cfg.seal_ok);
    }

    #[test]
    fn seal_ok_tracks_the_seal_in_constructors() {
        let base = defaults();
        assert!(Config::new("x", base.clone()).seal_ok);
        let mut sealed = integrity::seal(&base);
        assert!(Config::new("x", sealed.clone()).seal_ok);
        sealed.insert("aim_speed".into(), json!(2.0));
        assert!(!Config::new("x", sealed).seal_ok);
    }

    #[test]
    fn update_profile_field_preserves_seal() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut data = defaults();
        data = integrity::seal(&data);
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        update_profile_field(&path, "zone", json!(12)).unwrap();
        let on_disk = decode_config(&fs::read(&path).unwrap(), false).unwrap();
        assert_eq!(on_disk["zone"], 12);
        assert!(integrity::check(&on_disk).0);
        assert!(update_profile_field(&path, "not_a_setting", json!(1)).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn protect_profile_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        let data = defaults();
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        protect_profile(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(is_protected(&bytes));
        let raw_text = String::from_utf8(bytes.clone()).unwrap();
        assert!(!raw_text.contains("\"auth_key\":"));
        let loaded = load(&path, &mut |_| {});
        assert!(loaded.source_ok);
        assert!(loaded.protected);
        assert_eq!(loaded.auth_key(), DEFAULT_AUTH_KEY);
    }

    #[cfg(windows)]
    #[test]
    fn protected_mode_survives_corrupt_primary_fallback() {
        // F-01 regression: a protected .bak selected after a corrupt primary
        // must never cause the next save to write auth_key in clear text.
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, serde_json::to_vec(&defaults()).unwrap()).unwrap();
        protect_profile(&path).unwrap();
        let protected_backup = fs::read(&path).unwrap();
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        fs::write(&bak, &protected_backup).unwrap();
        fs::write(&path, b"{broken").unwrap();

        let mut cfg = load(&path, &mut |_| {});
        assert!(!cfg.source_ok, "the corrupt primary is a restricted source");
        assert!(cfg.protected, "DPAPI mode comes from the loaded backup");
        assert!(
            cfg.seal_ok,
            "a valid backup seal is trusted even though source_ok is false"
        );
        assert_eq!(cfg.auth_key(), DEFAULT_AUTH_KEY);
        cfg.set("zone", json!(7));
        cfg.save().unwrap();

        let bytes = fs::read(&path).unwrap();
        assert!(
            is_protected(&bytes),
            "protection must not downgrade to clear text"
        );
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("\"auth_key\":"),
            "plaintext key leaked: {text}"
        );
        let again = decode_config(&bytes, false).unwrap();
        assert_eq!(again["zone"], 7);
        let seal = again[integrity::SEAL_FIELD].as_str().unwrap();
        assert!(seal.starts_with("v5:"), "save must upgrade to v5: {seal}");
        assert!(integrity::check(&again).0);
        let reloaded = load(&path, &mut |_| {});
        assert!(reloaded.source_ok && reloaded.seal_ok && reloaded.protected);
        assert_eq!(reloaded.get_i64("zone"), Some(7));
    }
}
