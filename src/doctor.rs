//! Offline explanation of the last session and local file health (port of core/doctor.py).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::config::{self, Config};
use crate::diagnostics::{self, Row};
use crate::integrity;
use crate::journal;
use crate::profile_history;

mod dashboard;
mod support;
pub use dashboard::dashboard_command;
pub use support::{preview_support_bundle, preview_support_bundle_from_snapshot, SupportPreview};

struct Snapshot {
    rows: Vec<Row>,
    code: i32,
    document: Value,
    config: Config,
    session: Option<Value>,
}

fn collect(profile: &Path, live: Option<&Value>, human: bool) -> Snapshot {
    let saved = if live.is_some() {
        Ok(None)
    } else {
        journal::latest_checked()
    };
    let session = live.or_else(|| saved.as_ref().ok()?.as_ref().map(|(_, doc)| doc));
    let readings = diagnostics::session_metrics(session.unwrap_or(&Value::Null));
    let mut warnings: Vec<String> = Vec::new();
    let cfg: Config = config::load(profile, &mut |w| warnings.push(w.to_string()));
    let mut rows: Vec<Row> = Vec::new();
    rows.push((
        "Silune".to_string(),
        if human {
            format!(
                "{} · MSI {} · {}",
                crate::VERSION,
                env!("SILUNE_MSI_VERSION"),
                crate::paths::describe()
            )
        } else {
            crate::VERSION.into()
        },
        None,
    ));
    rows.push((
        "Профиль".to_string(),
        if human {
            profile.display().to_string()
        } else {
            "<path>".into()
        },
        None,
    ));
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

    let saved_at = session
        .and_then(|doc| doc.get("saved_at"))
        .and_then(Value::as_str)
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|date| date.to_rfc3339());
    if let Some(session) = session {
        rows.push((
            if live.is_some() {
                "Текущий сеанс"
            } else {
                "Последний сеанс"
            }
            .into(),
            if human {
                session
                    .get("session")
                    .and_then(Value::as_str)
                    .unwrap_or("—")
                    .to_string()
            } else {
                "Данные доступны".into()
            },
            None,
        ));
        if live.is_none() {
            rows.push((
                "Сохранён".into(),
                saved_at.clone().unwrap_or_else(|| "Нет данных".into()),
                Some("muted"),
            ));
        }
        let count = |key: &str| {
            session
                .get(key)
                .and_then(Value::as_u64)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "Нет данных".into())
        };
        rows.push((
            "Кадры / ошибки".to_string(),
            format!("{} / {}", count("frames"), count("errors")),
            None,
        ));
    } else {
        rows.push((
            "Последний сеанс".to_string(),
            if saved.is_err() {
                "Не удалось прочитать запись"
            } else {
                "записей пока нет"
            }
            .into(),
            Some("muted"),
        ));
    }
    let image = crate::image_info::bundled();
    let image_missing = !cfg!(feature = "desktop-only") && image.is_err();
    match image {
        Ok(image) => rows.push((
            "Образ в Silune".to_string(),
            format!("{} · SHA-256 {}", image.short_id, image.application_sha256),
            Some("good"),
        )),
        Err(_) => rows.push((
            "Образ в Silune".to_string(),
            if cfg!(feature = "desktop-only") {
                "не входит в версию для Windows"
            } else {
                "проверенный комплект прошивки не найден"
            }
            .to_string(),
            Some("muted"),
        )),
    }
    if cfg.get_bool("dry_run").unwrap_or(false) {
        rows.push(("Совет".to_string(), "Для управления платой установите board_trigger=true или используйте --dry-run только для наблюдения.".to_string(), Some("muted")));
    }
    if cfg.auth_key_is_default() {
        rows.push((
            "Ключ".to_string(),
            "используется стандартный ключ штатной платы".to_string(),
            Some("muted"),
        ));
    }
    let warning_count = warnings.len();
    rows.extend(warnings.into_iter().map(|w| {
        (
            "Предупреждение".to_string(),
            if human {
                w
            } else {
                "Проверьте параметры профиля".into()
            },
            Some("warn"),
        )
    }));
    let code = if !cfg.source_ok || (has_seal && !seal_ok) {
        1
    } else {
        0
    };
    let mut issues = Vec::new();
    if !cfg.source_ok {
        issues.push(diagnostics::issue(
            "profile.unreadable",
            "Профиль недоступен",
            "error",
            "restore_profile",
            1,
        ));
    }
    if has_seal && !seal_ok {
        issues.push(diagnostics::issue(
            "profile.invalid_seal",
            "Нарушена целостность профиля",
            "error",
            "review_profile",
            1,
        ));
    }
    if warning_count > 0 {
        issues.push(diagnostics::issue(
            "profile.warnings",
            "Предупреждения в профиле",
            "warning",
            "review_profile",
            warning_count as u64,
        ));
    }
    if image_missing {
        issues.push(diagnostics::issue(
            "firmware.unavailable",
            "Комплект прошивки недоступен",
            "warning",
            "check_installation",
            1,
        ));
    }
    if let Some(session) = session {
        issues.extend(diagnostics::session_issues(session, &readings));
    } else if saved.is_err() {
        issues.push(diagnostics::issue(
            "session.unreadable",
            "Последний сеанс недоступен",
            "warning",
            "retry",
            1,
        ));
    } else {
        issues.push(diagnostics::issue(
            "session.empty",
            "Сохранённых сеансов пока нет",
            "info",
            "view_sessions",
            1,
        ));
    }

    let age = readings["quality"]["last_reply_age_s"]
        .as_f64()
        .filter(|v| *v >= 0.0);
    rows.push((
        "Ответ платы на момент снимка".into(),
        age.map(|n| format!("{n:.3} с назад"))
            .unwrap_or_else(|| "Нет данных".into()),
        Some("muted"),
    ));
    let source = if live.is_some() {
        "live"
    } else if session.is_some() {
        "journal"
    } else {
        "none"
    };
    let document = report_document(
        code,
        source,
        saved_at.as_deref(),
        age,
        &readings,
        &issues,
        &rows,
    );
    let aggregate = session.map(|s| support::aggregate(s, &readings));
    Snapshot {
        rows,
        code,
        document,
        config: cfg,
        session: aggregate,
    }
}

