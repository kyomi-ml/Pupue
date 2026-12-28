//! Support export is an allowlist, not a recursive copy of locally trusted data.
//! Freeze the preview in memory. Publish its exact contents in one rename.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{json, Map, Value};

use super::{collect, Snapshot};
use crate::{config::Config, diagnostics, safeio};

pub struct SupportPreview {
    manifest: Value,
    contents: BTreeMap<String, String>,
}

fn configuration(cfg: &Config) -> Value {
    let mut out = Map::new();
    for key in [
        "schema_version",
        "capture_fps",
        "monitor",
        "zone_width",
        "zone_height",
        "zone_offset_x",
        "zone_offset_y",
        "poll_ms",
        "dry_run",
        "watchdog_enabled",
    ] {
        if let Some(value) = cfg.get(key).filter(|v| v.is_number() || v.is_boolean()) {
            out.insert(key.to_owned(), value.clone());
        }
    }
    Value::Object(out)
}

pub(super) fn aggregate(source: &Value, readings: &Value) -> Value {
    let mut out =
        diagnostics::measurements(source, &["elapsed_s", "frames", "errors", "fps", "monitor"]);
    out.insert(
        "conditions".into(),
        Value::Object(diagnostics::normalize_conditions(source.get("conditions"))),
    );
    for field in ["frame_health", "quality"] {
        out.insert(field.to_owned(), readings[field].clone());
    }
    let mut samples = Map::new();
    for (stage, _) in diagnostics::STAGES {
        let values = diagnostics::measurements(
            &source["measurements"][stage],
            &["samples", "p50_ms", "p95_ms", "p99_ms"],
        );
        if !values.is_empty() {
            samples.insert(stage.to_string(), Value::Object(values));
        }
    }
    if !samples.is_empty() {
        out.insert("measurements".into(), Value::Object(samples));
    }
    Value::Object(out)
}

fn report_projection(path: &Path) -> Result<Value, &'static str> {
    if path.extension().and_then(|s| s.to_str()) != Some("json") {
        return Err("unstructured_text");
    }
    let bytes = safeio::read_limited(path, 64 * 1024, false).map_err(|_| "unavailable")?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| "invalid_json")?;
    if doc["kind"] != diagnostics::REPORT_KIND
        || doc["schema_version"] != diagnostics::REPORT_SCHEMA_VERSION
    {
        return Err("unsupported_format");
    }
    let mut metrics = aggregate(&doc, &diagnostics::session_metrics(&doc));
    metrics["kind"] = json!(diagnostics::REPORT_KIND);
    metrics["schema_version"] = json!(diagnostics::REPORT_SCHEMA_VERSION);
    if let Some(at) = doc["saved_at"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
    {
        metrics["saved_at"] = json!(at.to_rfc3339());
    }
    Ok(metrics)
}

pub fn preview_support_bundle(profile: &Path) -> SupportPreview {
    SupportPreview::build(collect(profile, None, false), &diagnostics::report_folder())
}

pub fn preview_support_bundle_from_snapshot(profile: &Path, snapshot: &Value) -> SupportPreview {
    SupportPreview::build(
        collect(profile, Some(snapshot), false),
        &diagnostics::report_folder(),
    )
}

impl SupportPreview {
    pub(super) fn build(snapshot: Snapshot, reports: &Path) -> Self {
        let mut contents = BTreeMap::new();
        // Keys and filenames never come from the user's profile or from disk.
        let mut doctor = snapshot.document;
        // Free-form localized rows are intended for the local UI only.
        if let Some(fields) = doctor.as_object_mut() {
            fields.remove("rows");
        }
        contents.insert("doctor.json".into(), format!("{doctor:#}\n"));
        contents.insert(
            "config.redacted.json".into(),
            format!("{:#}\n", configuration(&snapshot.config)),
        );
        let mut skipped = vec![
            json!({"file":"logs", "reason":"unstructured_text"}),
            json!({"file":"text_reports", "reason":"unstructured_text"}),
        ];
        if let Some(session) = snapshot.session {
            contents.insert("latest-session.json".into(), format!("{session:#}\n"));
        } else {
            skipped.push(json!({"file":"latest-session.json", "reason":"unavailable"}));
        }
        let candidates = if safeio::has_reparse_component(reports) {
            Vec::new()
        } else {
            diagnostics::report_files_in(reports)
        };
        if candidates.is_empty() {
            skipped.push(json!({"file":"reports", "reason":"unavailable"}));
        }
        for (index, path) in candidates.iter().take(2).enumerate() {
            let name = format!("report-{}.json", index + 1);
            match report_projection(path) {
                Ok(doc) => {
                    contents.insert(name, format!("{doc:#}\n"));
                }
                Err(reason) => skipped.push(json!({"file":name,"reason":reason})),
            }
        }
        contents.insert(
            "README.txt".into(),
            "Silune — local diagnostics. Review each file before sharing.\nOnly selected settings and measurements are included. Logs, images and free-form text are omitted.\nSee manifest.json for included files and omissions. No automatic upload.\n".into(),
        );
        let mut names: Vec<_> = contents.keys().cloned().collect();
        names.push("manifest.json".to_string());
        names.sort();
        let manifest = json!({
            "kind": "pupue.support-bundle",
            "schema_version": 2,
            "pupue_version": crate::VERSION,
            "generated_at": Local::now().to_rfc3339(),
            "files": names,
            "skipped": skipped,
            "review_required": true,
        });
        contents.insert("manifest.json".into(), format!("{manifest:#}\n"));
        Self { manifest, contents }
    }

