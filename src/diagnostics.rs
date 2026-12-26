//! Bounded runtime measurements and an explicit, local report export.
//!
//! Rust port of core/diagnostics.py. Report JSON field names, text layout and
//! comparison thresholds follow the Python 3.1.11 implementation so old
//! reports remain readable and other tools can consume the new ones.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use regex::Regex;
use serde_json::{json, Map, Value};

/// Number of measurements retained per stage.
pub const SAMPLE_LIMIT: usize = 256;
/// Age of events visible in the live timeline and saved report.
pub const EVENT_WINDOW_S: f64 = 60.0;
/// Report kind marker stored in the JSON export.
pub const REPORT_KIND: &str = "pupue-diagnostics";
/// Current report schema version.
pub const REPORT_SCHEMA_VERSION: i64 = 1;

const EVENT_LIMIT: usize = 256;
const REPORT_MAX_BYTES: usize = 65536;
const REPORT_NAME: &str = r"^pupue-\d{8}-\d{6}-\d{6}$";
const REPORT_LINE: &str = r"^p50 (\d{1,9}\.\d{2}) ms · p95 (\d{1,9}\.\d{2}) ms(?: · p99 \d{1,9}\.\d{2} ms)? · n=(\d{1,6})$";

/// Stage identifiers and their display labels, in report order.
pub const STAGES: &[(&str, &str)] = &[
    ("capture", "Screen capture"),
    ("frame_gap", "Frame interval"),
    ("detect", "Colour detection"),
    ("notify", "Board notify"),
    ("click", "Click path"),
    ("usb", "USB status RTT"),
    ("usb_poll", "USB poll delay"),
];

const RESET_CAUSES: [&str; 5] = ["Power-on", "External reset", "Brownout", "Watchdog", "JTAG"];

const TOPOLOGIES: [(&str, &str); 3] = [
    ("capture-only", "Capture only"),
    ("usb-host", "USB Host Shield"),
    ("usb-direct", "Windows Raw Input"),
];

const CONDITION_LABELS: [(&str, &str); 5] = [
    ("topology", "Connection"),
    ("firmware", "Board firmware"),
    ("protocol", "USB protocol"),
    ("configured_polling_hz", "Mouse poll set"),
    ("capture_poll_ms", "Capture poll set"),
];

const CONDITION_UNITS: [(&str, &str); 2] = [
    ("configured_polling_hz", " Hz (configured)"),
    ("capture_poll_ms", " ms (configured)"),
];

const QUALITY_FIELDS: [&str; 8] = [
    "replies",
    "late_replies",
    "timeouts",
    "sync_timeouts",
    "io_errors",
    "reconnect_attempts",
    "consecutive_misses",
    "last_reply_age_s",
];

const RESOURCE_FIELDS: [&str; 5] = [
    "flash_bytes",
    "static_ram_bytes",
    "min_free_ram_bytes",
    "malformed_reports",
    "host_timeouts",
];

const MOUSE_FIELDS: [&str; 6] = [
    "mouse_vid",
    "mouse_pid",
    "mouse_poll_ms",
    "mouse_report_len",
    "mouse_last_len",
    "mouse_format",
];

const FRAME_HEALTH_FIELDS: [&str; 13] = [
    "gaps_over_100ms",
    "max_gap_ms",
    "stalls",
    "reopens",
    "switches",
    "fallback_failures",
    "fallback_timeouts",
    "diagnosis",
    "capture_limited",
    "limited_frames",
    "slow_stage",
    "slow_ms",
    "slow_counts",
];

/// Keep diagnostics machine-readable even for an older or untrusted journal.
/// Copy only known scalar measurements. In particular, do not forward raw
/// device errors, filenames, custom labels or nested values under familiar keys.
pub(crate) fn measurements(source: &Value, fields: &[&str]) -> Map<String, Value> {
    fields
        .iter()
        .filter_map(|&name| {
            let value = source.get(name)?;
            (value.is_number() || value.is_boolean() || value.is_null())
                .then(|| (name.to_owned(), value.clone()))
        })
        .collect()
}

fn object_or_null(fields: Map<String, Value>) -> Value {
    if fields.is_empty() {
        Value::Null
    } else {
        Value::Object(fields)
    }
}

pub(crate) fn aim_metrics(source: &Value) -> Value {
    let mut fields = measurements(
        source,
        &[
            "frames",
            "targets",
            "moves_sent",
            "saturated",
            "enabled",
            "motion_armed",
            "has_target",
            "has_error",
        ],
    );
    if let Some(error) = source.get("last_error") {
        fields.insert(
            "has_error".into(),
            json!(error.as_str().is_some_and(|s| !s.is_empty())),
        );
    }
    object_or_null(fields)
}

/// One diagnostics projection shared by the console, the UI and support export.
pub fn session_metrics(source: &Value) -> Value {
    let frame = &source["frame_health"];
    let mut health = measurements(frame, &FRAME_HEALTH_FIELDS);
    health.extend(measurements(
        frame,
        &[
            "frames",
            "errors",
            "duration_s",
            "fps_limit",
            "frames_per_s",
            "last_frame_ms",
            "recent_gap_p99_ms",
            "intervals",
            "over_60hz_budget",
            "over_120hz_budget",
            "gap_p50_ms",
            "gap_p95_ms",
            "gap_p99_ms",
            "ok",
        ],
    ));
    if let Some(stage) = frame["slow_stage"]
        .as_str()
        .filter(|v| crate::trend::STAGES.contains(v))
    {
        health.insert("slow_stage".into(), json!(stage));
    }
    if let Some(diagnosis) = frame["diagnosis"].as_str().filter(|v| {
        matches!(
            *v,
            "paused"
                | "capture off"
                | "reopening display"
                | "healthy"
                | "waiting for frame"
                | "slow capture"
                | "slow detector"
                | "delay before capture"
                | "delay between ticks"
        )
    }) {
        health.insert("diagnosis".into(), json!(diagnosis));
    }
    if let Some("gdi") = frame["backend"].as_str() {
        health.insert("backend".into(), json!("gdi"));
    }
    let slow = measurements(&frame["slow_counts"], &crate::trend::STAGES);
    if !slow.is_empty() {
        health.insert("slow_counts".into(), Value::Object(slow));
    }
    let mut quality = measurements(&source["quality"], &QUALITY_FIELDS);
    // Older versions reported zero when the board was offline, even if it
    // had never answered. Do not turn that sentinel into a fresh reply.
    if !quality.is_empty()
        && (source["conditions"]["topology"] == "capture-only"
            || source["controller_tone"] == "warn"
            || (source["quality"]["replies"] == 0
                && source["quality"]["last_reply_age_s"].as_f64() == Some(0.0)))
    {
        quality.insert("last_reply_age_s".into(), Value::Null);
    }
    json!({
        "frame_health": object_or_null(health),
        "quality": object_or_null(quality),
        "aim": aim_metrics(&source["aim"]),
    })
}

/// Stable commands and codes are separate from translated UI strings.
pub(crate) fn issue(code: &str, title: &str, severity: &str, action: &str, count: u64) -> Value {
    let action_label = match action {
        "restore_profile" => "Восстановить профиль",
        "review_profile" => "Проверить настройки",
        "check_installation" => "Проверить установку",
        "view_sessions" => "Открыть сеансы",
        "reconnect" => "Переподключить",
        "check_connection" => "Проверить подключение",
        "review_capture" => "Проверить захват",
        _ => "Повторить",
    };
    json!({"code":code, "title":title, "severity":severity, "action":action,
           "action_label":action_label, "count":count})
}

/// One entry per condition with the number of occurrences. Reconstruct the
/// same notices from a previous journal entry after the toast has expired.
pub(crate) fn session_issues(source: &Value, readings: &Value) -> Vec<Value> {
    let mut issues = Vec::new();
    for (field, problem, title, action) in [
        (
            "consecutive_misses",
            "device.no_reply",
            "Нет ответа платы",
            "reconnect",
        ),
        (
            "timeouts",
            "device.timeouts",
            "Превышено время ожидания ответа",
            "check_connection",
        ),
        (
            "io_errors",
            "device.io_error",
            "Ошибки связи с платой",
            "check_connection",
        ),
    ] {
        if let Some(count) = readings["quality"][field].as_u64().filter(|n| *n > 0) {
            issues.push(issue(problem, title, "warning", action, count));
        }
    }
    let errors = source["errors"]
        .as_u64()
        .or_else(|| readings["frame_health"]["errors"].as_u64())
        .unwrap_or_default();
    if errors > 0 {
        issues.push(issue(
            "capture.errors",
            "Ошибки захвата экрана",
            "warning",
            "review_capture",
            errors,
        ));
    }
    if readings["aim"]["has_error"] == true {
        issues.push(issue(
            "aim.capture_error",
            "Ошибка захвата области наведения",
            "warning",
            "review_capture",
            1,
        ));
    }
    issues
}

const BUNDLED_IMAGE_FIELDS: [&str; 7] = [
    "short_id",
    "application_sha256",
    "hex_sha256",
    "firmware",
    "protocol",
    "flash_bytes",
    "static_ram_bytes",
];

/// Controller-health extension fields copied into the report (hardware_lab.EXTENDED).
const CONTROLLER_EXTENDED: [&str; 20] = [
    "safe_boot",
    "eeprom_fault",
    "host_recovery_pending",
    "crash_streak",
    "recovery_attempts",
    "journal_seq",
    "policy_commits",
    "fault_history",
    "quick_edges",
    "long_holds",
    "manual_mouse_only",
    "descriptor_known",
    "descriptor_fallback",
    "last_poll_code",
    "poll_errors",
    "learning_reports",
    "other_reports",
    "policy_reports",
    "usb_wakeups",
    "movement_overflows",
];

const PERFORMANCE_PHASES: [(&str, &str); 9] = [
    ("startup", "запуск"),
    ("environment", "проверка дисплея"),
    ("USB", "связь с платой"),
    ("capture", "захват экрана"),
    ("detector", "обработка кадра"),
    ("status", "обновление статуса"),
    ("dashboard", "подготовка панели"),
    ("console", "ввод терминала"),
    ("other", "ожидание цикла"),
];

/// A display row: label, text and an optional semantic tone.
pub type Row = (String, String, Option<&'static str>);

/// A set of whitelisted, comparable run conditions (JSON object).
pub type Conditions = Map<String, Value>;

/// Nearest-rank measurement summary for one stage.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub samples: u32,
    pub p50: f64,
    pub p95: f64,
    pub p99: Option<f64>,
}

/// Stage summaries keyed by stage name, in display order.
pub type SummaryMap = Vec<(String, Summary)>;

/// One chronological latency point, read from a saved report.
#[derive(Debug, Clone, PartialEq)]
pub struct TrendPoint {
    pub saved_at: DateTime<Utc>,
    pub samples: u32,
    pub p50: f64,
    pub p95: f64,
}

/// A parsed diagnostics report (text or JSON).
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedReport {
    pub saved_at: DateTime<Utc>,
    pub samples: SummaryMap,
    pub conditions: Conditions,
}

/// Display label for a stage key.
pub fn stage_label(stage: &str) -> Option<&'static str> {
    STAGES
        .iter()
        .find(|(key, _)| *key == stage)
        .map(|(_, label)| *label)
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().map(|n| n != 0.0).unwrap_or(true),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn text_or_empty(value: Option<&Value>) -> String {
    value.map(value_text).unwrap_or_default()
}

fn count_text(snapshot: &Value, key: &str) -> String {
    match snapshot.get(key) {
        Some(value) if !value.is_null() => value_text(value),
        _ => "0".to_string(),
    }
}

fn static_tone(value: &Value) -> Option<&'static str> {
    match value.as_str() {
        Some("good") => Some("good"),
        Some("warn") => Some("warn"),
        Some("muted") => Some("muted"),
        Some("brand") => Some("brand"),
        Some("error") => Some("error"),
        _ => None,
    }
}

fn strict_u16(value: &Value) -> Option<u16> {
    let number = value.as_i64()?;
    if (0..=65535).contains(&number) {
        Some(number as u16)
    } else {
        None
    }
}

fn fmt2(number: f64) -> String {
    format!("{:.2}", number).replace('.', ",")
}

// ---------------------------------------------------------------------------
// Timeline
// ---------------------------------------------------------------------------

/// Recent local state changes, bounded to 256 entries and a 60 second window.
#[derive(Debug, Clone)]
pub struct Timeline {
    events: VecDeque<(f64, String)>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
    pub fn new() -> Self {
        Self {
            events: VecDeque::with_capacity(EVENT_LIMIT),
        }
    }

    /// Record a label, collapsing adjacent duplicates within one second.
    pub fn record(&mut self, now: f64, label: impl Into<String>) {
        let label = label.into();
        if let Some((last_now, last_label)) = self.events.back() {
            if *last_label == label && now - *last_now < 1.0 {
                return;
            }
        }
        if self.events.len() >= EVENT_LIMIT {
            self.events.pop_front();
        }
        self.events.push_back((now, label));
    }

