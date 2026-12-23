//! Offline explanation of the last session and local file health (port of core/doctor.py).

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{json, Value};

use crate::config::{self, Config};
use crate::diagnostics::{self, Row};
use crate::integrity;
use crate::journal;
use crate::profile_history;

fn collect(profile: &Path) -> (Vec<Row>, i32) {
    let mut warnings: Vec<String> = Vec::new();
    let cfg: Config = config::load(profile, &mut |w| warnings.push(w.to_string()));
    let mut rows: Vec<Row> = Vec::new();
    rows.push((
        "Pupue".to_string(),
        format!("{} · {}", crate::VERSION, crate::paths::describe()),
        None,
    ));
    rows.push(("Профиль".to_string(), profile.display().to_string(), None));
    let has_seal = cfg.data.contains_key(integrity::SEAL_FIELD);
    let (seal_ok, seal_reason) = integrity::check(&cfg.data);
    rows.push((
        "Чтение профиля".to_string(),
        if cfg.source_ok {
            "OK".to_string()
        } else {
            "ОШИБКА: используется копия или значения по умолчанию".to_string()
        },
        if cfg.source_ok {
            Some("good")
        } else {
            Some("warn")
        },
    ));
    rows.push((
        "Печать".to_string(),
        if has_seal {
            format!(
                "{} · {}",
                if seal_ok { "OK" } else { "FAILED" },
                seal_reason
            )
        } else {
            "не установлена".to_string()
        },
        if has_seal && seal_ok {
            Some("good")
        } else if has_seal {
            Some("error")
        } else {
            Some("muted")
        },
    ));
    rows.push((
        "Быстрый запуск".to_string(),
        if cfg.get_bool("dry_run").unwrap_or(false) {
            "dry_run".to_string()
        } else {
            "обычный".to_string()
        },
        None,
    ));
    rows.push((
        "Плата".to_string(),
        format!(
            "USB {:04X}:{:04X} · gate {}",
            cfg.vid(),
            cfg.pid(),
            cfg.gate_button()
        ),
        None,
    ));
    rows.push((
        "Захват".to_string(),
        format!(
            "{}×{} · {} FPS · экран {}",
            cfg.zone_px(true).0,
            cfg.zone_px(true).1,
            cfg.get_i64("capture_fps").unwrap_or(60),
            cfg.monitor()
        ),
        None,
    ));
    rows.push((
        "Предупреждений".to_string(),
        warnings.len().to_string(),
        if warnings.is_empty() {
            None
        } else {
            Some("warn")
        },
    ));

    let revisions = profile_history::revisions(profile);
    rows.push((
        "Ревизий профиля".to_string(),
        revisions.len().to_string(),
        None,
    ));
    let backups = crate::firmware_update::backup_folder();
    let backup_count = fs::read_dir(&backups)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.path().extension().and_then(|x| x.to_str()) == Some("json")
                        && e.file_name().to_string_lossy().ends_with(".pupue-fw.json")
                })
                .count()
        })
        .unwrap_or(0);
    rows.push(("Копий прошивки".to_string(), backup_count.to_string(), None));

    if let Some((path, session)) = journal::latest() {
        rows.push((
            "Последний сеанс".to_string(),
            session
                .get("session")
                .and_then(Value::as_str)
                .unwrap_or("—")
                .to_string(),
            None,
        ));
        rows.push((
            "Сохранён".to_string(),
            format!(
                "{} · {}",
                session
                    .get("saved_at")
                    .and_then(Value::as_str)
                    .unwrap_or("?"),
                path.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
            ),
            Some("muted"),
        ));
        rows.push((
            "Кадры / ошибки".to_string(),
            format!(
                "{} / {}",
                session.get("frames").and_then(Value::as_u64).unwrap_or(0),
                session.get("errors").and_then(Value::as_u64).unwrap_or(0)
            ),
            None,
        ));
    } else {
        rows.push((
            "Последний сеанс".to_string(),
            "записей пока нет".to_string(),
            Some("muted"),
        ));
    }
    match crate::image_info::bundled() {
        Ok(image) => rows.push((
            "Образ в Pupue".to_string(),
            format!("{} · SHA-256 {}", image.short_id, image.application_sha256),
            Some("good"),
        )),
        Err(_) => rows.push((
            "Образ в Pupue".to_string(),
            "проверенный комплект прошивки не найден".to_string(),
            Some("muted"),
        )),
    }
    if cfg.get_bool("dry_run").unwrap_or(false) {
        rows.push(("Совет".to_string(), "Для управления платой установите board_trigger=true или используйте --dry-run только для наблюдения.".to_string(), Some("muted")));
    }
    if cfg.auth_key_is_default() {
        rows.push((
            "Ключ".to_string(),
            "используется стандартный AUTH_KEY — допустимо для штатной платы".to_string(),
            Some("muted"),
        ));
    }
    rows.extend(
        warnings
            .into_iter()
            .map(|w| ("Предупреждение".to_string(), w, Some("warn"))),
    );
    let code = if !cfg.source_ok || (has_seal && !seal_ok) {
        1
    } else {
        0
    };
    (rows, code)
}