    pub fn manifest(&self) -> &Value {
        &self.manifest
    }

    pub fn file(&self, name: &str) -> Option<&str> {
        self.contents.get(name).map(String::as_str)
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        self.save_in(&crate::paths::app_data_dir().join("support"))
    }

    fn save_in(&self, root: &Path) -> Result<PathBuf, String> {
        if safeio::has_reparse_component(root) {
            return Err("Support folder redirects to another location".into());
        }
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let stage = tempfile::Builder::new()
            .prefix(".preview-")
            .tempdir_in(root)
            .map_err(|e| e.to_string())?;
        for (name, body) in &self.contents {
            let path = stage.path().join(name);
            let mut file = fs::File::create_new(path).map_err(|e| format!("{name}: {e}"))?;
            file.write_all(body.as_bytes())
                .and_then(|_| file.sync_all())
                .map_err(|e| format!("{name}: {e}"))?;
        }
        let token = Local::now().format("%Y%m%d-%H%M%S-%6f").to_string();
        let target = root.join(format!("silune-support-{token}"));
        fs::rename(stage.path(), &target).map_err(|e| e.to_string())?;
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_frozen_and_manifest_matches_disk_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let reports = dir.path().join("reports");
        fs::create_dir(&reports).unwrap();
        let profile = dir.path().join("личная папка canary.json");
        fs::write(
            &profile,
            br#"{"username":"canary","token":"canary","custom":99,"nested":{"a":"canary"},"aim_enabled":true}"#,
        )
        .unwrap();
        let session = json!({
            "frames":99,"errors":0,"profile":"canary","session":"canary",
            "frame_health":{"max_gap_ms":25,"diagnosis":"canary","slow_counts":{"other":"canary"}},
            "quality":{"timeouts":3,"last_reply_age_s":0.2,"replies":4,"secret":"canary"},
            "aim":{"frames":11,"last_error":"canary","unknown":"canary"},
            "board":{"serial":"canary"},"events":["canary"],
        });
        let report = reports.join("pupue-20261226-010101-000001.json");
        fs::write(
            &report,
            json!({
                "kind":diagnostics::REPORT_KIND, "schema_version":1,
                "saved_at":"canary", "status":{"file":"canary"},
                "quality":{"timeouts":4,"replies":"canary"},
                "aim":{"frames":11,"last_error":"canary"},
                "events":["canary"], "measurements":{"capture":{"p95_ms":1.2,"token":"canary"}},
            })
            .to_string(),
        )
        .unwrap();
        fs::write(reports.join("pupue-20261225-010101-000001.json"), "canary").unwrap();
        fs::write(reports.join("pupue-canary.json"), "canary").unwrap();
        fs::write(reports.join("crash.log"), "canary").unwrap();
        let snapshot = collect(&profile, Some(&session), false);
        assert!(snapshot.document.get("aim").is_none());
        assert_eq!(snapshot.document["quality"]["timeouts"], 3);
        assert!(snapshot.document["rows"].is_array());
        assert!(snapshot.document["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["code"] == "device.timeouts" && e["count"] == 3));
        assert!(!snapshot.document.to_string().contains("canary"));
        let preview = SupportPreview::build(snapshot, &reports);
        let target = dir.path().join("support");
        assert!(!target.exists());
        assert!(preview.manifest().get("contains_secrets").is_none());
        assert!(preview.manifest()["skipped"]
            .to_string()
            .contains("invalid_json"));
        assert!(preview.file("report-1.json").unwrap().contains("1.2"));
        assert!(preview.file("report-2.json").is_none());
        assert!(preview.file("../crash.log").is_none());
        assert!(!preview
            .file("config.redacted.json")
            .unwrap()
            .contains("custom"));
        fs::write(&report, "changed after preview").unwrap();
        let published = preview.save_in(&target).unwrap();
        let mut files: Vec<_> = fs::read_dir(&published)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        files.sort();
        assert_eq!(json!(files), preview.manifest()["files"]);
        for name in files {
            let contents = fs::read_to_string(published.join(&name)).unwrap();
            assert_eq!(Some(contents.as_str()), preview.file(&name));
            assert!(!contents.contains("canary"));
            assert!(!contents.contains("\"aim"));
            assert!(!contents.contains("auth_key"));
            assert!(!contents.contains("changed after preview"));
        }
        let bad_target = dir.path().join("bad");
        fs::write(&bad_target, "control").unwrap();
        assert!(preview.save_in(&bad_target).is_err());
        assert_eq!(fs::read_to_string(&bad_target).unwrap(), "control");
    }

    #[test]
    fn missing_metrics_remain_distinct_from_zero() {
        let session = json!({"quality":{"replies":0, "last_reply_age_s":0.0}});
        let doc = diagnostics::session_metrics(&session);
        assert_eq!(doc["quality"]["replies"], 0);
        assert!(doc["quality"]["last_reply_age_s"].is_null());
        assert!(doc.get("aim").is_none());
        assert!(doc["frame_health"].is_null());
        let doc =
            diagnostics::session_metrics(&json!({"quality":{"replies":1,"last_reply_age_s":0.0}}));
        assert_eq!(doc["quality"]["last_reply_age_s"], 0.0);
    }
}