    /// Events with their age in seconds, oldest first, inside the 60 second window.
    pub fn recent(&self, now: f64) -> Vec<(f64, String)> {
        self.events
            .iter()
            .filter_map(|(mark, label)| {
                let age = now - *mark;
                if (0.0..=EVENT_WINDOW_S).contains(&age) {
                    Some((age, label.clone()))
                } else {
                    None
                }
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Measurements
// ---------------------------------------------------------------------------

/// Bounded per-stage latency samples with nearest-rank percentiles.
#[derive(Debug, Clone)]
pub struct Measurements {
    samples: Vec<(String, VecDeque<f64>)>,
}

impl Default for Measurements {
    fn default() -> Self {
        Self::new()
    }
}

impl Measurements {
    pub fn new() -> Self {
        Self {
            samples: STAGES
                .iter()
                .map(|(stage, _)| ((*stage).to_string(), VecDeque::with_capacity(SAMPLE_LIMIT)))
                .collect(),
        }
    }

    fn push(stage: &mut VecDeque<f64>, value: f64) {
        if value.is_finite() && value >= 0.0 {
            if stage.len() >= SAMPLE_LIMIT {
                stage.pop_front();
            }
            stage.push_back(value);
        }
    }

    /// Record one nonnegative finite duration in milliseconds.
    pub fn observe(&mut self, stage: &str, duration_ms: f64) {
        if let Some((_, values)) = self.samples.iter_mut().find(|(name, _)| name == stage) {
            Self::push(values, duration_ms);
        }
    }

    /// Publish a completed frame in one step, including the first frame.
    pub fn observe_frame(&mut self, capture_ms: f64, detect_ms: f64, gap_ms: Option<f64>) {
        for (stage, value) in [
            ("capture", Some(capture_ms)),
            ("detect", Some(detect_ms)),
            ("frame_gap", gap_ms),
        ] {
            if let Some(value) = value {
                if let Some((_, values)) = self.samples.iter_mut().find(|(name, _)| name == stage) {
                    Self::push(values, value);
                }
            }
        }
    }

    /// Record elapsed milliseconds from an Instant.
    pub fn elapsed(&mut self, stage: &str, started: Instant) {
        self.observe(stage, started.elapsed().as_secs_f64() * 1000.0);
    }

    /// The newest samples for a stage (at most 256 and at most limit).
    pub fn series(&self, stage: &str, limit: usize) -> Vec<f64> {
        let size = SAMPLE_LIMIT.min(limit);
        if size == 0 {
            return Vec::new();
        }
        match self.samples.iter().find(|(name, _)| name == stage) {
            Some((_, values)) => {
                let skip = values.len().saturating_sub(size);
                values.iter().skip(skip).copied().collect()
            }
            None => Vec::new(),
        }
    }

    /// Nearest-rank p50/p95 (and optional p99) for every stage with samples.
    pub fn summary(&self, include_p99: bool) -> SummaryMap {
        let mut result = Vec::new();
        for (stage, values) in &self.samples {
            if values.is_empty() {
                continue;
            }
            let mut ranked: Vec<f64> = values.iter().copied().collect();
            ranked.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let n = ranked.len();
            let at = |level: f64| -> f64 {
                let index = ((level * n as f64).ceil() as usize)
                    .saturating_sub(1)
                    .min(n - 1);
                ranked[index]
            };
            result.push((
                stage.clone(),
                Summary {
                    samples: n as u32,
                    p50: at(0.50),
                    p95: at(0.95),
                    p99: if include_p99 { Some(at(0.99)) } else { None },
                },
            ));
        }
        result
    }
}

impl crate::capture::FrameMeasurements for Measurements {
    fn observe_frame(&mut self, capture_ms: f64, detect_ms: f64, gap_ms: Option<f64>) {
        Measurements::observe_frame(self, capture_ms, detect_ms, gap_ms);
    }

    fn observe(&mut self, stage: &str, duration_ms: f64) {
        Measurements::observe(self, stage, duration_ms);
    }

    fn series(&self, stage: &str, limit: usize) -> Vec<f64> {
        Measurements::series(self, stage, limit)
    }

    fn summary(&self, include_p99: bool) -> Value {
        summary_json(&Measurements::summary(self, include_p99))
    }
}

/// Serialize a summary map with the exact report measurement field names.
pub fn summary_json(summary: &SummaryMap) -> Value {
    let mut map = Map::new();
    for (stage, entry) in summary {
        let mut fields = Map::new();
        fields.insert("samples".into(), json!(entry.samples));
        fields.insert("p50_ms".into(), json!(entry.p50));
        fields.insert("p95_ms".into(), json!(entry.p95));
        if let Some(p99) = entry.p99 {
            fields.insert("p99_ms".into(), json!(p99));
        }
        map.insert(stage.clone(), Value::Object(fields));
    }
    Value::Object(map)
}

fn find_summary<'a>(summary: &'a SummaryMap, stage: &str) -> Option<&'a Summary> {
    summary
        .iter()
        .find(|(name, _)| name == stage)
        .map(|(_, entry)| entry)
}

// ---------------------------------------------------------------------------
// Availability
// ---------------------------------------------------------------------------

/// Tracks the last successful observation of each local component.
/// `(sampled_at, reports, dropped, mouse_disconnects, usb_disconnects)`.
type MouseSample = (f64, u16, u16, Option<Value>, Option<Value>);

#[derive(Debug, Clone, Default)]
pub struct Availability {
    frame_at: Option<f64>,
    board_at: Option<f64>,
    mouse_at: Option<f64>,
    board_connected: Option<bool>,
    mouse_connected: Option<bool>,
    mouse_sample: Option<MouseSample>,
}

impl Availability {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn frame(&mut self, now: f64) {
        self.frame_at = Some(now);
    }

    pub fn board_lost(&mut self) {
        self.board_connected = Some(false);
        self.mouse_connected = Some(false);
        self.mouse_sample = None;
    }

    /// Consume one board status reply. Only physical evidence (or accepted
    /// report deltas) marks the mouse as available.
    pub fn board_reply(&mut self, now: f64, stats: &Value) {
        self.board_at = Some(now);
        self.board_connected = Some(true);
        self.mouse_connected = stats.get("mouse_ready").and_then(Value::as_bool);
        if self.mouse_connected == Some(false) {
            self.mouse_sample = None;
            return;
        }
        if stats.get("physical_recent") == Some(&Value::Bool(true)) {
            self.mouse_at = Some(now);
        }
        let previous = self.mouse_sample.clone();
        let reports = stats.get("reports").and_then(strict_u16);
        let dropped = stats.get("dropped").and_then(strict_u16);
        let (Some(reports), Some(dropped)) = (reports, dropped) else {
            self.mouse_sample = None;
            return;
        };
        let mouse_disconnects = stats.get("mouse_disconnects").cloned();
        let usb_disconnects = stats.get("usb_disconnects").cloned();
        self.mouse_sample = Some((now, reports, dropped, mouse_disconnects, usb_disconnects));
        let Some((previous_at, previous_reports, previous_dropped, previous_mouse, previous_usb)) =
            previous
        else {
            return;
        };
        let Some((_, _, _, current_mouse, current_usb)) = &self.mouse_sample else {
            return;
        };
        if (previous_mouse.as_ref(), previous_usb.as_ref())
            != (current_mouse.as_ref(), current_usb.as_ref())
        {
            return;
        }
        let age = now - previous_at;
        let total = reports.wrapping_sub(previous_reports);
        let lost = dropped.wrapping_sub(previous_dropped);
        if age > 0.0 && age <= 2.0 && lost < total && f64::from(total) <= age * 10_000.0 {
            self.mouse_at = Some(now);
        }
    }

    /// Current ages (2 decimal places) and connection flags.
    pub fn snapshot(&self, now: f64) -> Value {
        fn age(now: f64, value: Option<f64>) -> Value {
            match value {
                Some(at) => json!((((now - at).max(0.0)) * 100.0).round() / 100.0),
                None => Value::Null,
            }
        }
        let mut out = Map::new();
        out.insert("frame_age_s".into(), age(now, self.frame_at));
        out.insert("board_age_s".into(), age(now, self.board_at));
        out.insert("mouse_age_s".into(), age(now, self.mouse_at));
        out.insert("board_connected".into(), json!(self.board_connected));
        out.insert("mouse_connected".into(), json!(self.mouse_connected));
        Value::Object(out)
    }
}

fn optional_f64(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

fn optional_bool(value: Option<&Value>) -> Option<bool> {
    value.and_then(Value::as_bool)
}

/// Rows describing the last frame, board reply and mouse report.
pub fn availability_rows(availability: &Value) -> Vec<Row> {
    fn describe(
        age: Option<f64>,
        connected: Option<bool>,
        idle: bool,
    ) -> (String, Option<&'static str>) {
        let elapsed = match age {
            None => "No sample yet".to_string(),
            Some(value) if value < 1.0 => "<1 s ago".to_string(),
            Some(value) => format!("{:.0} s ago", value),
        };
        if connected == Some(false) {
            return (format!("Disconnected · {}", elapsed), Some("warn"));
        }
        let tone = if age.is_none() || idle {
            Some("muted")
        } else if age.unwrap_or(0.0) < 3.0 {
            Some("good")
        } else {
            Some("warn")
        };
        (elapsed, tone)
    }
    let frame_age = optional_f64(availability.get("frame_age_s"));
    let board_age = optional_f64(availability.get("board_age_s"));
    let mouse_age = optional_f64(availability.get("mouse_age_s"));
    let board_connected = optional_bool(availability.get("board_connected"));
    let mouse_connected = optional_bool(availability.get("mouse_connected"));
    let (frame_text, frame_tone) = describe(frame_age, None, false);
    let (board_text, board_tone) = describe(board_age, board_connected, false);
    let (mouse_text, mouse_tone) = describe(mouse_age, mouse_connected, true);
    vec![
        ("Last frame".to_string(), frame_text, frame_tone),
        ("Last board reply".to_string(), board_text, board_tone),
        ("Last mouse report".to_string(), mouse_text, mouse_tone),
    ]
}

// ---------------------------------------------------------------------------
// Run conditions
// ---------------------------------------------------------------------------

fn condition_unit(name: &str) -> &'static str {
    CONDITION_UNITS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, unit)| *unit)
        .unwrap_or("")
}

fn topology_label(mode: &str) -> Option<&'static str> {
    TOPOLOGIES
        .iter()
        .find(|(key, _)| *key == mode)
        .map(|(_, label)| *label)
}

fn topology_mode(label: &str) -> Option<&'static str> {
    TOPOLOGIES
        .iter()
        .find(|(_, text)| *text == label)
        .map(|(key, _)| *key)
}

/// Keep only comparable, non-identifying run settings and received board versions.
pub fn report_conditions(
    topology: Option<&str>,
    firmware: Option<i64>,
    protocol: Option<i64>,
    configured_polling_hz: Option<i64>,
    capture_poll_ms: Option<i64>,
) -> Conditions {
    let mut conditions = Map::new();
    if let Some(mode) = topology {
        if topology_label(mode).is_some() {
            conditions.insert("topology".into(), json!(mode));
        }
    }
    for (name, value, limit) in [
        ("firmware", firmware, 255i64),
        ("protocol", protocol, 255),
        ("configured_polling_hz", configured_polling_hz, 10_000),
        ("capture_poll_ms", capture_poll_ms, 60_000),
    ] {
        if let Some(value) = value {
            if (1..=limit).contains(&value) {
                conditions.insert(name.into(), json!(value));
            }
        }
    }
    conditions
}

/// Project an arbitrary JSON value through the conditions whitelist.
pub fn normalize_conditions(value: Option<&Value>) -> Conditions {
    let Some(Value::Object(map)) = value else {
        return Map::new();
    };
    let int = |key: &str| map.get(key).and_then(Value::as_i64);
    report_conditions(
        map.get("topology").and_then(Value::as_str),
        int("firmware"),
        int("protocol"),
        int("configured_polling_hz"),
        int("capture_poll_ms"),
    )
}

/// Display rows for the recorded run conditions.
pub fn condition_rows(conditions: &Conditions) -> Vec<Row> {
    let mut result = Vec::new();
    for (name, label) in CONDITION_LABELS {
        let Some(value) = conditions.get(name) else {
            continue;
        };
        let text = if name == "topology" {
            let Some(mode) = value.as_str() else { continue };
            let Some(text) = topology_label(mode) else {
                continue;
            };
            text.to_string()
        } else {
            format!("{}{}", value_text(value), condition_unit(name))
        };
        result.push((label.to_string(), text, None));
    }
    result
}

/// Warnings for comparing two runs recorded under possibly different settings.
pub fn condition_warnings(
    before: &Conditions,
    after: &Conditions,
    compare_topology: bool,
) -> Vec<Row> {
    if before.is_empty() || after.is_empty() {
        return vec![(
            "Run conditions".to_string(),
            "One or both recordings have no condition tags.".to_string(),
            Some("warn"),
        )];
    }
    let mut result = Vec::new();
    if compare_topology && before.get("topology") != after.get("topology") {
        result.push((
            "Run conditions".to_string(),
            "Connection modes differ or are incomplete.".to_string(),
            Some("warn"),
        ));
    }
    for (name, label) in CONDITION_LABELS {
        if name == "topology" {
            continue;
        }
        let (Some(left), Some(right)) = (before.get(name), after.get(name)) else {
            continue;
        };
        if left != right {
            let unit = condition_unit(name).split(" (").next().unwrap_or("");
            result.push((
                label.to_string(),
                format!(
                    "Values differ · {}{} / {}{}",
                    value_text(left),
                    unit,
                    value_text(right),
                    unit
                ),
                Some("warn"),
            ));
        }
    }
    let is_mouse = |conditions: &Conditions| {
        matches!(
            conditions.get("topology").and_then(Value::as_str),
            Some("usb-host" | "usb-direct")
        )
    };
    if (is_mouse(before) || is_mouse(after))
        && (!before.contains_key("configured_polling_hz")
            || !after.contains_key("configured_polling_hz"))
    {
        result.push((
            "Mouse poll set".to_string(),
            "Configured rate was not recorded for both runs.".to_string(),
            Some("warn"),
        ));
    }
    result
}

// ---------------------------------------------------------------------------
// Display-only helpers (also the source of the report status map)
// ---------------------------------------------------------------------------

fn sizes(value: &Value) -> BTreeMap<&'static str, i64> {
    let mut out = BTreeMap::new();
    if !value.is_object() {
        return out;
    }
    let limits: [(&'static str, i64); 2] = [
        ("flash_bytes", crate::image_info::FLASH_LIMIT as i64),
        (
            "static_ram_bytes",
            crate::image_info::STATIC_RAM_LIMIT as i64,
        ),
    ];
    for (key, limit) in limits {
        if let Some(number) = value.get(key).and_then(Value::as_i64) {
            if number > 0 && number <= limit {
                out.insert(key, number);
            }
        }
    }
    out
}

fn resource_comparison_value(image: &Value, observation: &Value) -> &'static str {
    let expected = sizes(image);
    let observed = sizes(observation);
    if expected.keys().any(|key| {
        observed
            .get(key)
            .is_some_and(|value| value != &expected[key])
    }) {
        return "mismatch";
    }
    if !observed.is_empty() && expected.len() == 2 && observed.len() == 2 {
        "match"
    } else {
        "unavailable"
    }
}

