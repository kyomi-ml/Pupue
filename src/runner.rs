//! Native runtime for the simple terminal panel.
//!
//! The board owns click timing, the physical gate and the colour TTL. This loop
//! captures the configured zone, updates the board's colour-present state,
//! polls aggregate stats, sends authenticated noise, reconnects after cable
//! loss, and drives a compact terminal UI. Policy decisions reuse
//! crate::simple (SessionState, GatePolicy, ColorTracker, report_decision).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Map, Value};

use crate::aim_runtime::{AimRuntime, MotionSession};
use crate::capture::{CaptureEvent, CaptureMonitor};
use crate::codec::{self, FIRMWARE_VERSION};
use crate::config::{Config, ConfigWatch};
use crate::console_input;
use crate::detect::Detector;
use crate::diagnostics::{self, Measurements};
use crate::firmware_update;
use crate::hidlink::{self, RawHidLink};
use crate::hotkeys;
use crate::pacing::{capture_rate, FramePacer};
use crate::priority::ProcessPriority;
use crate::screen::{CaptureEnvironment, EnvEvent, ScreenCapture};
use crate::simple::{self, ColorTracker, DisarmReason, GatePolicy, SessionState};
use crate::terminal_panel::{Row, TerminalPanel};
use crate::wintimer;
mod pixel_lab;
mod session_control;

pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_NO_BOARD: i32 = 2;
const RECONNECT_S: f64 = 2.0;
const NOISE_TAIL_MAX: usize = 8;
/// A silently stalled main loop is stopped after this many seconds.
const WATCHDOG_STALL_S: f64 = 2.0;
/// A main-loop gap longer than this is local (menu/Control Center/slow UI),
/// not evidence that the board stopped answering STATS. The gap is excluded
/// from the 3.5 s board-status freshness check.
const STATS_LOCAL_GRACE_S: f64 = 1.0;
const STATUS_TIMEOUT_S: f64 = 3.5;
/// Minimum interval between repeated "board still unavailable" startup logs.
const STARTUP_RETRY_LOG_S: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Main,
    Diagnostics,
    Help,
    Settings,
}

#[derive(Clone, Copy)]
enum FieldKind {
    Int { step: i64, min: i64, max: i64 },
    Float { step: f64, min: f64, max: f64 },
    Choice(&'static [&'static str]),
    Bool,
}

struct FieldDef {
    key: &'static str,
    label: &'static str,
    kind: FieldKind,
}

const THEMES: &[&str] = &["aqua", "ice", "mint", "violet", "mono", "silver"];
const FPS_CHOICES: &[&str] = &["30", "60", "75", "90", "120", "144", "240"];
const MODES: &[&str] = &["edge", "hold"];
const GATES: &[&str] = &[
    "xbutton2", "xbutton1", "middle", "right", "left", "lalt", "lshift", "none",
];
const DENSITIES: &[&str] = &["normal", "air", "tight"];
const GLOWS: &[&str] = &["off", "soft", "bright"];

static SETTINGS: &[FieldDef] = &[
    FieldDef {
        key: "ui_theme",
        label: "Тема панели",
        kind: FieldKind::Choice(THEMES),
    },
    FieldDef {
        key: "capture_fps",
        label: "Лимит захвата, FPS",
        kind: FieldKind::Choice(FPS_CHOICES),
    },
    FieldDef {
        key: "trigger_mode",
        label: "Режим: удержание/появление",
        kind: FieldKind::Choice(MODES),
    },
    FieldDef {
        key: "hold_click_interval_ms",
        label: "Темп серии, мс",
        kind: FieldKind::Int {
            step: 5,
            min: 0,
            max: 60000,
        },
    },
    FieldDef {
        key: "interval_jitter_ms",
        label: "Разброс серии, мс",
        kind: FieldKind::Int {
            step: 5,
            min: 0,
            max: 60000,
        },
    },
    FieldDef {
        key: "max_clicks_per_sec",
        label: "Лимит нажатий, /с",
        kind: FieldKind::Int {
            step: 1,
            min: 0,
            max: 40,
        },
    },
    FieldDef {
        key: "click_pause_chance",
        label: "Пропуск повтора, доля",
        kind: FieldKind::Float {
            step: 0.05,
            min: 0.0,
            max: 1.0,
        },
    },
    FieldDef {
        key: "color_tolerance",
        label: "Допуск цвета",
        kind: FieldKind::Int {
            step: 5,
            min: 0,
            max: 255,
        },
    },
    FieldDef {
        key: "zone_width",
        label: "Ширина зоны",
        kind: FieldKind::Int {
            step: 1,
            min: 0,
            max: 4096,
        },
    },
    FieldDef {
        key: "zone_height",
        label: "Высота зоны",
        kind: FieldKind::Int {
            step: 1,
            min: 0,
            max: 4096,
        },
    },
    FieldDef {
        key: "gate_button",
        label: "Кнопка [G]",
        kind: FieldKind::Choice(GATES),
    },
    FieldDef {
        key: "always_enabled",
        label: "Без кнопки-гейта",
        kind: FieldKind::Bool,
    },
    FieldDef {
        key: "noise_enabled",
        label: "Шум в HID-канале",
        kind: FieldKind::Bool,
    },
    FieldDef {
        key: "ui_density",
        label: "Плотность панели",
        kind: FieldKind::Choice(DENSITIES),
    },
    FieldDef {
        key: "ui_glow",
        label: "Свечение рамок",
        kind: FieldKind::Choice(GLOWS),
    },
    FieldDef {
        key: "ui_shimmer",
        label: "Анимация",
        kind: FieldKind::Bool,
    },
];

fn field_value(cfg: &Config, field: &FieldDef) -> String {
    match field.kind {
        FieldKind::Bool => {
            if cfg.get_bool(field.key).unwrap_or(false) {
                "вкл".to_string()
            } else {
                "выкл".to_string()
            }
        }
        FieldKind::Int { .. } => cfg
            .get_i64(field.key)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "?".into()),
        FieldKind::Float { .. } => cfg
            .get_f64(field.key)
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "?".into()),
        FieldKind::Choice(_) => match cfg.get(field.key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => "?".into(),
        },
    }
}

fn adjust_field(cfg: &mut Config, field: &FieldDef, dir: i64) {
    let key = field.key;
    match field.kind {
        FieldKind::Bool => {
            let old = cfg.get_bool(key).unwrap_or(false);
            cfg.set(key, Value::Bool(!old));
        }
        FieldKind::Int { step, min, max } => {
            let old = cfg.get_i64(key).unwrap_or(min);
            let new = (old + step * dir).clamp(min, max);
            cfg.set(key, json!(new));
        }
        FieldKind::Float { step, min, max } => {
            let old = cfg.get_f64(key).unwrap_or(min);
            let new = (old + step * dir as f64).clamp(min, max);
            cfg.set(key, json!(new));
        }
        FieldKind::Choice(choices) => {
            if choices.is_empty() {
                return;
            }
            let current = field_value(cfg, field);
            let index = choices.iter().position(|c| *c == current).unwrap_or(0) as i64;
            let next = (index + dir).rem_euclid(choices.len() as i64) as usize;
            let text = choices[next];
            if key == "capture_fps" {
                if let Ok(rate) = text.parse::<i64>() {
                    cfg.set(key, json!(rate));
                }
            } else {
                cfg.set(key, Value::String(text.to_string()));
            }
        }
    }
}

