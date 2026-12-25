//! Passive, aggregate-only USB Host Shield diagnostics. Port of
//! \`core/hardware_lab.py\` (\`--hardware-lab\`).
//!
//! The lab never arms the controller. It records the existing status/report
//! counters into a health CSV, computes deltas for the POST/health counters,
//! saves a local JSON report and optionally correlates an external voltage CSV.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::codec;
use crate::config::Config;
use crate::diagnostics::{self, Row};
use crate::hidlink::RawHidLink;
use crate::power_diagnostics::{self, HealthLink, HealthObserver};

pub const EVENTS: [(u64, &str); 6] = [
    (1, "watchdog"),
    (2, "brownout"),
    (3, "USB init"),
    (4, "USB state"),
    (5, "USB restart"),
    (6, "safe boot"),
];
pub const LAYOUT: [(u64, &str); 3] = [(1, "XY8"), (2, "XY8 + wheel"), (3, "XY16 LE + wheel")];
pub const BRIDGE: [&str; 6] = [
    "poll_errors",
    "learning_reports",
    "other_reports",
    "policy_reports",
    "usb_wakeups",
    "movement_overflows",
];
pub const EXTENDED: [&str; 20] = [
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
pub const COUNTERS: [&str; 6] = [
    "reports",
    "dropped",
    "malformed_reports",
    "wheel_events",
    "mouse_disconnects",
    "usb_disconnects",
];

fn row(label: &str, message: impl Into<String>, tone: Option<&'static str>) -> Row {
    (label.to_string(), message.into(), tone)
}

fn truthy(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        _ => false,
    }
}