fn board_build_value(post: &Value) -> Option<i64> {
    let number = post.get("build")?.as_i64()?;
    if (0..=65535).contains(&number) {
        Some(number)
    } else {
        None
    }
}

fn image_board_rows(image: Option<&Value>, observation: &Value, post: Option<&Value>) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(post) = post {
        if let Some(build) = board_build_value(post) {
            rows.push((
                "Сборка платы".to_string(),
                format!("{} · номер может повторяться", build),
                Some("muted"),
            ));
        }
    }
    if let Some(image) = image {
        match resource_comparison_value(image, observation) {
            "mismatch" => rows.push((
                "Память платы".to_string(),
                "Размеры отличаются от образа в Pupue".to_string(),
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

const CONTROLLER_EVENTS: [(i64, &str); 6] = [
    (1, "watchdog"),
    (2, "brownout"),
    (3, "USB init"),
    (4, "USB state"),
    (5, "USB restart"),
    (6, "safe boot"),
];

fn controller_rows(post: &Value) -> Vec<Row> {
    if !truthy(Some(post)) || post.get("safe_boot").is_none() {
        return Vec::new();
    }
    let flag = |key: &str| truthy(post.get(key));
    let number = |key: &str| post.get(key).and_then(Value::as_i64).unwrap_or(0);
    let safe_boot = flag("safe_boot");
    let crash_streak = number("crash_streak");
    let recovery_attempts = number("recovery_attempts");
    let eeprom_fault = flag("eeprom_fault");
    let policy_commits = number("policy_commits");
    let history = post
        .get("fault_history")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let code = item.as_i64().unwrap_or(-1);
                    CONTROLLER_EVENTS
                        .iter()
                        .find(|(key, _)| *key == code)
                        .map(|(_, name)| *name)
                        .unwrap_or("?")
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let mut rows: Vec<Row> = vec![
        (
            "Режим платы".to_string(),
            if safe_boot {
                "Только мышь"
            } else {
                "Обычный"
            }
            .to_string(),
            Some(if safe_boot { "warn" } else { "good" }),
        ),
        (
            "Сбои запуска".to_string(),
            crash_streak.to_string(),
            if crash_streak != 0 {
                Some("warn")
            } else {
                None
            },
        ),
        (
            "Восстановление USB".to_string(),
            recovery_attempts.to_string(),
            if flag("host_recovery_pending") {
                Some("warn")
            } else {
                None
            },
        ),
        (
            "EEPROM".to_string(),
            if eeprom_fault {
                "Ошибка записи".to_string()
            } else {
                format!("{} записей настроек с запуска", policy_commits)
            },
            if eeprom_fault { Some("warn") } else { None },
        ),
        (
            "Журнал платы".to_string(),
            if history.is_empty() {
                "Пусто".to_string()
            } else {
                history
            },
            None,
        ),
        (
            "Кнопки".to_string(),
            format!(
                "≤5 мс · {}   ≥2 с · {}",
                number("quick_edges"),
                number("long_holds")
            ),
            None,
        ),
    ];
    if post.get("poll_errors").is_some() {
        let poll_errors = number("poll_errors");
        rows.push((
            "Формат мыши".to_string(),
            if flag("descriptor_known") {
                "По дескриптору".to_string()
            } else if flag("descriptor_fallback") {
                "По отчётам или ручной настройке".to_string()
            } else {
                "По отчётам".to_string()
            },
            None,
        ));
        rows.push((
            "Опрос Shield".to_string(),
            format!(
                "Сбоев {} · код {:02X} · пробуждений {}",
                poll_errors,
                number("last_poll_code"),
                number("usb_wakeups")
            ),
            if poll_errors != 0 { Some("warn") } else { None },
        ));
        rows.push((
            "Пропущено".to_string(),
            format!(
                "Обучение {} · другой ID/размер {} · профиль {}",
                number("learning_reports"),
                number("other_reports"),
                number("policy_reports")
            ),
            None,
        ));
        rows.push((
            "Защита буфера".to_string(),
            format!("Досрочных отправок {}", number("movement_overflows")),
            None,
        ));
    }
    rows
}

fn performance_rows(data: &Value, brief: bool) -> Vec<Row> {
    if !truthy(Some(data)) {
        return Vec::new();
    }
    let mut result = Vec::new();
    let cpu = data.get("cpu").and_then(Value::as_object);
    let memory = data.get("memory").and_then(Value::as_object);
    let number = |key: &str| data.get(key).and_then(Value::as_f64);
    if cpu.is_some_and(|map| !map.is_empty()) {
        let total = cpu
            .and_then(|map| map.get("total"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        result.push((
            "CPU · Pupue".to_string(),
            format!("{} % одного ядра", fmt2(total)),
            Some("brand"),
        ));
    } else if !brief {
        result.push((
            "CPU · Pupue".to_string(),
            "Первый замер через 5 секунд".to_string(),
            Some("muted"),
        ));
    }
    if !brief {
        if let Some(system) = data.get("system_cpu").and_then(Value::as_f64) {
            result.push((
                "CPU · весь ПК".to_string(),
                format!("{} %", fmt2(system)),
                None,
            ));
        }
    }
    if let Some(memory) = memory {
        if memory.contains_key("private_bytes") {
            let private = memory
                .get("private_bytes")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                / 1_048_576.0;
            let working = memory
                .get("working_set_bytes")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                / 1_048_576.0;
            result.push((
                "Память".to_string(),
                format!(
                    "{} МиБ выделено · {} МиБ в ОЗУ",
                    fmt2(private),
                    fmt2(working)
                ),
                None,
            ));
        }
        if let Some(handles) = memory.get("handles") {
            result.push(("Дескрипторы".to_string(), value_text(handles), None));
        }
    }
    if let Some(event) = data.get("peak_frame").filter(|value| truthy(Some(value))) {
        let late = event.get("start_late_ms").and_then(Value::as_f64);
        let detail = if truthy(event.get("interrupted")) {
            "после перерыва".to_string()
        } else if let Some(late) = late {
            format!("опоздание {} мс", fmt2(late))
        } else {
            "нет данных о старте".to_string()
        };
        result.push((
            "Пик кадра".to_string(),
            format!(
                "{} мс · чтение {} мс · {}",
                fmt2(event.get("gap_ms").and_then(Value::as_f64).unwrap_or(0.0)),
                fmt2(
                    event
                        .get("capture_ms")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                ),
                detail
            ),
            None,
        ));
    }
    if let Some(growth) = number("growth_bytes").filter(|value| *value != 0.0) {
        result.push((
            "Рост памяти".to_string(),
            format!("+{} МиБ · проверьте динамику", fmt2(growth / 1_048_576.0)),
            Some("warn"),
        ));
    }
    if let Some(growth) = data
        .get("growth_handles")
        .filter(|value| truthy(Some(value)))
    {
        result.push((
            "Рост объектов".to_string(),
            format!("+{} дескрипторов · проверьте динамику", value_text(growth)),
            Some("warn"),
        ));
    }
    if truthy(data.get("layout_slow"))
        || (!brief && number("layout_max_ms").is_some_and(|value| value != 0.0))
    {
        result.push((
            "Опрос экранов".to_string(),
            format!(
                "макс. {} мс · >100 мс × {}",
                fmt2(number("layout_max_ms").unwrap_or(0.0)),
                value_text(data.get("layout_slow").unwrap_or(&Value::Null))
            ),
            if truthy(data.get("layout_slow")) {
                Some("warn")
            } else {
                None
            },
        ));
    }
    if let Some(event) = data.get("stall").filter(|value| truthy(Some(value))) {
        let phase = event.get("phase").and_then(Value::as_str).unwrap_or("");
        let label = PERFORMANCE_PHASES
            .iter()
            .find(|(key, _)| *key == phase)
            .map(|(_, text)| *text)
            .unwrap_or("не определено");
        result.push((
            "Задержка цикла".to_string(),
            format!(
                "{} · от {} мс",
                label,
                value_text(event.get("ms").unwrap_or(&Value::Null))
            ),
            Some("warn"),
        ));
    }
    if !brief || truthy(data.get("render_slow")) || truthy(data.get("render_blocked")) {
        result.push((
            "Вывод панели".to_string(),
            format!(
                "макс. {} мс · >100 мс × {}",
                fmt2(number("render_max_ms").unwrap_or(0.0)),
                value_text(data.get("render_slow").unwrap_or(&Value::Null))
            ),
            if truthy(data.get("render_blocked")) {
                Some("warn")
            } else {
                None
            },
        ));
    }
    result
}

fn host_mouse(snapshot: &Value) -> Option<Map<String, Value>> {
    let data = snapshot.get("host_mouse")?.as_object()?;
    if data.get("mouse_ready") != Some(&Value::Bool(true)) {
        return None;
    }
    if snapshot
        .get("board")
        .and_then(|board| board.get("mouse_ready"))
        != Some(&Value::Bool(true))
    {
        return None;
    }
    for field in MOUSE_FIELDS {
        strict_u16(data.get(field)?)?;
    }
    if data.get("mouse_vid").and_then(Value::as_i64).unwrap_or(0) == 0 {
        return None;
    }
    let mut out = Map::new();
    for field in MOUSE_FIELDS {
        out.insert(field.to_string(), data.get(field)?.clone());
    }
    Some(out)
}

fn mouse_format_name(format: i64) -> &'static str {
    match format {
        1 => "XY8",
        2 => "XY8 + wheel",
        3 => "XY16 LE + wheel",
        _ => "unknown",
    }
}

fn capture_detail(stage: &str) -> &'static str {
    match stage {
        "capture" => "захват",
        "detector" | "detect" => "анализ",
        "before_capture" => "до захвата",
        "between_ticks" => "между кадрами",
        _ => "цикл",
    }
}

/// Localized capture-health rows from frame_health.
pub fn capture_rows(frame: &Value) -> Vec<Row> {
    let diagnosis = frame.get("diagnosis").and_then(Value::as_str).unwrap_or("");
    let translated = match diagnosis {
        "healthy" => "норма",
        "waiting for frame" => "ожидание",
        "paused" => "пауза",
        "capture off" => "выключен",
        "slow capture" => "медленный захват",
        "slow detector" => "медленный анализ",
        "fallback active" => "резерв",
        "reopening display" => "перезапуск",
        "capture error" => "ошибка захвата",
        "detector error" => "ошибка анализа",
        other => other,
    };
    let text = if translated.starts_with("delay ") {
        "задержка".to_string()
    } else {
        translated.to_string()
    };
    let mut result: Vec<Row> = vec![("Захват".to_string(), text, None)];
    if truthy(frame.get("capture_limited")) || truthy(frame.get("limited_frames")) {
        let state = if truthy(frame.get("capture_limited")) {
            "временно 60 FPS"
        } else {
            "обычный лимит"
        };
        result.push((
            "Нагрузка захвата".to_string(),
            format!(
                "{} · кадров при снижении {}",
                state,
                count_text(frame, "limited_frames")
            ),
            Some("muted"),
        ));
    }
    if let Some(stage) = frame.get("slow_stage").filter(|value| truthy(Some(value))) {
        let stage_text = stage.as_str().unwrap_or("");
        result.push((
            "Последняя задержка".to_string(),
            format!(
                "{} · {:.1} мс",
                capture_detail(stage_text),
                frame.get("slow_ms").and_then(Value::as_f64).unwrap_or(0.0)
            ),
            None,
        ));
    }
    if let Some(counts) = frame.get("slow_counts").and_then(Value::as_object) {
        let parts: Vec<String> = counts
            .iter()
            .filter(|(_, number)| truthy(Some(number)))
            .map(|(stage, number)| format!("{} {}", capture_detail(stage), value_text(number)))
            .collect();
        if !parts.is_empty() {
            result.push((
                "Задержки по причинам".to_string(),
                parts.join(" · "),
                Some("muted"),
            ));
        }
    }
    result
}

fn pixel_matched(pixel: &Value) -> bool {
    match pixel {
        Value::Array(items) => items
            .first()
            .map(|value| value.as_bool().unwrap_or(false))
            .unwrap_or(false),
        Value::Bool(flag) => *flag,
        Value::Object(map) => map.get("matched").and_then(Value::as_bool).unwrap_or(false),
        _ => false,
    }
}

/// A one-pixel-per-cell magnifier of the live capture zone.
pub fn zone_rows(
    sample: Option<&Value>,
    width: i64,
    height: i64,
    offset: (i64, i64),
    color: (i64, i64, i64),
    tolerance: i64,
) -> Vec<Row> {
    if !truthy(sample) {
        return vec![(
            "Зона".to_string(),
            format!("{}×{} · жду кадр", width, height),
            Some("muted"),
        )];
    }
    let sample = sample.unwrap();
    let rows = sample
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let first_len = rows
        .first()
        .and_then(Value::as_array)
        .map(|row| row.len())
        .unwrap_or(0);
    let shown_w = width.max(1).min(first_len as i64).clamp(0, 18) as usize;
    let shown_h = height.max(1).min(rows.len() as i64).clamp(0, 16) as usize;
    let left = if first_len > 0 {
        ((first_len as i64 - shown_w as i64) / 2).max(0) as usize
    } else {
        0
    };
    let top = ((rows.len() as i64 - shown_h as i64) / 2).max(0) as usize;
    let mut result: Vec<Row> = vec![
        (
            "Лупа зоны".to_string(),
            format!("{}×{} · X {:+} · Y {:+}", width, height, offset.0, offset.1),
            Some("muted"),
        ),
        (
            "Стрелки".to_string(),
            "сдвиг на 1 px · захват обновится сразу".to_string(),
            Some("muted"),
        ),
        (
            "Метка".to_string(),
            format!(
                "RGB {},{},{} · допуск {}",
                color.0, color.1, color.2, tolerance
            ),
            Some("muted"),
        ),
        (
            "Пиксели".to_string(),
            "◆ совпал · · не совпал".to_string(),
            None,
        ),
    ];
    let clip = (shown_w as i64 - if shown_w >= 3 { 2 } else { 0 }).max(1) as usize;
    for row in rows.iter().skip(top).take(shown_h) {
        let row = row.as_array();
        let mut cells = String::new();
        for x in left..(left + shown_w) {
            let matched = row
                .and_then(|items| items.get(x))
                .map(pixel_matched)
                .unwrap_or(false);
            cells.push(if matched { '◆' } else { '·' });
        }
        let line: String = cells.chars().take(clip).collect();
        let text = if shown_w >= 3 {
            format!("│{}│", line)
        } else {
            line
        };
        result.push((String::new(), text, None));
    }
    result
}

/// Board reset, USB host and resource health rows.
pub fn board_health_rows(board: &Value) -> Vec<Row> {
    let required = [
        "reset_flags",
        "usb_host_ready",
        "mouse_ready",
        "usb_disconnects",
        "mouse_disconnects",
    ];
    if board.as_object().is_none() || required.iter().any(|key| board.get(key).is_none()) {
        return Vec::new();
    }
    let flags = board
        .get("reset_flags")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let cause = RESET_CAUSES
        .iter()
        .enumerate()
        .filter(|(bit, _)| flags & (1i64 << bit) != 0)
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join(", ");
    let host = if truthy(board.get("usb_host_ready")) {
        "ready"
    } else {
        "not ready"
    };
    let mouse = if truthy(board.get("mouse_ready")) {
        "connected"
    } else {
        "absent"
    };
    let mut result: Vec<Row> = vec![
        (
            "Last reset".to_string(),
            if cause.is_empty() {
                "Unavailable through the bootloader".to_string()
            } else {
                cause
            },
            None,
        ),
        (
            "USB Host".to_string(),
            format!(
                "{} · mouse {} · losses {}/{}",
                host,
                mouse,
                value_text(board.get("usb_disconnects").unwrap_or(&Value::Null)),
                value_text(board.get("mouse_disconnects").unwrap_or(&Value::Null))
            ),
            None,
        ),
    ];
    let source = board
        .get("eeprom_source")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if (source == 2 || source == 3) && board.get("eeprom_generation").is_some() {
        result.push((
            "Board settings".to_string(),
            format!(
                "Slot {} · generation {}",
                if source == 2 { "A" } else { "B" },
                value_text(board.get("eeprom_generation").unwrap_or(&Value::Null))
            ),
            None,
        ));
    } else if source == 1 {
        result.push((
            "Board settings".to_string(),
            "Previous EEPROM format".to_string(),
            None,
        ));
    }
    let sizes: Vec<String> = [
        ("flash_bytes", "Flash"),
        ("static_ram_bytes", "Static RAM"),
        ("min_free_ram_bytes", "Min free RAM"),
    ]
    .iter()
    .filter_map(|(key, label)| {
        board
            .get(*key)
            .and_then(Value::as_i64)
            .map(|number| format!("{} {} B", label, number))
    })
    .collect();
    if !sizes.is_empty() {
        result.push(("Board resources".to_string(), sizes.join(" · "), None));
    }
    if let Some(value) = board.get("peak_stack_bytes") {
        result.push((
            "Stack sample".to_string(),
            format!("{} B · observed maximum", value_text(value)),
            None,
        ));
    }
    if board.get("malformed_reports").is_some() && board.get("host_timeouts").is_some() {
        result.push((
            "Host errors".to_string(),
            format!(
                "{} malformed reports · {} timeouts",
                value_text(board.get("malformed_reports").unwrap_or(&Value::Null)),
                value_text(board.get("host_timeouts").unwrap_or(&Value::Null))
            ),
            None,
        ));
    }
    result
}

/// The full diagnostics screen and the source of the report status map.
pub fn rows(snapshot: &Value, summary: &SummaryMap) -> Vec<Row> {
    let board = snapshot.get("board").cloned().unwrap_or(Value::Null);
    let fps = snapshot.get("fps").and_then(Value::as_f64);
    let rate = match fps {
        Some(value) => format!("{:.0}", value),
        None => "—".to_string(),
    };
    let session_tone = match snapshot.get("session_tone") {
        None => Some("brand"),
        Some(value) => static_tone(value),
    };
    let mut info: Vec<Row> = vec![
        (
            "Session".to_string(),
            text_or_empty(snapshot.get("session")),
            session_tone,
        ),
        (
            "Profile".to_string(),
            text_or_empty(snapshot.get("profile")),
            None,
        ),
        (
            "Board".to_string(),
            text_or_empty(snapshot.get("controller")),
            snapshot.get("controller_tone").and_then(static_tone),
        ),
        (
            "Capture".to_string(),
            format!(
                "{} · {} fps · {} frames · {} errors",
                text_or_empty(snapshot.get("capture")),
                rate,
                count_text(snapshot, "frames"),
                count_text(snapshot, "errors")
            ),
            None,
        ),
    ];
    if let Some(elapsed) = snapshot.get("elapsed_s").and_then(Value::as_f64) {
        let total = elapsed as i64;
        let minutes = total / 60;
        let seconds = total % 60;
        info.push((
            "Elapsed".to_string(),
            format!("{:02}:{:02}:{:02}", minutes / 60, minutes % 60, seconds),
            Some("muted"),
        ));
    }
    let frame = snapshot.get("frame_health");
    if let Some(frame) = frame {
        if truthy(Some(frame)) && frame.get("diagnosis").is_some() {
            info.extend(capture_rows(frame));
        }
    }
    let local_image = snapshot.get("bundled_image");
    if truthy(local_image) {
        if let Some(short_id) = local_image.and_then(|image| image.get("short_id")) {
            info.push((
                "Образ в Pupue".to_string(),
                format!("SHA-256 · {}", value_text(short_id)),
                Some("muted"),
            ));
        }
    }
    info.extend(image_board_rows(
        local_image.filter(|image| truthy(Some(image))),
        &board,
        snapshot.get("controller_health"),
    ));
    if let Some(post) = snapshot
        .get("controller_health")
        .filter(|value| truthy(Some(value)))
    {
        info.extend(controller_rows(post));
    }
    if let Some(frame) = frame.filter(|value| truthy(Some(value))) {
        info.push((
            "Frame health".to_string(),
            format!(
                "{} >100 ms · max {:.1} ms · {} stalls · {} reopens",
                count_text(frame, "gaps_over_100ms"),
                frame
                    .get("max_gap_ms")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
                count_text(frame, "stalls"),
                count_text(frame, "reopens")
            ),
            None,
        ));
    }
    if let Some(quality) = snapshot.get("quality").filter(|value| truthy(Some(value))) {
        let timeouts = quality.get("timeouts").and_then(Value::as_i64).unwrap_or(0)
            + quality
                .get("sync_timeouts")
                .and_then(Value::as_i64)
                .unwrap_or(0);
        let tone = if truthy(quality.get("consecutive_misses")) {
            Some("warn")
        } else {
            None
        };
        info.push((
            "USB quality".to_string(),
            format!(
                "{} replies · {} late · {} timeouts · {} I/O errors",
                count_text(quality, "replies"),
                count_text(quality, "late_replies"),
                timeouts,
                count_text(quality, "io_errors")
            ),
            tone,
        ));
        info.push((
            "USB recovery".to_string(),
            format!(
                "{} attempts · {} missed in a row",
                count_text(quality, "reconnect_attempts"),
                count_text(quality, "consecutive_misses")
            ),
            tone,
        ));
    }
    if let Some(availability) = snapshot
        .get("availability")
        .filter(|value| value.is_object())
    {
        info.extend(availability_rows(availability));
    }
    info.extend(condition_rows(&normalize_conditions(
        snapshot.get("conditions"),
    )));
    if truthy(Some(&board)) {
        let gate = if truthy(board.get("gate_held")) {
            "held"
        } else {
            "released"
        };
        info.push((
            "HID".to_string(),
            format!(
                "gate {} · {} drops · {} locked",
                gate,
                count_text(&board, "dropped"),
                count_text(&board, "cmd_locked")
            ),
            None,
        ));
        let drawn = board
            .get("last_delay_ms")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let held = board
            .get("last_hold_ms")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if drawn != 0.0 || held != 0.0 {
            info.push((
                "Last click".to_string(),
                format!(
                    "delay {} ms · hold {} ms",
                    value_text(board.get("last_delay_ms").unwrap_or(&Value::Null)),
                    value_text(board.get("last_hold_ms").unwrap_or(&Value::Null))
                ),
                Some("muted"),
            ));
        }
        info.extend(board_health_rows(&board));
    }
    if let Some(mouse) = host_mouse(snapshot) {
        let read = |field: &str| mouse.get(field).and_then(Value::as_i64).unwrap_or(0);
        let layout = mouse_format_name(read("mouse_format"));
        let selected = if read("mouse_report_len") == 0 {
            "—".to_string()
        } else {
            read("mouse_report_len").to_string()
        };
        let last = if read("mouse_last_len") == 0 {
            "—".to_string()
        } else {
            read("mouse_last_len").to_string()
        };
        info.push((
            "Host mouse".to_string(),
            format!(
                "VID {:04X} · PID {:04X}",
                read("mouse_vid"),
                read("mouse_pid")
            ),
            None,
        ));
        info.push((
            "Mouse format".to_string(),
            format!("{} · selected {} B · last {} B", layout, selected, last),
            None,
        ));
        if read("mouse_poll_ms") != 0 {
            info.push((
                "Host polling".to_string(),
                format!("{} ms · USB Host Shield interval", read("mouse_poll_ms")),
                None,
            ));
        }
    }
    for (stage, entry) in summary {
        if stage == "click" {
            continue;
        }
        let label = stage_label(stage).unwrap_or(stage.as_str());
        let extra = match entry.p99 {
            Some(p99) => format!(" · p99 {:.2} ms", p99),
            None => String::new(),
        };
        info.push((
            label.to_string(),
            format!(
                "p50 {:.2} ms · p95 {:.2} ms{} · n={}",
                entry.p50, entry.p95, extra, entry.samples
            ),
            None,
        ));
    }
    if summary.is_empty() {
        info.push((
            "Latency".to_string(),
            "Waiting for samples".to_string(),
            Some("muted"),
        ));
    }
    if let (Some(capture), Some(detect)) = (
        find_summary(summary, "capture"),
        find_summary(summary, "detect"),
    ) {
        let frame_wait = find_summary(summary, "frame_gap")
            .map(|entry| entry.p50)
            .unwrap_or(0.0)
            / 2.0;
        let notify = find_summary(summary, "notify")
            .map(|entry| entry.p50)
            .unwrap_or(0.0);
        let drawn_value = board
            .get("last_delay_ms")
            .filter(|value| truthy(Some(value)));
        let drawn = drawn_value.and_then(Value::as_f64).unwrap_or(0.0);
        let estimate = frame_wait + capture.p50 + detect.p50 + notify + drawn;
        let mut detail = format!("~{:.0} ms · detect {:.1}", estimate, detect.p50);
        if notify != 0.0 {
            detail.push_str(&format!(" · notify {:.1}", notify));
        }
        if drawn != 0.0 {
            detail.push_str(&format!(
                " · board delay {}",
                value_text(drawn_value.unwrap_or(&Value::Null))
            ));
        }
        info.push(("Expected click".to_string(), detail, Some("muted")));
    }
    if let Some(click) = find_summary(summary, "click") {
        let extra = match click.p99 {
            Some(p99) => format!(" · p99 {:.2} ms", p99),
            None => String::new(),
        };
        let tail = if click.p95 <= 25.0 {
            "good"
        } else if click.p95 > 50.0 {
            "warn"
        } else {
            "muted"
        };
        info.push((
            "Measured path".to_string(),
            format!(
                "p50 {:.2} ms · p95 {:.2} ms{} · n={}",
                click.p50, click.p95, extra, click.samples
            ),
            Some(tail),
        ));
    }
    if let Some(performance) = snapshot
        .get("performance")
        .filter(|value| truthy(Some(value)))
    {
        info.extend(performance_rows(performance, true));
    }
    info
}

fn translate_plain(text: &str) -> String {
    text.replace('→', "->").replace('·', "|").replace('—', "-")
}

/// Print rows using the plain-text console layout (label column width 17).
pub fn print_rows(items: &[Row]) {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for (label, message, _tone) in items {
        let line = translate_plain(&format!("{:<17} {}", label, message));
        let _ = writeln!(out, "{}", line);
    }
    let _ = out.flush();
}

// ---------------------------------------------------------------------------
// Report location and atomic writing
// ---------------------------------------------------------------------------

/// Folder that holds the explicit diagnostic reports.
pub fn report_folder() -> PathBuf {
    crate::paths::reports_dir()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = parent.join(format!(
        ".{}.{}.{}.tmp",
        name,
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        return Err(error.to_string());
    }
    let mut last_error = None;
    for attempt in 0..6u32 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                if attempt < 5 {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(last_error
        .map(|error| error.to_string())
        .unwrap_or_default())
}

fn round3(number: f64) -> f64 {
    (number * 1000.0).round() / 1000.0
}

fn trend_valid(points: &Value) -> bool {
    let Some(items) = points.as_array() else {
        return false;
    };
    if items.is_empty() || items.len() > 65 {
        return false;
    }
    let fields: [&str; 19] = [
        "start_s",
        "end_s",
        "active_s",
        "limit",
        "fps",
        "p95_ms",
        "p99_ms",
        "gaps",
        "peak_ms",
        "render_slow",
        "cpu",
        "system_cpu",
        "private_mib",
        "handles",
        "stalls",
        "capture",
        "detector",
        "before_capture",
        "between_ticks",
    ];
    let nullable = [
        "fps",
        "p95_ms",
        "p99_ms",
        "cpu",
        "system_cpu",
        "private_mib",
        "handles",
    ];
    let mut previous_end = 0.0f64;
    for item in items {
        let Some(object) = item.as_object() else {
            return false;
        };
        if object.len() != fields.len() || !fields.iter().all(|key| object.contains_key(*key)) {
            return false;
        }
        for (key, value) in object {
            if value.is_null() && nullable.contains(&key.as_str()) {
                continue;
            }
            let Some(number) = value.as_f64() else {
                return false;
            };
            if !(0.0..9007199254740992.0).contains(&number) {
                return false;
            }
        }
        let number = |key: &str| object.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN);
        let start_s = number("start_s");
        let end_s = number("end_s");
        let active_s = number("active_s");
        if start_s < previous_end || end_s <= start_s || active_s > end_s - start_s + 0.002 {
            return false;
        }
        previous_end = end_s;
    }
    true
}

fn trend_fmt_g(number: Option<f64>) -> String {
    let Some(value) = number else {
        return "—".to_string();
    };
    if !value.is_finite() {
        return "—".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let magnitude = value.abs().log10().floor() as i32;
    if !(-4..6).contains(&magnitude) {
        let raw = format!("{:.5e}", value);
        let (mantissa, exponent) = raw.split_once('e').unwrap_or((&raw, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exponent: i32 = exponent.parse().unwrap_or(0);
        return format!(
            "{}e{}{:02}",
            mantissa,
            if exponent < 0 { "-" } else { "+" },
            exponent.abs()
        );
    }
    let digits = (5 - magnitude).max(0) as usize;
    let mut text = format!("{:.*}", digits, value);
    if text.contains('.') {
        text = text.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    text.replace('.', ",")
}

fn trend_time(seconds: f64) -> String {
    let total = seconds as i64;
    let minutes = total / 60;
    let rest = total % 60;
    format!("{}:{:02}", minutes, rest)
}

fn trend_report_lines(points: &Value) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        "Динамика сеанса · время от запуска в минутах и секундах".to_string(),
        "Период | Активно, с | Лимит | FPS | P95, мс | P99, мс | Пик, мс | Кадр >100 мс | Панель >100 мс | CPU Pupue, % ядра | CPU ПК, % | МиБ | Дескрипторы".to_string(),
    ];
    let Some(items) = points.as_array() else {
        return lines;
    };
    for point in items {
        let number = |key: &str| {
            point
                .get(key)
                .and_then(Value::as_f64)
                .filter(|value| !value.is_nan())
        };
        let start = number("start_s").unwrap_or(0.0);
        let end = number("end_s").unwrap_or(0.0);
        let mut cells = vec![format!("{}–{}", trend_time(start), trend_time(end))];
        for key in [
            "active_s",
            "limit",
            "fps",
            "p95_ms",
            "p99_ms",
            "peak_ms",
            "gaps",
            "render_slow",
            "cpu",
            "system_cpu",
            "private_mib",
            "handles",
        ] {
            cells.push(trend_fmt_g(number(key)));
        }
        lines.push(cells.join(" | "));
    }
    lines.push("Память и дескрипторы приведены на конец периода. Прочерк означает отсутствие сравнимых данных.".to_string());
    lines.push("Лимит 0 означает паузу, отсутствие захвата или смену частоты. Верхняя граница шкалы P95 и P99 равна 200 мс.".to_string());
    lines
}

fn has_nonfinite(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.as_f64().is_some_and(|n| !n.is_finite()),
        Value::Array(items) => items.iter().any(has_nonfinite),
        Value::Object(map) => map.values().any(has_nonfinite),
        _ => false,
    }
}

fn try_bundled_image(snapshot: &Value) -> Option<Value> {
    if truthy(snapshot.get("bundled_image")) {
        return None;
    }
    let image = crate::image_info::bundled().ok()?;
    let mut object = serde_json::to_value(&image).ok()?.as_object().cloned()?;
    let mut copy = snapshot.clone();
    copy.as_object_mut()?.insert(
        "bundled_image".into(),
        Value::Object(std::mem::take(&mut object)),
    );
    Some(copy)
}

/// Save a report pair into an explicit folder (used by tests and callers with
/// their own report location). Returns the path of the text report.
pub fn save_report_to(
    folder: &Path,
    snapshot: &Value,
    summary: &SummaryMap,
    events: &[(f64, String)],
) -> Result<PathBuf, String> {
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let fallback_snapshot = try_bundled_image(snapshot);
    let snapshot = fallback_snapshot.as_ref().unwrap_or(snapshot);
    for entry in summary {
        if !entry.1.p50.is_finite()
            || !entry.1.p95.is_finite()
            || entry.1.p99.is_some_and(|value| !value.is_finite())
        {
            return Err("Out of range float values are not JSON compliant".to_string());
        }
    }
    let now = Local::now();
    let stamp = now.format("%Y%m%d-%H%M%S-%6f").to_string();
    let output = folder.join(format!("pupue-{}.txt", stamp));
    let machine_readable = output.with_extension("json");
    let saved_at_full = if now.timestamp_subsec_micros() == 0 {
        now.fixed_offset()
            .to_rfc3339_opts(SecondsFormat::Secs, false)
    } else {
        now.fixed_offset()
            .to_rfc3339_opts(SecondsFormat::Micros, false)
    };
    let saved_at_seconds = now
        .fixed_offset()
        .to_rfc3339_opts(SecondsFormat::Secs, false);
    let display_rows = rows(snapshot, summary);
    let mut lines: Vec<String> = vec![
        format!("Pupue {} · Diagnostics", crate::VERSION),
        format!("Saved {}", saved_at_seconds),
        String::new(),
    ];
    for (label, value, _tone) in &display_rows {
        lines.push(format!("{:<17} {}", label, value));
    }
    lines.push(String::new());
    lines.push(format!(
        "Events in the last {} seconds",
        EVENT_WINDOW_S as i64
    ));
    for (age, label) in events {
        lines.push(format!("  {:5.1} s ago  {}", age, label));
    }
    if events.is_empty() {
        lines.push("  No events".to_string());
    }
    lines.push(String::new());
    lines.push(format!(
        "Latency uses the latest {} measurements per stage.",
        SAMPLE_LIMIT
    ));
    lines.push("USB status RTT includes host scheduling. USB poll delay is the last gap between host checks.".to_string());
    lines.push(
        "Frame interval measures time between successful observations, including any stalls."
            .to_string(),
    );
    lines.push("The report contains aggregate measurements and local state changes.".to_string());

    let mut document = Map::new();
    document.insert("kind".into(), json!(REPORT_KIND));
    document.insert("schema_version".into(), json!(REPORT_SCHEMA_VERSION));
    document.insert("pupue_version".into(), json!(crate::VERSION));
    document.insert("saved_at".into(), json!(saved_at_full));
    document.insert("event_window_seconds".into(), json!(EVENT_WINDOW_S as i64));
    document.insert("measurements".into(), summary_json(summary));
    if let Some(aim) = snapshot.get("aim") {
        document.insert("aim".into(), aim_metrics(aim));
    }
    let stage_names: Vec<&str> = STAGES.iter().map(|(_, label)| *label).collect();
    let mut status = Map::new();
    for (label, value, _tone) in &display_rows {
        if !stage_names.contains(&label.as_str()) {
            status.insert(label.clone(), Value::String(value.clone()));
        }
    }
    document.insert("status".into(), Value::Object(status));
    document.insert(
        "events".into(),
        Value::Array(
            events
                .iter()
                .map(|(age, label)| json!({"age_seconds": round3(*age), "label": label}))
                .collect(),
        ),
    );
    let conditions = normalize_conditions(snapshot.get("conditions"));
    if !conditions.is_empty() {
        document.insert("conditions".into(), Value::Object(conditions));
    }
    if let Some(elapsed) = snapshot.get("elapsed_s") {
        document.insert("elapsed_s".into(), elapsed.clone());
    }
    if let Some(performance) = snapshot
        .get("performance")
        .filter(|value| truthy(Some(value)))
    {
        document.insert("performance".into(), performance.clone());
    }
    if let Some(quality) = snapshot.get("quality").filter(|value| truthy(Some(value))) {
        let mut projected = Map::new();
        for field in QUALITY_FIELDS {
            projected.insert(
                field.into(),
                quality.get(field).cloned().unwrap_or(Value::Null),
            );
        }
        document.insert("quality".into(), Value::Object(projected));
    }
    if let Some(frame) = snapshot.get("frame_health") {
        if frame.is_object() {
            let mut projected = Map::new();
            for field in FRAME_HEALTH_FIELDS {
                if let Some(value) = frame.get(field) {
                    projected.insert(field.into(), value.clone());
                }
            }
            document.insert("frame_health".into(), Value::Object(projected));
        }
    }
    if let Some(post) = snapshot
        .get("controller_health")
        .filter(|value| truthy(Some(value)))
    {
        let mut projected = Map::new();
        for field in CONTROLLER_EXTENDED {
            if let Some(value) = post.get(field) {
                projected.insert(field.into(), value.clone());
            }
        }
        if let Some(build) = board_build_value(post) {
            projected.insert("build".into(), json!(build));
        }
        document.insert("controller_health".into(), Value::Object(projected));
    }
    if let Some(image) = snapshot
        .get("bundled_image")
        .filter(|value| truthy(Some(value)))
    {
        let mut projected = Map::new();
        for field in BUNDLED_IMAGE_FIELDS {
            if let Some(value) = image.get(field) {
                projected.insert(field.into(), value.clone());
            }
        }
        document.insert("bundled_image".into(), Value::Object(projected));
        let observation = snapshot.get("board").cloned().unwrap_or(Value::Null);
        document.insert(
            "resource_comparison".into(),
            json!(resource_comparison_value(image, &observation)),
        );
    }
    if let Some(history) = snapshot
        .get("fps_history")
        .filter(|value| truthy(Some(value)))
    {
        if let Some(items) = history.as_array() {
            let start = items.len().saturating_sub(60);
            document.insert("fps_history".into(), Value::Array(items[start..].to_vec()));
        }
    }
    if let Some(board) = snapshot.get("board").filter(|value| value.is_object()) {
        let mut resources = Map::new();
        for field in RESOURCE_FIELDS {
            if let Some(value) = board.get(field) {
                if value.as_i64().is_some() {
                    resources.insert(field.into(), value.clone());
                }
            }
        }
        if !resources.is_empty() {
            document.insert("board_resources".into(), Value::Object(resources));
        }
    }
    if let Some(mouse) = host_mouse(snapshot) {
        document.insert("host_mouse".into(), Value::Object(mouse));
    }
    if let Some(availability) = snapshot.get("availability") {
        if availability.is_object() {
            let mut projected = Map::new();
            for field in [
                "frame_age_s",
                "board_age_s",
                "mouse_age_s",
                "board_connected",
                "mouse_connected",
            ] {
                projected.insert(
                    field.into(),
                    availability.get(field).cloned().unwrap_or(Value::Null),
                );
            }
            document.insert("availability".into(), Value::Object(projected));
        }
    }
    if let Some(history) = snapshot.get("trend") {
        if truthy(Some(history)) && trend_valid(history) {
            document.insert("trend".into(), history.clone());
            lines.extend(trend_report_lines(history));
        }
    }
    let document = crate::privacy::redact_value(&Value::Object(document));
    if has_nonfinite(&document) {
        return Err("Out of range float values are not JSON compliant".to_string());
    }
    let mut payload = format!(
        "{}{}",
        serde_json::to_string_pretty(&document).map_err(|error| error.to_string())?,
        "\n"
    );
    if payload.len() > REPORT_MAX_BYTES && document.get("trend").is_some() {
        payload = format!(
            "{}{}",
            serde_json::to_string(&document).map_err(|error| error.to_string())?,
            "\n"
        );
    }
    atomic_write(&machine_readable, payload.as_bytes())?;
    let text = format!("{}\n", crate::privacy::redact_text(&lines.join("\n")));
    if let Err(error) = atomic_write(&output, text.as_bytes()) {
        let _ = fs::remove_file(&machine_readable);
        return Err(error);
    }
    Ok(output)
}

/// Save a report pair into the default reports folder (report_folder()).
pub fn save_report(
    snapshot: &Value,
    summary: &SummaryMap,
    events: &[(f64, String)],
) -> Result<PathBuf, String> {
    save_report_to(&report_folder(), snapshot, summary, events)
}

// ---------------------------------------------------------------------------
// Reading reports
// ---------------------------------------------------------------------------

fn regex_report_name() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| Regex::new(REPORT_NAME).expect("report name regex"))
}

fn regex_report_line() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| Regex::new(REPORT_LINE).expect("report line regex"))
}

fn parse_tz_aware(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(parsed) = DateTime::parse_from_rfc3339(text) {
        return Some(parsed.with_timezone(&Utc));
    }
    let candidates = [text.to_string(), text.replacen(' ', "T", 1)];
    for candidate in candidates {
        for format in ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%dT%H:%M:%S%z"] {
            if let Ok(parsed) = DateTime::parse_from_str(&candidate, format) {
                return Some(parsed.with_timezone(&Utc));
            }
        }
    }
    None
}

fn parse_local_text(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    let candidates = [text.to_string(), text.replacen(' ', "T", 1)];
    for candidate in candidates {
        for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S"] {
            if let Ok(naive) = NaiveDateTime::parse_from_str(&candidate, format) {
                let local = Local.from_local_datetime(&naive).earliest()?;
                return Some(local.with_timezone(&Utc));
            }
        }
    }
    None
}