/// Watches the main loop's heartbeat. When the loop blocks for longer than
/// timeout, the watcher sends CMD_TRIGGER_STOP through the shared link and
/// records a trip so the owner exits safely as soon as it regains control.
struct StallWatchdog {
    heartbeat: Arc<Mutex<Instant>>,
    link: Arc<Mutex<Option<Arc<RawHidLink>>>>,
    stop: Arc<AtomicBool>,
    tripped: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl StallWatchdog {
    fn new(timeout: Duration) -> Self {
        let heartbeat = Arc::new(Mutex::new(Instant::now()));
        let link: Arc<Mutex<Option<Arc<RawHidLink>>>> = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let tripped = Arc::new(AtomicBool::new(false));
        let heartbeat_thread = Arc::clone(&heartbeat);
        let link_thread = Arc::clone(&link);
        let stop_thread = Arc::clone(&stop);
        let tripped_thread = Arc::clone(&tripped);
        let poll = (timeout / 4)
            .max(Duration::from_millis(10))
            .min(Duration::from_millis(100));
        let handle = std::thread::Builder::new()
            .name("pupue-watchdog".into())
            .spawn(move || {
                // While a tray menu / Control Center / update check blocks the
                // owner thread, keep the board's 3 s host-silence failsafe fed
                // with an authenticated no-op. No motion/trigger command is sent;
                // STATS replies are still read only by the owner after it resumes.
                let mut last_keepalive: Option<Instant> = None;
                while !stop_thread.load(Ordering::SeqCst) {
                    wintimer::wait_seconds(poll.as_secs_f64());
                    if stop_thread.load(Ordering::SeqCst) {
                        break;
                    }
                    if crate::tray::menu_is_open() || crate::tray::ui_is_blocked() {
                        let keepalive_due = last_keepalive
                            .map(|at| at.elapsed() >= Duration::from_secs(1))
                            .unwrap_or(true);
                        if keepalive_due {
                            if let Ok(guard) = link_thread.lock() {
                                if let Some(link) = guard.as_ref() {
                                    let _ = link.send_noise(0, &[]);
                                }
                            }
                            last_keepalive = Some(Instant::now());
                        }
                        // The owner is intentionally inside a modal UI: it is
                        // not a stalled capture loop.
                        if let Ok(mut at) = heartbeat_thread.lock() {
                            *at = Instant::now();
                        }
                        continue;
                    }
                    last_keepalive = None;
                    let elapsed = heartbeat_thread
                        .lock()
                        .map(|at| at.elapsed())
                        .unwrap_or_default();
                    if elapsed >= timeout && !tripped_thread.swap(true, Ordering::SeqCst) {
                        if let Ok(guard) = link_thread.lock() {
                            if let Some(link) = guard.as_ref() {
                                let _ = link.trigger_stop();
                            }
                        }
                        break;
                    }
                }
            })
            .ok();
        Self {
            heartbeat,
            link,
            stop,
            tripped,
            handle,
        }
    }

    fn beat(&self) {
        if let Ok(mut at) = self.heartbeat.lock() {
            *at = Instant::now();
        }
    }

    fn set_link(&self, link: Option<Arc<RawHidLink>>) {
        if let Ok(mut slot) = self.link.lock() {
            *slot = link;
        }
    }

    fn tripped(&self) -> bool {
        self.tripped.load(Ordering::SeqCst)
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for StallWatchdog {
    fn drop(&mut self) {
        self.shutdown();
    }
}

type SoundReply = std::sync::mpsc::SyncSender<Result<Value, String>>;
struct SoundJob {
    job: JoinHandle<Result<(), String>>,
    next: bool,
    reply: Option<SoundReply>,
}

struct Runner<'a> {
    cfg: &'a mut Config,
    config_watch: ConfigWatch,
    desktop: Option<crate::silune::Desktop>,
    panel: TerminalPanel,
    capture: ScreenCapture,
    aim: Option<AimRuntime>,
    motion_session: MotionSession,
    pixels: pixel_lab::PixelLab,
    next_config_check: f64,
    config_retries: u8,
    next_tray_render: f64,
    desktop_page: Option<u8>,
    order: crate::silune::SessionOrder,
    sound_job: Option<SoundJob>,
    report_job: Option<JoinHandle<Result<std::path::PathBuf, String>>>,
    detector: Detector,
    gate: GatePolicy,
    environment: CaptureEnvironment,
    session: SessionState,
    link: Option<Arc<RawHidLink>>,
    connected: bool,
    watchdog: StallWatchdog,
    capture_monitor: CaptureMonitor,
    pacer: FramePacer,
    frame_pixels: Vec<u8>,
    priority: ProcessPriority,
    timer_started: bool,
    started: Instant,
    measurements: Measurements,
    events: VecDeque<(f64, String)>,
    frames: u64,
    errors: u64,
    noise_sent: u64,
    presents: u64,
    last_present: Option<bool>,
    last_ratio: f64,
    last_stats: Option<Value>,
    status_window_start: f64,
    actual_stats_at: Option<f64>,
    last_loop_seen: f64,
    firmware: Option<u8>,
    protocol: Option<u8>,
    view: View,
    settings_index: usize,
    settings_snapshot: Option<Map<String, Value>>,
    seconds: Option<f64>,
    allow_flash: bool,
    flash_requested: bool,
    zone_dirty: bool,
    exit_code: i32,
    last_error: String,
    next_capture: f64,
    next_stats: f64,
    next_noise: f64,
    next_reconnect: f64,
    next_auto_arm: f64,
    last_frame_at: Option<f64>,
    last_capture_ms: f64,
    last_sent_at: f64,
    stop_confirmed: Option<bool>,
    startup_failed: bool,
    startup_retry_attempts: u32,
    last_startup_log_at: f64,
    reconnect_attempts: u64,
    detected_present: Option<bool>,
    last_detect_ms: f64,
    last_gap_ms: Option<f64>,
    fps: f64,
    fps_window_start: f64,
    fps_window_frames: u64,
    fps_history: VecDeque<f64>,
}

impl<'a> Runner<'a> {
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn log(&mut self, level: &str, message: impl Into<String>) {
        let text = message.into();
        let now = self.now();
        self.events.push_back((now, text.clone()));
        while self.events.front().is_some_and(|(at, _)| now - *at > 120.0) {
            self.events.pop_front();
        }
        crate::logger::append_from_config(self.cfg, level, &text);
        self.panel.push_log(text, level);
    }

    fn capture_rate(&self) -> u32 {
        capture_rate(self.cfg.get_i64("capture_fps").unwrap_or(60))
    }

    /// Prepare all fallible resources before swapping the active revision.
    /// No new detector may run against stale capture geometry.
    fn apply_revision(&mut self, next: Config) -> Result<(), String> {
        self.cancel_pixel_lab(None);
        for key in [
            "dry_run",
            "hid_vid",
            "hid_pid",
            "hid_serial",
            "auth_key",
            "expected_build",
            "board_trigger",
        ] {
            if next.get(key) != self.cfg.get(key) {
                return Err(format!(
                    "Изменение {key} требует перезапуска. Действует предыдущая ревизия."
                ));
            }
        }
        let changed = |key: &str| next.get(key) != self.cfg.get(key);
        let recapture = [
            "monitor",
            "zone",
            "zone_width",
            "zone_height",
            "zone_offset_x",
            "zone_offset_y",
            "capture_backend",
        ]
        .iter()
        .any(|key| changed(key));
        let motion_changed = changed("monitor")
            || crate::config::DEFAULTS
                .keys()
                .any(|k| k.starts_with("aim_") && changed(k));
        let wanted = next.get_bool("aim_enabled").unwrap_or(false)
            || next.get_bool("aim_recoil_enabled").unwrap_or(false);
        if wanted && self.connected && !self.aim_capable() {
            return Err("Подключённая плата не поддерживает эту настройку.".into());
        }
        let new_capture = if recapture {
            Some(ScreenCapture::new(&next).map_err(|e| format!("Ошибка захвата: {e}"))?)
        } else {
            None
        };
        let new_motion = if motion_changed && wanted {
            Some(AimRuntime::new(&next).map_err(|e| format!("Ошибка захвата области: {e}"))?)
        } else {
            None
        };
        if let Some(capture) = new_capture {
            self.capture = capture;
        }
        if motion_changed {
            if let Some(current) = &self.aim {
                self.motion_session = MotionSession::snapshot(current);
            }
            self.aim = new_motion;
            if let Some(rt) = self.aim.as_mut() {
                self.motion_session.restore(rt);
            }
        }
        *self.cfg = next;
        self.detector = Detector::from_config(self.cfg);
        self.gate = GatePolicy::from_gate(
            &self.cfg.gate_button(),
            self.cfg.get_bool("always_enabled").unwrap_or(false),
        );
        let rate = self.capture_rate();
        self.pacer.configure(rate);
        self.capture_monitor
            .apply_capture_limit(rate, self.cfg.get_i64("poll_ms").unwrap_or(2));
        self.capture_monitor.frame_pacer = Some(self.pacer.clone());
        if recapture {
            self.capture_monitor.capture_retry_at = None;
            self.capture_monitor.capture_error = false;
            self.capture_monitor.pipeline_fault.clear();
        }
        crate::sounds::set_enabled(
            self.panel.is_tray() && self.cfg.get_bool("sound_enabled").unwrap_or(true),
        );
        self.reset_capture_pacing(self.now());
        self.sync_tray_state();
        Ok(())
    }

    fn install_revision(&mut self, next: Config) -> Result<&'static str, String> {
        self.apply_revision(next)?;
        if !self.connected {
            return Ok("Применено на ПК. Плата не подключена.");
        }
        if !self.push_policy(self.session.armed && !self.session.paused) {
            if !self.session.paused {
                self.toggle_pause(self.now());
            }
            return Err(
                "Применено на ПК. Передача на плату не удалась. Сеанс приостановлен.".into(),
            );
        }
        Ok("Применено на ПК. Отправлено на плату без подтверждения.")
    }

    /// True when the connected board advertises the v8 aim-move capability.
    fn aim_capable(&self) -> bool {
        self.connected
            && self.firmware.is_some_and(|fw| fw >= 8)
            && self
                .link
                .as_ref()
                .is_some_and(|link| link.capabilities() & codec::CAP_AIM_MOVE != 0)
    }

    fn sync_tray_state(&self) {
        use crate::tray::MenuSession;
        let session = if self.session.paused {
            MenuSession::Paused
        } else if self.observing() {
            MenuSession::Observing {
                resumable: self.can_resume_session(),
                stop_unconfirmed: self.stop_confirmed == Some(false),
            }
        } else {
            MenuSession::Active
        };
        crate::tray::set_menu_state(
            session,
            self.session.trigger_on,
            self.cfg.get_bool("aim_enabled").unwrap_or(false),
            self.cfg.get_bool("aim_recoil_enabled").unwrap_or(false),
        );
    }

    /// Apply an external edit to config.json while the tray is running. The
    /// Control Center and tray toggles write through `cfg.save()` and then
    /// compare equal, so this path only handles edits made in an editor.
    fn maybe_reload_config(&mut self, now: f64) {
        if now < self.next_config_check {
            return;
        }
        self.next_config_check = now + 0.25;
        if !self.config_watch.changed() {
            self.config_retries = 0;
            return;
        }
        if self.config_retries == 0 {
            self.config_retries = 1;
            return; // Coalesce a burst of writes before opening the file.
        }
        let mut warnings = Vec::new();
        let next = crate::config::load(&self.cfg.path, &mut |warning| {
            warnings.push(warning.to_string())
        });
        if (!next.source_ok || !next.seal_ok) && self.config_retries < 4 {
            self.config_retries += 1;
            return;
        }
        self.config_retries = 0;
        self.config_watch.ack();
        if !next.source_ok || !next.seal_ok {
            self.log(
                "WARN",
                "config.json изменён, но не прошёл чтение/проверку печати; изменения не применены. Исправьте файл и выполните --seal-config.",
            );
            return;
        }
        if next.data == self.cfg.data {
            *self.cfg = next;
            return;
        }
        for warning in warnings.iter().take(3) {
            self.log("WARN", format!("config.json: {warning}"));
        }
        match self.install_revision(next) {
            Ok(status) => self.log("INFO", status),
            Err(error) => self.log("WARN", error),
        }
    }

    fn control_center_context(&self) -> crate::control_center::ControlCenterContext {
        crate::control_center::ControlCenterContext {
            board_checked: !self.session.dry_run,
            connected: self.connected,
            firmware: self.firmware,
            protocol: self.protocol,
            paused: self.session.paused,
            trigger_on: self.session.trigger_on,
            aim_active: self.aim.as_ref().is_some_and(AimRuntime::is_motion_armed),
            aim_capable: self.aim_capable(),
        }
    }

    /// Save a calibration BMP (frame + FOV + boxes / HSV mask) next to the
    /// reports and open it with the shell. Works even when aim is disabled.
    fn save_aim_preview(&mut self) {
        let dir = crate::paths::reports_dir();
        if let Err(error) = std::fs::create_dir_all(&dir) {
            self.log(
                "WARN",
                format!("Не удалось создать папку предпросмотра: {error}"),
            );
            return;
        }
        let path = dir.join("aim-preview.bmp");
        let result = match self.aim.as_mut() {
            Some(aim) => aim.save_preview(&path),
            None => match AimRuntime::new(self.cfg) {
                Ok(mut aim) => aim.save_preview(&path),
                Err(error) => Err(error),
            },
        };
        match result {
            Ok(info) => {
                self.log(
                    "INFO",
                    format!(
                        "Aim preview: {} ({}x{}, boxes={}, target={})",
                        path.display(),
                        info.width,
                        info.height,
                        info.rects,
                        if info.has_target { "yes" } else { "no" }
                    ),
                );
                crate::tray::shell_open(&path);
            }
            Err(error) => self.log("WARN", format!("Aim preview: {error}")),
        }
    }

    fn desktop_state(&mut self) -> Value {
        let mut state = json!({
            "checked":!self.session.dry_run,"connected":self.connected, "paused":self.session.paused,
            "trigger":self.session.trigger_on,"armed":self.session.armed,"stop":self.stop_confirmed,
            "observation":self.observation_code(), "canResume":self.can_resume_session(),
            "pixel": self.pixel_state(),
            "boardAgeMs":self.actual_stats_at.map(|time|((self.now()-time).max(0.0)*1000.0).round()),
            "firmware":self.firmware,"protocol":self.protocol,"capable":self.aim_capable(),
            "blocked":self.aim.as_ref().is_some_and(|rt| !rt.is_enabled()),
            "values":crate::control_center::editor_values(self.cfg),
            "canFlash":self.allow_flash, "fps":self.fps.round(), "frames":self.frames, "errors":self.errors
        });
        state["sound"] = json!(self.cfg.get_bool("sound_enabled").unwrap_or(true));
        self.order.stamp(&mut state);
        state
    }

    fn desktop_command(&mut self, command: crate::silune::Command) -> Result<Value, String> {
        use crate::silune::Command;
        self.order.accept(&command)?;
        match command {
            Command::Snapshot => {
                let mut state = self.desktop_state();
                if let Some(page) = self.desktop_page.take() {
                    state["page"] = json!(page);
                }
                return Ok(state);
            }
            Command::SetSound(_) => return Err("Для звука требуется отдельная очередь.".into()),
            Command::Report => return Ok(self.report_snapshot(self.now())),
            Command::Pause(on, ..) => {
                if self.session.paused != on {
                    self.toggle_pause(self.now());
                }
            }
            Command::Trigger(on, _) => {
                if self.session.trigger_on != on {
                    self.toggle_trigger(self.now());
                }
            }
            Command::Reconnect => self.reconnect_now(),
            Command::ResumeSession(..) => self.resume_session().map_err(str::to_string)?,
            Command::PixelStart(id, _, lang) => self.open_pixel_lab(id, lang)?,
            Command::PixelCancel(id) => self.cancel_pixel_lab(Some(id)),
            Command::Apply(next, _) => {
                if !self.session.paused || self.stop_confirmed == Some(false) {
                    return Err("Пауза изменилась во время сохранения. Проверьте состояние.".into());
                }
                let status = self.install_revision(*next)?;
                return Ok(json!({"status":status,"state":self.desktop_state()}));
            }
            Command::ConfirmWrite | Command::CancelWrite | Command::EndWizard => {
                return Err("Мастер ещё не запущен.".into())
            }
            Command::Flash(_) => {
                if !self.allow_flash || !self.session.paused || self.stop_confirmed == Some(false) {
                    return Err("Для прошивки необходима подтверждённая пауза.".into());
                }
                self.request_flash();
                if !self.flash_requested {
                    return Err("Мастер прошивки недоступен.".into());
                }
            }
        }
        Ok(self.desktop_state())
    }

    fn poll_desktop(&mut self) {
        let Some(ui) = self.desktop.as_ref() else {
            return;
        };
        if ui.finished() {
            self.cancel_pixel_lab(None);
            if let Some(ui) = self.desktop.take() {
                if let Err(e) = ui.finish() {
                    self.log("WARN", e);
                    self.open_legacy_center();
                }
            }
            return;
        }
        if let Ok(request) = ui.stops.try_recv().or_else(|_| ui.commands.try_recv()) {
            self.reply_to_desktop(request);
        }
    }

    fn reply_to_desktop(&mut self, request: crate::silune::Request) {
        if Instant::now() < request.deadline {
            if let crate::silune::Command::SetSound(next) = request.command {
                self.schedule_sound(next, request.deadline, Some(request.result));
                return;
            }
            let result = self.desktop_command(request.command);
            let _ = request.result.try_send(result);
        }
    }

    // Only the priority queue can be serviced inside a connection attempt.
    // The normal queue could recursively enter reconnect or change the profile.
    fn poll_pending_pause(&mut self) {
        if let Some(request) = self
            .desktop
            .as_ref()
            .and_then(|ui| ui.stops.try_recv().ok())
        {
            self.reply_to_desktop(request);
        }
    }

    fn open_control_center(&mut self) {
        if let Some(ui) = self.desktop.as_ref() {
            ui.restore();
            return;
        }
        self.order.new_window();
        match crate::silune::Desktop::spawn(self.cfg.clone()) {
            Ok(ui) => self.desktop = Some(ui),
            Err(error) => {
                self.log("WARN", error);
                self.open_legacy_center();
            }
        }
    }

    fn open_legacy_center(&mut self) {
        if !self.session.paused {
            self.toggle_pause(self.now());
        }
        let context = self.control_center_context();
        let mut edited = self.cfg.clone();
        crate::tray::set_ui_blocked(true);
        let outcome = crate::control_center::open(&mut edited, &context);
        crate::tray::set_ui_blocked(false);
        match outcome {
            Ok(crate::control_center::ControlOutcome::Saved) => {
                match self.install_revision(edited) {
                    Ok(status) => self.log("INFO", status),
                    Err(error) => self.log("WARN", error),
                }
            }
            Ok(crate::control_center::ControlOutcome::Cancelled) => {}
            Err(error) => self.log("ERROR", format!("Control Center: {error}")),
        }
    }

    /// Persist one aim-related boolean and apply it immediately.
    fn set_motion_option(&mut self, key: &str, enabled: bool) {
        if enabled && self.connected && !self.aim_capable() {
            self.log(
                "WARN",
                "Aim недоступен: подключённая плата не поддерживает CMD_AIM_MOVE (нужна прошивка v8 / CAP_AIM_MOVE).",
            );
            return;
        }
        let edits = serde_json::Map::from_iter([(key.to_owned(), Value::Bool(enabled))]);
        match crate::control_center::save_edits(self.cfg, &edits, &[]) {
            Ok(crate::control_center::EditOutcome::Saved(next)) => {
                match self.install_revision(next) {
                    Ok(status) => self.log("INFO", status),
                    Err(message) => self.log("WARN", message),
                }
            }
            Ok(crate::control_center::EditOutcome::Conflicts(_)) => {
                self.log("WARN", "Настройка изменилась на диске. Откройте редактор.")
            }
            Err(message) => self.log("WARN", message),
        }
    }

    fn toggle_aim(&mut self) {
        let next = !self.cfg.get_bool("aim_enabled").unwrap_or(false);
        self.set_motion_option("aim_enabled", next);
    }

    fn toggle_recoil(&mut self) {
        let next = !self.cfg.get_bool("aim_recoil_enabled").unwrap_or(false);
        self.set_motion_option("aim_recoil_enabled", next);
    }

    fn build_gate(&self, arm: bool) -> hidlink::GatePolicy {
        let hold = self.cfg.get_str("trigger_mode") == Some("hold");
        let interval = self.cfg.get_i64("hold_click_interval_ms").unwrap_or(150);
        let jitter = self.cfg.get_i64("interval_jitter_ms").unwrap_or(0);
        let pause_pct = if hold {
            (self
                .cfg
                .get_f64("click_pause_chance")
                .unwrap_or(0.0)
                .clamp(0.0, 1.0)
                * 100.0)
                .round() as i64
        } else {
            0
        };
        hidlink::GatePolicy {
            gate_button: self.cfg.gate_button(),
            hold_mode: hold,
            dry_run: false,
            gate_required: self.gate.board_gate,
            arm,
            interval_ms: if interval <= 0 { 150 } else { interval },
            jitter_ms: jitter.max(0),
            max_per_sec: self.cfg.max_clicks_per_sec(),
            ttl_ms: self.cfg.trigger_ttl_ms(),
            pin_len: self.cfg.mouse_report_len() as i64,
            pause_pct,
        }
    }

    fn push_policy(&self, arm: bool) -> bool {
        let Some(link) = self.link.as_ref() else {
            return false;
        };
        let (dmin, dmax, hmin, hmax) = self.cfg.timing();
        if !link.set_timing(dmin, dmax, hmin, hmax) {
            return false;
        }
        let pin = self.cfg.mouse_report_len();
        if pin != 0 && !link.set_frame_policy(pin as i64) {
            // A failed pin is a warning in the original; keep the rest of the policy.
        }
        link.set_gate(&self.build_gate(arm))
    }

    /// Open, verify and arm the board. Returns an error message and exit code on failure.
    fn open_board(&mut self, arm: bool) -> Result<(), (String, i32)> {
        self.watchdog.beat();
        if self.link.is_none() {
            self.link = Some(Arc::new(RawHidLink::new(self.cfg)));
            self.watchdog.set_link(self.link.clone());
        }
        let link = self.link.as_ref().expect("link just created").clone();
        if !link.connect() {
            let detail = link.last_error().unwrap_or_default();
            let message = if detail.is_empty() {
                "board not found".to_string()
            } else {
                format!("board not found: {detail}")
            };
            return Err((message, EXIT_NO_BOARD));
        }
        self.watchdog.beat();
        let info = link.handshake();
        if !info.ok {
            link.close();
            let detail = if info.error.is_empty() {
                "no PONG from the board"
            } else {
                info.error.as_str()
            };
            return Err((format!("handshake failed: {detail}"), EXIT_NO_BOARD));
        }
        // Both aim and recoil move the cursor via CMD_AIM_MOVE, so either one
        // requires a v8 board with CAP_AIM_MOVE. A recoil-only profile must not
        // slip through the old aim_enabled-only gate on a v7 board.
        let aim_wanted = self.cfg.get_bool("aim_enabled").unwrap_or(false)
            || self.cfg.get_bool("aim_recoil_enabled").unwrap_or(false);
        if let Some(fw) = info.firmware {
            if !(7..=FIRMWARE_VERSION).contains(&fw) {
                link.close();
                return Err((format!("board firmware v{fw}, this client supports v7..=v{FIRMWARE_VERSION} (reflash firmware/)"), EXIT_NO_BOARD));
            }
            if aim_wanted
                && (fw != FIRMWARE_VERSION || info.capabilities & codec::CAP_AIM_MOVE == 0)
            {
                link.close();
                return Err((
                    format!("board firmware v{fw} has no aim-move support; reflash firmware/ v{FIRMWARE_VERSION} (CAP_AIM_MOVE) to enable aim_enabled or aim_recoil_enabled"),
                    EXIT_NO_BOARD,
                ));
            }
        }
        let expected = self.cfg.expected_build();
        if expected != 0 && info.build != Some(expected as u32) {
            link.close();
            return Err((
                "controller firmware fingerprint does not match this profile".into(),
                EXIT_NO_BOARD,
            ));
        }
        if info.capabilities & codec::CAP_SELFTEST != 0 {
            if let Some(post) = link.read_selftest(150) {
                if post.safe_boot == Some(true) {
                    link.close();
                    let message = if post.manual_mouse_only == Some(true) {
                        "Режим только мыши. Перезапустите плату, отпустив M4 и M5."
                    } else {
                        "Safe boot · physical mouse only. After 20 stable seconds restart the board."
                    };
                    return Err((message.into(), EXIT_NO_BOARD));
                }
            }
        }
        self.watchdog.beat();
        if !hidlink::confirm_stop(link.as_ref()) {
            link.close();
            return Err((
                "controller stop could not be verified before arming".into(),
                EXIT_FAIL,
            ));
        }
        // A pause may have arrived while handshake/STOP blocked. Consume it
        // before publishing the new connection and before any activation.
        self.poll_pending_pause();
        self.firmware = info.firmware;
        self.protocol = info.proto;
        self.order.connection_changed();
        self.connected = true;
        self.stop_confirmed = (!arm || self.session.paused).then_some(true);
        self.watchdog.set_link(Some(link.clone()));
        self.watchdog.beat();
        self.restart_status_polling();
        if self.session.paused {
            self.stop_confirmed = Some(true);
        } else if arm {
            if !self.push_policy(true) {
                let detail = link.last_error().unwrap_or_default();
                self.force_close_link();
                return Err((
                    format!(
                        "controller policy could not be applied{}{detail}",
                        if detail.is_empty() { "" } else { ": " }
                    ),
                    EXIT_FAIL,
                ));
            }
            self.session.mark_armed();
            self.priority.raise_for_trigger();
            self.tracker_reset();
            self.next_noise = self.now() + self.cfg.noise_gap_s();
        }
        self.watchdog.beat();
        Ok(())
    }

    /// Close the HID handle without sending or confirming another STOP. Used
    /// when STOP could not be verified: fail closed, drop all link-derived
    /// state, and let the reconnect path verify STOP from scratch.
    fn force_close_link(&mut self) {
        if let Some(link) = self.link.as_ref() {
            link.close();
        }
        if self.connected {
            self.order.connection_changed();
        }
        self.connected = false;
        self.watchdog.set_link(None);
        self.watchdog.beat();
        self.firmware = None;
        self.protocol = None;
        self.last_stats = None;
        self.actual_stats_at = None;
        self.status_window_start = self.now();
    }

    fn close_link(&mut self) {
        if let Some(link) = self.link.as_mut() {
            if link.connected() {
                self.stop_confirmed = Some(hidlink::confirm_stop(&**link));
            }
        }
        self.force_close_link();
    }

    fn tracker_reset(&mut self) {
        self.last_present = None;
        self.last_sent_at = 0.0;
        self.last_ratio = 0.0;
        self.detected_present = None;
    }

    fn tracker_mark(&mut self, present: bool, now: f64) {
        self.last_present = Some(present);
        self.last_sent_at = now;
    }

    fn handle_display_event(&mut self, event: EnvEvent) {
        let now = self.now();
        match event {
            EnvEvent::Resume => {
                let was_armed = self.session.armed;
                if was_armed {
                    self.session.disarm(DisarmReason::WindowsResumed);
                }
                self.session.auto_resume_after_reconnect = false;
                self.priority.restore();
                self.close_link();
                self.firmware = None;
                self.protocol = None;
                self.next_reconnect = now;
                self.tracker_reset();
                self.log("INFO", "Windows resumed from sleep. Reopening capture.");
                self.environment.acknowledge_resume();
                if was_armed && self.observing() {
                    self.log("WARN", "Наблюдение. Windows вышла из сна. Проверьте подключение перед возобновлением.");
                }
            }
            EnvEvent::Display => {
                let disarm = self
                    .cfg
                    .get_bool("disarm_on_resolution_change")
                    .unwrap_or(true);
                if disarm {
                    let was_armed = self.session.armed;
                    let confirmed = if was_armed && self.connected {
                        self.link
                            .as_ref()
                            .is_some_and(|link| hidlink::confirm_stop(link.as_ref()))
                    } else {
                        true
                    };
                    if was_armed {
                        self.session.disarm(DisarmReason::DisplayLayoutChanged);
                        self.stop_confirmed = Some(confirmed);
                        self.priority.restore();
                        self.tracker_reset();
                    }
                    if was_armed && !confirmed {
                        self.force_close_link();
                        self.firmware = None;
                        self.protocol = None;
                        self.next_reconnect = now + RECONNECT_S;
                        self.log("WARN", "Наблюдение. Экран изменился, STOP не подтверждён. Проверьте подключение.");
                    } else if was_armed && self.observing() {
                        self.log("WARN", "Наблюдение. Экран изменился. Проверьте зону захвата перед возобновлением.");
                    } else {
                        self.log("INFO", "Display layout changed. Reopening capture.");
                    }
                } else {
                    self.log("INFO", "Display layout changed. Reopening capture.");
                }
            }
        }
        match self.capture.reopen() {
            Ok(()) => {
                self.capture_monitor.capture_retry_at = None;
                self.capture_monitor.capture_error = false;
                self.capture_monitor.pipeline_fault.clear();
            }
            Err(error) => {
                self.capture_monitor.errors += 1;
                self.errors = self.capture_monitor.errors;
                let retry_at = self
                    .capture_monitor
                    .retry_capture_failed(now.max(self.now()), &format!("display reopen: {error}"));
                self.pacer.deadline = Some(retry_at);
                self.drain_capture_events();
            }
        }
        // The main capture reopen above does not touch aim's own ScreenCapture.
        // Reopen it after the main capture for both resume and display events;
        // a WARN is enough because the next aim tick will report its own error.
        let aim_result = self.aim.as_mut().map(AimRuntime::on_display_change);
        if let Some(Err(error)) = aim_result {
            self.log(
                "WARN",
                format!("Аимбот: не удалось переоткрыть захват: {error}"),
            );
        }
        self.reset_capture_pacing(now);
    }

    fn send_colour(&mut self, present: bool, now: f64) -> bool {
        let ttl = self.cfg.trigger_ttl_ms();
        let tracker = ColorTracker {
            last_sent: self.last_present,
            sent_at: self.last_sent_at,
        };
        let decision = simple::report_decision(
            self.session.dry_run,
            self.session.armed,
            present,
            self.environment.resume_pending(),
            &tracker,
            now,
            ttl,
        );
        let Some(decision) = decision else {
            return true;
        };
        let Some(link) = self.link.as_ref() else {
            return true;
        };
        if link.trigger_state(decision, ttl, false) {
            self.tracker_mark(decision, now);
            if decision {
                self.presents += 1;
            }
            true
        } else {
            self.session.note_state_write_failed();
            self.priority.restore();
            self.close_link();
            self.firmware = None;
            self.protocol = None;
            self.next_reconnect = now + RECONNECT_S;
            self.tracker_reset();
            self.log("WARN", "Board state write failed. Reconnecting.");
            false
        }
    }

    /// Pause keeps pumping UI messages but suspends STATS. The first
    /// nonblocking poll after resume only queues a request. Deadline and
    /// telemetry are separate: granting time to reply is not a measurement.
    fn restart_status_polling(&mut self) {
        let now = self.now();
        self.next_stats = now;
        self.status_window_start = now;
        self.last_stats = None;
        self.actual_stats_at = None;
    }

    fn note_loop_progress(&mut self, now: f64) {
        let gap = if self.last_loop_seen > 0.0 {
            now - self.last_loop_seen
        } else {
            0.0
        };
        grant_stats_grace(
            &mut self.status_window_start,
            &mut self.next_stats,
            gap,
            now,
        );
        self.last_loop_seen = now;
    }

    fn collect_stats(&mut self, now: f64) {
        if !self.connected {
            return;
        }
        // If this loop iteration was delayed by a local UI block (tray menu,
        // Control Center, update check), do not let that wall-clock gap age
        // the board's STATS freshness. Poll immediately and start a new grace
        // window; a genuinely unresponsive board still times out after 3.5 s
        // because normal loop iterations advance last_loop_seen every tick.
        grant_stats_grace(
            &mut self.status_window_start,
            &mut self.next_stats,
            now - self.last_loop_seen,
            now,
        );
        let request = now >= self.next_stats;
        if request {
            self.next_stats = now + 1.0;
        }
        let Some(link) = self.link.as_ref() else {
            return;
        };
        let stats = link.poll_stats(request);
        if let Some(stats) = stats {
            self.status_window_start = now;
            self.last_stats = Some(stats.to_json());
            self.actual_stats_at = Some(now);
            if self.session.armed && !stats.trigger_on {
                let reason = if stats.usb_host_ready == Some(false) {
                    DisarmReason::UsbHostUnavailable
                } else if stats.mouse_ready == Some(false) {
                    DisarmReason::MouseDisconnected
                } else {
                    DisarmReason::BoardDisarmed
                };
                self.session.disarm(reason);
                self.priority.restore();
                self.tracker_reset();
                self.log("WARN", "Наблюдение. Плата остановила сеанс. Проверьте подключение мыши и возобновите работу.");
            } else if !self.session.armed && stats.trigger_on && !self.session.paused {
                // The board still reports an armed policy while the PC believes
                // it is disarmed. Ask it to stop; do not trust the stale state.
                self.stop_confirmed = None;
                if let Some(link) = self.link.as_ref() {
                    let _ = link.trigger_stop();
                }
                self.tracker_reset();
            }
        }
        if self.connected && self.session.armed && now - self.status_window_start > STATUS_TIMEOUT_S
        {
            self.session.disarm(DisarmReason::BoardStatusTimeout);
            self.priority.restore();
            self.close_link();
            self.firmware = None;
            self.protocol = None;
            self.next_reconnect = now + RECONNECT_S;
            self.tracker_reset();
            let message = if self.stop_confirmed == Some(true) {
                "Наблюдение. Плата не ответила за 3,5 с. После подключения отпустите кнопку мыши и выберите «Проверить и возобновить»."
            } else {
                "Наблюдение. Плата не ответила за 3,5 с. STOP не подтверждён. Проверьте подключение."
            };
            self.log("WARN", message);
        }
    }

    fn gate_held_now(&self) -> Option<bool> {
        if let Some(key) = self.gate.pc_gate {
            return Some(hotkeys::is_down(key));
        }
        if !self.gate.board_gate {
            return Some(false);
        }
        self.last_stats
            .as_ref()
            .and_then(|value| value.get("gate_held"))
            .and_then(Value::as_bool)
    }

    /// Read a fresh status reply after a reconnect so auto-resume knows whether
    /// the physical gate is released. Unknown stays None (not "released").
    fn probe_gate_held(&mut self) -> Option<bool> {
        if let Some(key) = self.gate.pc_gate {
            return Some(hotkeys::is_down(key));
        }
        if !self.gate.board_gate {
            return Some(false);
        }
        let link = self.link.as_ref()?.clone();
        let stats = link.read_stats(300)?;
        let value = stats.to_json();
        let held = value.get("gate_held").and_then(Value::as_bool);
        self.last_stats = Some(value);
        self.actual_stats_at = Some(self.now());
        self.status_window_start = self.now();
        held
    }

    fn tick_aim(&mut self, now: f64) {
        if self.pixels.busy() {
            return;
        }
        if self.aim.is_none() || (!self.connected && !self.session.dry_run) {
            return;
        }
        let link = if self.connected {
            self.link.as_deref()
        } else {
            None
        };
        let tick = {
            let Some(aim) = self.aim.as_mut() else {
                return;
            };
            aim.tick(self.cfg, link, now)
        };
        if let Some(toggled) = tick.toggled {
            self.log(
                "INFO",
                if toggled {
                    "Аимбот: наведение включено."
                } else {
                    "Аимбот: наведение выключено."
                },
            );
        }
        if let Some(error) = tick.error {
            self.log("WARN", format!("Аимбот: {error}"));
        }
    }

    fn try_reconnect(&mut self) {
        let now = self.now();
        if self.connected || now < self.next_reconnect {
            return;
        }
        self.next_reconnect = now + RECONNECT_S;
        self.reconnect_attempts = self.reconnect_attempts.saturating_add(1);
        // Reconnect disarmed first. Pushing the unarmed gate policy makes the
        // board's gate_held observation meaningful before any auto-arm.
        let result = self.open_board(false);
        match result {
            Ok(()) => {
                if let Some(aim) = self.aim.as_mut() {
                    aim.reset_motion();
                }
                // open_board(false) verified STOP before reporting connected.
                // While paused this makes the pause safe again, so a later
                // resume may restore arming; a non-paused reconnect still only
                // auto-arms when auto_resume_after_reconnect allows it.
                if self.session.paused {
                    self.stop_confirmed = Some(true);
                }
                if self.session.auto_resume_after_reconnect && !self.session.paused {
                    if self.push_policy(false) {
                        let gate_held = self.probe_gate_held();
                        self.poll_pending_pause();
                        if self.session.paused {
                            return;
                        }
                        if simple::auto_arm_ready(&self.session, gate_held) {
                            if self.push_policy(true) {
                                self.session.mark_armed();
                                self.stop_confirmed = None;
                                self.priority.raise_for_trigger();
                                self.tracker_reset();
                                self.next_noise = self.now() + self.cfg.noise_gap_s();
                                self.log("INFO", "Controller reconnected and auto-armed.");
                            } else {
                                self.log("WARN", "Controller reconnected, but arming failed.");
                                self.close_link();
                                self.next_reconnect = self.now() + RECONNECT_S;
                            }
                        } else {
                            // Paced retry: do not storm arming while the gate is
                            // held or its state is still unknown.
                            self.next_auto_arm = self.now() + 0.25;
                            self.log(
                                "INFO",
                                "Controller reconnected. Waiting for gate release before auto-arm.",
                            );
                        }
                    } else {
                        self.log(
                            "WARN",
                            "Controller reconnected, but the gate policy was not applied.",
                        );
                    }
                } else {
                    self.log("INFO", "Controller reconnected. Session stays disarmed.");
                    // Make sure the board starts disarmed after a reconnect.
                    self.session.disarm(DisarmReason::BoardDisconnected);
                }
            }
            Err((error, _code)) => {
                if self.last_error != error {
                    self.last_error = error.clone();
                    self.log("WARN", format!("Reconnect failed: {error}"));
                }
            }
        }
    }

    /// Explicit user reconnect (C or the tray "Переподключить" item).
    /// A failed startup retries the armed startup attempt immediately; a live
    /// session with a lost link reconnects unarmed at once. A connected board
    /// and dry-run mode only report their state.
    fn reconnect_now(&mut self) {
        if self.startup_failed {
            self.retry_startup();
            return;
        }
        if self.connected {
            self.log("INFO", "Плата уже подключена.");
            return;
        }
        if self.session.dry_run {
            self.log("INFO", "Тестовый режим: плата не используется.");
            return;
        }
        self.next_reconnect = 0.0;
        self.try_reconnect();
    }

    fn send_noise(&mut self, now: f64) {
        if !self.connected
            || !self.cfg.get_bool("noise_enabled").unwrap_or(true)
            || now < self.next_noise
        {
            return;
        }
        let param = rand::random::<u8>();
        let len = (rand::random::<u8>() as usize) % (NOISE_TAIL_MAX + 1);
        let mut tail = vec![0u8; len];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut tail);
        let sent = self
            .link
            .as_ref()
            .is_some_and(|link| link.send_noise(param, &tail));
        if sent {
            self.noise_sent += 1;
        }
        self.next_noise = now + self.cfg.noise_gap_s();
    }