#[allow(dead_code)]
fn text_value(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn int_value(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// Rows for the extended controller health fields in a POST/selftest dict.
pub fn controller_rows(post: &Value) -> Vec<Row> {
    if post.get("safe_boot").is_none() {
        return Vec::new();
    }
    let history = post
        .get("fault_history")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let index = item.as_u64().unwrap_or(0);
                    EVENTS
                        .iter()
                        .find(|(event, _)| *event == index)
                        .map(|(_, name)| *name)
                        .unwrap_or("?")
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let safe_boot = truthy(post, "safe_boot");
    let crash_streak = int_value(post, "crash_streak");
    let eeprom_fault = truthy(post, "eeprom_fault");
    let mut rows = vec![
        row(
            "Режим платы",
            if safe_boot {
                "Только мышь"
            } else {
                "Обычный"
            },
            Some(if safe_boot { "warn" } else { "good" }),
        ),
        row(
            "Сбои запуска",
            crash_streak.to_string(),
            if crash_streak != 0 {
                Some("warn")
            } else {
                None
            },
        ),
        row(
            "Восстановление USB",
            int_value(post, "recovery_attempts").to_string(),
            if truthy(post, "host_recovery_pending") {
                Some("warn")
            } else {
                None
            },
        ),
        row(
            "EEPROM",
            if !eeprom_fault {
                format!(
                    "{} записей настроек с запуска",
                    int_value(post, "policy_commits")
                )
            } else {
                "Ошибка записи".to_string()
            },
            if eeprom_fault { Some("warn") } else { None },
        ),
        row(
            "Журнал платы",
            if history.is_empty() {
                "Пусто".to_string()
            } else {
                history
            },
            None,
        ),
        row(
            "Кнопки",
            format!(
                "≤5 мс · {}   ≥2 с · {}",
                int_value(post, "quick_edges"),
                int_value(post, "long_holds")
            ),
            None,
        ),
    ];
    if post.get("poll_errors").is_some() {
        let poll_errors = int_value(post, "poll_errors");
        rows.extend([
            row(
                "Формат мыши",
                if truthy(post, "descriptor_known") {
                    "По дескриптору"
                } else if truthy(post, "descriptor_fallback") {
                    "По отчётам или ручной настройке"
                } else {
                    "По отчётам"
                },
                None,
            ),
            row(
                "Опрос Shield",
                format!(
                    "Сбоев {} · код {:02X} · пробуждений {}",
                    poll_errors,
                    int_value(post, "last_poll_code"),
                    int_value(post, "usb_wakeups")
                ),
                if poll_errors != 0 { Some("warn") } else { None },
            ),
            row(
                "Пропущено",
                format!(
                    "Обучение {} · другой ID/размер {} · профиль {}",
                    int_value(post, "learning_reports"),
                    int_value(post, "other_reports"),
                    int_value(post, "policy_reports")
                ),
                None,
            ),
            row(
                "Защита буфера",
                format!(
                    "Досрочных отправок {}",
                    int_value(post, "movement_overflows")
                ),
                None,
            ),
        ]);
    }
    rows
}

fn layout_name(format: Option<u64>) -> Option<&'static str> {
    let format = format?;
    LAYOUT
        .iter()
        .find(|(number, _)| *number == format)
        .map(|(_, name)| *name)
}

/// Classify the observed mouse report length/format against the profile pin
/// and the USB Host descriptors.
pub fn layout(post: &Value, stats: &Value, requested: Option<i64>) -> Value {
    let truthy_len = |value: Option<&Value>| -> Option<u64> {
        value.and_then(Value::as_u64).filter(|length| *length != 0)
    };
    let length =
        truthy_len(post.get("mouse_report_len")).or_else(|| truthy_len(stats.get("mouse_len")));
    let expected: Option<u64> = length.and_then(|length| match length {
        3 => Some(1),
        4 | 5 => Some(2),
        6..=15 => Some(3),
        _ => None,
    });
    let format = post.get("mouse_format").and_then(Value::as_u64);
    let requested = requested.filter(|value| *value != 0);
    let state =
        if stats.get("mouse_ready").and_then(Value::as_bool) == Some(false) || length.is_none() {
            "unobserved"
        } else if requested.is_some() && requested.map(|value| value as u64) != length {
            "profile-mismatch"
        } else if expected.is_none() || (format.is_some() && format != expected) {
            "check-format"
        } else if format.is_some() {
            "consistent"
        } else {
            "length-only"
        };
    json!({
        "status": state,
        "length": length,
        "format": layout_name(format),
        "poll_ms": post.get("mouse_poll_ms").cloned().unwrap_or(Value::Null),
    })
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

/// Aggregate state for one Hardware Lab run. The observer hooks receive
/// already-parsed JSON status snapshots (the same keys as the Python dicts).
#[derive(Debug, Clone)]
pub struct Lab {
    pub expected_build: u16,
    pub requested_len: Option<i64>,
    pub before: Value,
    pub post: Value,
    pub last: Value,
    pub last_at: f64,
    pub max_gap: f64,
    pub samples: u64,
    pub offline: u64,
    pub resets: u64,
    pub buttons: u32,
    pub sizes: BTreeSet<u64>,
    pub totals: Vec<(String, i64)>,
}

impl Default for Lab {
    fn default() -> Self {
        Self {
            expected_build: 0,
            requested_len: None,
            before: empty_object(),
            post: empty_object(),
            last: empty_object(),
            last_at: 0.0,
            max_gap: 0.0,
            samples: 0,
            offline: 0,
            resets: 0,
            buttons: 0,
            sizes: BTreeSet::new(),
            totals: Vec::new(),
        }
    }
}

impl Lab {
    pub fn new(cfg: &Config) -> Self {
        Self {
            expected_build: cfg.expected_build(),
            requested_len: cfg.get("mouse_report_len").and_then(Value::as_i64),
            ..Self::default()
        }
    }

    fn add_total(&mut self, key: &str, value: i64) {
        if let Some((_, total)) = self.totals.iter_mut().find(|(name, _)| name == key) {
            *total += value;
        } else {
            self.totals.push((key.to_string(), value));
        }
    }

    /// Validate the connected board identity and read the pre-run POST.
    pub fn start(&mut self, identity: &Value, link: &mut dyn HealthLink) -> Result<(), String> {
        let proto = identity.get("proto").and_then(Value::as_i64);
        let firmware = identity.get("firmware").and_then(Value::as_i64);
        let build = identity.get("build").and_then(Value::as_i64);
        let version_mismatch = proto != Some(i64::from(codec::PROTO_VERSION))
            || firmware != Some(i64::from(codec::FIRMWARE_VERSION));
        let build_mismatch =
            self.expected_build != 0 && build != Some(i64::from(self.expected_build));
        if version_mismatch || build_mismatch {
            return Err("Board version or build does not match the client profile.".to_string());
        }
        self.before = link.read_selftest(300).unwrap_or_else(empty_object);
        Ok(())
    }

    /// Consume one status snapshot. Only an idle board may be observed.
    pub fn observe(&mut self, elapsed: f64, stats: &Value) -> Result<(), String> {
        let idle = stats.get("state").and_then(Value::as_i64) == Some(0)
            && stats.get("trigger_on").and_then(Value::as_bool) == Some(false);
        if !idle {
            return Err("Hardware Lab requires an idle board.".to_string());
        }
        self.max_gap = self.max_gap.max(elapsed - self.last_at);
        self.samples += 1;
        if stats.get("mouse_ready").and_then(Value::as_bool) == Some(false) {
            self.offline += 1;
        }
        if let Some(length) = stats.get("mouse_len").and_then(Value::as_u64) {
            if length != 0 {
                self.sizes.insert(length);
            }
        }
        self.buttons |= (stats
            .get("physical_buttons")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32)
            & 31;
        if self.last.as_object().is_some_and(|map| !map.is_empty()) {
            // At most 10000 physical reports per second. Reject discontinuities,
            // including resets of the 16-bit counters, instead of adding 65536.
            let gap = elapsed - self.last_at;
            let mut deltas: Vec<(String, i64)> = Vec::new();
            for key in COUNTERS {
                let Some(current) = stats.get(key).and_then(Value::as_i64) else {
                    continue;
                };
                let Some(previous) = self.last.get(key).and_then(Value::as_i64) else {
                    continue;
                };
                let delta = if key == "reports" || key == "dropped" {
                    (current - previous) & 0xFFFF
                } else {
                    current - previous
                };
                deltas.push((key.to_string(), delta));
            }
            let discontinuity = deltas
                .iter()
                .any(|(_, value)| *value < 0 || (*value as f64) > 10000.0 * gap + 10.0);
            if discontinuity {
                self.resets += 1;
            } else {
                for (key, value) in deltas {
                    self.add_total(&key, value);
                }
            }
        }
        self.last_at = elapsed;
        self.last = stats.clone();
        Ok(())
    }

    /// Read the post-run POST.
    pub fn finish(&mut self, link: &mut dyn HealthLink) {
        self.post = link.read_selftest(300).unwrap_or_else(empty_object);
    }

    /// Build the Hardware Lab report (same keys as the Python dict).
    pub fn report(&self, seconds: f64) -> Value {
        let mouse = layout(&self.post, &self.last, self.requested_len);
        let mut alerts: Vec<String> = self
            .totals
            .iter()
            .filter(|(key, value)| key != "wheel_events" && key != "reports" && *value != 0)
            .map(|(key, _)| key.clone())
            .collect();
        if self.resets != 0 {
            alerts.push("counter-discontinuity".to_string());
        }
        if self.offline != 0 {
            alerts.push("mouse-offline".to_string());
        }
        let status = mouse.get("status").and_then(Value::as_str).unwrap_or("");
        if status != "consistent" && status != "length-only" {
            alerts.push(status.to_string());
        }
        for key in ["safe_boot", "eeprom_fault", "host_recovery_pending"] {
            if truthy(&self.post, key) {
                alerts.push(key.to_string());
            }
        }
        let mut button_events = Map::new();
        if self.resets == 0 {
            for key in ["quick_edges", "long_holds"] {
                let (Some(before), Some(after)) = (
                    self.before.get(key).and_then(Value::as_i64),
                    self.post.get(key).and_then(Value::as_i64),
                ) else {
                    continue;
                };
                if before <= after {
                    button_events.insert(key.to_string(), Value::from(after - before));
                }
            }
        }
        if ["quick_edges", "long_holds"]
            .iter()
            .any(|key| self.post.get(*key).and_then(Value::as_u64) == Some(65535))
        {
            alerts.push("button-counter-saturated".to_string());
        }
        let mut bridge = Map::new();
        for key in BRIDGE {
            if self.resets != 0 {
                continue;
            }
            let (Some(end), Some(begin)) = (
                self.post.get(key).and_then(Value::as_i64),
                self.before.get(key).and_then(Value::as_i64),
            ) else {
                continue;
            };
            let saturated_end =
                if key == BRIDGE[BRIDGE.len() - 2] || key == BRIDGE[BRIDGE.len() - 1] {
                    255
                } else {
                    65535
                };
            if end < begin || end == saturated_end {
                alerts.push(format!("{key}-unreliable"));
                continue;
            }
            let delta = end - begin;
            bridge.insert(key.to_string(), Value::from(delta));
            if (key == "poll_errors" || key == "policy_reports") && delta != 0 {
                alerts.push(key.to_string());
            }
        }
        let counters: Map<String, Value> = self
            .totals
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(*value)))
            .collect();
        let mut controller = Map::new();
        for key in EXTENDED {
            if let Some(value) = self.post.get(key) {
                controller.insert(key.to_string(), value.clone());
            }
        }
        let mut resources = Map::new();
        for key in [
            "min_free_ram_bytes",
            "static_ram_bytes",
            "flash_bytes",
            "eeprom_generation",
            "reset_flags",
        ] {
            if let Some(value) = self.last.get(key) {
                resources.insert(key.to_string(), value.clone());
            }
        }
        let has_physical_buttons = self.last.get("physical_buttons").is_some();
        let offline_samples = if self.last.get("mouse_ready").is_some() {
            Value::from(self.offline)
        } else {
            Value::Null
        };
        let sizes: Vec<u64> = self.sizes.iter().copied().collect();
        let firmware = self.last.get("firmware").cloned().unwrap_or(Value::Null);
        let protocol = self.last.get("proto").cloned().unwrap_or(Value::Null);
        let resets = self.resets;
        let activity_observed = self
            .totals
            .iter()
            .find(|(key, _)| key == "reports")
            .is_some_and(|(_, value)| *value != 0);
        json!({
            "kind": "pupue-hardware-lab",
            "bridge_deltas": Value::Object(bridge),
            "schema_version": 1,
            "pupue_version": crate::VERSION,
            "duration_s": seconds,
            "samples": self.samples,
            "max_status_gap_ms": (self.max_gap * 1000.0 * 100.0).round() / 100.0,
            "firmware": firmware,
            "protocol": protocol,
            "mouse": mouse,
            "sizes": sizes,
            "offline_samples": offline_samples,
            "observed_button_count": if has_physical_buttons { Value::from(self.buttons.count_ones()) } else { Value::Null },
            "button_events": Value::Object(button_events),
            "usb_counters_available": self.last.get("usb_disconnects").is_some(),
            "counters": Value::Object(counters),
            "resets": resets,
            "alerts": alerts,
            "activity_observed": activity_observed,
            "controller": Value::Object(controller),
            "resources": Value::Object(resources),
            "power": Value::Null,
        })
    }
}