fn parse_aware_or_local(text: &str) -> Option<DateTime<Utc>> {
    parse_tz_aware(text).or_else(|| parse_local_text(text))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut raw = Vec::new();
    file.take((REPORT_MAX_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|error| error.to_string())?;
    if raw.len() > REPORT_MAX_BYTES {
        return Err("Report exceeds 64 KiB".to_string());
    }
    Ok(raw)
}

fn utc_from_system_time(time: std::time::SystemTime) -> DateTime<Utc> {
    DateTime::<Utc>::from(time)
}

fn read_json_report(text: &str) -> Result<ParsedReport, String> {
    let invalid = || "Expected a valid Pupue diagnostics JSON report".to_string();
    let report: Value = serde_json::from_str(text).map_err(|_| invalid())?;
    let Some(object) = report.as_object() else {
        return Err(invalid());
    };
    if object.get("kind").and_then(Value::as_str) != Some(REPORT_KIND) {
        return Err(invalid());
    }
    let version_ok =
        object.get("schema_version").and_then(Value::as_f64) == Some(REPORT_SCHEMA_VERSION as f64);
    if !version_ok {
        return Err(invalid());
    }
    let saved_text = object
        .get("saved_at")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let saved_at = parse_tz_aware(saved_text).ok_or_else(invalid)?;
    let Some(measurements) = object.get("measurements").and_then(Value::as_object) else {
        return Err(invalid());
    };
    let mut samples = Vec::new();
    for (stage, measurement) in measurements {
        if stage_label(stage).is_none() {
            continue;
        }
        let Some(measurement) = measurement.as_object() else {
            return Err(invalid());
        };
        let parse_int = |key: &str| -> Result<i64, String> {
            measurement
                .get(key)
                .and_then(Value::as_i64)
                .ok_or_else(invalid)
        };
        let parse_float = |key: &str| -> Result<f64, String> {
            match measurement.get(key) {
                Some(value) if value.is_number() => value.as_f64().ok_or_else(invalid),
                _ => Err(invalid()),
            }
        };
        let count = parse_int("samples")?;
        let p50 = parse_float("p50_ms")?;
        let p95 = parse_float("p95_ms")?;
        if !(1..=SAMPLE_LIMIT as i64).contains(&count)
            || !(0.0..=p95).contains(&p50)
            || !p95.is_finite()
        {
            return Err(invalid());
        }
        samples.push((
            stage.clone(),
            Summary {
                samples: count as u32,
                p50,
                p95,
                p99: None,
            },
        ));
    }
    Ok(ParsedReport {
        saved_at,
        samples,
        conditions: normalize_conditions(object.get("conditions")),
    })
}

fn read_text_report(path: &Path, text: &str) -> Result<ParsedReport, String> {
    let (header, body) = match text.split_once('\n') {
        Some((header, body)) => (header.strip_suffix('\r').unwrap_or(header), body),
        None => (text, ""),
    };
    if !header.starts_with("Pupue ") || !header.trim_end().ends_with(" · Diagnostics") {
        return Err("Expected a Pupue diagnostics report".to_string());
    }
    let date_line = body
        .split('\n')
        .next()
        .unwrap_or("")
        .trim_end_matches('\r')
        .trim();
    let mut saved_at = fs::metadata(path)
        .and_then(|meta| meta.modified())
        .map(utc_from_system_time)
        .unwrap_or_else(|_| DateTime::<Utc>::from(std::time::SystemTime::UNIX_EPOCH));
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if regex_report_name().is_match(stem) && stem.len() > 6 {
        if let Ok(naive) = NaiveDateTime::parse_from_str(&stem[6..], "%Y%m%d-%H%M%S-%f") {
            if let Some(local) = Local.from_local_datetime(&naive).earliest() {
                saved_at = local.with_timezone(&Utc);
            }
        }
    }
    if let Some(rest) = date_line.strip_prefix("Saved ") {
        if let Some(parsed) = parse_aware_or_local(rest) {
            saved_at = parsed;
        }
    }
    let mut samples = Vec::new();
    let mut conditions = Map::new();
    for line in body.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some((label, value)) = line.split_once("  ") else {
            continue;
        };
        let value = value.trim();
        if let Some(stage) = STAGES
            .iter()
            .find(|(_, text)| *text == label)
            .map(|(key, _)| *key)
        {
            if let Some(captures) = regex_report_line().captures(value) {
                let p50: f64 = captures[1].parse().unwrap_or(f64::NAN);
                let p95: f64 = captures[2].parse().unwrap_or(f64::NAN);
                let count: i64 = captures[3].parse().unwrap_or(0);
                if count > 0 && count <= SAMPLE_LIMIT as i64 && p50 <= p95 {
                    samples.push((
                        stage.to_string(),
                        Summary {
                            samples: count as u32,
                            p50,
                            p95,
                            p99: None,
                        },
                    ));
                }
            }
        }
        if let Some((field, _)) = CONDITION_LABELS.iter().find(|(_, text)| *text == label) {
            if *field == "topology" {
                if let Some(mode) = topology_mode(value) {
                    conditions.insert("topology".into(), json!(mode));
                }
            } else {
                let unit = condition_unit(field);
                if let Some(captured) = value.strip_suffix(unit) {
                    if !captured.is_empty()
                        && captured.len() <= 5
                        && captured.bytes().all(|byte| byte.is_ascii_digit())
                    {
                        if let Ok(number) = captured.parse::<i64>() {
                            conditions.insert(field.to_string(), json!(number));
                        }
                    }
                }
            }
        }
    }
    Ok(ParsedReport {
        saved_at,
        samples,
        conditions: normalize_conditions(Some(&Value::Object(conditions))),
    })
}

