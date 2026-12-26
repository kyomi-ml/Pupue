//! Local diagnostics commands. Inputs from the WebView are IDs, never paths.
//! The caller owns the profile path and supplies the trusted runner snapshot.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{collect, SupportPreview};
use crate::{diagnostics, journal};

struct Pending<T> {
    id: String,
    profile: PathBuf,
    created: Instant,
    value: T,
}

// One active preview of each type per application, with single-use confirmation.
static BUNDLE: Mutex<Option<Pending<SupportPreview>>> = Mutex::new(None);
static CLEANUP: Mutex<Option<Pending<journal::RetentionPlan>>> = Mutex::new(None);

fn remember<T>(
    slot: &Mutex<Option<Pending<T>>>,
    profile: &Path,
    value: T,
) -> Result<String, String> {
    let id = format!("{:032x}", rand::random::<u128>());
    *slot.lock().map_err(|_| "Предпросмотр недоступен")? = Some(Pending {
        id: id.clone(),
        profile: profile.to_owned(),
        created: Instant::now(),
        value,
    });
    Ok(id)
}

fn confirm<T>(slot: &Mutex<Option<Pending<T>>>, profile: &Path, id: &str) -> Result<T, String> {
    let mut slot = slot.lock().map_err(|_| "Предпросмотр недоступен")?;
    if slot.as_ref().is_some_and(|p| {
        p.id == id && p.profile == profile && p.created.elapsed() < Duration::from_secs(15 * 60)
    }) {
        if let Some(p) = slot.take() {
            return Ok(p.value);
        }
    }
    Err("Предпросмотр устарел. Проверьте состав ещё раз.".into())
}

pub fn dashboard_command(
    profile: &Path,
    snapshot: &Value,
    message: &Value,
) -> Result<Value, String> {
    let live = snapshot
        .as_object()
        .filter(|s| {
            s.contains_key("frame_health") || s.contains_key("quality") || s.contains_key("aim")
        })
        .map(|_| snapshot);
    let id = || message["id"].as_str().ok_or("Не указан идентификатор");
    let offset = message["offset"].as_u64().unwrap_or_default() as usize;
    let list = || {
        journal::sessions_page(offset).map_err(|_| "Не удалось открыть журнал сеансов".to_owned())
    };
    match message["action"].as_str() {
        Some("doctor") => Ok(collect(profile, live, false).document),
        Some("sessions") => list(),
        Some("sessionCompare") => journal::compare(
            id()?,
            message["other"].as_str().ok_or("Выберите второй сеанс")?,
        )
        .map_err(|_| "Выберите два разных доступных сеанса".into()),
        Some("sessionPin") => {
            let pinned = message["pinned"]
                .as_bool()
                .ok_or("Не указан статус закрепления")?;
            journal::set_pinned(id()?, pinned)
                .map_err(|_| "Не удалось изменить закрепление сеанса")?;
            list()
        }
        Some("bundlePreview") => {
            let bundle =
                SupportPreview::build(collect(profile, live, false), &diagnostics::report_folder());
            let mut view = bundle.manifest().clone();
            let contents: serde_json::Map<_, _> = view["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| {
                    let name = name.as_str()?;
                    Some((
                        name.to_owned(),
                        Value::String(bundle.file(name)?.to_owned()),
                    ))
                })
                .collect();
            view["contents"] = Value::Object(contents);
            view["id"] = json!(remember(&BUNDLE, profile, bundle)?);
            Ok(view)
        }
        Some("bundleSave") => {
            let bundle = confirm(&BUNDLE, profile, id()?)?;
            let dir = bundle
                .save()
                .map_err(|_| "Не удалось сохранить пакет. Проверьте доступ и свободное место.")?;
            Ok(
                json!({"saved":true, "folder":dir.file_name().and_then(|n| n.to_str()),
                "files":bundle.manifest()["files"]}),
            )
        }
        Some("retentionPreview") => {
            let max = message["max_bytes"]
                .as_u64()
                .ok_or("Укажите ограничение в байтах")?;
            let plan = journal::retention_preview(max)
                .map_err(|_| "Не удалось подсчитать объём журнала")?;
            let mut view = json!(plan);
            view["id"] = json!(remember(&CLEANUP, profile, plan)?);
            Ok(view)
        }
        Some("retentionApply") => {
            let plan = confirm(&CLEANUP, profile, id()?)?;
            let removed = plan
                .apply()
                .map_err(|_| "Журнал изменился или недоступен. Проверьте список заново.")?;
            Ok(json!({"removed":removed}))
        }
        _ => Err("Неизвестная команда диагностики".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_is_bound_to_profile_and_consumed_once() {
        let slot = Mutex::new(None);
        let profile = Path::new("one.json");
        let old = remember(&slot, profile, 55).unwrap();
        let id = remember(&slot, profile, 56).unwrap();
        assert!(confirm(&slot, profile, &old).is_err());
        assert!(confirm(&slot, Path::new("two.json"), &id).is_err());
        assert_eq!(confirm(&slot, profile, &id).unwrap(), 56);
        assert!(confirm(&slot, profile, &id).is_err());
    }
}