/// A \`HealthLink\` adapter around the typed \`RawHidLink\` for the
/// \`power_diagnostics::record_health\` loop.
pub struct BenchHealthLink<'a> {
    link: &'a RawHidLink,
}

impl<'a> BenchHealthLink<'a> {
    pub fn new(link: &'a RawHidLink) -> Self {
        Self { link }
    }
}

impl HealthLink for BenchHealthLink<'_> {
    fn connect(&mut self) -> bool {
        self.link.connect()
    }

    fn handshake(&mut self) -> Value {
        self.link.handshake().to_json()
    }

    fn read_stats(&mut self, timeout_ms: u32) -> Option<Value> {
        self.link
            .read_stats(timeout_ms)
            .map(|stats| stats.to_json())
    }

    fn read_selftest(&mut self, timeout_ms: u32) -> Option<Value> {
        self.link
            .read_selftest(timeout_ms)
            .map(|info| crate::hidlink::selftest_to_json(&info))
    }

    fn list_interfaces(&self) -> Vec<String> {
        self.link
            .list_interfaces()
            .into_iter()
            .map(|item| item.path)
            .collect()
    }

    fn stats_io_error_count(&self) -> u32 {
        self.link.stats_io_error_count() as u32
    }

    fn close(&mut self) {
        self.link.close()
    }
}

