//! Runtime glue between the Unibot aim core and Pupue.
//!
//! All output is CMD_AIM_MOVE over RawHID -> Arduino firmware -> Mouse.move.
//! No WinAPI cursor movement and no Interception driver are used. The existing
//! Pupue trigger (colour zone + board-side gate/TTL/click FSM) is untouched.

use serde_json::Value;

use crate::aim::{self, AimController, AimSettings, RecoilMode, RecoilSettings, RecoilState};
use crate::config::Config;
use crate::hidlink::RawHidLink;
use crate::hotkeys;
use crate::screen::ScreenCapture;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AimTick {
    pub captured: bool,
    pub has_target: bool,
    pub aim_active: bool,
    pub moved: (i16, i16),
    pub sent: bool,
    pub toggled: Option<bool>,
    pub error: Option<String>,
}

pub struct AimRuntime {
    settings: AimSettings,
    capture: ScreenCapture,
    monitor: i32,
    capture_size: (i32, i32),
    capture_y_offset: i32,
    pixels: Vec<u8>,
    controller: AimController,
    recoil: RecoilState,
    recoil_settings: RecoilSettings,
    aim_enabled: bool,
    recoil_enabled: bool,
    aim_state: bool,
    toggle_prev: bool,
    next_due: f64,
    last_tick: Option<f64>,
    last_error: Option<String>,
    pub frames: u64,
    pub targets: u64,
    pub moves_sent: u64,
}

fn parse_hsv_array(value: Option<&Value>, default: [u8; 3], hue_cap: u8) -> [u8; 3] {
    let read = |items: &[Value]| -> Option<[u8; 3]> {
        if items.len() < 3 {
            return None;
        }
        let mut out = [0u8; 3];
        for (i, item) in items.iter().take(3).enumerate() {
            let raw = item.as_i64()?;
            if raw < 0 {
                return None;
            }
            let cap = if i == 0 { hue_cap } else { 255 };
            out[i] = raw.min(i64::from(cap)) as u8;
        }
        Some(out)
    };
    match value {
        Some(Value::Array(items)) => read(items).unwrap_or(default),
        Some(Value::String(text)) => {
            let nums: Option<Vec<Value>> = text
                .split(',')
                .map(|part| part.trim().parse::<i64>().ok().map(Value::from))
                .collect();
            nums.and_then(|items| read(&items)).unwrap_or(default)
        }
        _ => default,
    }
}