fn rows_to_json(rows: &[Row], code: i32) -> Value {
    json!({
        "kind": "pupue.doctor",
        "schema_version": 1,
        "pupue_version": crate::VERSION,
        "ok": code == 0,
        "exit_code": code,
        "rows": rows.iter().map(|(label, value, tone)| json!({
            "label": label,
            "value": value,
            "tone": tone,
        })).collect::<Vec<_>>(),
    })
}

/// Human-readable doctor output (the original command).
pub fn run(profile: &Path) -> i32 {
    let (rows, code) = collect(profile);
    diagnostics::print_rows(&rows);
    code
}

/// Machine-readable doctor output for CI and support tooling.
pub fn run_json(profile: &Path) -> i32 {
    let (rows, code) = collect(profile);
    match serde_json::to_string_pretty(&rows_to_json(&rows, code)) {
        Ok(text) => {
            println!("{text}");
            code
        }
        Err(error) => {
            eprintln!("Cannot serialize doctor report: {error}");
            1
        }
    }
}

pub fn report(profile: &Path) -> Value {
    let (rows, code) = collect(profile);
    rows_to_json(&rows, code)
}

/// Build a sanitized support bundle directory (no raw logs/reports with
/// secrets or user paths). Returns the bundle path.
pub fn write_support_bundle(profile: &Path) -> Result<PathBuf, String> {
    let token = Local::now().format("%Y%m%d-%H%M%S-%6f").to_string();
    let folder = crate::paths::app_data_dir()
        .join("support")
        .join(format!("pupue-support-{token}"));
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

    let doctor_value = crate::privacy::redact_value(&report(profile));
    fs::write(
        folder.join("doctor.json"),
        serde_json::to_vec_pretty(&doctor_value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let mut warnings = Vec::new();
    let cfg = config::load(profile, &mut |w| warnings.push(w.to_string()));
    let mut redacted = serde_json::Map::new();
    for (key, value) in &cfg.data {
        if matches!(key.as_str(), "auth_key" | "auth_key_protected") {
            continue;
        }
        redacted.insert(key.clone(), value.clone());
    }
    fs::write(
        folder.join("config.redacted.json"),
        serde_json::to_vec_pretty(&crate::privacy::redact_value(&Value::Object(redacted)))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    if let Some((_, session)) = journal::latest() {
        let sanitized = crate::privacy::redact_value(&session);
        fs::write(
            folder.join("latest-session.json"),
            serde_json::to_vec_pretty(&sanitized).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }

    // Latest report pair, sanitized before copying.
    let mut reports: Vec<PathBuf> = fs::read_dir(diagnostics::report_folder())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect()
        })
        .unwrap_or_default();
    reports.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
    reports.reverse();
    for report in reports.into_iter().take(4) {
        let Some(name) = report.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("pupue-") || name.contains("..") {
            continue;
        }
        let Ok(bytes) = crate::safeio::read_small(&report) else {
            continue;
        };
        if name.ends_with(".json") {
            if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                let sanitized = crate::privacy::redact_value(&value);
                if let Ok(text) = serde_json::to_vec_pretty(&sanitized) {
                    let _ = fs::write(folder.join(name), text);
                }
            }
        } else if let Ok(text) = String::from_utf8(bytes) {
            let _ = fs::write(folder.join(name), crate::privacy::redact_text(&text));
        }
    }

    // Sanitized tail of the configured log file (if any).
    let log_path = crate::logger::log_path(&cfg);
    if let Ok(bytes) = crate::safeio::read_limited(&log_path, 16 * 1024 * 1024, true) {
        let start = bytes.len().saturating_sub(128 * 1024);
        let tail = String::from_utf8_lossy(&bytes[start..]);
        let _ = fs::write(
            folder.join("log-tail.txt"),
            crate::privacy::redact_text(&tail),
        );
    }

    // Flash wizard and panic logs: sanitize and include their last 64 KiB.
    for name in ["flash.log", "crash.log"] {
        let path = crate::paths::app_data_dir().join(name);
        if let Ok(bytes) = crate::safeio::read_limited(&path, 1024 * 1024, true) {
            let start = bytes.len().saturating_sub(64 * 1024);
            let tail = String::from_utf8_lossy(&bytes[start..]);
            let _ = fs::write(folder.join(name), crate::privacy::redact_text(&tail));
        }
    }

    let manifest = json!({
        "kind": "pupue.support-bundle",
        "schema_version": 1,
        "pupue_version": crate::VERSION,
        "generated_at": Local::now().to_rfc3339(),
        "contains_secrets": false,
        "files": ["doctor.json", "config.redacted.json", "latest-session.json", "recent reports", "log-tail.txt", "flash.log tail", "crash.log tail"],
    });
    fs::write(
        folder.join("README.txt"),
        "Pupue sanitized support bundle.\nNo auth keys or absolute user paths are intentionally included.\nReview before sharing; reports are aggregate diagnostics.\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        folder.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(folder)
}