/// Read and validate one diagnostics report (text or JSON).
pub fn read_report(path: &Path) -> Result<ParsedReport, String> {
    let raw = read_bounded(path)?;
    let bytes = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    let is_json = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if is_json {
        read_json_report(text)
    } else {
        read_text_report(path, text)
    }
}

/// Condition rows read back from a saved report.
pub fn report_condition_rows(path: &Path) -> Result<Vec<Row>, String> {
    let report = read_report(path)?;
    Ok(condition_rows(&report.conditions))
}

// ---------------------------------------------------------------------------
// Comparison and trends
// ---------------------------------------------------------------------------

fn change(before: f64, after: f64) -> i32 {
    let delta = after - before;
    let threshold = (before * 0.1).max(0.25);
    if delta >= threshold {
        1
    } else if delta <= -threshold {
        -1
    } else {
        0
    }
}

/// Compare matching measurements from two reports.
pub fn compare_reports(before_path: &Path, after_path: &Path) -> Result<Vec<Row>, String> {
    let earlier = read_report(before_path)?;
    let latest = read_report(after_path)?;
    let mut result: Vec<Row> = Vec::new();
    for (name, label) in STAGES {
        let before = find_summary(&earlier.samples, name);
        let after = find_summary(&latest.samples, name);
        if before.is_none() && after.is_none() {
            continue;
        }
        let (Some(before), Some(after)) = (before, after) else {
            result.push((
                label.to_string(),
                "Missing in one report".to_string(),
                Some("muted"),
            ));
            continue;
        };
        let typical = change(before.p50, after.p50);
        let tail = change(before.p95, after.p95);
        let comparison = if before.samples.min(after.samples) < 20 {
            "Few samples"
        } else if typical > 0 {
            "Typical slower"
        } else if tail > 0 {
            "Tail slower"
        } else if typical < 0 || tail < 0 {
            "Improved"
        } else {
            "Stable"
        };
        let tone = if comparison.ends_with("slower") {
            Some("warn")
        } else {
            None
        };
        result.push((
            label.to_string(),
            format!(
                "{} · p50 {:.2} → {:.2} ms",
                comparison, before.p50, after.p50
            ),
            tone,
        ));
        result.push((
            String::new(),
            format!(
                "p95 {:.2} → {:.2} ms · n {} → {}",
                before.p95, after.p95, before.samples, after.samples
            ),
            None,
        ));
    }
    if result.is_empty() {
        result.push((
            "Comparison".to_string(),
            "No stage has measurements".to_string(),
            Some("muted"),
        ));
    }
    result.extend(condition_warnings(
        &earlier.conditions,
        &latest.conditions,
        true,
    ));
    Ok(result)
}