impl AimRuntime {
    /// Build the FOV capture and aim/recoil state from config.
    pub fn new(cfg: &Config) -> Result<Self, String> {
        let defaults = AimSettings::default();
        let settings = AimSettings {
            lower_color: parse_hsv_array(cfg.get("aim_lower_color"), defaults.lower_color, 179),
            upper_color: parse_hsv_array(cfg.get("aim_upper_color"), defaults.upper_color, 179),
            group_close_target_blobs_threshold: (
                cfg.get_i64("aim_group_x")
                    .unwrap_or(i64::from(defaults.group_close_target_blobs_threshold.0))
                    .clamp(1, 15) as u8,
                cfg.get_i64("aim_group_y")
                    .unwrap_or(i64::from(defaults.group_close_target_blobs_threshold.1))
                    .clamp(1, 15) as u8,
            ),
            capture_fov_x: cfg
                .get_i64("aim_capture_fov_x")
                .unwrap_or(i64::from(defaults.capture_fov_x))
                .clamp(32, 1024) as u32,
            capture_fov_y: cfg
                .get_i64("aim_capture_fov_y")
                .unwrap_or(i64::from(defaults.capture_fov_y))
                .clamp(32, 1024) as u32,
            aim_fov_x: cfg
                .get_i64("aim_fov_x")
                .unwrap_or(i64::from(defaults.aim_fov_x))
                .clamp(0, 2048) as u32,
            aim_fov_y: cfg
                .get_i64("aim_fov_y")
                .unwrap_or(i64::from(defaults.aim_fov_y))
                .clamp(0, 2048) as u32,
            aim_height: cfg
                .get_f64("aim_height")
                .unwrap_or(defaults.aim_height)
                .clamp(0.0, 1.0),
            speed: cfg
                .get_f64("aim_speed")
                .unwrap_or(defaults.speed)
                .clamp(0.05, 10.0),
            aim_smoothing_factor: cfg
                .get_f64("aim_smoothing_factor")
                .unwrap_or(defaults.aim_smoothing_factor)
                .clamp(0.0, 1.0),
            y_speed_multiplier: cfg
                .get_f64("aim_y_speed_multiplier")
                .unwrap_or(defaults.y_speed_multiplier)
                .clamp(0.05, 10.0),
            screen_center_offset: cfg
                .get_i64("aim_screen_center_offset")
                .unwrap_or(i64::from(defaults.screen_center_offset))
                .clamp(-10000, 10000) as i32,
            max_loops_per_sec: cfg
                .get_i64("aim_max_fps")
                .unwrap_or(i64::from(defaults.max_loops_per_sec))
                .clamp(1, 240) as u32,
        };
        let monitor = cfg.monitor().min(i32::MAX as u32) as i32;
        let capture_size = (settings.capture_fov_x as i32, settings.capture_fov_y as i32);
        let capture_y_offset = settings.screen_capture_offset(0).1;
        let capture = ScreenCapture::from_settings(monitor, capture_size, 0, capture_y_offset)?;
        let pixels = Vec::with_capacity(
            settings.capture_fov_x as usize * settings.capture_fov_y as usize * 4,
        );
        let aim_enabled = cfg.get_bool("aim_enabled").unwrap_or(false);
        let recoil_enabled = cfg.get_bool("aim_recoil_enabled").unwrap_or(false);
        let recoil_settings = RecoilSettings {
            mode: if cfg
                .get_str("aim_recoil_mode")
                .is_some_and(|m| m.eq_ignore_ascii_case("offset"))
            {
                RecoilMode::Offset
            } else {
                RecoilMode::Move
            },
            recoil_x: cfg.get_f64("aim_recoil_x").unwrap_or(0.0),
            recoil_y: cfg.get_f64("aim_recoil_y").unwrap_or(0.0),
            max_offset: cfg
                .get_f64("aim_recoil_max_offset")
                .unwrap_or(100.0)
                .max(0.0),
            recover: cfg.get_f64("aim_recoil_recover").unwrap_or(0.0).max(0.0),
        };
        Ok(Self {
            settings,
            capture,
            monitor,
            capture_size,
            capture_y_offset,
            pixels,
            controller: AimController::new(),
            recoil: RecoilState::new(),
            recoil_settings,
            aim_enabled,
            recoil_enabled,
            aim_state: aim_enabled,
            toggle_prev: false,
            next_due: 0.0,
            last_tick: None,
            last_error: None,
            frames: 0,
            targets: 0,
            moves_sent: 0,
        })
    }

    pub fn is_active_enabled(&self) -> bool {
        self.aim_enabled || self.recoil_enabled
    }

    pub fn settings(&self) -> &AimSettings {
        &self.settings
    }

    /// Clear smoothing/remainder/recoil after pause, disconnect or an explicit
    /// stop so the next aim tick cannot jump from stale state.
    pub fn reset_motion(&mut self) {
        self.controller.reset();
        self.recoil.reset();
        self.last_tick = None;
        self.next_due = 0.0;
    }

    fn note_error(&mut self, message: String, out: &mut AimTick) {
        if self.last_error.as_deref() != Some(message.as_str()) {
            out.error = Some(message.clone());
        }
        self.last_error = Some(message);
    }

    fn clear_error(&mut self) {
        self.last_error = None;
    }

    fn ensure_capture_offset(&mut self, recoil_offset: i32) -> Result<(), String> {
        let (_, wanted_y) = self.settings.screen_capture_offset(recoil_offset);
        if wanted_y == self.capture_y_offset {
            return Ok(());
        }
        let capture = ScreenCapture::from_settings(self.monitor, self.capture_size, 0, wanted_y)?;
        self.capture = capture;
        self.capture_y_offset = wanted_y;
        Ok(())
    }