    fn save_report(&mut self, now: f64) {
        self.finish_report(false);
        if self.report_job.is_some() {
            self.log("INFO", "Предыдущий отчёт ещё сохраняется.");
            return;
        }
        let summary = self.measurements.summary(true);
        let snapshot = self.report_snapshot(now);
        let events: Vec<(f64, String)> = self
            .events
            .iter()
            .rev()
            .map(|(at, text)| ((now - *at).max(0.0), text.clone()))
            .collect();
        match std::thread::Builder::new()
            .name("silune-report".into())
            .spawn(move || diagnostics::save_report(&snapshot, &summary, &events))
        {
            Ok(job) => self.report_job = Some(job),
            Err(error) => self.log(
                "WARN",
                format!("Не удалось запустить запись отчёта: {error}"),
            ),
        }
    }

    fn finish_report(&mut self, wait: bool) {
        if self
            .report_job
            .as_ref()
            .is_some_and(|job| wait || job.is_finished())
        {
            let Some(job) = self.report_job.take() else {
                return;
            };
            self.report_result(
                job.join()
                    .unwrap_or_else(|_| Err("Ошибка потока отчёта.".into())),
            );
        }
    }

    fn report_result(&mut self, result: Result<std::path::PathBuf, String>) {
        match result {
            Ok(path) => {
                self.log("INFO", format!("Отчёт сохранён: {}", path.display()));
                crate::sounds::play(crate::sounds::Sound::Success);
            }
            Err(error) => self.log("WARN", format!("Не удалось сохранить отчёт: {error}")),
        }
    }