impl HealthObserver for Lab {
    fn start(&mut self, identity: &Value, link: &mut dyn HealthLink) -> Result<(), String> {
        Lab::start(self, identity, link)
    }

    fn observe(&mut self, elapsed: f64, status: &Value) -> Result<(), String> {
        Lab::observe(self, elapsed, status)
    }

    fn finish(&mut self, link: &mut dyn HealthLink) {
        Lab::finish(self, link)
    }
}

fn replace_file(path: &Path, payload: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let unique = format!(
        ".lab-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or(0)
    );
    let temporary = parent.join(unique);
    std::fs::write(&temporary, payload).map_err(|error| error.to_string())?;
    match std::fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error.to_string())
        }
    }
}

fn run_inner(cfg: &Config, seconds: f64, voltage: Option<&Path>) -> Result<i32, String> {
    let mut lab = Lab::new(cfg);
    let folder = diagnostics::report_folder().join("lab");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let now = chrono::Local::now();
    let name = folder.join(format!("lab-{}.json", now.format("%Y%m%d-%H%M%S-%6f")));
    let health = name.with_extension("csv");
    let link = RawHidLink::new(cfg);
    let mut adapter = BenchHealthLink::new(&link);
    power_diagnostics::record_health(&health, seconds, &mut adapter, Some(&mut lab))?;
    let mut result = lab.report(seconds);
    if let Some(voltage_path) = voltage {
        let usb_counters = result
            .get("usb_counters_available")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !usb_counters {
            if let Some(alerts) = result.get_mut("alerts").and_then(Value::as_array_mut) {
                alerts.push(Value::from("voltage-needs-usb-counters"));
            }
        } else {
            let power = power_diagnostics::compare_power(voltage_path, &health)?;
            let below = power
                .get("below_limit_samples")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if let Some(object) = result.as_object_mut() {
                object.insert("power".to_string(), power);
            }
            if below != 0 {
                if let Some(alerts) = result.get_mut("alerts").and_then(Value::as_array_mut) {
                    alerts.push(Value::from("voltage-below-limit"));
                }
            }
        }
    }
    let mut payload = serde_json::to_string_pretty(&result).map_err(|error| error.to_string())?;
    payload.push('\n');
    replace_file(&name, payload.as_bytes())?;
    println!(
        "{}",
        serde_json::to_string(&result).map_err(|error| error.to_string())?
    );
    println!("Hardware Lab: {}", name.display());
    let alerting = result
        .get("alerts")
        .and_then(Value::as_array)
        .is_some_and(|alerts| !alerts.is_empty());
    Ok(if alerting { 1 } else { 0 })
}

