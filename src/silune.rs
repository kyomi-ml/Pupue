//! Rust application services for the native window and profile editor.
mod extensions;
mod lab;
mod native;
mod performance;
mod placement;
mod preferences;
mod probe;
mod session;
pub mod upgrade;
mod vault;
use crate::{config::Config, control_center as editor};
use preferences::Preferences;
use serde_json::{json, Value};
pub(crate) use session::SessionOrder;
use std::sync::{
    atomic::{AtomicIsize, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

pub(crate) enum Command {
    Snapshot,
    SetSound(bool),
    Report,
    Pause(bool, u64, u64),
    ResumeSession(u64, u64),
    PixelStart(u64, u64, String),
    PixelCancel(u64),
    Trigger(bool, u64),
    Reconnect,
    Apply(Box<Config>, u64),
    Flash(u64),
    ConfirmWrite,
    CancelWrite,
    EndWizard,
}
pub(crate) struct Request {
    pub command: Command,
    pub result: mpsc::SyncSender<Result<Value, String>>,
    pub deadline: Instant,
}
#[derive(Clone)]
struct Link {
    normal: mpsc::SyncSender<Request>,
    stop: mpsc::SyncSender<Request>,
}
impl Link {
    fn send(&self, command: Command) -> Result<Value, String> {
        let (result, rx) = mpsc::sync_channel(1);
        let timeout = Duration::from_secs(5);
        let tx = if matches!(command, Command::Pause(true, ..)) {
            &self.stop
        } else {
            &self.normal
        };
        tx.try_send(Request {
            command,
            result,
            deadline: Instant::now() + timeout,
        })
        .map_err(|_| "Сеанс занят или уже закрыт.")?;
        rx.recv_timeout(timeout)
            .map_err(|_| "Сеанс не ответил вовремя. Проверьте состояние.")?
    }
}

pub(crate) struct Desktop {
    pub commands: mpsc::Receiver<Request>,
    pub stops: mpsc::Receiver<Request>,
    hwnd: Arc<AtomicIsize>,
    thread: std::thread::JoinHandle<Result<(), String>>,
}
impl Desktop {
    pub fn spawn(cfg: Config) -> Result<Self, String> {
        let (normal, commands) = mpsc::sync_channel(16);
        let (stop, stops) = mpsc::sync_channel(2);
        let hwnd = Arc::new(AtomicIsize::new(0));
        let handle = hwnd.clone();
        let thread = std::thread::Builder::new()
            .name("silune-ui".into())
            .spawn(move || native::show(cfg, Some(Link { normal, stop }), handle, false))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            commands,
            stops,
            hwnd,
            thread,
        })
    }
    pub fn finished(&self) -> bool {
        self.thread.is_finished()
    }
    /// Native parent for the in-menu Lab surface. The handle never crosses IPC.
    pub(crate) fn frame(&self) -> Option<isize> {
        let handle = self.hwnd.load(Ordering::Acquire);
        (handle > 0 && !self.finished()).then_some(handle)
    }
    pub fn restore(&self) {
        native::signal(self.hwnd.load(Ordering::Acquire), false)
    }
    pub fn finish(self) -> Result<(), String> {
        // A pending Link request must see disconnection before the UI joins
        // its workers, since the runner can no longer process any commands.
        drop((self.commands, self.stops));
        self.thread.join().map_err(|_| "Ошибка потока окна.")?
    }
    pub fn shutdown(&self) {
        native::signal(self.hwnd.swap(-1, Ordering::AcqRel), true)
    }
}

/// Visibility and automatic startup are separate opt-ins. Existing settings
/// and malformed preference files leave the recording window independent.
pub fn controller_on_launch(dir: &std::path::Path) -> bool {
    let prefs = Preferences::load(dir);
    prefs.show_trigger == Some(true) && prefs.start_trigger == Some(true)
}

/// Standalone mode opens a diagnostic link only on explicit request.
pub fn offline(cfg: Config) -> Result<(), String> {
    native::show(cfg, None, Arc::new(AtomicIsize::new(0)), false)
}

/// First normal launch opens the offline editor before starting any device session.
pub fn welcome(cfg: Config) -> Result<(), String> {
    let first =
        Preferences::initialize_language(&crate::paths::app_data_dir()).unwrap_or_else(|_| {
            eprintln!("Could not save the default window language.");
            true
        });
    native::show(cfg, None, Arc::new(AtomicIsize::new(0)), first)
}