    /// One non-blocking aim/recoil tick. The caller invokes it in the main
    /// loop; it captures at most aim_max_fps and sends at most one
    /// CMD_AIM_MOVE frame. link == None is dry-run/offline: detection runs but
    /// no bytes are sent.
    pub fn tick(&mut self, cfg: &Config, link: Option<&RawHidLink>, now: f64) -> AimTick {
        let mut out = AimTick::default();

        // F2-style momentary toggle, polled every loop so it does not depend on
        // the aim frame rate. Disabled with "off" or empty string.
        let toggle_spec = cfg.get_str("aim_toggle_key").unwrap_or("f2").trim();
        let toggle_down = !(toggle_spec.is_empty() || toggle_spec.eq_ignore_ascii_case("off"))
            && hotkeys::combo_down(toggle_spec);
        if toggle_down && !self.toggle_prev {
            self.aim_state = !self.aim_state;
            out.toggled = Some(self.aim_state);
            if !self.aim_state {
                self.controller.reset();
            }
        }
        self.toggle_prev = toggle_down;

        let hold_spec = cfg.get_str("aim_hold_keys").unwrap_or("rmb").trim();
        let hold = if hold_spec.is_empty() || hold_spec.eq_ignore_ascii_case("off") {
            true
        } else {
            hold_spec
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .any(hotkeys::combo_down)
        };
        let aim_active = self.aim_enabled && self.aim_state && hold;
        let recoil_active = self.recoil_enabled;
        out.aim_active = aim_active;

        if now < self.next_due {
            return out;
        }
        if !aim_active && !recoil_active {
            // Keep Unibot's previous/remainder semantics while aim is merely
            // not held; reset only on the explicit toggle/pause path above.
            self.recoil.update(false, false, 0.0, &self.recoil_settings);
            self.last_tick = None;
            self.next_due = 0.0;
            self.clear_error();
            return out;
        }

        let dt = self
            .last_tick
            .map(|previous| (now - previous).clamp(0.0, 0.2))
            .unwrap_or(0.0);
        self.last_tick = Some(now);

        // Match Unibot's loop limiter (min_loop_time = 1000 // max_loops + 1).
        let min_interval = self.settings.min_loop_time_ms() as f64 / 1000.0;
        let interval = if min_interval > 0.0 {
            min_interval
        } else {
            1.0 / f64::from(self.settings.max_loops_per_sec.max(1))
        };
        self.next_due = now + interval;

        // Unibot captures with the recoil offset from the *previous* frame:
        // get_target(recoil_offset) runs before apply_recoil() updates it.
        let mut target: Option<crate::aim::Point> = None;
        if aim_active {
            let capture_offset = self.recoil.capture_offset();
            if let Err(error) = self.ensure_capture_offset(capture_offset) {
                self.note_error(format!("aim capture geometry: {error}"), &mut out);
                return out;
            }
            match self.capture.grab_into(&mut self.pixels) {
                Ok((width, height)) => {
                    out.captured = true;
                    self.frames += 1;
                    let detection = aim::detect_target(
                        &self.pixels,
                        width as usize,
                        height as usize,
                        &self.settings,
                    );
                    target = detection.target.map(|found| found.offset);
                }
                Err(error) => {
                    self.note_error(format!("aim capture: {error}"), &mut out);
                    return out;
                }
            }
        }
        if target.is_some() {
            self.targets += 1;
        }
        out.has_target = target.is_some();

        // Recoil apply_recoil() after target selection, then BaseMouse rounding
        // over aim + recoil together (calculate_aim_with_recoil).
        let lmb_down = hotkeys::is_down("lmb");
        let recoil_move = self
            .recoil
            .update(recoil_active, lmb_down, dt, &self.recoil_settings);
        let (dx, dy) = self.controller.calculate_aim_with_recoil(
            aim_active,
            target,
            &self.settings,
            recoil_move,
        );
        out.moved = (dx, dy);

        let mut failed = false;
        if dx != 0 || dy != 0 {
            if let Some(link) = link {
                if link.aim_move(dx, dy) {
                    self.moves_sent += 1;
                    out.sent = true;
                } else {
                    let detail = link
                        .last_error()
                        .unwrap_or_else(|| "CMD_AIM_MOVE failed".to_string());
                    self.note_error(detail, &mut out);
                    failed = true;
                }
            }
        }
        if !failed {
            self.clear_error();
        }
        out
    }
}