fn report_document(
    code: i32,
    source: &str,
    saved_at: Option<&str>,
    age: Option<f64>,
    readings: &Value,
    issues: &[Value],
    rows: &[Row],
) -> Value {
    json!({
        "kind": "pupue.doctor",
        "schema_version": 2,
        "pupue_version": crate::VERSION,
        "windows_version": env!("SILUNE_MSI_VERSION"),
        "ok": code == 0,
        "exit_code": code,
        "source": source,
        "session_saved_at": saved_at,
        "last_reply_age_s": age,
        "frame_health": readings["frame_health"],
        "quality": readings["quality"],
        "issues": issues,
        "rows": rows.iter().map(|(label, value, tone)| json!({
            "label": label,
            "value": value,
            "tone": tone,
        })).collect::<Vec<_>>(),
    })
}

/// Human-readable local output retains detailed configuration warnings.
pub fn run(profile: &Path) -> i32 {
    let snapshot = collect(profile, None, true);
    diagnostics::print_rows(&snapshot.rows);
    snapshot.code
}

/// Keep the rows contract for existing clients alongside structured telemetry.
pub fn run_json(profile: &Path) -> i32 {
    let snapshot = collect(profile, None, false);
    match serde_json::to_string_pretty(&snapshot.document) {
        Ok(text) => {
            println!("{text}");
            snapshot.code
        }
        Err(error) => {
            eprintln!("Cannot serialize doctor report: {error}");
            1
        }
    }
}

pub fn report(profile: &Path) -> Value {
    collect(profile, None, false).document
}

/// UI entry point. The caller supplies one immutable runner snapshot.
pub fn report_from_snapshot(profile: &Path, snapshot: &Value) -> Value {
    collect(profile, Some(snapshot), false).document
}

/// Explicit local export. Preview clients call preview_support_bundle first
/// and save that same object after approval.
pub fn write_support_bundle(profile: &Path) -> Result<PathBuf, String> {
    preview_support_bundle(profile).save()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_include_product_and_windows_versions_without_a_session() {
        let report = report_document(0, "none", None, None, &Value::Null, &[], &[]);
        assert_eq!(report["pupue_version"], crate::VERSION);
        assert_eq!(report["windows_version"], env!("SILUNE_MSI_VERSION"));
        assert_eq!(report["schema_version"], 2);
    }
}