/// Return chronological latency data for each stage from distinct report files.
pub fn report_trends(paths: &[PathBuf]) -> Result<BTreeMap<String, Vec<TrendPoint>>, String> {
    let mut distinct: Vec<(PathBuf, PathBuf)> = Vec::new();
    for path in paths {
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| {
            if path.is_absolute() {
                path.clone()
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(path))
                    .unwrap_or_else(|_| path.clone())
            }
        });
        let identity = resolved.with_extension("");
        let prefer = path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        if let Some(slot) = distinct.iter_mut().find(|(key, _)| *key == identity) {
            if prefer {
                slot.1 = path.clone();
            }
        } else {
            distinct.push((identity, path.clone()));
        }
    }
    let mut parsed: Vec<(DateTime<Utc>, SummaryMap)> = Vec::new();
    for (_, path) in &distinct {
        let report = read_report(path)?;
        parsed.push((report.saved_at, report.samples));
    }
    parsed.sort_by_key(|(saved_at, _)| *saved_at);
    let mut trends: BTreeMap<String, Vec<TrendPoint>> = BTreeMap::new();
    for (saved_at, samples) in parsed {
        for (stage, entry) in samples {
            trends.entry(stage).or_default().push(TrendPoint {
                saved_at,
                samples: entry.samples,
                p50: entry.p50,
                p95: entry.p95,
            });
        }
    }
    Ok(trends)
}

/// List saved report files in an explicit folder (newest first, JSON preferred).
pub fn report_files_in(folder: &Path) -> Vec<PathBuf> {
    let mut reports: BTreeMap<String, (PathBuf, bool)> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if !name.starts_with("pupue-") {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|ext| ext == "json")
            .unwrap_or(false);
        let is_txt = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|ext| ext == "txt")
            .unwrap_or(false);
        if !(is_json || is_txt) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if !regex_report_name().is_match(stem) || !path.is_file() {
            continue;
        }
        let replace = match reports.get(stem) {
            None => true,
            Some((_, existing_json)) => is_json && !*existing_json,
        };
        if replace {
            reports.insert(stem.to_string(), (path, is_json));
        }
    }
    reports.into_values().map(|(path, _)| path).rev().collect()
}

/// List saved report files in the default reports folder (newest first).
pub fn report_files() -> Vec<PathBuf> {
    report_files_in(&report_folder())
}

fn stem_slice(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    stem.get(6..21).unwrap_or(stem).to_string()
}

/// Compare the two newest saved reports.
pub fn compare_recent_reports_in(folder: &Path) -> Result<Vec<Row>, String> {
    let paths = report_files_in(folder);
    if paths.len() < 2 {
        return Err("Save at least two reports with [R]".to_string());
    }
    let mut rows = vec![(
        "Reports".to_string(),
        format!("{} → {}", stem_slice(&paths[1]), stem_slice(&paths[0])),
        Some("brand"),
    )];
    rows.extend(compare_reports(&paths[1], &paths[0])?);
    Ok(rows)
}

/// Compare the two newest saved reports in the default reports folder.
pub fn compare_recent_reports() -> Result<Vec<Row>, String> {
    compare_recent_reports_in(&report_folder())
}