fn monitors() -> Vec<Value> {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
    };
    let records = crate::screen::display_layout()
        .map(crate::screen::primary_first)
        .unwrap_or_default();
    let mut result = Vec::new();
    for (index, d) in records.iter().enumerate() {
        let name: Vec<u16> = d.name.encode_utf16().chain([0]).collect();
        // Windows reports the active refresh mode, independent of capture FPS.
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let mut display = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let hz = if unsafe { EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) }
            != 0
            && mode.dmDisplayFrequency > 1
        {
            Some(mode.dmDisplayFrequency)
        } else {
            None
        };
        let model = if unsafe { EnumDisplayDevicesW(name.as_ptr(), 0, &mut display, 0) } != 0 {
            String::from_utf16_lossy(&display.DeviceString)
                .trim_end_matches(char::from(0))
                .to_uppercase()
        } else {
            String::new()
        };
        let label = if model.contains("ZOWIE") || model.contains("XL2586X") {
            hz.map(|v| format!("ZOWIE · {v} Гц"))
                .unwrap_or_else(|| "ZOWIE".into())
        } else {
            format!("Дисплей {}", index + 1)
        };
        result.push(
            json!({"index":index+1,"name":label,"width":d.width(),"height":d.height(),"hz":hz,
                "model":if model.is_empty() {None} else {Some(model.chars().take(80).collect::<String>())}}),
        );
    }
    if result.is_empty() {
        let (w, h) = crate::screen::screen_size();
        result.push(
            json!({"index":1,"name":"Дисплей 1","width":w,"height":h,"hz":null,"model":null}),
        );
    }
    result
}