    fn aim_status_suffix(&self) -> String {
        let aim_cfg = self.cfg.get_bool("aim_enabled").unwrap_or(false);
        let recoil_cfg = self.cfg.get_bool("aim_recoil_enabled").unwrap_or(false);
        if !aim_cfg && !recoil_cfg {
            return String::new();
        }
        let Some(aim) = self.aim.as_ref() else {
            return " · aim: ошибка".to_string();
        };
        let state = if aim.is_enabled() {
            "вкл"
        } else {
            "F2 выкл"
        };
        let what = match (aim_cfg, recoil_cfg) {
            (true, true) => "aim+отд",
            (true, false) => "aim",
            _ => "отд",
        };
        format!(" · {what}: {state}")
    }

    fn status_line(&self) -> String {
        let base = if self.session.dry_run {
            "Тест · только захват (dry-run)".to_string()
        } else if self.session.paused {
            "Пауза".to_string()
        } else if self.session.armed && self.session.trigger_on {
            "Активен".to_string()
        } else if self.session.armed {
            "Триггер выключен".to_string()
        } else if self.observation_code() == Some("timeout") {
            if self.stop_confirmed == Some(false) {
                "Наблюдение · тайм-аут платы · STOP не подтверждён".to_string()
            } else {
                "Наблюдение · тайм-аут платы".to_string()
            }
        } else if !self.session.disarmed_reason.is_empty() {
            format!("Наблюдение · {}", self.session.disarmed_reason)
        } else {
            "Наблюдение".to_string()
        };
        format!("{base}{}", self.aim_status_suffix())
    }

    /// Aim counters shared by saved reports, doctor/session snapshots and the
    /// bounded-run PUPUE_CAPTURE JSON.
    fn aim_metrics(&self) -> Value {
        self.aim
            .as_ref()
            .map(|aim| {
                json!({
                    "frames": aim.frames,
                    "targets": aim.targets,
                    "moves_sent": aim.moves_sent,
                    "saturated": aim.saturated_ticks,
                    "enabled": aim.is_enabled(),
                    "motion_armed": aim.is_motion_armed(),
                    "has_target": aim.motion_has_target(),
                    "last_error": aim.last_error_text(),
                })
            })
            .unwrap_or(Value::Null)
    }

    fn report_snapshot(&self, now: f64) -> Value {
        let gate_name = self.cfg.gate_button();
        let stats = self.last_stats.as_ref();
        let fw = self
            .firmware
            .map(|v| v.to_string())
            .unwrap_or_else(|| "—".into());
        let proto = self
            .protocol
            .map(|v| v.to_string())
            .unwrap_or_else(|| "—".into());
        let mouse_len = stats
            .and_then(|s| s.get("mouse_len"))
            .cloned()
            .unwrap_or(Value::Null);
        // Reuse the same capture health that is exported as PUPUE_CAPTURE
        // instead of hard-coded zeros: diagnosis, gaps, reopens, slow stages,
        // stalls, capture load and the measurement summary all come from the
        // live CaptureMonitor/Measurements.
        let frame_health = self.capture_report(now);
        let aim = self.aim_metrics();
        json!({
            "version": crate::VERSION,
            "elapsed_s": now,
            "session": self.status_line(),
            "session_tone": if self.session.armed && self.session.trigger_on { "brand" } else { "muted" },
            "profile": if self.cfg.profile_restricted { "Ограниченный профиль" } else { "Проверен" },
            "controller": if self.connected { format!("Подключена · v{fw} · proto {proto}") } else { "Не подключена".to_string() },
            "controller_tone": if self.connected { "good" } else { "warn" },
            "monitor": self.cfg.monitor(),
            "capture": format!("{}×{}", self.cfg.zone_px(true).0, self.cfg.zone_px(true).1),
            "fps": self.fps.round(),
            "frames": self.frames,
            "errors": self.errors,
            "fps_history": self.fps_history.iter().copied().collect::<Vec<_>>(),
            "board": stats.cloned().unwrap_or(Value::Null),
            "frame_health": frame_health,
            "conditions": diagnostics::report_conditions(
                if self.session.dry_run { Some("capture-only") } else { Some("usb-host") },
                self.firmware.map(i64::from),
                self.protocol.map(i64::from),
                None,
                Some(self.cfg.get_i64("poll_ms").unwrap_or(2)),
            ),
            "quality": {
                "replies": self.link.as_ref().map(|l| l.stats_reply_count()).unwrap_or(0),
                "late_replies": self.link.as_ref().map(|l| l.stats_late_reply_count()).unwrap_or(0),
                "timeouts": self.link.as_ref().map(|l| l.stats_timeout_count()).unwrap_or(0),
                "sync_timeouts": self.link.as_ref().map(|l| l.stats_sync_timeout_count()).unwrap_or(0),
                "io_errors": self.link.as_ref().map(|l| l.stats_io_error_count()).unwrap_or(0),
                "reconnect_attempts": self.reconnect_attempts,
                "consecutive_misses": self.link.as_ref().map(|l| l.stats_consecutive_misses()).unwrap_or(0),
                "last_reply_age_s": self.actual_stats_at.filter(|_| self.connected).map(|t|(now-t).max(0.0))
            },
            "aim": aim,
            "gate": {"name": gate_name, "always_enabled": self.cfg.get_bool("always_enabled").unwrap_or(false)},
            "color": {"rgb": self.cfg.get("color").cloned().unwrap_or(Value::Null), "tolerance": self.cfg.get("color_tolerance").cloned().unwrap_or(Value::Null), "ratio": self.last_ratio, "present": self.detected_present},
            "mouse": {"length": mouse_len, "format": stats.and_then(|s| s.get("mouse_format")).cloned().unwrap_or(Value::Null)},
            "noise_sent": self.noise_sent,
            "presents": self.presents,
        })
    }

