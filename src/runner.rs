//! Native runtime for the simple terminal panel.
//!
//! The board owns click timing, the physical gate and the colour TTL. This loop
//! captures the configured zone, updates the board's colour-present state,
//! polls aggregate stats, sends authenticated noise, reconnects after cable
//! loss, and drives a compact terminal UI. Policy decisions reuse
//! crate::simple (SessionState, GatePolicy, ColorTracker, report_decision).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Map, Value};

use crate::codec::{self, FIRMWARE_VERSION};
use crate::config::Config;
use crate::detect::Detector;
use crate::diagnostics::{self, Measurements};
use crate::firmware_update;
use crate::hidlink::{self, RawHidLink};
use crate::hotkeys;
use crate::priority::ProcessPriority;
use crate::screen::{CaptureEnvironment, EnvEvent, ScreenCapture};
use crate::simple::{self, ColorTracker, DisarmReason, GatePolicy, SessionState};
use crate::terminal_panel::{self, Row, TerminalPanel};
use crate::wintimer;

pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_NO_BOARD: i32 = 2;
const RECONNECT_S: f64 = 2.0;
const NOISE_TAIL_MAX: usize = 8;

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

struct Runner<'a> {
    cfg: &'a mut Config,
    panel: TerminalPanel,
    capture: ScreenCapture,
    detector: Detector,
    gate: GatePolicy,
    environment: CaptureEnvironment,
    session: SessionState,
    link: Option<RawHidLink>,
    connected: bool,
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
    last_stats_reply: f64,
    last_stats_timeout_count: usize,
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
    last_frame_at: Option<f64>,
    last_capture_ms: f64,
    last_sent_at: f64,
    stop_confirmed: Option<bool>,
    startup_failed: bool,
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
        let requested = self.cfg.get_i64("capture_fps").unwrap_or(60);
        let mut rate = crate::pacing::capture_rate(requested);
        if self.session.background_monitoring() && !self.session.dry_run {
            rate = rate.min(30);
        }
        rate
    }

    fn refresh_after_settings(&mut self) {
        self.detector = Detector::from_config(self.cfg);
        self.gate = GatePolicy::from_gate(
            &self.cfg.gate_button(),
            self.cfg.get_bool("always_enabled").unwrap_or(false),
        );
        match ScreenCapture::new(self.cfg) {
            Ok(capture) => self.capture = capture,
            Err(error) => self.log(
                "WARN",
                format!("Не удалось применить геометрию захвата: {error}"),
            ),
        }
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
        if self.link.is_none() {
            self.link = Some(RawHidLink::new(self.cfg));
        }
        let link = self.link.as_ref().expect("link just created");
        if !link.connect() {
            let detail = link.last_error().unwrap_or_default();
            let message = if detail.is_empty() {
                "board not found".to_string()
            } else {
                format!("board not found: {detail}")
            };
            return Err((message, EXIT_NO_BOARD));
        }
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
        if let Some(fw) = info.firmware {
            if fw != FIRMWARE_VERSION {
                link.close();
                return Err((format!("board firmware v{fw}, this client needs v{FIRMWARE_VERSION} (reflash firmware/)"), EXIT_NO_BOARD));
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
        self.firmware = info.firmware;
        self.protocol = info.proto;
        if !hidlink::confirm_stop(link) {
            link.close();
            return Err((
                "controller stop could not be verified before arming".into(),
                EXIT_FAIL,
            ));
        }
        self.connected = true;
        self.last_stats = None;
        self.last_stats_reply = self.now();
        self.last_stats_timeout_count = link.stats_timeout_count();
        if arm {
            if !self.push_policy(true) {
                let detail = link.last_error().unwrap_or_default();
                link.close();
                self.connected = false;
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
        Ok(())
    }

    fn close_link(&mut self) {
        if let Some(link) = self.link.as_mut() {
            if link.connected() {
                let _ = hidlink::confirm_stop(link);
            }
            link.close();
        }
        self.connected = false;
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
                if self.session.armed {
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
                            .is_some_and(|link| hidlink::confirm_stop(link))
                    } else {
                        true
                    };
                    if was_armed {
                        self.session.disarm(DisarmReason::DisplayLayoutChanged);
                        self.priority.restore();
                        self.tracker_reset();
                    }
                    if was_armed && !confirmed {
                        self.close_link();
                        self.firmware = None;
                        self.protocol = None;
                        self.next_reconnect = now + RECONNECT_S;
                        self.log("WARN", "Display layout changed; controller stop was not confirmed. Link closed.");
                    } else {
                        self.log("INFO", "Display layout changed. Reopening capture.");
                    }
                } else {
                    self.log("INFO", "Display layout changed. Reopening capture.");
                }
            }
        }
        if let Err(error) = self.capture.reopen() {
            self.errors += 1;
            self.log("WARN", format!("Screen capture reopen failed: {error}"));
        }
        self.next_capture = now;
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

    fn collect_stats(&mut self, now: f64) {
        if !self.connected {
            return;
        }
        let request = now >= self.next_stats;
        if request {
            self.next_stats = now + 1.0;
        }
        let Some(link) = self.link.as_ref() else {
            return;
        };
        let stats = link.poll_stats(request);
        let current_timeouts = link.stats_timeout_count();
        let timeouts_increased = current_timeouts > self.last_stats_timeout_count;
        self.last_stats_timeout_count = current_timeouts;
        if let Some(stats) = stats {
            self.last_stats_reply = now;
            self.last_stats = Some(stats.to_json());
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
                self.log("WARN", format!("Controller disarmed: {}", reason.label()));
            } else if !self.session.armed && stats.trigger_on && !self.session.paused {
                // The board still reports an armed policy while the PC believes
                // it is disarmed. Ask it to stop; do not trust the stale state.
                if let Some(link) = self.link.as_ref() {
                    let _ = link.trigger_stop();
                }
                self.tracker_reset();
            }
        } else if timeouts_increased && self.session.armed {
            // A missing status reply is only fatal after several misses; the
            // 3.5 s freshness check below handles that without closing a link
            // that merely had one lost reply.
        }
        if self.connected && self.session.armed && now - self.last_stats_reply > 3.5 {
            self.session.disarm(DisarmReason::BoardStatusTimeout);
            self.priority.restore();
            self.close_link();
            self.firmware = None;
            self.protocol = None;
            self.next_reconnect = now + RECONNECT_S;
            self.tracker_reset();
            self.log("WARN", "Board status timeout. Reconnecting.");
        }
    }

    fn try_reconnect(&mut self) {
        let now = self.now();
        if self.connected || now < self.next_reconnect {
            return;
        }
        self.next_reconnect = now + RECONNECT_S;
        let should_resume = self.session.auto_resume_after_reconnect && !self.session.paused;
        let previous_armed = self.session.armed;
        let _ = previous_armed;
        let result = self.open_board(should_resume);
        match result {
            Ok(()) => {
                self.log(
                    "INFO",
                    if should_resume {
                        "Controller reconnected. Session armed."
                    } else {
                        "Controller reconnected. Session stays disarmed."
                    },
                );
                if !should_resume {
                    // Make sure the board starts disarmed after a reconnect.
                    self.session.disarm(DisarmReason::BoardDisconnected);
                }
            }
            Err((error, _code)) => {
                self.last_error = error.clone();
                self.log("WARN", format!("Reconnect failed: {error}"));
            }
        }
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
        let summary = self.measurements.summary(true);
        let snapshot = self.report_snapshot(now);
        let events: Vec<(f64, String)> = self
            .events
            .iter()
            .rev()
            .map(|(at, text)| ((now - *at).max(0.0), text.clone()))
            .collect();
        match diagnostics::save_report(&snapshot, &summary, &events) {
            Ok(path) => self.log("INFO", format!("Отчёт сохранён: {}", path.display())),
            Err(error) => self.log("WARN", format!("Не удалось сохранить отчёт: {error}")),
        }
    }

    fn status_line(&self) -> String {
        if self.session.dry_run {
            "Тест · только захват (dry-run)".to_string()
        } else if self.session.paused {
            "Пауза".to_string()
        } else if self.session.armed && self.session.trigger_on {
            "Активен".to_string()
        } else if self.session.armed {
            "Триггер выключен".to_string()
        } else if let Some(reason) = self.session.disarmed_reason.strip_prefix("") {
            if reason.is_empty() {
                "Наблюдение".to_string()
            } else {
                format!("Наблюдение · {}", self.session.disarmed_reason)
            }
        } else {
            "Наблюдение".to_string()
        }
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
        json!({
            "version": crate::VERSION,
            "elapsed_s": now,
            "session": self.status_line(),
            "session_tone": if self.session.armed && self.session.trigger_on { "brand" } else { "muted" },
            "profile": if self.cfg.profile_restricted { "Ограниченный профиль" } else { "Проверен" },
            "controller": if self.connected { format!("Подключена · v{fw} · proto {proto}") } else { "Не подключена".to_string() },
            "controller_tone": if self.connected { "good" } else { "warn" },
            "capture": format!("{}×{}", self.cfg.zone_px(true).0, self.cfg.zone_px(true).1),
            "fps": self.fps.round(),
            "frames": self.frames,
            "errors": self.errors,
            "fps_history": self.fps_history.iter().copied().collect::<Vec<_>>(),
            "board": stats.cloned().unwrap_or(Value::Null),
            "frame_health": {
                "diagnosis": if self.errors > 0 && self.frames == 0 { "capture error" } else { "healthy" },
                "backend": "gdi",
                "gaps_over_100ms": 0,
                "max_gap_ms": self.last_gap_ms.unwrap_or(0.0),
                "stalls": 0,
                "reopens": 0,
                "slow_stage": "",
                "slow_ms": 0.0,
                "slow_counts": {"capture":0,"detector":0,"before_capture":0,"between_ticks":0},
                "capture_limited": false,
                "limited_frames": 0,
                "switches": 0,
                "fallback_failures": 0,
                "fallback_timeouts": 0
            },
            "conditions": diagnostics::report_conditions(
                if self.session.dry_run { Some("capture-only") } else { Some("usb-host") },
                self.firmware.map(i64::from),
                self.protocol.map(i64::from),
                None,
                Some(self.cfg.get_i64("poll_ms").unwrap_or(2)),
            ),
            "quality": {
                "replies": self.last_stats.as_ref().filter(|v| !v.is_null()).map(|_| 1).unwrap_or(0),
                "late_replies": 0,
                "timeouts": self.link.as_ref().map(|l| l.stats_timeout_count()).unwrap_or(0),
                "sync_timeouts": self.link.as_ref().map(|l| l.stats_sync_timeout_count()).unwrap_or(0),
                "io_errors": self.link.as_ref().map(|l| l.stats_io_error_count()).unwrap_or(0),
                "reconnect_attempts": 0,
                "consecutive_misses": 0,
                "last_reply_age_s": if self.connected { (now - self.last_stats_reply).max(0.0) } else { 0.0 }
            },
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
                "Pupue — терминальное управление цветовым триггером на плате.",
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
            Row::new("F", "мастер прошивки (если разрешён профилем)"),
            Row::new("H", "эта справка"),
            Row::new("Q / Ctrl+C", "выход с подтверждённым STOP для платы"),
            Row::new("ESC", "возврат из диагностики / справки / настроек"),
        ];
        rows.push(Row::new("CLI", "--help, --selftest, --doctor, --compare-reports, --report-trends, --mouse-bench, --flash, --profile-history"));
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
                adjust_field(self.cfg, field, dir);
                self.refresh_after_settings();
                self.next_capture = self.now();
            }
            KeyCode::Enter => {
                match self.cfg.save() {
                    Ok(_) => self.log("INFO", "Настройки сохранены."),
                    Err(error) => {
                        self.log("WARN", format!("Не удалось сохранить настройки: {error}"))
                    }
                }
                self.refresh_after_settings();
                self.settings_snapshot = Some(self.cfg.data.clone());
                if self.connected {
                    let arm = self.session.armed && !self.session.paused;
                    if !self.push_policy(arm) {
                        self.log("WARN", "Не удалось применить новую политику на плате.");
                    }
                }
                self.view = View::Main;
                self.next_capture = self.now();
            }
            KeyCode::Esc => {
                if let Some(snapshot) = self.settings_snapshot.take() {
                    self.cfg.data = snapshot;
                }
                self.refresh_after_settings();
                self.next_capture = self.now();
                self.view = View::Main;
            }
            _ => {}
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            return true; // quit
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
                if self.allow_flash {
                    self.flash_requested = true;
                    self.session.running = false;
                    self.panel
                        .push_log("Открываю мастер прошивки Leonardo.", "INFO");
                } else {
                    self.log("WARN", "Мастер прошивки недоступен для ограниченного профиля или режима наблюдения.");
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
                self.cfg.set("zone_offset_x", json!(x));
                self.cfg.set("zone_offset_y", json!(y));
                self.zone_dirty = true;
                self.refresh_after_settings();
                self.next_capture = now;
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
        self.next_capture = now;
    }

    fn toggle_trigger(&mut self, now: f64) {
        let on = self.session.toggle_trigger();
        if on {
            self.tracker_reset();
            self.next_capture = now;
            self.log("INFO", "Цветовой триггер включён.");
        } else {
            if self.session.armed {
                let _ = self.send_colour(false, now);
            }
            self.tracker_reset();
            self.log("INFO", "Цветовой триггер выключен.");
        }
    }

    fn toggle_pause(&mut self, now: f64) {
        if !self.session.paused {
            let was_armed = self.session.armed;
            self.session.enter_pause();
            self.stop_confirmed = if self.connected {
                Some(self.link.as_ref().is_some_and(|l| hidlink::confirm_stop(l)))
            } else {
                None
            };
            self.priority.restore();
            self.tracker_reset();
            self.log("INFO", "Пауза.");
            let _ = was_armed;
        } else {
            let stop_confirmed = self.stop_confirmed;
            let connected = self.connected || self.session.dry_run;
            let outcome = self.session.leave_pause(stop_confirmed, connected);
            if outcome.restore_arm {
                if self.session.dry_run {
                    self.session.mark_armed();
                } else if self.connected && self.push_policy(true) {
                    self.session.mark_armed();
                    self.priority.raise_for_trigger();
                }
            }
            self.session.apply_pause_outcome(outcome);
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
            self.next_capture = now;
        }
    }
}

impl<'a> Runner<'a> {
    fn retry_startup(&mut self) {
        match self.open_board(true) {
            Ok(()) => {
                self.startup_failed = false;
                self.exit_code = 0;
                self.last_error.clear();
                self.log("INFO", "Плата подключена. Сеанс активен.");
            }
            Err((message, code)) => {
                self.last_error = message.clone();
                self.exit_code = code;
                self.log("WARN", format!("Плата всё ещё недоступна: {message}"));
            }
        }
    }

    fn handle_unexpected_disconnect(&mut self) {
        self.session.note_link_lost();
        self.priority.restore();
        if let Some(link) = self.link.as_mut() {
            link.close();
        }
        self.connected = false;
        self.firmware = None;
        self.protocol = None;
        self.last_stats = None;
        self.tracker_reset();
        self.next_reconnect = self.now() + RECONNECT_S;
        self.log("WARN", "Связь с платой потеряна. Переподключение…");
    }

    fn run(&mut self) -> i32 {
        let _ = self.render();
        let mut logged_disconnected = false;
        loop {
            if !self.session.running {
                break;
            }
            let now = self.now();
            if self.seconds.is_some_and(|seconds| now >= seconds) {
                break;
            }

            if self.startup_failed {
                if let Some(key) = self.panel.poll_key().unwrap_or(None) {
                    if terminal_panel::key_ctrl_c(key)
                        || (key.modifiers.is_empty()
                            && matches!(
                                key.code,
                                KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc
                            ))
                    {
                        break;
                    }
                    if key.modifiers.is_empty()
                        && matches!(key.code, KeyCode::Char('r') | KeyCode::Char('R'))
                    {
                        self.retry_startup();
                    }
                }
                let _ = self.render();
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }

            if let Some(key) = self.panel.poll_key().unwrap_or(None) {
                if self.handle_key(key) {
                    break;
                }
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
                let _ = self.render();
                std::thread::sleep(Duration::from_millis(20));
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

            if !trigger_allowed {
                if self.session.armed && self.connected {
                    let _ = self.send_colour(false, now);
                }
                self.last_frame_at = None;
                self.next_capture = now;
            }

            if trigger_allowed && now >= self.next_capture {
                let rate = self.capture_rate().max(1);
                let interval = 1.0 / rate as f64;
                self.next_capture = now + interval;
                let grab_started = Instant::now();
                let grabbed = self.capture.grab();
                let capture_ms = grab_started.elapsed().as_secs_f64() * 1000.0;
                match grabbed {
                    Ok(frame) => {
                        let detect_started = Instant::now();
                        let (mut present, ratio) = self.detector.ratio_present(&frame.pixels);
                        let detect_ms = detect_started.elapsed().as_secs_f64() * 1000.0;
                        self.last_capture_ms = capture_ms;
                        self.last_detect_ms = detect_ms;
                        self.frames += 1;
                        self.last_ratio = ratio;
                        self.detected_present = Some(present);
                        // Re-check the PC keyboard gate after the blocking capture:
                        // a key released while grabbing must not produce a true frame.
                        if let Some(key) = self.gate.pc_gate {
                            if !hotkeys::is_down(key) {
                                present = false;
                            }
                        }
                        let gap_ms = self
                            .last_frame_at
                            .map(|last| ((now - last) * 1000.0).max(0.0));
                        self.measurements
                            .observe_frame(capture_ms, detect_ms, gap_ms);
                        self.last_gap_ms = gap_ms;
                        self.last_frame_at = Some(now);
                        self.fps_window_frames += 1;
                        let elapsed = now - self.fps_window_start;
                        if elapsed >= 1.0 {
                            self.fps = self.fps_window_frames as f64 / elapsed;
                            while self.fps_history.len() >= 30 {
                                self.fps_history.pop_front();
                            }
                            self.fps_history.push_back(self.fps);
                            self.fps_window_frames = 0;
                            self.fps_window_start = now;
                        }
                        if self.session.armed && self.connected {
                            let _ = self.send_colour(present, now);
                        }
                    }
                    Err(error) => {
                        self.errors += 1;
                        self.last_frame_at = None;
                        self.last_gap_ms = None;
                        self.detected_present = None;
                        self.log("WARN", format!("Screen capture failed: {error}"));
                        if self.session.armed && self.connected {
                            let _ = self.send_colour(false, now);
                        }
                        self.next_capture = now + 0.25;
                        if let Err(reopen) = self.capture.reopen() {
                            self.log("WARN", format!("Не удалось переоткрыть захват: {reopen}"));
                            self.next_capture = now + 1.0;
                        }
                    }
                }
            }

            let now = self.now();
            if self.connected {
                self.collect_stats(now);
                self.send_noise(now);
            }

            let _ = self.render();
            let poll_ms = self.cfg.get_i64("poll_ms").unwrap_or(2).clamp(1, 10) as u64;
            std::thread::sleep(Duration::from_millis(poll_ms));
        }
        self.exit_code
    }

    fn cleanup(&mut self) {
        if self.connected {
            self.close_link();
        }
        self.priority.restore();
        self.capture.close();
        if self.timer_started {
            wintimer::end();
            self.timer_started = false;
        }
    }

    fn capture_report(&self, now: f64) -> Value {
        let duration = now.max(0.0);
        let fps = if duration > 0.0 {
            self.frames as f64 / duration
        } else {
            0.0
        };
        let rate = self.capture_rate();
        json!({
            "frames": self.frames,
            "errors": self.errors,
            "duration_s": (duration * 1000.0).round() / 1000.0,
            "fps_limit": rate,
            "frames_per_s": if duration > 0.0 { Some((fps * 100.0).round() / 100.0) } else { None },
            "last_frame_ms": if self.last_frame_at.is_some() { json!(0.0) } else { Value::Null },
            "max_gap_ms": (self.last_gap_ms.unwrap_or(0.0) * 1000.0).round() / 1000.0,
            "backend": "gdi",
            "capture_limited": false,
            "limited_frames": 0,
            "ok": self.frames > 0 && self.errors <= self.frames / 100,
            "diagnosis": if self.session.paused { "paused" } else if self.frames > 0 { "healthy" } else { "waiting for frame" }
        })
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

    let mut panel = match TerminalPanel::open() {
        Ok(panel) => panel,
        Err(error) => {
            eprintln!("error: terminal unavailable: {error}");
            return EXIT_FAIL;
        }
    };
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
    let detector = Detector::from_config(cfg);
    let gate = GatePolicy::from_gate(
        &cfg.gate_button(),
        cfg.get_bool("always_enabled").unwrap_or(false),
    );
    let timer_started = wintimer::begin(1);
    let started = Instant::now();
    let session = SessionState::new(dry_run, !dry_run, false, false, Some((true, false)));

    let mut runner = Runner {
        cfg,
        panel,
        capture,
        detector,
        gate,
        environment: CaptureEnvironment::new(),
        session,
        link: None,
        connected: false,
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
        last_stats_reply: 0.0,
        last_stats_timeout_count: 0,
        firmware: None,
        protocol: None,
        view: View::Main,
        settings_index: 0,
        settings_snapshot: None,
        seconds,
        allow_flash,
        flash_requested: false,
        zone_dirty: false,
        exit_code: EXIT_OK,
        last_error: String::new(),
        next_capture: 0.0,
        next_stats: 0.0,
        next_noise: 0.0,
        next_reconnect: 0.0,
        last_frame_at: None,
        last_capture_ms: 0.0,
        last_detect_ms: 0.0,
        last_gap_ms: None,
        last_sent_at: 0.0,
        stop_confirmed: None,
        startup_failed: false,
        detected_present: None,
        fps: 0.0,
        fps_window_start: 0.0,
        fps_window_frames: 0,
        fps_history: VecDeque::new(),
    };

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
    let flash_requested = runner.flash_requested;
    let startup_failed = runner.startup_failed;
    let last_error = runner.last_error.clone();

    runner.cleanup();
    runner.panel.close();

    if flash_requested {
        return firmware_update::run_wizard(Some(&*runner.cfg), None);
    }
    if seconds.is_some() && !was_interactive {
        println!(
            "PUPUE_CAPTURE {}",
            serde_json::to_string(&capture_json).unwrap_or_else(|_| "{}".into())
        );
    }
    if was_interactive {
        if code != EXIT_OK || startup_failed {
            println!("Pupue startup failed: {last_error}");
        } else {
            println!("Pupue stopped · {total_frames} frames · {total_errors} errors");
        }
    } else if code != EXIT_OK && !last_error.is_empty() {
        eprintln!("{last_error}");
    }
    code
}