/// \`--hardware-lab\`: passive 30 s aggregate diagnostics, optionally correlated
/// with an external \`seconds,volts\` CSV.
pub fn run(cfg: &Config, seconds: f64, voltage: Option<&Path>) -> i32 {
    match run_inner(cfg, seconds, voltage) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Hardware Lab failed: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> Config {
        Config::from_defaults("lab-test.json")
    }

    fn full_post() -> Value {
        let mut post = json!({
            "proto": 5,
            "firmware": 7,
            "usb_ready": true,
            "eeprom_ok": true,
            "watchdog": true,
            "rawhid": true,
            "build": 1234,
            "mouse_ready": true,
            "mouse_vid": 0x1038,
            "mouse_pid": 0x1820,
            "mouse_poll_ms": 1,
            "mouse_report_len": 8,
            "mouse_last_len": 8,
            "mouse_format": 2,
            "peak_stack_bytes": 300,
            "safe_boot": true,
            "eeprom_fault": false,
            "host_recovery_pending": false,
            "crash_streak": 0,
            "recovery_attempts": 0,
            "journal_seq": 257,
            "policy_commits": 3,
            "fault_history": [3, 1],
            "quick_edges": 511,
            "long_holds": 513,
            "manual_mouse_only": false,
            "descriptor_known": true,
            "descriptor_fallback": false,
            "last_poll_code": 0xBE,
            "poll_errors": 510,
            "learning_reports": 1,
            "other_reports": 0,
            "policy_reports": 2,
            "usb_wakeups": 1,
            "movement_overflows": 2,
        });
        let _ = &mut post;
        post
    }

    #[test]
    fn controller_rows_show_extended_health() {
        let post = full_post();
        let rows = controller_rows(&post);
        assert!(rows.iter().any(|(label, _, _)| label == "Опрос Shield"));
        assert!(rows
            .iter()
            .any(|(_, message, _)| message.contains("Shield") || message.contains("Сбоев 510")));
        assert_eq!(rows[0].1, "Только мышь");
        assert_eq!(rows[0].2, Some("warn"));
        let by_label: Map<String, Value> = rows
            .iter()
            .map(|(label, message, _)| (label.clone(), Value::from(message.clone())))
            .collect();
        assert!(by_label["Журнал платы"]
            .as_str()
            .unwrap()
            .contains("USB init"));
        assert!(by_label["Журнал платы"]
            .as_str()
            .unwrap()
            .contains("watchdog"));
        assert_eq!(by_label["Формат мыши"], "По дескриптору");
        assert_eq!(by_label["Защита буфера"], "Досрочных отправок 2");
    }

    #[test]
    fn layout_classifies_lengths_formats_and_pins() {
        let stats = json!({"mouse_len": 8, "mouse_ready": true});
        assert_eq!(layout(&json!({}), &stats, Some(0))["status"], "length-only");
        assert_eq!(
            layout(
                &json!({"mouse_report_len": 4, "mouse_format": 2}),
                &stats,
                None
            )["status"],
            "consistent"
        );
        assert_eq!(
            layout(&json!({"mouse_format": 1}), &stats, None)["status"],
            "check-format"
        );
        assert_eq!(
            layout(&json!({}), &stats, Some(7))["status"],
            "profile-mismatch"
        );
        assert_eq!(
            layout(
                &json!({}),
                &json!({"mouse_ready": false, "mouse_len": 8}),
                None
            )["status"],
            "unobserved"
        );
        assert_eq!(
            layout(&json!({}), &json!({"mouse_ready": true}), None)["status"],
            "unobserved"
        );
        assert_eq!(
            layout(
                &json!({"mouse_report_len": 8, "mouse_format": 2}),
                &stats,
                None
            )["format"],
            "XY8 + wheel"
        );
        assert_eq!(
            layout(&json!({"mouse_report_len": 8}), &stats, None)["poll_ms"],
            Value::Null
        );
        assert_eq!(
            layout(
                &json!({"mouse_report_len": 8, "mouse_poll_ms": 1}),
                &stats,
                None
            )["poll_ms"],
            1
        );
        // descriptor length pick: 3 -> XY8, 4/5 -> XY8 + wheel, 6..=15 -> XY16
        assert_eq!(
            layout(&json!({}), &json!({"mouse_len": 3}), None)["length"],
            3
        );
        assert_eq!(
            layout(
                &json!({"mouse_report_len": 16, "mouse_format": 3}),
                &json!({"mouse_len": 16}),
                None
            )["status"],
            "check-format"
        );
    }

    struct FakeHealthLink {
        selftest: Option<Value>,
        closed: bool,
    }

    impl HealthLink for FakeHealthLink {
        fn connect(&mut self) -> bool {
            true
        }
        fn handshake(&mut self) -> Value {
            json!({})
        }
        fn read_stats(&mut self, _timeout_ms: u32) -> Option<Value> {
            None
        }
        fn read_selftest(&mut self, _timeout_ms: u32) -> Option<Value> {
            self.selftest.clone()
        }
        fn close(&mut self) {
            self.closed = true;
        }
    }

    #[test]
    fn lab_counts_wraps_and_flags_safe_boot() {
        let mut item = Lab::new(&cfg());
        let post = full_post();
        let mut device = FakeHealthLink {
            selftest: Some(post.clone()),
            closed: false,
        };
        assert!(item
            .start(&json!({"proto": 1, "firmware": 1}), &mut device)
            .is_err());
        item.start(
            &json!({"proto": 5, "firmware": crate::codec::FIRMWARE_VERSION}),
            &mut device,
        )
        .unwrap();
        let base = json!({"trigger_on": false, "state": 0, "mouse_len": 8, "reports": 65530, "dropped": 0, "mouse_disconnects": 2});
        item.observe(0.0, &base).unwrap();
        item.observe(0.25, &json!({"trigger_on": false, "state": 0, "mouse_len": 8, "reports": 200, "dropped": 0, "mouse_disconnects": 2})).unwrap();
        item.finish(&mut device);
        let result = item.report(0.25);
        assert_eq!(result["counters"]["reports"], 206);
        assert!(result["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "safe_boot"));
        assert_eq!(result["kind"], "pupue-hardware-lab");
        assert_eq!(result["schema_version"], 1);
        assert_eq!(result["pupue_version"], crate::VERSION);
        assert_eq!(result["activity_observed"], true);
        assert_eq!(result["mouse"]["status"], "check-format");
        assert_eq!(result["observed_button_count"], Value::Null);
        assert_eq!(result["offline_samples"], Value::Null);
        assert_eq!(result["power"], Value::Null);
        assert_eq!(result["sizes"], json!([8]));

        item.observe(0.5, &json!({"trigger_on": false, "state": 0, "mouse_len": 8, "reports": 201, "dropped": 0, "mouse_disconnects": 1})).unwrap();
        assert_eq!(item.resets, 1);
        assert!(item
            .observe(1.0, &json!({"trigger_on": true, "state": 0, "reports": 1}))
            .is_err());
        assert!(item
            .observe(1.0, &json!({"trigger_on": false, "state": 1, "reports": 1}))
            .is_err());
        assert!(
            !device.closed,
            "the lab never closes a link it does not own"
        );
    }

    #[test]
    fn lab_uses_counter_deltas_and_saturation_rules() {
        let mut lab = Lab::new(&cfg());
        let post = full_post();
        let mut before = post.clone();
        before["poll_errors"] = json!(509);
        lab.before = before;
        lab.post = post.clone();
        let report = lab.report(2.0);
        assert_eq!(report["bridge_deltas"]["poll_errors"], 1);
        assert!(!report["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "movement_overflows"));
        assert!(!report["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "policy_reports"));
        assert!(report["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "poll_errors"));

        lab.before["movement_overflows"] = json!(1);
        assert!(!lab.report(2.0)["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "movement_overflows"));
        lab.post["poll_errors"] = json!(65535);
        assert!(lab.report(2.0)["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "poll_errors-unreliable"));
        assert!(lab.report(2.0)["bridge_deltas"]
            .get("poll_errors")
            .is_none());
        lab.post["usb_wakeups"] = json!(255);
        assert!(lab.report(2.0)["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "usb_wakeups-unreliable"));
        lab.post["quick_edges"] = json!(65535);
        assert!(lab.report(2.0)["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "button-counter-saturated"));
    }

    #[test]
    fn lab_report_tracks_button_deltas_and_profile_pin() {
        let mut lab = Lab::new(&cfg());
        lab.before = json!({
            "quick_edges": 10, "long_holds": 20, "poll_errors": 0, "usb_wakeups": 0,
            "learning_reports": 0, "other_reports": 0, "policy_reports": 0, "movement_overflows": 0,
        });
        lab.post = json!({
            "quick_edges": 13, "long_holds": 20, "poll_errors": 0, "usb_wakeups": 2,
            "learning_reports": 5, "other_reports": 1, "policy_reports": 0, "movement_overflows": 120,
            "mouse_report_len": 8, "mouse_format": 3,
        });
        lab.last = json!({"proto": 5, "firmware": 7, "mouse_ready": true, "mouse_len": 8,
                          "usb_disconnects": 0, "reset_flags": 0, "physical_buttons": 5,
                          "host_timeouts": 0, "malformed_reports": 0});
        lab.buttons = 5;
        lab.sizes.insert(8);
        let report = lab.report(1.0);
        assert_eq!(report["button_events"]["quick_edges"], 3);
        assert_eq!(report["button_events"]["long_holds"], 0);
        assert_eq!(report["bridge_deltas"]["learning_reports"], 5);
        assert_eq!(report["bridge_deltas"]["movement_overflows"], 120);
        assert_eq!(report["observed_button_count"], 2);
        assert_eq!(report["sizes"], json!([8]));
        assert_eq!(report["mouse"]["status"], "consistent");
        assert!(!report["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "movement_overflows"));
    }

    #[test]
    fn lab_detects_counter_discontinuities() {
        let mut lab = Lab::new(&cfg());
        let baseline = json!({"trigger_on": false, "state": 0, "reports": 100, "dropped": 0, "mouse_len": 8, "mouse_ready": true});
        lab.observe(0.0, &baseline).unwrap();
        lab.observe(0.25, &json!({"trigger_on": false, "state": 0, "reports": 100, "dropped": 0, "mouse_len": 8, "mouse_ready": true})).unwrap();
        assert_eq!(lab.resets, 0);
        // A reset of the 16-bit counter would look like a huge wrap; reject it.
        lab.observe(0.5, &json!({"trigger_on": false, "state": 0, "reports": 1, "dropped": 0, "mouse_len": 8, "mouse_ready": true})).unwrap();
        assert_eq!(lab.resets, 1);
        assert_eq!(
            lab.totals
                .iter()
                .find(|(key, _)| key == "reports")
                .map(|(_, value)| *value),
            Some(0)
        );
        let report = lab.report(0.5);
        assert!(report["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "counter-discontinuity"));
    }

    #[test]
    fn lab_marks_mouse_offline_and_unobserved_alerts() {
        let mut lab = Lab::new(&cfg());
        let status = json!({"trigger_on": false, "state": 0, "reports": 5, "dropped": 0,
                            "mouse_len": 8, "mouse_ready": false, "usb_disconnects": 0});
        lab.observe(0.0, &status).unwrap();
        let report = lab.report(1.0);
        assert_eq!(report["offline_samples"], 1);
        let alerts = report["alerts"].as_array().unwrap();
        assert!(alerts.iter().any(|value| value == "mouse-offline"));
        assert!(alerts.iter().any(|value| value == "unobserved"));
    }
}