    fn base_rows(&self, now: f64) -> Vec<Row> {
        let mut rows = Vec::new();
        let state = self.status_line();
        let state_tone = if self.session.paused {
            "warn"
        } else if self.session.armed && self.session.trigger_on {
            "good"
        } else {
            "brand"
        };
        rows.push(Row::toned("Сеанс", state, state_tone));
        let board = if self.connected {
            format!(
                "подключена · v{} · proto {}",
                self.firmware
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".into()),
                self.protocol
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".into())
            )
        } else if self.session.dry_run {
            "тестовый режим, плата не используется".to_string()
        } else {
            "не подключена".to_string()
        };
        rows.push(Row::toned(
            "Плата",
            board,
            if self.connected || self.session.dry_run {
                "good"
            } else {
                "warn"
            },
        ));
        let gate = if self.cfg.get_bool("always_enabled").unwrap_or(false) {
            "none (always enabled)".to_string()
        } else {
            self.cfg.gate_button()
        };
        rows.push(Row::new("Кнопка [G]", gate));
        rows.push(Row::new(
            "Режим",
            format!(
                "{} · {} FPS",
                self.cfg.get_str("trigger_mode").unwrap_or("edge"),
                self.cfg.get_i64("capture_fps").unwrap_or(60)
            ),
        ));
        let (w, h) = self.cfg.zone_px(true);
        let ratio = if self.last_ratio.is_finite() {
            self.last_ratio
        } else {
            0.0
        };
        let colour_state = match self.detected_present {
            Some(true) => "цвет найден",
            Some(false) => "цвета нет",
            None => "нет кадра",
        };
        rows.push(Row::toned(
            "Захват",
            format!(
                "{w}×{h} · {colour_state} · {:.0}% · {:.0} fps",
                ratio * 100.0,
                self.fps
            ),
            if self.detected_present == Some(true) {
                "good"
            } else {
                "muted"
            },
        ));
        rows.push(Row::new(
            "Цвет метки",
            format!(
                "RGB({}, {}, {}) · допуск {}",
                self.cfg
                    .get("color")
                    .and_then(|v| v.get(0))
                    .and_then(Value::as_i64)
                    .unwrap_or(250),
                self.cfg
                    .get("color")
                    .and_then(|v| v.get(1))
                    .and_then(Value::as_i64)
                    .unwrap_or(100),
                self.cfg
                    .get("color")
                    .and_then(|v| v.get(2))
                    .and_then(Value::as_i64)
                    .unwrap_or(250),
                self.cfg.get_i64("color_tolerance").unwrap_or(60)
            ),
        ));
        rows.push(Row::new(
            "Кадры",
            format!(
                "{} · ошибок {} · шума {} · отметок {}",
                self.frames, self.errors, self.noise_sent, self.presents
            ),
        ));
        let accepted = self
            .last_stats
            .as_ref()
            .and_then(|value| value.get("trigger_clicks"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let refused = self
            .last_stats
            .as_ref()
            .and_then(|value| value.get("trigger_blocked"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        rows.push(Row::new(
            "Клики платы",
            format!("принято {accepted} · отклонено {refused}"),
        ));
        if self.session.paused {
            rows.push(Row::toned(
                "Подсказка",
                "Пауза: захват и команды на плату остановлены. P — продолжить.",
                "warn",
            ));
        } else if !self.session.armed
            && !self.session.dry_run
            && !self.session.disarmed_reason.is_empty()
        {
            rows.push(Row::toned(
                "Причина",
                self.session.disarmed_reason.clone(),
                "warn",
            ));
        }
        if let Some(error) = self.last_error.strip_prefix("") {
            if !error.is_empty() && !self.connected && !self.session.dry_run {
                rows.push(Row::toned("Ошибка", error.to_string(), "warn"));
            }
        }
        let _ = now;
        rows
    }

    fn diagnostics_rows(&self, now: f64) -> Vec<Row> {
        let mut rows = self.base_rows(now);
        let stats = self.last_stats.as_ref().cloned().unwrap_or(Value::Null);
        rows.push(Row::toned(
            "Режим экрана",
            "Диагностика · ←→↑↓ сдвиг зоны · D/Esc назад · R отчёт",
            "muted",
        ));
        rows.push(Row::new(
            "Смещение зоны",
            format!(
                "x={} y={}",
                self.cfg.zone_offset().0,
                self.cfg.zone_offset().1
            ),
        ));
        rows.push(Row::new(
            "Статус с платы",
            if stats.is_null() {
                "нет ответа".to_string()
            } else {
                "получен".to_string()
            },
        ));
        if let Some(reply) = stats.as_object() {
            for key in [
                "reports",
                "dropped",
                "trigger_on",
                "trigger_clicks",
                "trigger_blocked",
                "trigger_interval_ms",
                "trigger_cap",
                "last_delay_ms",
                "last_hold_ms",
                "mouse_len",
                "usb_disconnects",
                "mouse_disconnects",
                "flash_bytes",
                "static_ram_bytes",
                "min_free_ram_bytes",
                "malformed_reports",
                "host_timeouts",
            ] {
                if let Some(value) = reply.get(key) {
                    rows.push(Row::new(format!("  {key}"), value.to_string()));
                }
            }
        }
        rows.push(Row::new("Тайминги", format!("{:?}", self.cfg.timing())));
        rows.push(Row::new(
            "Телеметрия",
            format!(
                "grab {:.2} ms · detect {:.2} ms · gap {:.1} ms",
                self.last_capture_ms,
                self.last_detect_ms,
                self.last_gap_ms.unwrap_or(0.0)
            ),
        ));
        rows
    }

    fn help_rows(&self) -> Vec<Row> {
        let mut rows = vec![
            Row::toned(
                "Справка",
                "Silune — терминальное управление цветовым триггером на плате.",
                "brand",
            ),
            Row::new(
                "P",
                "пауза / продолжить (локальный захват и команды на плату останавливаются)",
            ),
            Row::new("T", "включить / выключить цветовой триггер"),
            Row::new("D", "диагностика; стрелки сдвигают зону на 1 px"),
            Row::new(
                "S",
                "настройки: ↑↓ выбор, ←→ изменение, Enter сохранить, Esc отмена",
            ),
            Row::new("G", "циклически сменить кнопку-гейт"),
            Row::new("R", "сохранить диагностический отчёт TXT + JSON"),
            Row::new(
                "C",
                "переподключить плату (без армирования, если связь потеряна)",
            ),
            Row::new("F", "мастер прошивки (если разрешён профилем)"),
            Row::new("H", "эта справка"),
            Row::new("Q / Ctrl+C", "выход с подтверждённым STOP для платы"),
            Row::new("ESC", "возврат из диагностики / справки / настроек"),
        ];
        rows.push(Row::new("CLI", "--help, --selftest, --doctor, --compare-reports, --report-trends, --mouse-bench, --profile-history, --restore-desktop"));
        rows.push(Row::new("Подсказка", "Изменения, требующие перезапуска (клавиши управления), применяются при следующем запуске."));
        rows
    }

    fn settings_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        rows.push(Row::toned(
            "Настройки",
            "↑↓ — поле · ←→ — изменить · Enter — сохранить · Esc — отменить",
            "brand",
        ));
        for (index, field) in SETTINGS.iter().enumerate() {
            let marker = if index == self.settings_index {
                "▶"
            } else {
                " "
            };
            let value = field_value(self.cfg, field);
            let row = if index == self.settings_index {
                Row::toned(format!("{marker} {}", field.label), value, "brand")
            } else {
                Row::new(format!("{marker} {}", field.label), value)
            };
            rows.push(row);
        }
        rows.push(Row::new("Профиль", self.cfg.path.display().to_string()));
        rows
    }

    fn render(&mut self) -> std::io::Result<()> {
        let now = self.now();
        if self.panel.is_tray() {
            if now < self.next_tray_render {
                return Ok(());
            }
            self.next_tray_render = now + 0.25;
            self.sync_tray_state();
        }
        let (rows, heading, title) = match self.view {
            View::Main => (self.base_rows(now), String::new(), "Мониторинг"),
            View::Diagnostics => (
                self.diagnostics_rows(now),
                "ДИАГНОСТИКА".into(),
                "Мониторинг",
            ),
            View::Help => (self.help_rows(), "СПРАВКА".into(), "Мониторинг"),
            View::Settings => (self.settings_rows(), "НАСТРОЙКИ".into(), "Мониторинг"),
        };
        let shortcuts = match self.view {
            View::Main => "P пауза · T триггер · D диагностика · S настройки · G кнопка · R отчёт · H справка · F прошивка · Q выход",
            View::Diagnostics => "D / Esc назад · ←→↑↓ сдвиг зоны · R отчёт · H справка · P пауза · Q выход",
            View::Help => "H / Esc / Enter — назад",
            View::Settings => "↑↓ поле · ←→ изменить · Enter сохранить · Esc отмена",
        };
        self.panel.render(title, &rows, shortcuts, &heading)
    }

    fn handle_settings_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up => {
                if self.settings_index > 0 {
                    self.settings_index -= 1;
                } else {
                    self.settings_index = SETTINGS.len().saturating_sub(1);
                }
            }
            KeyCode::Down => {
                self.settings_index = (self.settings_index + 1) % SETTINGS.len();
            }
            KeyCode::Left | KeyCode::Right => {
                let dir = if key.code == KeyCode::Left { -1 } else { 1 };
                let field = &SETTINGS[self.settings_index];
                let mut next = self.cfg.clone();
                adjust_field(&mut next, field, dir);
                if let Err(error) = self.apply_revision(next) {
                    self.log("WARN", error);
                }
                self.reset_capture_pacing(self.now());
            }
            KeyCode::Enter => {
                match self.cfg.save() {
                    Ok(_) => self.log("INFO", "Настройки сохранены."),
                    Err(error) => {
                        self.log("WARN", format!("Не удалось сохранить настройки: {error}"))
                    }
                }
                self.settings_snapshot = Some(self.cfg.data.clone());
                if self.connected {
                    let arm = self.session.armed && !self.session.paused;
                    if !self.push_policy(arm) {
                        self.log("WARN", "Не удалось применить новую политику на плате.");
                    }
                }
                self.view = View::Main;
                self.reset_capture_pacing(self.now());
            }
            KeyCode::Esc => {
                if let Some(snapshot) = self.settings_snapshot.take() {
                    let mut next = self.cfg.clone();
                    next.data = snapshot;
                    if let Err(error) = self.apply_revision(next) {
                        self.log("WARN", error);
                    }
                }
                self.reset_capture_pacing(self.now());
                self.view = View::Main;
            }
            _ => {}
        }
    }

    /// Shared by the tray/menu Flash entry points. With a console wizard this
    /// used to require a running board; the tray wizard can also rescue a
    /// board that is already in bootloader/startup-failed state.
    fn request_flash(&mut self) {
        let bundle = firmware_update::bundle_status();
        if !bundle.is_verified() {
            self.log("WARN", format!("Прошивка недоступна: {}", bundle.summary()));
        } else if self.allow_flash {
            self.flash_requested = true;
            self.session.running = false;
            self.panel
                .push_log("Открываю мастер прошивки Leonardo.", "INFO");
        } else {
            self.log(
                "WARN",
                "Мастер прошивки недоступен для ограниченного профиля или режима наблюдения.",
            );
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            return true; // quit
        }
        // Tray Exit (and every other quit key) must work from any view:
        // cleanup sends the confirmed STOP and removes the tray icon.
        if key.modifiers.is_empty()
            && matches!(
                key.code,
                KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('й') | KeyCode::Char('Й')
            )
        {
            self.session.running = false;
            return true;
        }
        if self.panel.is_tray() && key.code == KeyCode::Char('v') {
            match self.resume_session() {
                Ok(()) => self.panel.session_resumed(),
                Err(reason) => self.log("WARN", reason),
            }
            return false;
        }
        match self.view {
            View::Help => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Enter)
                    || matches!(
                        key.code,
                        KeyCode::Char('h')
                            | KeyCode::Char('H')
                            | KeyCode::Char('р')
                            | KeyCode::Char('Р')
                    )
                {
                    self.view = View::Main;
                }
            }
            View::Settings => self.handle_settings_key(key),
            View::Diagnostics => self.handle_diagnostics_key(key),
            View::Main => self.handle_main_key(key),
        }
        false
    }

    fn handle_main_key(&mut self, key: KeyEvent) {
        let now = self.now();
        match key.code {
            KeyCode::Char('p') | KeyCode::Char('P') | KeyCode::Char('з') | KeyCode::Char('З') => {
                self.toggle_pause(now)
            }
            KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('с') | KeyCode::Char('С') => {
                self.reconnect_now()
            }
            KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Char('ф') | KeyCode::Char('Ф') => {
                self.toggle_aim();
            }
            KeyCode::Char('j') | KeyCode::Char('J') | KeyCode::Char('о') | KeyCode::Char('О') => {
                self.toggle_recoil();
            }
            KeyCode::Char('u') => {
                self.desktop_page = Some(5);
                self.open_control_center();
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('т') | KeyCode::Char('Т') => {
                self.open_control_center();
            }
            KeyCode::Char('b') | KeyCode::Char('B') | KeyCode::Char('и') | KeyCode::Char('И') => {
                self.save_aim_preview();
            }
            KeyCode::Char('t') | KeyCode::Char('T') | KeyCode::Char('е') | KeyCode::Char('Е') => {
                self.toggle_trigger(now)
            }
            KeyCode::Char('d') | KeyCode::Char('D') | KeyCode::Char('в') | KeyCode::Char('В') => {
                self.view = View::Diagnostics;
            }
            KeyCode::Char('h') | KeyCode::Char('H') | KeyCode::Char('р') | KeyCode::Char('Р') => {
                self.view = View::Help
            }
            KeyCode::Char('s') | KeyCode::Char('S') | KeyCode::Char('ы') | KeyCode::Char('Ы') => {
                self.settings_snapshot = Some(self.cfg.data.clone());
                self.settings_index = 0;
                self.view = View::Settings;
            }
            KeyCode::Char('g') | KeyCode::Char('G') | KeyCode::Char('п') | KeyCode::Char('П') => {
                self.cycle_gate(now)
            }
            KeyCode::Char('r') | KeyCode::Char('R') | KeyCode::Char('к') | KeyCode::Char('К') => {
                self.save_report(now)
            }
            KeyCode::Char('f') | KeyCode::Char('F') | KeyCode::Char('а') | KeyCode::Char('А') => {
                if self.panel.is_tray() {
                    self.desktop_page = Some(6);
                    self.open_control_center();
                } else {
                    self.request_flash();
                }
            }
            KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('й') | KeyCode::Char('Й') => {
                self.session.running = false;
            }
            KeyCode::Esc => {
                if self.session.paused {
                    self.toggle_pause(now);
                } else {
                    self.save_report(now);
                }
            }
            KeyCode::Char('m') | KeyCode::Char('M') | KeyCode::Char('ь') | KeyCode::Char('Ь') => {
                self.toggle_sound();
            }
            _ => {}
        }
    }

    fn handle_diagnostics_key(&mut self, key: KeyEvent) {
        let now = self.now();
        match key.code {
            KeyCode::Char('d')
            | KeyCode::Char('D')
            | KeyCode::Char('в')
            | KeyCode::Char('В')
            | KeyCode::Esc => {
                if self.zone_dirty {
                    match self.cfg.save() {
                        Ok(_) => {
                            self.zone_dirty = false;
                            self.log("INFO", "Позиция зоны сохранена.");
                        }
                        Err(error) => self.log(
                            "WARN",
                            format!("Не удалось сохранить позицию зоны: {error}"),
                        ),
                    }
                }
                self.view = View::Main;
            }
            KeyCode::Char('h') | KeyCode::Char('H') | KeyCode::Char('р') | KeyCode::Char('Р') => {
                self.view = View::Help;
            }
            KeyCode::Char('r') | KeyCode::Char('R') | KeyCode::Char('к') | KeyCode::Char('К') => {
                self.save_report(now)
            }
            KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('с') | KeyCode::Char('С') => {
                self.reconnect_now();
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down => {
                let (mut x, mut y) = self.cfg.zone_offset();
                match key.code {
                    KeyCode::Left => x -= 1,
                    KeyCode::Right => x += 1,
                    KeyCode::Up => y -= 1,
                    KeyCode::Down => y += 1,
                    _ => {}
                }
                x = x.clamp(-10000, 10000);
                y = y.clamp(-10000, 10000);
                let mut next = self.cfg.clone();
                next.set("zone_offset_x", json!(x));
                next.set("zone_offset_y", json!(y));
                if let Err(error) = self.apply_revision(next) {
                    self.log("WARN", error);
                    return;
                }
                self.zone_dirty = true;
                self.reset_capture_pacing(now);
                self.log("INFO", format!("Зона: x={x}, y={y}"));
            }
            KeyCode::Char('p') | KeyCode::Char('P') | KeyCode::Char('з') | KeyCode::Char('З') => {
                self.toggle_pause(now);
                if self.session.paused {
                    self.view = View::Main;
                }
            }
            _ => {}
        }
    }

    fn cycle_gate(&mut self, now: f64) {
        let current = self.cfg.gate_button();
        let index = GATES.iter().position(|g| *g == current).unwrap_or(0);
        // Keep keyboard aliases stable. 'none' maps to always enabled-style no gate.
        let next = GATES[(index + 1) % GATES.len()];
        self.cfg.set("gate_button", Value::String(next.to_string()));
        self.gate =
            GatePolicy::from_gate(next, self.cfg.get_bool("always_enabled").unwrap_or(false));
        match self.cfg.save() {
            Ok(_) => self.log("INFO", format!("Кнопка-гейт: {next}.")),
            Err(error) => self.log(
                "WARN",
                format!("Гейт изменён до перезапуска, сохранить не удалось: {error}"),
            ),
        }
        if self.connected {
            let arm = self.session.armed && !self.session.paused;
            if !self.push_policy(arm) {
                self.log("WARN", "Не удалось применить новую кнопку-гейт на плате.");
            }
        }
        self.tracker_reset();
        self.reset_capture_pacing(now);
    }

    fn toggle_trigger(&mut self, now: f64) {
        let on = self.session.toggle_trigger();
        if on {
            self.tracker_reset();
            self.reset_capture_pacing(now);
            self.log("INFO", "Цветовой триггер включён.");
        } else {
            if self.session.armed {
                let _ = self.send_colour(false, now);
            }
            self.tracker_reset();
            self.log("INFO", "Цветовой триггер выключен.");
        }
        crate::sounds::play(if on {
            crate::sounds::Sound::TriggerOn
        } else {
            crate::sounds::Sound::TriggerOff
        });
    }

    fn schedule_sound(&mut self, next: bool, deadline: Instant, reply: Option<SoundReply>) {
        let path = self.cfg.path.clone();
        let launch = if self.sound_job.is_some() {
            Err("Изменение звука уже сохраняется.".to_owned())
        } else {
            std::thread::Builder::new()
                .name("profile-sound".into())
                .spawn(move || {
                    crate::config::save_sound(&path, next, deadline).map_err(|e| e.to_string())
                })
                .map_err(|e| e.to_string())
        };
        match launch {
            Ok(job) => self.sound_job = Some(SoundJob { job, next, reply }),
            Err(err) => {
                if let Some(tx) = reply {
                    let _ = tx.try_send(Err(err));
                } else {
                    self.log("WARN", err);
                }
            }
        }
    }

    fn finish_sound(&mut self, wait: bool) {
        if self
            .sound_job
            .as_ref()
            .is_some_and(|s| !wait && !s.job.is_finished())
        {
            return;
        }
        let Some(SoundJob { job, next, reply }) = self.sound_job.take() else {
            return;
        };
        let result = job
            .join()
            .unwrap_or_else(|_| Err("Запись настройки прервана.".into()));
        if result.is_ok() {
            if !next && reply.is_none() {
                crate::sounds::play(crate::sounds::Sound::Mute);
            }
            crate::sounds::set_enabled(next);
            self.cfg.set("sound_enabled", json!(next));
            self.next_config_check = 0.0;
            if reply.is_none() {
                if next {
                    crate::sounds::play(crate::sounds::Sound::Unmute);
                }
                let text = if next {
                    "Звуки включены."
                } else {
                    "Звуки выключены."
                };
                self.log("INFO", text);
                crate::tray::notify_global("Silune — звуки", text, "INFO");
            }
        } else if let Err(message) = &result {
            self.log(
                "WARN",
                format!("Не удалось сохранить настройку звука: {message}"),
            );
        }
        if let Some(tx) = reply {
            let _ = tx.try_send(result.map(|_| json!({"enabled":next})));
        }
    }

    fn toggle_sound(&mut self) {
        self.schedule_sound(
            !self.cfg.get_bool("sound_enabled").unwrap_or(true),
            Instant::now() + Duration::from_secs(4),
            None,
        );
    }

    fn toggle_pause(&mut self, now: f64) {
        self.cancel_pixel_lab(None);
        if !self.session.paused {
            self.session.enter_pause();
            if self.startup_failed {
                // A manual resume after the first connection is allowed only
                // after the handshake has confirmed STOP.
                self.session.resume_after_pause = true;
            }
            if self.connected {
                // A pause is only "safe" after STOP is verified. A single
                // lost status reply is not proof, so try up to three times; if
                // it still fails, fail closed: close the HID handle without
                // another STOP, forget link state and reconnect unarmed later.
                let mut confirmed = false;
                for _ in 0..3 {
                    if self
                        .link
                        .as_ref()
                        .is_some_and(|link| hidlink::confirm_stop(link.as_ref()))
                    {
                        confirmed = true;
                        break;
                    }
                }
                self.stop_confirmed = Some(confirmed);
                self.priority.restore();
                self.tracker_reset();
                if confirmed {
                    self.log("INFO", "Пауза.");
                } else {
                    self.force_close_link();
                    self.next_reconnect = now + RECONNECT_S;
                    self.log(
                        "ERROR",
                        "Пауза: STOP не подтверждён после 3 попыток. HID-канал закрыт принудительно; переподключение без армирования.",
                    );
                }
            } else {
                self.stop_confirmed = None;
                self.priority.restore();
                self.tracker_reset();
                self.log("INFO", "Пауза.");
            }
        } else {
            let stop_confirmed = self.stop_confirmed;
            let connected = self.connected || self.session.dry_run;
            let outcome = self.session.leave_pause(stop_confirmed, connected);
            if outcome.restore_arm {
                if self.session.dry_run {
                    self.session.mark_armed();
                } else if self.connected && self.push_policy(true) {
                    self.session.mark_armed();
                    self.stop_confirmed = None;
                    self.priority.raise_for_trigger();
                }
            }
            self.session.apply_pause_outcome(outcome);
            if self.connected && !self.session.paused {
                self.restart_status_polling();
            }
            if self.session.paused {
                self.log("WARN", "Не удалось выйти из паузы.");
            } else {
                self.log(
                    "INFO",
                    if self.session.armed {
                        "Пауза снята. Триггер активен."
                    } else {
                        "Пауза снята."
                    },
                );
            }
            self.tracker_reset();
            self.reset_capture_pacing(now);
            if !self.connected && !self.session.dry_run {
                // A resume without a confirmed STOP is allowed out of pause but
                // may not arm. Let the main loop reconnect unarmed immediately;
                // that reconnect verifies STOP before anything can arm.
                self.next_reconnect = now;
            }
        }
        crate::sounds::play(if self.session.paused {
            crate::sounds::Sound::Pause
        } else {
            crate::sounds::Sound::Resume
        });
        if let Some(aim) = self.aim.as_mut() {
            aim.reset_motion();
        }
    }
}

impl<'a> Runner<'a> {
    fn retry_startup(&mut self) {
        let now = self.now();
        self.next_reconnect = now + RECONNECT_S;
        self.reconnect_attempts = self.reconnect_attempts.saturating_add(1);
        let arm = !self.session.paused;
        match self.open_board(arm) {
            Ok(()) => {
                self.startup_failed = false;
                self.exit_code = 0;
                self.last_error.clear();
                self.startup_retry_attempts = 0;
                self.last_startup_log_at = 0.0;
                if self.session.armed {
                    self.log("INFO", "Плата подключена. Сеанс активен.");
                } else {
                    self.stop_confirmed = Some(true);
                    self.log("INFO", "Плата подключена. Пауза сохранена.");
                }
            }
            Err((message, code)) => {
                self.last_error = message.clone();
                self.exit_code = code;
                self.startup_retry_attempts = self.startup_retry_attempts.saturating_add(1);
                // Rate-limit the log: a missing board is retried every 2 s, but
                // the same error is only reported on change or every 10 s.
                let now = self.now();
                let due = now - self.last_startup_log_at >= STARTUP_RETRY_LOG_S;
                if due {
                    self.log(
                        "WARN",
                        format!(
                            "Плата всё ещё недоступна (попытка {}): {message}",
                            self.startup_retry_attempts
                        ),
                    );
                    self.last_startup_log_at = now;
                }
            }
        }
    }

    fn handle_unexpected_disconnect(&mut self) {
        self.session.note_link_lost();
        self.priority.restore();
        if let Some(link) = self.link.as_mut() {
            link.close();
        }
        if self.connected {
            self.order.connection_changed();
        }
        self.connected = false;
        self.watchdog.set_link(None);
        self.firmware = None;
        self.protocol = None;
        self.last_stats = None;
        self.actual_stats_at = None;
        self.tracker_reset();
        if let Some(aim) = self.aim.as_mut() {
            aim.reset_motion();
        }
        self.next_reconnect = self.now() + RECONNECT_S;
        self.log("WARN", "Связь с платой потеряна. Переподключение…");
    }

    fn drain_capture_events(&mut self) {
        for event in self.capture_monitor.take_events() {
            match event {
                CaptureEvent::Record(text) => self.log("INFO", text),
                CaptureEvent::Warn(text) => self.log("WARN", text),
            }
        }
    }

    fn handle_watchdog_trip(&mut self) {
        if self.exit_code == EXIT_OK {
            self.exit_code = EXIT_FAIL;
        }
        self.session.disarm(DisarmReason::BoardStatusTimeout);
        self.session.running = false;
        self.priority.restore();
        self.close_link();
        self.log(
            "ERROR",
            "Основной цикл завис — watchdog отправил STOP и остановил сеанс.",
        );
    }

    /// Reset the capture schedule after pause, gate block, zone/config change.
    fn reset_capture_pacing(&mut self, now: f64) {
        self.next_capture = now;
        self.pacer.deadline = None;
        self.capture_monitor.reset_frame_gap();
        self.capture_monitor.next_background_capture = 0.0;
        self.last_frame_at = None;
    }

    fn run(&mut self) -> i32 {
        let _ = self.render();
        let mut logged_disconnected = false;
        // Start the local-gap clock before the first iteration: a UI block that
        // happens before the first top-of-loop timestamp must still count as a
        // local pause, not as a board timeout.
        self.last_loop_seen = self.now();
        loop {
            if !self.session.running {
                break;
            }
            self.watchdog.beat();
            if console_input::shutdown_requested() {
                self.log(
                    "INFO",
                    "Получен сигнал завершения Windows/консоли — выполняю подтверждённый STOP.",
                );
                self.session.running = false;
                break;
            }
            if self.watchdog.tripped() {
                self.handle_watchdog_trip();
                break;
            }
            let now = self.now();
            if self.seconds.is_some_and(|seconds| now >= seconds) {
                break;
            }
            self.note_loop_progress(now);
            self.finish_report(false);
            self.finish_sound(false);
            self.poll_desktop();
            if !self.session.running {
                break;
            }
            self.maybe_reload_config(now);

            // One dispatcher before and after the board appears. Preserve the
            // original Escape-to-quit shortcut during startup.
            if let Some(key) = self.panel.poll_key().unwrap_or(None) {
                if (self.startup_failed && key.modifiers.is_empty() && key.code == KeyCode::Esc)
                    || self.handle_key(key)
                    || self.flash_requested
                    || !self.session.running
                {
                    break;
                }
            }

            self.poll_pixel_lab();

            // Finish a reconnect auto-resume only after a real gate-release
            // observation. Unknown/hardware-held gates keep the session disarmed.
            if self.connected
                && self.session.auto_resume_after_reconnect
                && !self.session.armed
                && !self.session.paused
                && now >= self.next_auto_arm
            {
                let gate_held = self.gate_held_now();
                if simple::auto_arm_ready(&self.session, gate_held) {
                    if self.push_policy(true) {
                        self.session.mark_armed();
                        self.stop_confirmed = None;
                        self.priority.raise_for_trigger();
                        self.tracker_reset();
                        self.next_noise = now + self.cfg.noise_gap_s();
                        self.log(
                            "INFO",
                            "Gate released — session auto-armed after reconnect.",
                        );
                    } else {
                        self.log("WARN", "Auto-arm failed; reconnecting.");
                        self.close_link();
                        self.next_reconnect = now + RECONNECT_S;
                    }
                } else {
                    self.next_auto_arm = now + 0.25;
                }
            }

            if self.startup_failed {
                if self.now() >= self.next_reconnect {
                    self.retry_startup();
                }
                let _ = self.render();
                self.watchdog.beat();
                wintimer::wait_seconds(0.025);
                continue;
            }

            // A raw HID write/read may retire the handle without a higher-level
            // operation reporting it. Detect that promptly before deciding to arm.
            if self.connected && self.link.as_ref().is_some_and(|link| !link.connected()) {
                self.handle_unexpected_disconnect();
            }

            let now = self.now();
            if let Some(event) = self.environment.poll(Some(now)) {
                self.handle_display_event(event);
            }
            if self.session.paused {
                // While paused the link may be reopened, but always unarmed:
                // try_reconnect calls open_board(false), which verifies STOP
                // before marking connected. A successful reconnect therefore
                // makes the pause safe again (resume may restore arming).
                if !self.session.dry_run && !self.connected {
                    self.try_reconnect();
                    if self.connected {
                        self.stop_confirmed = Some(true);
                    }
                }
                let _ = self.render();
                self.watchdog.beat();
                wintimer::wait_seconds(0.02);
                continue;
            }

            if !self.session.dry_run && !self.connected {
                self.try_reconnect();
            }
            if !self.connected && !self.session.dry_run && !logged_disconnected {
                logged_disconnected = true;
            } else if self.connected {
                logged_disconnected = false;
            }

            let now = self.now();
            let pc_gate_ok = match self.gate.pc_gate {
                Some(key) => hotkeys::is_down(key),
                None => true,
            };
            let trigger_allowed = self.session.trigger_on && pc_gate_ok;

            let background = self.session.background_monitoring();
            let mut completed_frame = false;

            if !trigger_allowed {
                if self.session.armed && self.connected {
                    let _ = self.send_colour(false, now);
                }
                self.capture_monitor.reset_frame_gap();
                self.pacer.reset_load();
                self.pacer.deadline = None;
                self.last_frame_at = None;
                self.next_capture = now;
            } else if now >= self.next_capture {
                // A released capture (after three consecutive faults) is reopened
                // only when the backoff deadline is due.
                let mut can_capture = true;
                if let Some(retry_at) = self.capture_monitor.capture_retry_at {
                    if now < retry_at {
                        can_capture = false;
                    } else {
                        self.watchdog.beat();
                        match self.capture.reopen() {
                            Ok(()) => {
                                self.capture_monitor.retry_capture_succeeded();
                                self.capture_monitor.capture_retry_at = None;
                                self.capture_monitor.capture_error = false;
                                self.capture_monitor.pipeline_fault.clear();
                                self.pacer.deadline = None;
                                self.drain_capture_events();
                            }
                            Err(error) => {
                                let retry_at = self.capture_monitor.retry_capture_failed(
                                    now.max(self.now()),
                                    &format!("capture reopen failed: {error}"),
                                );
                                self.pacer.deadline = Some(retry_at);
                                self.drain_capture_events();
                                can_capture = false;
                            }
                        }
                    }
                }
                let due = !background || self.capture_monitor.background_due(now);
                if can_capture && due && self.pacer.take(now) {
                    if background {
                        self.capture_monitor.advance_background(now);
                    }
                    // next_capture remains in the past: FramePacer now owns the
                    // slot deadline. Resets clear the pacer deadline explicitly.
                    self.next_capture = now;
                    let tick_start = now;
                    let grab_started_at = Instant::now();
                    let grab_started = self.now();
                    let grabbed = self.capture.grab_into(&mut self.frame_pixels);
                    let capture_ms = grab_started_at.elapsed().as_secs_f64() * 1000.0;
                    self.watchdog.beat();
                    if self.watchdog.tripped() {
                        self.handle_watchdog_trip();
                        break;
                    }
                    match grabbed {
                        Ok((_width, _height)) => {
                            let detect_started = Instant::now();
                            let (count, ratio) = self.detector.count_and_ratio(&self.frame_pixels);
                            let mut present = count > 0;
                            let detect_ms = detect_started.elapsed().as_secs_f64() * 1000.0;
                            self.last_capture_ms = capture_ms;
                            self.last_detect_ms = detect_ms;
                            self.last_ratio = ratio;
                            self.detected_present = Some(present);
                            if self.pixels.busy() {
                                present &= self.pixels.frame(&self.frame_pixels, count);
                            }
                            // Re-check the PC keyboard gate after the blocking
                            // capture: a key released while grabbing must not
                            // produce a true frame.
                            if let Some(key) = self.gate.pc_gate {
                                if !hotkeys::is_down(key) {
                                    present = false;
                                }
                            }
                            let gap_ms = self
                                .last_frame_at
                                .map(|last| ((tick_start - last) * 1000.0).max(0.0));
                            let now_after = self.now();
                            // Loss has priority over diagnostics and rendering
                            // in every session, including captures outside Lab.
                            if !present && self.session.armed && self.connected {
                                let _ = self.send_colour(false, now_after);
                            }
                            self.capture_monitor.frame_pacer = Some(self.pacer.clone());
                            self.capture_monitor.frame_processed(
                                now_after,
                                tick_start,
                                capture_ms,
                                detect_ms,
                                background,
                                Some(grab_started),
                                &mut self.measurements,
                            );
                            self.pacer.observe_read(capture_ms);
                            self.capture_monitor.frame_pacer = Some(self.pacer.clone());
                            self.capture_monitor.capture_error = false;
                            self.capture_monitor.pipeline_fault.clear();
                            self.capture_monitor.capture_retry_at = None;
                            self.capture_monitor.frames += 1;
                            self.frames = self.capture_monitor.frames;
                            self.errors = self.capture_monitor.errors;
                            self.drain_capture_events();
                            self.last_gap_ms = gap_ms;
                            self.last_frame_at = Some(now_after);
                            completed_frame = true;
                            self.fps_window_frames += 1;
                            let elapsed = now_after - self.fps_window_start;
                            if elapsed >= 1.0 {
                                self.fps = self.fps_window_frames as f64 / elapsed;
                                while self.fps_history.len() >= 30 {
                                    self.fps_history.pop_front();
                                }
                                self.fps_history.push_back(self.fps);
                                self.fps_window_frames = 0;
                                self.fps_window_start = now_after;
                            }
                            if present && self.session.armed && self.connected {
                                let _ = self.send_colour(true, now_after);
                            }
                        }
                        Err(error) => {
                            if self.session.armed && self.connected {
                                let _ = self.send_colour(false, self.now());
                            }
                            let detail = format!("Screen capture failed: {error}");
                            let fault = self
                                .capture_monitor
                                .capture_fault(now.max(self.now()), &detail);
                            self.errors = self.capture_monitor.errors;
                            self.last_frame_at = None;
                            self.last_gap_ms = None;
                            self.detected_present = None;
                            self.drain_capture_events();
                            if fault.release_capture {
                                self.capture.close();
                                self.pacer.deadline = None;
                            } else {
                                self.pacer.deadline = Some(now + 0.25);
                            }
                            self.next_capture = now;
                        }
                    }
                }
            }

            let now = self.now();
            self.tick_aim(now);
            if self.connected {
                self.collect_stats(now);
                self.send_noise(now);
            }

            let _ = self.render();
            let poll_s = self.cfg.get_i64("poll_ms").unwrap_or(2).clamp(1, 10) as f64 / 1000.0;
            let now_after = self.now();
            let delay = self.pacer.sleep_delay(now_after, poll_s, completed_frame);
            self.watchdog.beat();
            wintimer::wait_seconds(delay);
        }
        self.exit_code
    }

    fn cleanup(&mut self) {
        self.cancel_pixel_lab(None);
        self.watchdog.shutdown();
        if self.connected {
            self.close_link();
        }
        self.priority.restore();
        if let Some(aim) = self.aim.as_ref() {
            if aim.frames > 0 || aim.moves_sent > 0 {
                let summary = format!(
                    "Aim summary: frames={}, targets={}, moves_sent={}, saturated={}",
                    aim.frames, aim.targets, aim.moves_sent, aim.saturated_ticks
                );
                self.log("INFO", summary);
            }
        }
        if let Some(aim) = self.aim.as_mut() {
            aim.reset_motion();
        }
        self.capture.close();
        self.finish_sound(true);
        self.finish_report(true);
        if self.timer_started {
            wintimer::end();
            self.timer_started = false;
        }
    }

    fn capture_report(&self, now: f64) -> Value {
        let mut value = capture_report_json(
            &self.capture_monitor,
            &self.measurements,
            now,
            self.session.paused,
            self.session.trigger_on,
            self.watchdog.tripped(),
        );
        if let Some(object) = value.as_object_mut() {
            object.insert("aim".into(), self.aim_metrics());
        }
        value
    }
}

/// Ignore a local main-loop gap for board-status freshness. A gap is time
/// spent inside a modal menu/window or another local blocking UI call; the
/// board was not asked for STATS during that time. Reset the freshness origin
/// and request a poll immediately. Returns true when grace was granted.
fn grant_stats_grace(
    status_window_start: &mut f64,
    next_stats: &mut f64,
    loop_gap: f64,
    now: f64,
) -> bool {
    if loop_gap > STATS_LOCAL_GRACE_S {
        *status_window_start = now.max(*status_window_start);
        *next_stats = now;
        true
    } else {
        false
    }
}

/// Build the `PUPUE_CAPTURE` / `frame_health` JSON from the live capture
/// monitor and measurement sink. Used by bounded runs, `report_snapshot` and
/// the health regression test so all three share one source of truth.
fn capture_report_json(
    monitor: &CaptureMonitor,
    measurements: &Measurements,
    now: f64,
    paused: bool,
    trigger_on: bool,
    watchdog_stalled: bool,
) -> Value {
    let result = monitor.capture_result(now, paused, trigger_on, "gdi", measurements);
    let mut value = serde_json::to_value(&result).unwrap_or_else(|_| json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "measurements".into(),
            diagnostics::summary_json(&measurements.summary(true)),
        );
        object.insert(
            "watchdog".into(),
            json!({"stalled": watchdog_stalled, "timeout_s": WATCHDOG_STALL_S}),
        );
    }
    value
}