struct Backend {
    base: Config,
    live: Option<Link>,
    probes: probe::ProbeHistory,
    first_run: bool,
}
impl Backend {
    fn command(&self, command: Command) -> Result<Value, String> {
        self.live
            .as_ref()
            .ok_or("Редактор без подключения к плате.")?
            .send(command)
    }
    fn state(&self) -> Result<Value, String> {
        let mut state = if self.live.is_none() {
            let mut snapshot = self.probes.snapshot();
            snapshot["sound"] = json!(self.base.get_bool("sound_enabled").unwrap_or(true));
            snapshot
        } else {
            self.command(Command::Snapshot)?
        };
        // Query the shell in the editor worker, never on the capture thread.
        state["autostart"] = json!(crate::autostart::is_enabled());
        Ok(state)
    }
    fn execute(&mut self, data: &Value) -> Result<Value, String> {
        let epoch = || {
            data["connection"]
                .as_u64()
                .ok_or("Сначала обновите состояние платы.")
        };
        let id = || data["seq"].as_u64().ok_or("Отсутствует номер команды.");
        let enabled = || data["enabled"].as_bool().ok_or("Не задано состояние.");
        let action = data["action"].as_str().ok_or("Нет команды.")?;
        let unavailable = self.live.is_none()
            && (!self.base.source_ok || !self.base.seal_ok || self.base.profile_restricted);
        if unavailable
            && !matches!(
                action,
                "init"
                    | "state"
                    | "preferences"
                    | "checkLocal"
                    | "autostart"
                    | "performanceSample"
                    | "labLoad"
                    | "labSave"
                    | "labExport"
                    | "monitors"
            )
        {
            return Err("Профиль устройства недоступен. Запись работает независимо.".into());
        }
        match action {
            "init" => {
                let monitors = monitors();
                let prefs = Preferences::load(&crate::paths::app_data_dir());
                let first_run = self.first_run && prefs.onboarded != Some(true);
                Ok(
                    json!({"version":crate::VERSION,"desktopOnly":cfg!(feature="desktop-only"),"controllerUnavailable":unavailable,"profileName":if unavailable||self.live.is_none()&&prefs.show_trigger!=Some(true){None}else{crate::profiles::matching_name(&self.base)},"schema":editor::editor_schema(), "values":editor::editor_values(&self.base),
                    "state":self.state()?, "monitors":monitors,"sound":self.base.get_bool("sound_enabled").unwrap_or(true),
                    "prefs":prefs.initial(), "firstRun":first_run,
                    "autostart":crate::autostart::is_enabled()}),
                )
            }
            "probe" if self.live.is_none() => {
                // The offline editor owns the existing process mutex. This short-lived
                // diagnostic link never activates a session or applies a policy.
                let result = probe::observe(&self.base);
                Ok(self
                    .probes
                    .record(result, chrono::Utc::now().timestamp_millis()))
            }
            "preferences" => Preferences::save(&crate::paths::app_data_dir(), &data["prefs"]),
            "monitors" => Ok(json!({"monitors":monitors()})),
            "devices" => {
                let mice = crate::mouse_bench::direct_mice(Some(&self.base))
                    .map_err(|_| "Не удалось получить список мышей. Повторите проверку.")?;
                Ok(json!({"mice":mouse_list(&mice),"monitors":monitors()}))
            }
            "vault" => vault::execute(&self.base, data),
            "labLoad" => lab::load(&crate::paths::app_data_dir()),
            "labExport" => lab::export_report(&crate::paths::reports_dir(), data),
            "performanceSample" => Ok(performance::observe()),
            "labSave" => lab::save(
                &crate::paths::app_data_dir(),
                &data["reports"],
                data.get("expected"),
            ),
            #[cfg(not(feature = "desktop-only"))]
            "restorePoint" if data["confirmed"] == true => {
                let id = crate::restore_point::create(&self.base.path)?;
                Ok(json!({"id":id}))
            }
            "checkLocal" => {
                let root = crate::paths::app_dir();
                if !root.join("pupue.release.json").is_file() {
                    return Err("В этой папке нет манифеста поставки. Проверка доступна в полном комплекте.".into());
                }
                let info = crate::release::verify_release(&root, Some(crate::VERSION), None)?;
                Ok(json!({"version":info["version"]}))
            }
            "state" => self.state(),
            "pause" => self.command(Command::Pause(enabled()?, id()?, epoch()?)),
            "resumeSession" if data["confirmed"] == true => {
                self.command(Command::ResumeSession(id()?, epoch()?))
            }
            "pixelStart" if data["confirmed"] == true => {
                let lang = data["lang"]
                    .as_str()
                    .filter(|v| v.len() == 2 && v.bytes().all(|c| c.is_ascii_lowercase()))
                    .unwrap_or("en");
                self.command(Command::PixelStart(id()?, epoch()?, lang.into()))
            }
            "pixelCancel" => self.command(Command::PixelCancel(
                data["run"].as_u64().ok_or("Нет номера проверки.")?,
            )),
            "trigger" => self.command(Command::Trigger(enabled()?, epoch()?)),
            "reconnect" => self.command(Command::Reconnect),
            "firmwareInfo" => {
                let info = crate::firmware_update::bundle_status();
                Ok(json!({"verified":info.is_verified(),"summary":info.summary()}))
            }
            "confirmWrite" if data["confirmed"] == true => self.command(Command::ConfirmWrite),
            "cancelWrite" => self.command(Command::CancelWrite),
            "endWizard" => self.command(Command::EndWizard),
            "flash" if !cfg!(feature = "desktop-only") && data["confirmed"] == true => {
                self.command(Command::Flash(epoch()?))
            }
            "autostart" => {
                crate::autostart::set_enabled(enabled()?)?;
                Ok(json!({"enabled":crate::autostart::is_enabled()}))
            }
            "sound" => {
                let on = enabled()?;
                if self.live.is_some() {
                    let result = self.command(Command::SetSound(on))?;
                    self.base.set("sound_enabled", Value::Bool(on));
                    return Ok(result);
                }
                crate::config::update_profile_field(
                    &self.base.path,
                    "sound_enabled",
                    Value::Bool(on),
                )
                .map_err(|e| e.to_string())?;
                crate::sounds::set_enabled(on);
                self.base.set("sound_enabled", Value::Bool(on));
                Ok(json!({"enabled":on}))
            }
            "save" => {
                let edits = data["edits"].as_object().ok_or("Не указаны изменения.")?;
                let original = data["original"]
                    .as_object()
                    .ok_or("Обновите редактор перед сохранением.")?;
                let visible = editor::editor_values(&self.base);
                if visible.len() != original.len()
                    || !visible.keys().all(|k| original.contains_key(k))
                {
                    return Err("Обновите редактор перед сохранением.".into());
                }
                // A reload can finish in Rust after its result was discarded by the UI.
                // Keep all non-editor metadata and transaction ownership on the host.
                let mut displayed = self.base.clone();
                for key in edits.keys() {
                    let value = original.get(key).ok_or("Недоступный параметр.")?;
                    if !crate::profile_history::py_equal(&visible[key], value) {
                        displayed.data.insert(key.clone(), value.clone());
                    }
                }
                let resolutions: Vec<editor::EditResolution> =
                    serde_json::from_value(data.get("resolutions").cloned().unwrap_or(json!([])))
                        .map_err(|_| "Некорректное разрешение конфликта.")?;
                if self.live.is_some() {
                    let state = self.command(Command::Pause(true, id()?, epoch()?))?;
                    if state["connection"] != data["connection"] {
                        return Err(
                            "Подключение изменилось. Проверьте профиль и повторите сохранение."
                                .into(),
                        );
                    }
                    if state["paused"] != true || state["stop"] == false {
                        return Err(
                            "Пауза не подтверждена. Проверьте соединение и повторите.".into()
                        );
                    }
                }
                match editor::save_edits(&displayed, edits, &resolutions)? {
                    editor::EditOutcome::Conflicts(list) => Ok(json!({"conflicts":list})),
                    editor::EditOutcome::Saved(cfg) => {
                        self.base = cfg;
                        let applied = match &self.live {
                            Some(link) => link
                                .send(Command::Apply(Box::new(self.base.clone()), epoch()?))
                                .unwrap_or_else(|e| json!({"error":e})),
                            None => json!({"status":"Профиль сохранён. Рабочий сеанс выключен."}),
                        };
                        Ok(
                            json!({"profileName":crate::profiles::matching_name(&self.base),"values":editor::editor_values(&self.base),"applied":applied}),
                        )
                    }
                }
            }
            "reload" => {
                let cfg = crate::config::load(&self.base.path, &mut |_| {});
                if !cfg.source_ok || !cfg.seal_ok {
                    return Err("Проверка профиля не пройдена.".into());
                }
                self.base = cfg;
                Ok(
                    json!({"profileName":crate::profiles::matching_name(&self.base),"values":editor::editor_values(&self.base)}),
                )
            }
            "profiles" | "presetSave" | "presetRename" | "presetDuplicate" | "presetDelete"
            | "presetRead" | "revisionRead" | "presetExport" | "presetImport" => {
                editor::profile_command(&self.base, data)
            }
            "doctor" | "sessions" | "sessionCompare" | "sessionPin" | "bundlePreview"
            | "bundleSave" | "retentionPreview" | "retentionApply" => {
                let snapshot =
                    if self.live.is_some() && matches!(action, "doctor" | "bundlePreview") {
                        self.command(Command::Report)?
                    } else {
                        Value::Null
                    };
                crate::doctor::dashboard_command(&self.base.path, &snapshot, data)
            }
            _ => extensions::handle(&self.base, data),
        }
    }
}

