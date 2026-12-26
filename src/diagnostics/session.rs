//! Projection shared by the diagnostics panel, journal and support export.
use super::{FRAME_HEALTH_FIELDS, QUALITY_FIELDS};
use serde_json::{json, Map, Value};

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

/// Keep measured zeros distinct from legacy placeholders. An old journal may
/// omit the counter entirely, so only an explicit zero rules out a sample.
fn check_sample(fields: &mut Map<String, Value>, key: &str, missing: bool) {
    if let Some(value) = fields.get_mut(key) {
        if missing || !value.as_f64().is_some_and(|v| v >= 0.0) {
            *value = Value::Null;
        }
    }
}

pub(super) fn quality_metrics(source: &Value) -> Map<String, Value> {
    let mut quality = measurements(&source["quality"], &QUALITY_FIELDS);
    for (field, value) in &mut quality {
        if field != "last_reply_age_s" && value.as_u64().is_none() {
            *value = Value::Null;
        }
    }
    let missing = source["conditions"]["topology"] == "capture-only"
        || source["controller_tone"] == "warn"
        || source["quality"]["replies"] == 0;
    check_sample(&mut quality, "last_reply_age_s", missing);
    quality
}

/// The synchronous and asynchronous counters cover separate operations.
pub(super) fn timeout_count(quality: &Value) -> u64 {
    quality["timeouts"]
        .as_u64()
        .unwrap_or_default()
        .saturating_add(quality["sync_timeouts"].as_u64().unwrap_or_default())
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
    let no_frames = frame["frames"] == 0;
    check_sample(&mut health, "last_frame_ms", no_frames);
    for name in [
        "gap_p50_ms",
        "gap_p95_ms",
        "gap_p99_ms",
        "recent_gap_p99_ms",
    ] {
        check_sample(&mut health, name, no_frames || frame["intervals"] == 0);
    }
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
    json!({
        "frame_health": object_or_null(health),
        "quality": object_or_null(quality_metrics(source)),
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
    let quality = &readings["quality"];
    for (count, problem, title, action) in [
        (
            quality["consecutive_misses"].as_u64().unwrap_or_default(),
            "device.no_reply",
            "Нет ответа платы",
            "reconnect",
        ),
        (
            timeout_count(quality),
            "device.timeouts",
            "Превышено время ожидания ответа",
            "check_connection",
        ),
        (
            quality["io_errors"].as_u64().unwrap_or_default(),
            "device.io_error",
            "Ошибки связи с платой",
            "check_connection",
        ),
    ] {
        if count > 0 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_or_invalid_samples_do_not_look_fresh() {
        let metrics = session_metrics(&json!({
            "frame_health": {
                "frames":0, "last_frame_ms":0, "duration_s":10.0, "frames_per_s":0.0,
                "intervals":0, "gap_p95_ms":0.0, "recent_gap_p99_ms":1.0, "diagnosis":"paused"
            },
            "quality":{"replies":0, "last_reply_age_s":2.5}
        }));
        let frame = &metrics["frame_health"];
        assert_eq!(frame["frames"], 0);
        assert_eq!(frame["frames_per_s"], 0.0);
        for field in ["last_frame_ms", "gap_p95_ms", "recent_gap_p99_ms"] {
            assert!(frame[field].is_null(), "{field}");
        }
        assert!(metrics["quality"]["last_reply_age_s"].is_null());
        for age in [json!(-1), json!(false), json!("invalid")] {
            let source = json!({"quality":{"replies":1,"last_reply_age_s":age}});
            assert!(session_metrics(&source)["quality"]["last_reply_age_s"].is_null());
        }
        let measured = session_metrics(&json!({
            "frame_health":{"frames":1,"last_frame_ms":0.0},
            "quality":{"replies":1,"last_reply_age_s":0.0}
        }));
        assert_eq!(measured["frame_health"]["last_frame_ms"], 0.0);
        assert_eq!(measured["quality"]["last_reply_age_s"], 0.0);
    }

    #[test]
    fn timeout_notice_counts_both_sources_once_and_cannot_overflow() {
        for (missed, sync, total) in [(0, 3, 3), (2, 4, 6), (u64::MAX, 1, u64::MAX)] {
            let source = json!({"quality":{"timeouts":missed,"sync_timeouts":sync}});
            let issues = session_issues(&source, &session_metrics(&source));
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0]["code"], "device.timeouts");
            assert_eq!(issues[0]["count"], total);
            assert!(super::super::rows(&source, &Vec::new())
                .iter()
                .any(|(label, value, _)| label == "USB quality"
                    && value.contains(&format!("{total} timeouts"))));
        }
    }
}