impl<'a> Runner<'a> {
    fn new(
        cfg: &'a mut Config,
        panel: TerminalPanel,
        capture: ScreenCapture,
        seconds: Option<f64>,
        allow_flash: bool,
        timer_started: bool,
    ) -> Self {
        let dry_run = cfg.get_bool("dry_run").unwrap_or(false);
        let detector = Detector::from_config(cfg);
        let gate = GatePolicy::from_gate(
            &cfg.gate_button(),
            cfg.get_bool("always_enabled").unwrap_or(false),
        );

        let started = Instant::now();
        let session = SessionState::new(dry_run, !dry_run, false, false, Some((true, false)));
        let capture_hz = capture_rate(cfg.get_i64("capture_fps").unwrap_or(60));
        let poll_ms = cfg.get_i64("poll_ms").unwrap_or(2);
        let pacer = FramePacer::new(capture_hz);
        let mut capture_monitor = CaptureMonitor::new(capture_hz, poll_ms);
        capture_monitor.frame_pacer = Some(pacer.clone());
        capture_monitor.start_watch(0.0);
        let watchdog = StallWatchdog::new(Duration::from_secs_f64(WATCHDOG_STALL_S));
        let (zone_w, zone_h) = cfg.zone_px(true);
        let frame_pixels = Vec::with_capacity(zone_w as usize * zone_h as usize * 4);
        let config_watch = ConfigWatch::new(cfg.path.clone());

        Self {
            cfg,
            config_watch,
            desktop: None,
            panel,
            capture,
            aim: None,
            motion_session: MotionSession::default(),
            pixels: pixel_lab::PixelLab::default(),
            next_config_check: 0.0,
            config_retries: 0,
            next_tray_render: 0.0,
            desktop_page: None,
            order: crate::silune::SessionOrder::default(),
            sound_job: None,
            report_job: None,
            detector,
            gate,
            environment: CaptureEnvironment::new(),
            session,
            link: None,
            connected: false,
            watchdog,
            capture_monitor,
            pacer,
            frame_pixels,
            priority: ProcessPriority::new(),
            timer_started,
            started,
            measurements: Measurements::new(),
            events: VecDeque::new(),
            frames: 0,
            errors: 0,
            noise_sent: 0,
            presents: 0,
            last_present: None,
            last_ratio: 0.0,
            last_stats: None,
            status_window_start: 0.0,
            actual_stats_at: None,
            last_loop_seen: 0.0,
            firmware: None,
            protocol: None,
            view: View::Main,
            settings_index: 0,
            settings_snapshot: None,
            seconds,
            allow_flash: allow_flash && !cfg!(feature = "desktop-only"),
            flash_requested: false,
            zone_dirty: false,
            exit_code: EXIT_OK,
            last_error: String::new(),
            next_capture: 0.0,
            next_stats: 0.0,
            next_noise: 0.0,
            next_reconnect: 0.0,
            next_auto_arm: 0.0,
            last_frame_at: None,
            last_capture_ms: 0.0,
            last_detect_ms: 0.0,
            last_gap_ms: None,
            last_sent_at: 0.0,
            stop_confirmed: None,
            startup_failed: false,
            startup_retry_attempts: 0,
            last_startup_log_at: 0.0,
            reconnect_attempts: 0,
            detected_present: None,
            fps: 0.0,
            fps_window_start: 0.0,
            fps_window_frames: 0,
            fps_history: VecDeque::new(),
        }
    }
}

