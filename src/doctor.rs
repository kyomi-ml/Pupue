//! Offline explanation of the last session and local file health (port of core/doctor.py).

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::config::{self, Config};
use crate::diagnostics::{self, Row};
use crate::integrity;
use crate::journal;
use crate::profile_history;

pub fn run(profile: &Path) -> i32 {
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
    diagnostics::print_rows(&rows);
    if !cfg.source_ok || (has_seal && !seal_ok) {
        1
    } else {
        0
    }
}