fn iso_seconds(saved_at: DateTime<Utc>) -> String {
    saved_at.to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn trend_rows(trends: &BTreeMap<String, Vec<TrendPoint>>) -> Vec<Row> {
    let mut ordered: Vec<&str> = STAGES.iter().map(|(stage, _)| *stage).collect();
    for stage in trends.keys() {
        if !ordered.contains(&stage.as_str()) {
            ordered.push(stage.as_str());
        }
    }
    let mut rows: Vec<Row> = Vec::new();
    for stage in ordered {
        let Some(points) = trends.get(stage) else {
            continue;
        };
        let label = stage_label(stage).unwrap_or(stage);
        for point in points {
            rows.push((
                label.to_string(),
                format!(
                    "{} | p50 {:.2} ms | p95 {:.2} ms | n={}",
                    iso_seconds(point.saved_at),
                    point.p50,
                    point.p95,
                    point.samples
                ),
                None,
            ));
        }
    }
    rows
}

/// CLI wrapper for --compare-reports BEFORE AFTER.
pub fn run_compare_reports(before: &Path, after: &Path) -> i32 {
    match compare_reports(before, after) {
        Ok(comparison) => {
            print_rows(&comparison);
            0
        }
        Err(error) => {
            eprintln!("Cannot compare reports: {}", error);
            1
        }
    }
}

/// CLI wrapper for --report-trends [REPORT ...]. An empty slice selects the
/// last 20 saved reports, matching the Python launcher.
pub fn run_report_trends(paths: &[PathBuf]) -> i32 {
    let selected: Vec<PathBuf> = if paths.is_empty() {
        report_files().into_iter().take(20).collect()
    } else {
        paths.to_vec()
    };
    match report_trends(&selected) {
        Ok(trends) => {
            let mut rows = trend_rows(&trends);
            if rows.is_empty() {
                rows.push((
                    "History".to_string(),
                    "No measurements in the selected reports".to_string(),
                    None,
                ));
            }
            print_rows(&rows);
            0
        }
        Err(error) => {
            eprintln!("Cannot load report history: {}", error);
            1
        }
    }
}

/// Dispatch the offline report commands from the parsed CLI, when present.
pub fn run_report_command(cli: &crate::cli::Cli) -> Option<i32> {
    if let Some(args) = &cli.compare_reports {
        if args.len() == 2 {
            return Some(run_compare_reports(&args[0], &args[1]));
        }
    }
    if let Some(args) = &cli.report_trends {
        return Some(run_report_trends(args));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use tempfile::tempdir;

    fn snapshot() -> Value {
        json!({
            "session": "Paused",
            "profile": "Loaded",
            "controller": "Connected",
            "capture": "Closed",
            "fps": null,
            "frames": 5,
            "errors": 0,
            "board": {
                "dropped": 7,
                "cmd_locked": 1,
                "raw_report": "RAW_MOUSE_REPORT",
                "usb_path": "PRIVATE_USB_PATH"
            },
            "target_window": "PRIVATE_WINDOW_TITLE",
            "auth_key": "PRIVATE_AUTH_KEY"
        })
    }

    fn by_label(rows: &[Row]) -> HashMap<String, String> {
        rows.iter()
            .map(|(label, value, _)| (label.clone(), value.clone()))
            .collect()
    }

    fn tone_of(rows: &[Row], label: &str) -> Option<&'static str> {
        rows.iter()
            .find(|(name, _, _)| name == label)
            .and_then(|(_, _, tone)| *tone)
    }

    fn summary(entries: &[(&str, u32, f64, f64)]) -> SummaryMap {
        entries
            .iter()
            .map(|(stage, samples, p50, p95)| {
                (
                    (*stage).to_string(),
                    Summary {
                        samples: *samples,
                        p50: *p50,
                        p95: *p95,
                        p99: None,
                    },
                )
            })
            .collect()
    }

    fn trend_point(start: f64, end: f64) -> Value {
        json!({
            "start_s": start, "end_s": end, "active_s": end - start, "limit": 60,
            "fps": 60.0, "p95_ms": 20.0, "p99_ms": 35.0, "gaps": 0, "peak_ms": 0.0,
            "render_slow": 0, "cpu": 2.0, "system_cpu": 5.0, "private_mib": 251.0,
            "handles": 200, "stalls": 0, "capture": 0, "detector": 0,
            "before_capture": 0, "between_ticks": 0
        })
    }

    #[test]
    fn timeline_bounds_and_duplicate_collapse() {
        let mut timeline = Timeline::new();
        timeline.record(9.0, "Expired");
        timeline.record(10.0, "Controller disconnected");
        timeline.record(10.5, "Controller disconnected");
        timeline.record(69.0, "STOP confirmed");
        timeline.record(71.0, "Future timestamp");
        let events = timeline.recent(70.0);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].0, 60.0);
        assert_eq!(events[0].1, "Controller disconnected");
        assert_eq!(events[1].0, 1.0);
        assert_eq!(events[1].1, "STOP confirmed");
    }

    #[test]
    fn measurements_use_nearest_rank_percentiles_and_bounded_samples() {
        let mut measures = Measurements::new();
        for sample in 1..=(SAMPLE_LIMIT + 4) {
            measures.observe("capture", sample as f64);
        }
        measures.observe("capture", f64::INFINITY);
        measures.observe("capture", -1.0);
        let result = measures.summary(false);
        let capture = find_summary(&result, "capture").unwrap();
        assert_eq!(
            (capture.samples, capture.p50, capture.p95, capture.p99),
            (256, 132.0, 248.0, None)
        );
        let with_p99 = measures.summary(true);
        assert_eq!(find_summary(&with_p99, "capture").unwrap().p99, Some(258.0));
        assert_eq!(measures.series("capture", 1), vec![260.0]);
        assert_eq!(measures.series("capture", 60).len(), 60);
        assert!(measures.series("capture", 0).is_empty());
        assert!(measures.summary(false).len() == 1);
    }

    #[test]
    fn observe_frame_publishes_capture_detect_and_gap_together() {
        let mut measures = Measurements::new();
        measures.observe_frame(2.0, 0.1, None);
        assert!(measures.series("frame_gap", 10).is_empty());
        for index in 0..300 {
            measures.observe_frame(index as f64, index as f64 / 2.0, Some(14.0));
        }
        for stage in ["capture", "detect", "frame_gap"] {
            assert_eq!(
                find_summary(&measures.summary(false), stage)
                    .unwrap()
                    .samples,
                SAMPLE_LIMIT as u32
            );
        }
        measures.observe_frame(f64::INFINITY, f64::NAN, Some(-1.0));
        assert_eq!(measures.series("capture", 1), vec![299.0]);
        assert_eq!(measures.series("detect", 1), vec![149.5]);
        assert_eq!(measures.series("frame_gap", 1), vec![14.0]);
        measures.observe("capture", 45.0);
        assert_eq!(measures.series("capture", 1), vec![45.0]);
    }

    #[test]
    fn report_roundtrip_privacy_and_modern_fields() {
        let folder = tempdir().unwrap();
        let mut measures = Measurements::new();
        for sample in 1..=(SAMPLE_LIMIT + 4) {
            measures.observe("capture", sample as f64);
        }
        measures.observe("capture", f64::INFINITY);
        measures.observe("capture", -1.0);
        let mut timeline = Timeline::new();
        timeline.record(10.0, "Controller disconnected");
        timeline.record(69.0, "STOP confirmed");
        let events = timeline.recent(70.0);
        let output = save_report_to(
            folder.path(),
            &snapshot(),
            &measures.summary(false),
            &events,
        )
        .unwrap();
        assert_eq!(output.parent().unwrap(), folder.path());
        let report = fs::read_to_string(&output).unwrap();
        assert!(report.contains("p50 132.00 ms · p95 248.00 ms · n=256"));
        assert!(report.contains("60.0 s ago  Controller disconnected"));
        assert!(report.contains("1.0 s ago  STOP confirmed"));
        assert!(!report.contains("Expired"));
        assert!(!report.contains("PRIVATE_"));
        assert!(!report.contains("RAW_MOUSE_REPORT"));
        assert!(report.starts_with("Pupue "));
        assert!(report.lines().next().unwrap().ends_with(" · Diagnostics"));
        let structured = output.with_extension("json");
        let exported: Value =
            serde_json::from_str(&fs::read_to_string(&structured).unwrap()).unwrap();
        assert_eq!(
            exported["measurements"]["capture"],
            json!({"samples": 256, "p50_ms": 132.0, "p95_ms": 248.0})
        );
        assert_eq!(report_files_in(folder.path()), vec![structured.clone()]);
        assert_eq!(exported["events"].as_array().unwrap().len(), 2);
        assert!(!fs::read_to_string(&structured)
            .unwrap()
            .contains("PRIVATE_"));
        assert!(compare_recent_reports_in(folder.path())
            .unwrap_err()
            .contains("at least two"));
        assert_eq!(exported["kind"], "pupue-diagnostics");
        assert_eq!(exported["schema_version"], 1);
        assert_eq!(exported["event_window_seconds"], 60);
        assert_eq!(exported["status"]["Session"], "Paused");

        let mut data = snapshot();
        data["board"] = json!({
            "dropped": 7, "cmd_locked": 1, "raw_report": "RAW_MOUSE_REPORT",
            "usb_path": "PRIVATE_USB_PATH", "flash_bytes": 3000, "min_free_ram_bytes": 420,
            "static_ram_bytes": 500, "reset_flags": 1, "malformed_reports": 1,
            "host_timeouts": 3, "usb_host_ready": true, "mouse_ready": true,
            "usb_disconnects": 2, "mouse_disconnects": 2
        });
        data["fps_history"] = json!((0..65).collect::<Vec<i32>>());
        data["elapsed_s"] = json!(63.8);
        data["quality"] = json!({
            "replies": 2, "late_replies": 1, "io_errors": 1, "reconnect_attempts": 2,
            "consecutive_misses": 0, "timeouts": 4, "private": "PRIVATE_DETAILS"
        });
        data["host_mouse"] = json!({
            "mouse_ready": true, "mouse_vid": 0x1234, "mouse_pid": 0x5678,
            "mouse_poll_ms": 1, "mouse_format": 3, "mouse_last_len": 8,
            "mouse_report_len": 8, "serial": "PRIVATE_SERIAL"
        });
        std::thread::sleep(Duration::from_millis(3));
        let mut more = Measurements::new();
        for sample in 1..=(SAMPLE_LIMIT + 4) {
            more.observe("capture", sample as f64);
        }
        for sample in 1..=100 {
            more.observe("frame_gap", sample as f64);
        }
        more.observe("usb_poll", 23.6);
        let modern = save_report_to(folder.path(), &data, &more.summary(true), &events).unwrap();
        let modern_json: Value =
            serde_json::from_str(&fs::read_to_string(modern.with_extension("json")).unwrap())
                .unwrap();
        assert_eq!(modern_json["measurements"]["frame_gap"]["p99_ms"], 99.0);
        assert_eq!(
            modern_json["fps_history"],
            json!((5..65).collect::<Vec<i32>>())
        );
        assert_eq!(modern_json["quality"]["timeouts"], 4);
        assert_eq!(modern_json["board_resources"]["min_free_ram_bytes"], 420);
        assert!(!serde_json::to_string(&modern_json)
            .unwrap()
            .contains("PRIVATE_"));
        assert!(modern_json["status"]
            .as_object()
            .unwrap()
            .contains_key("Board resources"));
        assert!(modern_json["status"]["Host mouse"]
            .as_str()
            .unwrap()
            .contains("1234"));
        assert_eq!(modern_json["host_mouse"]["mouse_pid"], 0x5678);
        assert!(modern_json["status"]["Host polling"]
            .as_str()
            .unwrap()
            .contains("USB Host Shield"));
        let txt_report = read_report(&modern).unwrap();
        let json_report = read_report(&modern.with_extension("json")).unwrap();
        assert_eq!(txt_report.samples, json_report.samples);
        assert_eq!(txt_report.conditions, json_report.conditions);
        assert!(compare_reports(&output, &modern)
            .unwrap()
            .iter()
            .any(|(label, _, _)| label == "Screen capture"));
    }

    #[test]
    fn availability_tracks_independent_components_and_counter_wraps() {
        let mut health = Availability::new();
        assert_eq!(
            health.snapshot(0.0),
            json!({
                "frame_age_s": null, "board_age_s": null, "mouse_age_s": null,
                "board_connected": null, "mouse_connected": null
            })
        );
        health.frame(1.0);
        health.board_reply(
            2.0,
            &json!({"reports": 65534, "dropped": 65535, "mouse_ready": true}),
        );
        health.board_reply(
            2.4,
            &json!({"reports": 0, "dropped": 1, "mouse_ready": true}),
        );
        assert!(health.snapshot(2.4)["mouse_age_s"].is_null());
        health.board_reply(
            2.8,
            &json!({"reports": 3, "dropped": 2, "mouse_ready": true}),
        );
        let at_three = health.snapshot(3.0);
        assert_eq!(at_three["frame_age_s"].as_f64(), Some(2.0));
        assert_eq!(at_three["board_age_s"].as_f64(), Some(0.2));
        assert_eq!(at_three["mouse_age_s"].as_f64(), Some(0.2));
        assert_eq!(at_three["board_connected"], true);
        assert_eq!(at_three["mouse_connected"], true);
        health.board_lost();
        let rows = availability_rows(&health.snapshot(7.0));
        let labels = by_label(&rows);
        assert!(labels["Last board reply"].starts_with("Disconnected"));
        assert!(labels["Last mouse report"].ends_with("s ago"));
        health.board_reply(
            8.0,
            &json!({"reports": 13, "dropped": 2, "mouse_ready": true}),
        );
        assert_eq!(health.snapshot(8.0)["mouse_age_s"].as_f64(), Some(5.2));
        health.board_reply(
            9.0,
            &json!({"reports": 14, "dropped": 2, "mouse_ready": true, "physical_recent": true}),
        );
        assert_eq!(health.snapshot(9.0)["mouse_age_s"].as_f64(), Some(0.0));
        health.board_reply(
            10.0,
            &json!({"reports": 16, "dropped": 2, "mouse_ready": false, "physical_recent": true}),
        );
        assert_eq!(health.snapshot(10.0)["mouse_age_s"].as_f64(), Some(1.0));
    }

    #[test]
    fn conditions_are_whitelisted_and_mismatches_are_flagged() {
        let normalized = normalize_conditions(Some(&json!({
            "topology": "/private/device", "configured_polling_hz": true,
            "protocol": 0, "firmware": 7, "secret": "hidden"
        })));
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized.get("firmware"), Some(&json!(7)));
        let folder = tempdir().unwrap();
        let previous = report_conditions(Some("usb-host"), Some(6), Some(4), Some(1000), None);
        let next = report_conditions(Some("usb-host"), Some(7), Some(4), Some(8000), None);
        let mut health = Availability::new();
        health.frame(1.0);
        let mut data = snapshot();
        data["conditions"] = Value::Object(previous.clone());
        data["availability"] = health.snapshot(1.0);
        let first = save_report_to(
            folder.path(),
            &data,
            &summary(&[("capture", 40, 1.0, 2.0)]),
            &[],
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(3));
        data["conditions"] = Value::Object(next.clone());
        let second = save_report_to(
            folder.path(),
            &data,
            &summary(&[("capture", 40, 2.0, 4.0)]),
            &[],
        )
        .unwrap();
        assert_eq!(
            report_condition_rows(&first).unwrap(),
            report_condition_rows(&first.with_extension("json")).unwrap()
        );
        let contents: Value =
            serde_json::from_str(&fs::read_to_string(first.with_extension("json")).unwrap())
                .unwrap();
        assert_eq!(contents["conditions"], Value::Object(previous.clone()));
        assert_eq!(contents["availability"]["frame_age_s"].as_f64(), Some(0.0));
        let warnings = compare_reports(&first, &second).unwrap();
        assert!(warnings
            .iter()
            .any(|(label, _, tone)| label == "Board firmware" && *tone == Some("warn")));
        assert!(warnings
            .iter()
            .any(|(label, _, tone)| label == "Mouse poll set" && *tone == Some("warn")));
        assert!(warnings
            .iter()
            .any(|(label, _, _)| label == "Screen capture"));
        assert_eq!(
            condition_rows(&previous),
            vec![
                (
                    "Connection".to_string(),
                    "USB Host Shield".to_string(),
                    None
                ),
                ("Board firmware".to_string(), "6".to_string(), None),
                ("USB protocol".to_string(), "4".to_string(), None),
                (
                    "Mouse poll set".to_string(),
                    "1000 Hz (configured)".to_string(),
                    None
                ),
            ]
        );
        let empty = Conditions::new();
        let warning = condition_warnings(&empty, &previous, true);
        assert_eq!(
            warning[0].1,
            "One or both recordings have no condition tags."
        );
    }

    #[test]
    fn comparison_handles_legacy_text_and_trends_dedupe_formats() {
        let folder = tempdir().unwrap();
        let legacy = folder.path().join("pupue-20200101-000000-000000.txt");
        fs::write(
            &legacy,
            "\u{feff}Pupue 1.9.0 · Diagnostics\nScreen capture    p50 2.00 ms · p95 3.00 ms · n=256\nColour detection  p50 0.02 ms · p95 0.05 ms · n=256\nUSB status RTT    p50 5.00 ms · p95 7.00 ms · n=256\n",
        )
        .unwrap();
        let later = summary(&[
            ("capture", 256, 2.10, 4.00),
            ("detect", 256, 0.05, 0.06),
            ("usb", 200, 6.00, 7.00),
        ]);
        let after = save_report_to(folder.path(), &snapshot(), &later, &[]).unwrap();
        let comparison = compare_reports(&legacy, &after).unwrap();
        let labels = by_label(&comparison);
        assert_eq!(labels["Screen capture"], "Tail slower · p50 2.00 → 2.10 ms");
        assert!(labels["Colour detection"].starts_with("Stable"));
        assert!(labels["USB status RTT"].starts_with("Typical slower"));
        assert!(comparison.contains(&(
            String::new(),
            "p95 3.00 → 4.00 ms · n 256 → 256".to_string(),
            None
        )));
        assert_eq!(
            by_label(&compare_recent_reports_in(folder.path()).unwrap())["Screen capture"],
            labels["Screen capture"]
        );
        let points =
            report_trends(&[after.with_extension("json"), after.clone(), legacy.clone()]).unwrap();
        let capture = &points["capture"];
        assert_eq!(capture.len(), 2);
        assert_eq!(
            (capture[0].samples, capture[0].p50, capture[0].p95),
            (256, 2.0, 3.0)
        );
        assert_eq!(
            (capture[1].samples, capture[1].p50, capture[1].p95),
            (256, 2.1, 4.0)
        );
        assert!(capture[0].saved_at < capture[1].saved_at);

        std::thread::sleep(Duration::from_millis(3));
        let sparse = save_report_to(
            folder.path(),
            &snapshot(),
            &summary(&[("capture", 256, 2.10, 4.00)]),
            &[],
        )
        .unwrap();
        assert_eq!(
            by_label(&compare_reports(&sparse, &after).unwrap())["Colour detection"],
            "Missing in one report"
        );

        let mut broken: Value =
            serde_json::from_str(&fs::read_to_string(after.with_extension("json")).unwrap())
                .unwrap();
        broken["measurements"]["capture"]["p95_ms"] = json!("NaN");
        let invalid_json = folder.path().join("invalid.json");
        fs::write(&invalid_json, serde_json::to_string(&broken).unwrap()).unwrap();
        assert!(compare_reports(&after, &invalid_json).is_err());
        let invalid = folder.path().join("invalid.txt");
        fs::write(&invalid, "Another application\n").unwrap();
        assert_eq!(
            compare_reports(&invalid, &after).unwrap_err(),
            "Expected a Pupue diagnostics report"
        );
        let oversized = folder.path().join("oversized.txt");
        fs::write(&oversized, vec![b'x'; 65537]).unwrap();
        assert_eq!(
            compare_reports(&after, &oversized).unwrap_err(),
            "Report exceeds 64 KiB"
        );
    }

    #[test]
    fn rows_include_latency_estimates_and_capture_details() {
        let mut data = snapshot();
        data["board"] = json!({"last_delay_ms": 5, "last_hold_ms": 14});
        let data_summary = summary(&[
            ("capture", 9, 2.0, 3.0),
            ("detect", 9, 0.5, 0.8),
            ("frame_gap", 9, 16.0, 18.0),
            ("notify", 9, 0.9, 1.2),
        ]);
        let display_rows = rows(&data, &data_summary);
        let labels = by_label(&display_rows);
        assert!(labels["Expected click"].starts_with("~16 ms"));
        assert!(labels["Expected click"].contains("detect 0.5"));
        assert!(labels["Expected click"].contains("notify 0.9"));
        assert!(labels["Expected click"].contains("board delay 5"));
        assert_eq!(labels["Last click"], "delay 5 ms · hold 14 ms");
        assert!(
            !by_label(&rows(&snapshot(), &summary(&[("usb", 2, 1.0, 2.0)])))
                .contains_key("Expected click")
        );
        let frame = json!({
            "diagnosis": "healthy", "slow_stage": "capture", "slow_ms": 30.0,
            "slow_counts": {"capture": 3, "detector": 0, "before_capture": 1, "between_ticks": 0}
        });
        assert_eq!(
            by_label(&capture_rows(&frame))["Задержки по причинам"],
            "захват 3 · до захвата 1"
        );
        let mut frame2 = frame.clone();
        frame2["capture_limited"] = json!(true);
        frame2["limited_frames"] = json!(12);
        assert!(by_label(&capture_rows(&frame2))["Нагрузка захвата"].starts_with("временно 60 FPS"));
        let mut frame3 = frame.clone();
        frame3["diagnosis"] = json!("delay 40 ms");
        assert_eq!(by_label(&capture_rows(&frame3))["Захват"], "задержка");
        let frame4 = json!({"diagnosis": "reopening display", "slow_stage": "", "slow_ms": 0.0});
        assert_eq!(by_label(&capture_rows(&frame4))["Захват"], "перезапуск");
    }

    #[test]
    fn measured_click_path_and_zone_magnifier() {
        let mut data = json!({
            "session": "Armed", "profile": "Loaded", "controller": "Connected",
            "capture": "Open", "fps": 60.0, "frames": 10, "errors": 0, "board": {}
        });
        let mut summary = summary(&[
            ("capture", 9, 2.0, 3.0),
            ("detect", 9, 0.5, 0.8),
            ("click", 12, 4.0, 9.0),
        ]);
        let rows_now = rows(&data, &summary);
        assert_eq!(
            by_label(&rows_now)["Measured path"],
            "p50 4.00 ms · p95 9.00 ms · n=12"
        );
        assert_eq!(tone_of(&rows_now, "Measured path"), Some("good"));
        assert!(!by_label(&rows_now).contains_key("Click path"));
        if let Some((_, click)) = summary.iter_mut().find(|(stage, _)| stage == "click") {
            click.p95 = 60.0;
        }
        let slow = rows(&data, &summary);
        assert_eq!(tone_of(&slow, "Measured path"), Some("warn"));
        data["board"] = json!({});

        let mut sample_rows: Vec<Value> = Vec::new();
        for y in 0..10 {
            let mut row = Vec::new();
            for x in 0..5 {
                let matched = x == 0 && y == 0;
                let rgb = if matched {
                    json!([250, 100, 250])
                } else {
                    json!([0, 0, 0])
                };
                row.push(json!([matched, rgb]));
            }
            sample_rows.push(Value::Array(row));
        }
        let sample = json!({"width": 5, "height": 10, "rows": sample_rows, "ratio": 0.2});
        let zone = zone_rows(Some(&sample), 5, 10, (0, 0), (250, 100, 250), 60);
        let text = zone
            .iter()
            .map(|(_, value, _)| value.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains('◆') && text.contains('·') && text.contains("5×10"));
        assert_eq!(zone_rows(None, 5, 10, (0, 0), (0, 0, 0), 60)[0].0, "Зона");
        assert_eq!(
            zone_rows(Some(&json!({})), 5, 10, (0, 0), (0, 0, 0), 60)[0].0,
            "Зона"
        );
        let width = zone_rows(Some(&sample), 5, 10, (-1, 2), (1, 2, 3), 5);
        assert_eq!(width[0].1, "5×10 · X -1 · Y +2");
    }

    #[test]
    fn board_health_and_host_mouse_rows() {
        let board = json!({
            "reset_flags": 12, "usb_host_ready": true, "mouse_ready": true,
            "usb_disconnects": 2, "mouse_disconnects": 3, "eeprom_source": 3,
            "eeprom_generation": 17, "flash_bytes": 3000, "min_free_ram_bytes": 420,
            "static_ram_bytes": 500, "malformed_reports": 1, "host_timeouts": 3
        });
        let health_rows = board_health_rows(&board);
        let labels = by_label(&health_rows);
        assert_eq!(labels["Last reset"], "Brownout, Watchdog");
        assert!(labels["USB Host"].ends_with("losses 2/3"));
        assert_eq!(labels["Board settings"], "Slot B · generation 17");
        assert_eq!(
            labels["Board resources"],
            "Flash 3000 B · Static RAM 500 B · Min free RAM 420 B"
        );
        assert_eq!(labels["Host errors"], "1 malformed reports · 3 timeouts");
        assert!(board_health_rows(&json!({"reset_flags": 1})).is_empty());
        let legacy = json!({
            "reset_flags": 0, "usb_host_ready": false, "mouse_ready": false,
            "usb_disconnects": 0, "mouse_disconnects": 0, "eeprom_source": 1
        });
        let legacy_rows = board_health_rows(&legacy);
        assert_eq!(
            by_label(&legacy_rows)["Last reset"],
            "Unavailable through the bootloader"
        );
        assert_eq!(
            by_label(&legacy_rows)["Board settings"],
            "Previous EEPROM format"
        );

        let mut data = snapshot();
        data["board"] = json!({
            "dropped": 7, "cmd_locked": 1, "mouse_ready": true,
            "reset_flags": 1, "usb_host_ready": true, "usb_disconnects": 2, "mouse_disconnects": 2
        });
        data["host_mouse"] = json!({
            "mouse_ready": true, "mouse_vid": 0x1234, "mouse_pid": 0x5678,
            "mouse_poll_ms": 1, "mouse_format": 3, "mouse_last_len": 8, "mouse_report_len": 8
        });
        let labels = by_label(&rows(&data, &summary(&[])));
        assert!(labels["Host mouse"].contains("VID 1234 · PID 5678"));
        assert!(labels["Mouse format"].contains("XY16 LE + wheel · selected 8 B · last 8 B"));
        assert_eq!(labels["Host polling"], "1 ms · USB Host Shield interval");
        assert_eq!(labels["Latency"], "Waiting for samples");
        data["host_mouse"]["mouse_vid"] = json!(0);
        assert!(!by_label(&rows(&data, &summary(&[]))).contains_key("Host mouse"));
    }

    #[test]
    fn trend_history_is_validated_and_exported_with_a_readable_table() {
        let points = json!([trend_point(0.0, 60.0), trend_point(60.0, 120.0)]);
        assert!(trend_valid(&points));
        assert!(!trend_valid(&json!([
            trend_point(60.0, 120.0),
            trend_point(0.0, 60.0)
        ])));
        let mut extra = trend_point(0.0, 60.0);
        extra["unknown"] = json!(1);
        assert!(!trend_valid(&json!([extra])));
        let mut bad = trend_point(0.0, 60.0);
        bad["fps"] = json!("unsafe");
        assert!(!trend_valid(&json!([bad])));
        let mut bad = trend_point(0.0, 60.0);
        bad["cpu"] = json!(-1.0);
        assert!(!trend_valid(&json!([bad])));
        let mut null_ok = trend_point(0.0, 60.0);
        null_ok["fps"] = Value::Null;
        assert!(trend_valid(&json!([null_ok])));
        assert!(!trend_valid(&Value::Array(vec![
            trend_point(0.0, 60.0);
            66
        ])));
        let mut overlap = trend_point(0.0, 60.0);
        overlap["start_s"] = json!(30.0);
        overlap["end_s"] = json!(90.0);
        overlap["active_s"] = json!(60.0);
        assert!(!trend_valid(&json!([trend_point(0.0, 60.0), overlap])));
        let mut forward = trend_point(0.0, 60.0);
        forward["start_s"] = json!(120.0);
        forward["end_s"] = json!(180.0);
        forward["active_s"] = json!(60.0);
        assert!(trend_valid(&json!([trend_point(0.0, 60.0), forward])));

        let folder = tempdir().unwrap();
        let mut data = snapshot();
        data["trend"] = points.clone();
        let output = save_report_to(
            folder.path(),
            &data,
            &summary(&[("capture", 40, 4.0, 9.0)]),
            &[],
        )
        .unwrap();
        let exported: Value =
            serde_json::from_str(&fs::read_to_string(output.with_extension("json")).unwrap())
                .unwrap();
        assert_eq!(exported["trend"], points);
        let text = fs::read_to_string(&output).unwrap();
        assert!(text.contains("Динамика сеанса"));
        assert!(text.contains("0:00–1:00 | 60 | 60 | 60 | 20 | 35 | 0 | 0 | 0 | 2 | 5 | 251 | 200"));
        let size = fs::metadata(&output).unwrap().len();
        let json_size = fs::metadata(output.with_extension("json")).unwrap().len();
        assert!(size <= 65536 && json_size <= 65536);
        read_report(&output).unwrap();
        read_report(&output.with_extension("json")).unwrap();

        std::thread::sleep(Duration::from_millis(3));
        let mut invalid = snapshot();
        invalid["trend"] = json!([{"start_s": 0}]);
        let clean = save_report_to(folder.path(), &invalid, &summary(&[]), &[]).unwrap();
        let clean_json: Value =
            serde_json::from_str(&fs::read_to_string(clean.with_extension("json")).unwrap())
                .unwrap();
        assert!(clean_json.get("trend").is_none());
        assert!(!fs::read_to_string(&clean)
            .unwrap()
            .contains("Динамика сеанса"));
    }

    #[test]
    fn plain_rows_translate_symbols_and_report_files_prefer_json() {
        assert_eq!(translate_plain("A → B · C — D"), "A -> B | C - D");
        let folder = tempdir().unwrap();
        let txt = folder.path().join("pupue-20240101-010101-000001.txt");
        let json_path = folder.path().join("pupue-20240101-010101-000001.json");
        fs::write(&txt, "x").unwrap();
        fs::write(&json_path, "{}").unwrap();
        fs::write(folder.path().join("pupue-20240101-010101-000002.txt"), "x").unwrap();
        fs::write(folder.path().join("other.txt"), "x").unwrap();
        assert_eq!(
            report_files_in(folder.path()),
            vec![
                folder.path().join("pupue-20240101-010101-000002.txt"),
                json_path
            ]
        );
        assert!(report_files_in(&folder.path().join("missing")).is_empty());
    }

    #[test]
    fn cli_wrappers_report_failures_and_dispatch() {
        let missing = Path::new("C:/definitely/not/a/report.txt");
        assert_eq!(run_compare_reports(missing, missing), 1);
        assert_eq!(run_report_trends(&[missing.to_path_buf()]), 1);
        let cli = crate::cli::Cli::default();
        assert!(run_report_command(&cli).is_none());
        let cli = crate::cli::Cli {
            report_trends: Some(vec![missing.to_path_buf()]),
            ..Default::default()
        };
        assert_eq!(run_report_command(&cli), Some(1));
        let cli = crate::cli::Cli {
            compare_reports: Some(vec![missing.to_path_buf(), missing.to_path_buf()]),
            ..Default::default()
        };
        assert_eq!(run_report_command(&cli), Some(1));
    }
}