/// Run the terminal app. The caller owns config loading, single-instance and
/// profile verification. Exit codes match the Python launcher.
pub fn run_simple(
    cfg: &mut Config,
    seconds: Option<f64>,
    warnings: &[String],
    allow_flash: bool,
) -> i32 {
    let dry_run = cfg.get_bool("dry_run").unwrap_or(false);
    if !dry_run && !cfg.get_bool("board_trigger").unwrap_or(false) {
        eprintln!("error: board_trigger is false; the simple path needs the board-side trigger (set board_trigger=true or use --dry-run)");
        return EXIT_FAIL;
    }

    // The tray owns interactive lifetime. Silune can be hidden and restored.
    // Finite headless runs keep a plain non-interactive sink for their JSON line.
    let mut panel = if seconds.is_none() {
        match TerminalPanel::open_tray(cfg.path.clone(), diagnostics::report_folder()) {
            Ok(panel) => panel,
            Err(error) => {
                eprintln!("error: system tray unavailable: {error}");
                return EXIT_FAIL;
            }
        }
    } else {
        TerminalPanel::open_headless()
    };
    crate::sounds::set_enabled(panel.is_tray() && cfg.get_bool("sound_enabled").unwrap_or(true));
    if panel.is_tray() {
        crate::sounds::play(crate::sounds::Sound::AppOpen);
    }
    for warning in warnings {
        panel.push_log(format!("Config: {warning}"), "WARN");
        if !panel.is_interactive() {
            eprintln!("Config: {warning}");
        }
    }

    let capture = match ScreenCapture::new(cfg) {
        Ok(capture) => capture,
        Err(error) => {
            eprintln!("error: capture unavailable: {error}");
            panel.close();
            return EXIT_FAIL;
        }
    };
    let timer_started = wintimer::begin(1);
    console_input::reset_shutdown_requested();
    let _ = console_input::install_shutdown_handler();
    let mut runner = Runner::new(cfg, panel, capture, seconds, allow_flash, timer_started);

    if runner.cfg.get_bool("aim_enabled").unwrap_or(false)
        || runner.cfg.get_bool("aim_recoil_enabled").unwrap_or(false)
    {
        match AimRuntime::new(runner.cfg) {
            Ok(aim) => {
                let s = aim.settings();
                let message = format!(
                    "Aim: HSV {}..{}, {}..{}, {}..{}; FOV {}x{}, aim FOV {}x{}; {} fps; hold=\"{}\" toggle=\"{}\"",
                    s.lower_color[0], s.upper_color[0], s.lower_color[1], s.upper_color[1], s.lower_color[2], s.upper_color[2],
                    s.capture_fov_x, s.capture_fov_y, s.aim_fov_x, s.aim_fov_y, s.max_loops_per_sec,
                    runner.cfg.get_str("aim_hold_keys").unwrap_or("rmb"),
                    runner.cfg.get_str("aim_toggle_key").unwrap_or("f2"),
                );
                runner.log("INFO", message);
                runner.aim = Some(aim);
            }
            Err(error) => runner.log("ERROR", format!("Aim runtime unavailable: {error}")),
        }
    }

    if !dry_run {
        match runner.open_board(true) {
            Ok(()) => {
                runner.log("INFO", "Плата подключена. Сеанс активен.");
            }
            Err((message, code)) => {
                runner.startup_failed = true;
                runner.exit_code = code;
                runner.last_error = message.clone();
                runner.session.armed = false;
                runner.session.disarmed_reason = "controller unavailable".to_string();
                runner.last_startup_log_at = runner.now();
                runner.next_reconnect = runner.now() + RECONNECT_S;
                runner.log("ERROR", message);
            }
        }
    } else {
        runner.log(
            "INFO",
            "Тестовый режим: только локальный захват, без команд на плату.",
        );
    }

    // In a bounded or non-interactive run a missing board is a terminal error.
    let can_wait_for_board = runner.panel.is_interactive() && runner.seconds.is_none();
    if runner.panel.is_tray() && !crate::autostart::is_enabled() {
        runner.open_control_center();
    }
    let code = if runner.startup_failed && !can_wait_for_board {
        runner.exit_code
    } else {
        runner.run()
    };
    let now = runner.now();
    let _ = crate::journal::save_summary(&runner.report_snapshot(now));
    let capture_json = runner.capture_report(now);
    let total_frames = runner.frames;
    let total_errors = runner.errors;
    let was_interactive = runner.panel.is_interactive();
    let was_tray = runner.panel.is_tray();
    #[cfg(not(feature = "desktop-only"))]
    let flash_requested = runner.flash_requested;
    let startup_failed = runner.startup_failed;
    let last_error = runner.last_error.clone();

    runner.cleanup();
    if let Some(ui) = runner.desktop.take() {
        #[cfg(not(feature = "desktop-only"))]
        if flash_requested && was_tray && !ui.finished() {
            let code = desktop_firmware(&mut runner, &ui);
            ui.shutdown();
            runner.panel.close();
            return code;
        }
        ui.shutdown();
    }

    // Tray mode: keep the icon alive during the notification-driven wizard.
    // run_wizard() expects a console, so it must not be used for tray clicks.
    #[cfg(not(feature = "desktop-only"))]
    if flash_requested && was_tray {
        let mut flash_code = firmware_update::run_wizard_tray(&*runner.cfg);
        // On failure keep the tray icon and its error notification alive so the
        // user can read it, retry with F, or exit explicitly with Q. The normal
        // runtime is already stopped, so only Flash/Close are meaningful here.
        while flash_code != EXIT_OK {
            while let Some(key) = runner.panel.poll_key().unwrap_or(None) {
                let plain = key.modifiers.is_empty();
                if crate::terminal_panel::key_ctrl_c(key)
                    || (plain
                        && matches!(
                            key.code,
                            KeyCode::Char('q')
                                | KeyCode::Char('Q')
                                | KeyCode::Char('й')
                                | KeyCode::Char('Й')
                                | KeyCode::Esc
                        ))
                {
                    runner.panel.close();
                    return flash_code;
                }
                if plain
                    && matches!(
                        key.code,
                        KeyCode::Char('f')
                            | KeyCode::Char('F')
                            | KeyCode::Char('а')
                            | KeyCode::Char('А')
                    )
                {
                    flash_code = firmware_update::run_wizard_tray(&*runner.cfg);
                    break;
                }
                let _ = crate::tray::notify_global(
                    "Silune — прошивка не завершена",
                    "Доступны «Прошивка Leonardo…» (повтор) и «Закрыть Silune» (выход). Остальные действия — после перезапуска.",
                    "WARN",
                );
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        runner.panel.close();
        return flash_code;
    }
    runner.panel.close();

    #[cfg(not(feature = "desktop-only"))]
    if flash_requested {
        return firmware_update::run_wizard(Some(&*runner.cfg), None);
    }
    if seconds.is_some() && !was_interactive {
        println!(
            "PUPUE_CAPTURE {}",
            serde_json::to_string(&capture_json).unwrap_or_else(|_| "{}".into())
        );
    }
    if was_interactive && !was_tray {
        if code != EXIT_OK || startup_failed {
            println!("Silune startup failed: {last_error}");
        } else {
            println!("Silune stopped · {total_frames} frames · {total_errors} errors");
        }
    } else if !was_tray && code != EXIT_OK && !last_error.is_empty() {
        eprintln!("{last_error}");
    }
    code
}

/// The runtime and its HID connection have stopped before this function.
/// The only commands accepted during programming are progress and window actions.
#[cfg(not(feature = "desktop-only"))]
fn desktop_firmware(runner: &mut Runner<'_>, ui: &crate::silune::Desktop) -> i32 {
    use crate::silune::Command;
    let progress = firmware_update::Progress::default();
    let cfg = runner.cfg.clone();
    std::thread::scope(|scope| {
        let job = scope.spawn(|| firmware_update::run_wizard_observed(&cfg, Some(&progress)));
        let mut done = false;
        while !done {
            if ui.finished() || console_input::shutdown_requested() {
                progress.cancel();
                break;
            }
            if let Some(key) = runner.panel.poll_key().unwrap_or(None) {
                if matches!(key.code, KeyCode::Char('q') | KeyCode::Char('Q')) {
                    if progress.cancel() || job.is_finished() {
                        break;
                    }
                } else {
                    ui.restore();
                }
            }
            if let Ok(req) = ui.stops.try_recv() {
                let _ = req
                    .result
                    .try_send(Err("Во время прошивки сеанс уже приостановлен.".into()));
            }
            match ui.commands.recv_timeout(Duration::from_millis(40)) {
                Ok(req) => {
                    if req.deadline <= Instant::now() {
                        continue;
                    }
                    let accepted = match req.command {
                        Command::Snapshot => true,
                        Command::ConfirmWrite => progress.confirm(),
                        Command::CancelWrite => progress.cancel(),
                        Command::EndWizard if job.is_finished() => {
                            done = true;
                            true
                        }
                        _ => false,
                    };
                    let result = if accepted {
                        let mut state = json!({"checked":true,"connected":false,"paused":true,"wizard":progress.view()});
                        runner.order.stamp(&mut state);
                        Ok(state)
                    } else {
                        Err("Команда недоступна на текущем этапе прошивки.".into())
                    };
                    let _ = req.result.try_send(result);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    progress.cancel();
                    break;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        job.join().unwrap_or(EXIT_FAIL)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn simulated_session(
        cfg: &mut Config,
    ) -> (Runner<'_>, crate::hidlink::tests::SessionBoard) {
        let panel = TerminalPanel::open_headless();
        let capture = ScreenCapture::new(cfg).unwrap();
        let mut runner = Runner::new(cfg, panel, capture, None, false, false);
        let (link, board) = crate::hidlink::tests::session_link();
        runner.link = Some(Arc::new(link));
        runner.connected = true;
        runner.started = Instant::now() - Duration::from_secs(1);
        runner.note_loop_progress(runner.now());
        runner.collect_stats(runner.now());
        runner.collect_stats(runner.now());
        assert!(runner.last_stats.is_some());
        (runner, board)
    }

    #[test]
    fn modal_gap_and_quick_pause_keep_fresh_link() {
        let mut cfg = Config::new("unused.json", crate::config::defaults());
        let (mut runner, _) = simulated_session(&mut cfg);
        runner.started -= Duration::from_secs(8);
        runner.collect_stats(runner.now());
        assert!(runner.connected && runner.session.armed);
        runner.collect_stats(runner.now());
        exercise_pause(&mut runner, 20);
    }

    fn exercise_pause(runner: &mut Runner<'_>, ticks: u32) {
        runner.toggle_pause(runner.now());
        assert!(runner.session.paused && runner.stop_confirmed == Some(true));
        // A paused runner still pumps the UI every 25ms, but skips STATS.
        for _ in 0..ticks {
            runner.started -= Duration::from_millis(25);
            runner.note_loop_progress(runner.now());
        }
        runner.toggle_pause(runner.now());
        assert!(runner.session.armed);
        assert!(runner.actual_stats_at.is_none() && runner.last_stats.is_none());
        runner.collect_stats(runner.now());
        runner.priority.restore();
        assert!(
            runner.connected && runner.session.armed,
            "{}",
            runner.status_line()
        );
        runner.collect_stats(runner.now());
        assert!(runner.connected && runner.session.armed);
        assert!(runner.actual_stats_at.is_some());
    }

    #[test]
    fn long_pause_does_not_report_board_status_timeout_on_first_poll() {
        let mut cfg = Config::new("unused.json", crate::config::defaults());
        let (mut runner, _) = simulated_session(&mut cfg);
        exercise_pause(&mut runner, 200);
    }

    #[test]
    fn fresh_link_then_silent_still_times_out_and_stops() {
        let mut cfg = Config::new("unused.json", crate::config::defaults());
        let (mut runner, board) = simulated_session(&mut cfg);
        board.silent(true);
        for _ in 0..15 {
            runner.started -= Duration::from_millis(250);
            runner.note_loop_progress(runner.now());
            runner.collect_stats(runner.now());
        }
        assert!(!runner.session.armed && !runner.connected && !board.armed());
        assert_eq!(runner.session.disarmed_reason, "board status timeout");
        assert!(!runner.session.auto_resume_after_reconnect);
        let stopped = runner.desktop_state();
        assert_eq!(stopped["stop"], false);
        assert_eq!(stopped["canResume"], false);
        assert!(stopped["boardAgeMs"].is_null());
        assert!(runner.status_line().contains("STOP не подтверждён"));
        // A new connection can confirm STOP, but an ordinary STATS reply
        // must never turn a timeout into permission to arm.
        board.silent(false);
        runner.next_reconnect = 0.0;
        runner.try_reconnect();
        runner.collect_stats(runner.now());
        runner.collect_stats(runner.now());
        let verified = runner.desktop_state();
        assert_eq!(verified["observation"], "timeout");
        assert_eq!(verified["stop"], true);
        assert_eq!(verified["canResume"], true);
        assert!(!runner.session.armed && !board.armed());
        assert!(runner
            .desktop_command(crate::silune::Command::ResumeSession(1, 0))
            .is_err());
        let epoch = verified["connection"].as_u64().unwrap();
        let result = runner.desktop_command(crate::silune::Command::ResumeSession(2, epoch));
        runner.priority.restore();
        assert_eq!(result.unwrap()["armed"], true);
        assert!(board.armed());
    }

    #[test]
    fn observation_waits_for_explicit_fresh_recovery_and_released_gate() {
        let mut cfg = Config::new("unused.json", crate::config::defaults());
        let (mut runner, board) = simulated_session(&mut cfg);
        assert!(runner.resume_session().is_err());
        runner.session.disarm(DisarmReason::BoardStatusTimeout);
        let state = runner.desktop_state();
        assert_eq!(state["observation"], "timeout");
        assert_eq!(state["canResume"], true);
        assert!(runner.session.trigger_on && !runner.session.armed);
        board.held(true);
        assert!(runner.resume_session().is_err());
        assert!(!runner.session.armed && !board.armed());
        board.held(false);
        board.offline(true);
        assert!(runner.resume_session().is_err());
        assert!(!runner.session.armed && !board.armed());
        board.offline(false);
        let resumed = runner.desktop_command(crate::silune::Command::ResumeSession(1, 0));
        runner.priority.restore();
        let state = resumed.unwrap();
        assert!(runner.session.armed && board.armed());
        assert!(state["observation"].is_null());
        assert_eq!(state["canResume"], false);
        assert!(runner.actual_stats_at.is_some());
        assert!(runner.resume_session().is_err());
    }

    #[test]
    fn recovery_never_arms_a_paused_unverified_or_silent_controller() {
        let mut cfg = Config::new("unused.json", crate::config::defaults());
        let (mut runner, board) = simulated_session(&mut cfg);
        runner.session.disarm(DisarmReason::BoardStatusTimeout);
        runner.toggle_pause(runner.now());
        assert!(runner.resume_session().is_err());
        runner.toggle_pause(runner.now());
        runner.cfg.profile_restricted = true;
        assert!(runner.resume_session().is_err());
        runner.cfg.profile_restricted = false;
        assert!(!runner.session.armed && !board.armed());
        board.silent(true);
        assert!(runner.resume_session().is_err());
        assert!(!runner.session.armed && !runner.connected && !board.armed());
        assert_eq!(runner.stop_confirmed, Some(false));
    }

    #[test]
    fn capture_health_report_is_nonzero_on_error_and_reopen() {
        let mut monitor = CaptureMonitor::new(60, 2);
        monitor.started_at = Some(0.0);
        monitor.frames = 10;
        monitor.errors = 3;
        monitor.reopens = 2;
        monitor.capture_error = true;
        monitor.pipeline_fault = "capture error".to_string();
        monitor.longest_gap_ms = 180.0;
        monitor.gap_count = 1;
        let measurements = Measurements::new();

        let errored = capture_report_json(&monitor, &measurements, 5.0, false, true, false);
        assert_eq!(errored["diagnosis"], "capture error");
        assert_eq!(errored["errors"], 3);
        assert_eq!(errored["reopens"], 2);
        assert_eq!(errored["gaps_over_100ms"], 1);
        assert_eq!(errored["max_gap_ms"], 180.0);
        assert_eq!(errored["ok"], false);
        assert!(errored["measurements"].is_object());
        assert_eq!(errored["watchdog"]["stalled"], false);

        // A reopen scheduled after a fault is reported as such, not as healthy.
        monitor.capture_error = false;
        monitor.pipeline_fault.clear();
        monitor.capture_retry_at = Some(10.0);
        let reopening = capture_report_json(&monitor, &measurements, 5.0, false, true, false);
        assert_eq!(reopening["diagnosis"], "reopening display");
        assert_eq!(reopening["errors"], 3);
        assert_eq!(reopening["reopens"], 2);
        assert_eq!(reopening["ok"], false);
    }

    #[test]
    fn local_ui_gap_resets_stats_freshness_but_normal_loop_does_not() {
        // A modal Control Center / tray menu blocked the loop for 8 s: the host
        // did not poll STATS, so the board must not be blamed for the stale age.
        let mut last_reply = 2.0;
        let mut next_stats = 3.0;
        assert!(grant_stats_grace(
            &mut last_reply,
            &mut next_stats,
            8.0,
            10.0
        ));
        assert_eq!(last_reply, 10.0);
        assert_eq!(next_stats, 10.0);

        // Ordinary busy-loop iterations (no local block) keep the real age:
        // an unresponsive board still reaches the 3.5 s timeout.
        let mut last_reply = 2.0;
        let mut next_stats = 3.0;
        assert!(!grant_stats_grace(
            &mut last_reply,
            &mut next_stats,
            0.05,
            6.0,
        ));
        assert_eq!(last_reply, 2.0);
        assert_eq!(next_stats, 3.0);
        assert!(6.0 - last_reply > 3.5);
    }
}