/// Use ephemeral one-based choices for UI, without exposing raw input handles
/// or filesystem/device paths. IDs are valid only until the next enumeration.
fn mouse_list(mice: &[crate::mouse_bench::DirectMouse]) -> Vec<Value> {
    mice.iter()
        .take(64)
        .enumerate()
        .map(|(i, m)| {
            let name: String = m
                .name
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            let name = name.trim();
            let label = if name.is_empty() || name.contains(['\\', '/']) {
                "USB mouse"
            } else {
                name
            };
            json!({"index": i + 1, "name": label})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "writes a UI fixture only when SILUNE_TEST_SCHEMA is set"]
    fn export_ui_fixture() {
        let path = std::env::var_os("SILUNE_TEST_SCHEMA").expect("output file");
        let fields = editor::editor_schema();
        let data = crate::config::decode_config(crate::embedded::DEFAULT_CONFIG, false).unwrap();
        let values = editor::editor_values(&Config::new("mock.json", data));
        std::fs::write(
            path,
            serde_json::to_vec_pretty(
                &json!({"schema":fields,"values":values,"version":crate::VERSION}),
            )
            .unwrap(),
        )
        .unwrap();
    }
    #[test]
    fn preferences_survive_reopening_and_reject_invalid_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(!Preferences::load(dir).opaque);
        let prefs = json!({"still":false, "opaque":true});
        Preferences::save(dir, &prefs).unwrap();
        for invalid in [
            json!({"opaque":"yes", "still":false}),
            json!({"opaque":false,"still":false,"path":"extra"}),
            json!({"opaque":true,"still":false,"scale":20}),
        ] {
            assert!(Preferences::save(dir, &invalid).is_err());
        }
        assert_eq!(
            json!(Preferences::load(dir)),
            json!({"opaque":true, "still":false, "pauseWave":false,"scale":100})
        );
        let updated = json!({"opaque":true, "still":false, "pauseWave":true,"scale":110});
        Preferences::save(dir, &updated).unwrap();
        assert_eq!(json!(Preferences::load(dir)), updated);
        assert!(!dir.join("config.json").exists());
    }
    #[test]
    fn editor_resolves_trigger_conflicts_in_both_directions() {
        for keep in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("config.json");
            let mut cfg = Config::new(
                path.clone(),
                crate::integrity::seal(&crate::config::defaults()),
            );
            cfg.save().unwrap();
            let original = editor::editor_values(&cfg);
            let mut backend = Backend {
                base: cfg,
                live: None,
                probes: Default::default(),
                first_run: false,
            };
            crate::config::update_profile_field(&path, "capture_fps", json!(90)).unwrap();
            backend.execute(&json!({"action":"reload"})).unwrap();
            let mut request =
                json!({"action":"save","original":original,"edits":{"capture_fps":120}});
            assert!(backend.execute(&request).unwrap()["conflicts"].is_array());
            request["resolutions"] = json!([{"key":"capture_fps","disk":90,"use_draft":keep}]);
            let result = backend.execute(&request).unwrap();
            assert_eq!(result["values"]["capture_fps"], if keep { 120 } else { 90 });
        }
    }

    #[test]
    fn dropped_reload_cannot_overwrite_an_unseen_monitor_change() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("profile.json");
        let mut base = Config::new(
            path.clone(),
            crate::integrity::seal(&crate::config::defaults()),
        );
        base.save().unwrap();
        let original = editor::editor_values(&base);
        let mut backend = Backend {
            base,
            live: None,
            probes: Default::default(),
            first_run: false,
        };
        crate::config::update_profile_field(&path, "monitor", json!(2)).unwrap();
        let _dropped = backend.execute(&json!({"action":"reload"})).unwrap();
        let save = json!({"action":"save","original":original,"edits":{"monitor":3}});
        let result = backend.execute(&save).unwrap();
        assert_eq!(result["conflicts"][0]["disk"], 2);
        assert_eq!(result["conflicts"][0]["base"], original["monitor"]);
        assert_eq!(crate::config::load(&path, &mut |_| {}).data["monitor"], 2);
        let mut resolved = save;
        resolved["resolutions"] = json!([{"key":"monitor","disk":2,"use_draft":true}]);
        assert_eq!(backend.execute(&resolved).unwrap()["values"]["monitor"], 3);
    }

    #[test]
    fn unreadable_controller_keeps_capture_navigation_and_profile_bytes_intact() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.json");
        let corrupt = b"{broken";
        std::fs::write(&path, corrupt).unwrap();
        let mut base = Config::from_defaults(&path);
        base.profile_restricted = true;
        let mut backend = Backend {
            base,
            live: None,
            probes: Default::default(),
            first_run: false,
        };
        let init = backend.execute(&json!({"action":"init"})).unwrap();
        assert_eq!(init["controllerUnavailable"], true);
        assert!(init["profileName"].is_null());
        assert_eq!(init["state"]["standalone"], true);
        for action in ["probe", "devices", "reload", "save", "vault", "reconnect"] {
            let error = backend.execute(&json!({"action":action})).unwrap_err();
            assert!(error.contains("Запись работает независимо"));
        }
        assert_eq!(std::fs::read(path).unwrap(), corrupt);
    }

    #[test]
    fn offline_editor_refuses_runtime_commands_and_arbitrary_fields() {
        let mut b = Backend {
            base: Config::from_defaults("offline.json"),
            live: None,
            probes: probe::ProbeHistory::default(),
            first_run: false,
        };
        for msg in [
            json!({"action":"flash","confirmed":true}),
            json!({"action":"pause","enabled":false}),
            json!({"action":"reconnect"}),
            json!({"action":"save","edits":{"hid_vid":1}}),
        ] {
            assert!(b.execute(&msg).is_err());
        }
        let visible = editor::editor_values(&b.base);
        assert_eq!(visible.len(), 13);
        assert!(!visible.keys().any(|key| key.starts_with("aim_")));
        assert!(!visible.contains_key("auth_key"));
        for field in ["aim_enabled", "aim_recoil_enabled"] {
            let request = json!({"action":"save","original":visible,"edits":{(field):true}});
            assert!(b.execute(&request).is_err());
        }
    }
    #[test]
    fn public_mouse_list_drops_paths_and_private_handles() {
        use crate::mouse_bench::DirectMouse;
        let mice = vec![
            DirectMouse {
                handle: 1024,
                name: "USB mouse\n".into(),
            },
            DirectMouse {
                handle: 8675,
                name: r"\\?\hid#device".into(),
            },
        ];
        assert_eq!(
            mouse_list(&mice),
            vec![
                json!({"index":1,"name":"USB mouse"}),
                json!({"index":2,"name":"USB mouse"}),
            ]
        );
    }
}
