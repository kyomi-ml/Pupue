//! Runtime glue between the Unibot aim core and Pupue.
//!
//! All output is CMD_AIM_MOVE over RawHID -> Arduino firmware -> Mouse.move.
//! No WinAPI cursor movement and no Interception driver are used. The existing
//! Pupue trigger (colour zone + board-side gate/TTL/click FSM) is untouched.

use std::fs;
use std::path::Path;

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
    /// True when the host had to clamp the step to the firmware limit
    /// (`aim::AIM_MOVE_MAX`). Whole counts above the limit are dropped, not
    /// queued as a catch-up tail.
    pub saturated: bool,
    pub toggled: Option<bool>,
    pub error: Option<String>,
}

/// Summary of a saved calibration preview BMP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AimPreview {
    pub width: u32,
    pub height: u32,
    pub rects: usize,
    pub has_target: bool,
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
    last_has_target: bool,
    pub frames: u64,
    pub targets: u64,
    pub moves_sent: u64,
    /// Ticks whose output was capped at the firmware limit.
    pub saturated_ticks: u64,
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

/// State owned by the session, independent of capture resources and profile revisions.
#[derive(Clone, Copy, Default)]
pub(crate) struct MotionSession {
    disabled: bool,
    toggle_held: bool,
    frames: u64,
    targets: u64,
    moves_sent: u64,
    saturated_ticks: u64,
}

impl MotionSession {
    pub(crate) fn snapshot(runtime: &AimRuntime) -> Self {
        Self {
            disabled: !runtime.is_enabled(),
            toggle_held: runtime.toggle_prev,
            frames: runtime.frames,
            targets: runtime.targets,
            moves_sent: runtime.moves_sent,
            saturated_ticks: runtime.saturated_ticks,
        }
    }

    pub(crate) fn restore(self, runtime: &mut AimRuntime) {
        runtime.set_enabled(!self.disabled);
        runtime.toggle_prev = self.toggle_held;
        runtime.frames = self.frames;
        runtime.targets = self.targets;
        runtime.moves_sent = self.moves_sent;
        runtime.saturated_ticks = self.saturated_ticks;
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
            // F2/tray switch: on whenever a runtime exists, including a
            // recoil-only runtime (aim_enabled == false, recoil_enabled == true).
            aim_state: true,
            toggle_prev: false,
            next_due: 0.0,
            last_tick: None,
            last_error: None,
            last_has_target: false,
            frames: 0,
            targets: 0,
            moves_sent: 0,
            saturated_ticks: 0,
        })
    }

    pub fn is_active_enabled(&self) -> bool {
        self.aim_enabled || self.recoil_enabled
    }

    /// Current F2/tray switch state. Starts on whenever a runtime exists,
    /// including recoil-only (`aim_enabled=false`, `aim_recoil_enabled=true`).
    pub fn is_enabled(&self) -> bool {
        self.aim_state
    }

    /// Set the F2/tray switch. Disabling resets controller/recoil/remainder so
    /// a later enable cannot resume stale motion; enabling lets the next tick
    /// run immediately.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.aim_state = enabled;
        if enabled {
            self.next_due = 0.0;
        } else {
            self.reset_motion();
        }
    }

    /// Whether motion is armed at all: the runtime is for aim or recoil and
    /// the F2/tray switch is on. The aim hold key is checked per tick.
    pub fn is_motion_armed(&self) -> bool {
        self.aim_state && self.is_active_enabled()
    }

    /// Whether the latest aim capture produced a target.
    pub fn motion_has_target(&self) -> bool {
        self.last_has_target
    }

    /// Last capture/geometry error, if any (cleared on a healthy tick or
    /// after a successful display-change reopen).
    pub fn last_error_text(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn settings(&self) -> &AimSettings {
        &self.settings
    }

    /// Reopen the aim capture after a resume or display-layout change. Always
    /// drops stale motion state; clears `last_error` on success and records the
    /// reopen error otherwise.
    pub fn on_display_change(&mut self) -> Result<(), String> {
        let result = self.capture.reopen();
        self.reset_motion();
        match result {
            Ok(()) => {
                self.clear_error();
                Ok(())
            }
            Err(error) => {
                let message = format!("aim capture reopen: {error}");
                self.last_error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Save a calibration preview: left = captured BGRA frame with the aim
    /// FOV (red) and detected bounding boxes (green), right = raw HSV mask with
    /// the same overlays. The file is a plain 24-bit BMP so it opens everywhere
    /// without adding an image crate to the shipping binary.
    pub fn save_preview(&mut self, path: &Path) -> Result<AimPreview, String> {
        let (width, height) = self
            .capture
            .grab_into(&mut self.pixels)
            .map_err(|error| format!("aim capture: {error}"))?;
        let (width, height) = (width as usize, height as usize);
        if width == 0 || height == 0 {
            return Err("aim capture returned an empty frame".to_string());
        }
        let detection = aim::detect_target(&self.pixels, width, height, &self.settings);
        let mask = aim::bgra_to_mask(
            &self.pixels,
            width,
            height,
            self.settings.lower_color,
            self.settings.upper_color,
        );
        let gap = 8usize;
        let panel_width = width * 2 + gap;
        let mut image = vec![12u8; panel_width * height * 3];
        for y in 0..height {
            for x in 0..width {
                let source = (y * width + x) * 4;
                let left = (y * panel_width + x) * 3;
                image[left] = self.pixels[source];
                image[left + 1] = self.pixels[source + 1];
                image[left + 2] = self.pixels[source + 2];
                let right = (y * panel_width + width + gap + x) * 3;
                let value = mask[y * width + x];
                image[right] = value;
                image[right + 1] = value;
                image[right + 2] = value;
            }
        }
        let cx = (width / 2) as i32;
        let cy = (height / 2) as i32;
        let fov_x = self.settings.aim_fov_x.min(i32::MAX as u32) as i32;
        let fov_y = self.settings.aim_fov_y.min(i32::MAX as u32) as i32;
        for (offset, color) in [(0usize, [0u8, 0, 255]), (width + gap, [0u8, 0, 255])] {
            draw_border(
                &mut image,
                panel_width,
                height,
                offset,
                width,
                cx - fov_x,
                cy - fov_y,
                cx + fov_x,
                cy + fov_y,
                color,
            );
        }
        for rect in &detection.rects {
            for offset in [0usize, width + gap] {
                draw_border(
                    &mut image,
                    panel_width,
                    height,
                    offset,
                    width,
                    rect.x,
                    rect.y,
                    rect.x + rect.w - 1,
                    rect.y + rect.h - 1,
                    [0, 255, 0],
                );
            }
        }
        write_bmp24(path, &image, panel_width, height)?;
        Ok(AimPreview {
            width: panel_width as u32,
            height: height as u32,
            rects: detection.rects.len(),
            has_target: detection.target.is_some(),
        })
    }

    /// Clear smoothing/remainder/recoil after pause, disconnect or an explicit
    /// stop so the next aim tick cannot jump from stale state.
    pub fn reset_motion(&mut self) {
        self.controller.reset();
        self.recoil.reset();
        self.last_tick = None;
        self.next_due = 0.0;
        self.last_has_target = false;
    }

    /// Edge-triggered F2/tray toggle. Returns the new state only on a press
    /// edge; disabling resets controller/recoil/remainder so both aim and
    /// recoil stop at once.
    fn update_toggle(&mut self, toggle_down: bool) -> Option<bool> {
        let toggled = if toggle_down && !self.toggle_prev {
            self.aim_state = !self.aim_state;
            if !self.aim_state {
                self.reset_motion();
            }
            Some(self.aim_state)
        } else {
            None
        };
        self.toggle_prev = toggle_down;
        toggled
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
        if let Some(state) = self.update_toggle(toggle_down) {
            out.toggled = Some(state);
        }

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
        let recoil_active = self.recoil_enabled && self.aim_state;
        out.aim_active = aim_active;

        if now < self.next_due {
            return out;
        }
        if !aim_active && !recoil_active {
            // No motion is authorized: drop the pending fractional remainder so
            // a later engagement cannot replay stale motion. Keep Unibot's
            // previous smoothed position for continuity while aim is not held.
            self.controller.clear_remainder();
            self.recoil.update(false, false, 0.0, &self.recoil_settings);
            self.last_tick = None;
            self.next_due = 0.0;
            self.last_has_target = false;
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
                self.last_has_target = false;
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
                    self.last_has_target = false;
                    self.note_error(format!("aim capture: {error}"), &mut out);
                    return out;
                }
            }
        }
        self.last_has_target = target.is_some();
        if target.is_some() {
            self.targets += 1;
        }
        out.has_target = target.is_some();
        // A lost target must not keep a pending remainder alive (no tail).
        if aim_active && target.is_none() {
            self.controller.clear_remainder();
        }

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
        out.saturated = self.controller.last_saturated;
        if out.saturated {
            self.saturated_ticks += 1;
        }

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

/// Draw a 1 px clipped rectangle on one side of a top-down BGR image.
#[allow(clippy::too_many_arguments)]
fn draw_border(
    image: &mut [u8],
    stride_px: usize,
    height: usize,
    panel_offset: usize,
    panel_width: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: [u8; 3],
) {
    let left = panel_offset as i32;
    let right = (panel_offset + panel_width) as i32 - 1;
    let x0 = x0.max(left);
    let x1 = x1.min(right);
    let y0 = y0.max(0);
    let y1 = y1.min(height as i32 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    for x in x0..=x1 {
        for y in [y0, y1] {
            let index = (y as usize * stride_px + x as usize) * 3;
            image[index..index + 3].copy_from_slice(&color);
        }
    }
    for y in y0..=y1 {
        for x in [x0, x1] {
            let index = (y as usize * stride_px + x as usize) * 3;
            image[index..index + 3].copy_from_slice(&color);
        }
    }
}

fn write_bmp24(path: &Path, bgr: &[u8], width: usize, height: usize) -> Result<(), String> {
    if width == 0 || height == 0 || bgr.len() < width * height * 3 {
        return Err("invalid BMP buffer".to_string());
    }
    let stride = (width * 3 + 3) & !3;
    let image_size = stride
        .checked_mul(height)
        .ok_or_else(|| "BMP is too large".to_string())?;
    let file_size = 54usize
        .checked_add(image_size)
        .ok_or_else(|| "BMP is too large".to_string())?;
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..height).rev() {
        let start = y * width * 3;
        out.extend_from_slice(&bgr[start..start + width * 3]);
        out.resize(out.len() + (stride - width * 3), 0);
    }
    fs::write(path, out).map_err(|error| format!("cannot save {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config(aim: bool, recoil: bool) -> Config {
        let mut cfg = Config::from_defaults("aim-runtime-test.json");
        cfg.set("aim_enabled", Value::Bool(aim));
        cfg.set("aim_recoil_enabled", Value::Bool(recoil));
        cfg.set("aim_capture_fov_x", json!(32));
        cfg.set("aim_capture_fov_y", json!(32));
        cfg.set("aim_toggle_key", Value::String("off".into()));
        cfg.set("aim_hold_keys", Value::String("off".into()));
        // An empty HSV window: no pixel can match, so detection is deterministic
        // and never depends on what is currently visible on the desktop.
        cfg.set("aim_lower_color", Value::String("179,255,255".into()));
        cfg.set("aim_upper_color", Value::String("0,0,0".into()));
        cfg
    }

    fn runtime(aim: bool, recoil: bool) -> AimRuntime {
        AimRuntime::new(&config(aim, recoil)).expect("GDI capture should open on a desktop")
    }

    #[test]
    fn disabled_session_survives_rebuild_and_held_toggle() {
        let mut rt = runtime(true, false);
        rt.frames = 77;
        rt.targets = 3;
        assert_eq!(rt.update_toggle(true), Some(false));
        let saved = MotionSession::snapshot(&rt);
        drop(rt);
        let mut next = runtime(false, true);
        saved.restore(&mut next);
        assert_eq!(next.update_toggle(true), None);
        assert!(!next.is_motion_armed());
        assert_eq!((next.frames, next.targets), (77, 3));
        assert_eq!(next.update_toggle(false), None);
        assert_eq!(next.update_toggle(true), Some(true));
    }

    #[test]
    fn recoil_only_runtime_starts_enabled_and_is_motion_armed() {
        let mut rt = runtime(false, true);
        assert!(rt.is_active_enabled());
        assert!(
            rt.is_enabled(),
            "F2 state starts on for a recoil-only runtime"
        );
        assert!(rt.is_motion_armed());
        rt.controller.remainder_x = 0.9;
        rt.recoil.offset = 12.0;
        rt.set_enabled(false);
        assert!(!rt.is_enabled());
        assert!(!rt.is_motion_armed());
        assert_eq!(rt.controller, AimController::new());
        assert_eq!(rt.recoil.offset, 0.0);
        rt.set_enabled(true);
        assert!(rt.is_enabled());
        assert!(rt.is_motion_armed());
    }

    #[test]
    fn runtime_without_aim_or_recoil_is_never_motion_armed() {
        let rt = runtime(false, false);
        assert!(!rt.is_active_enabled());
        assert!(rt.is_enabled());
        assert!(!rt.is_motion_armed());
    }

    #[test]
    fn f2_edge_mutes_aim_and_recoil_and_resets_motion() {
        let mut rt = runtime(true, true);
        rt.controller.remainder_x = 0.75;
        rt.controller.previous_x = 12.0;
        rt.recoil.offset = 33.0;
        rt.last_tick = Some(0.5);
        rt.last_has_target = true;
        assert_eq!(rt.update_toggle(true), Some(false));
        assert!(!rt.is_enabled());
        assert!(!rt.is_motion_armed());
        assert_eq!(rt.controller, AimController::new());
        assert_eq!(rt.recoil.offset, 0.0);
        assert_eq!(rt.last_tick, None);
        assert!(!rt.motion_has_target());
        // Holding F2 does not toggle again; releasing and pressing does.
        assert_eq!(rt.update_toggle(true), None);
        assert!(!rt.is_enabled());
        assert_eq!(rt.update_toggle(false), None);
        assert_eq!(rt.update_toggle(true), Some(true));
        assert!(rt.is_enabled());
        assert_eq!(rt.update_toggle(true), None);
    }

    #[test]
    fn lost_target_clears_remainder_but_keeps_previous_smoothing() {
        let cfg = config(true, false);
        let mut rt = runtime(true, false);
        rt.controller.remainder_x = 0.75;
        rt.controller.remainder_y = -0.5;
        rt.controller.previous_x = 12.0;
        let tick = rt.tick(&cfg, None, 10.0);
        assert!(
            tick.captured,
            "aim capture should run while the hold is off"
        );
        assert!(!tick.has_target);
        assert_eq!(tick.moved, (0, 0));
        assert!(!tick.saturated);
        assert_eq!(
            (rt.controller.remainder_x, rt.controller.remainder_y),
            (0.0, 0.0)
        );
        assert_eq!(rt.controller.previous_x, 12.0);
        assert!(!rt.motion_has_target());
        assert_eq!(rt.saturated_ticks, 0);
    }

    #[test]
    fn inactivity_clears_remainder_and_moves_nothing() {
        let cfg = config(false, true);
        let mut rt = runtime(false, true);
        rt.set_enabled(false);
        rt.controller.remainder_x = 0.75;
        rt.recoil.offset = 10.0;
        let tick = rt.tick(&cfg, None, 10.0);
        assert!(!tick.captured);
        assert!(!tick.aim_active);
        assert_eq!(tick.moved, (0, 0));
        assert_eq!(rt.controller.remainder_x, 0.0);
        assert_eq!(rt.recoil.offset, 0.0);
    }

    #[test]
    fn on_display_change_reopens_capture_and_clears_motion_and_error() {
        let mut rt = runtime(true, false);
        rt.capture.close();
        rt.controller.remainder_x = 0.5;
        rt.controller.previous_x = 9.0;
        rt.recoil.offset = 20.0;
        rt.last_tick = Some(1.0);
        rt.next_due = 5.0;
        rt.last_error = Some("stale error".into());
        rt.last_has_target = true;
        rt.on_display_change()
            .expect("GDI capture should reopen on an interactive desktop");
        assert!(rt.last_error_text().is_none());
        assert_eq!(rt.controller, AimController::new());
        assert_eq!(rt.recoil.offset, 0.0);
        assert_eq!(rt.last_tick, None);
        assert_eq!(rt.next_due, 0.0);
        assert!(!rt.motion_has_target());
        let mut pixels = Vec::new();
        let (w, h) = rt
            .capture
            .grab_into(&mut pixels)
            .expect("grab after reopen");
        assert_eq!((w, h), (32, 32));
        assert_eq!(pixels.len(), 32 * 32 * 4);
    }

    #[test]
    fn bmp24_preview_has_valid_header_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preview.bmp");
        let bgr = vec![0u8; 3 * 3 * 2];
        write_bmp24(&path, &bgr, 3, 2).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[0..2], b"BM");
        assert_eq!(bytes.len(), 54 + 12 * 2);
        assert_eq!(
            u32::from_le_bytes(bytes[2..6].try_into().unwrap()),
            bytes.len() as u32
        );
        assert_eq!(i32::from_le_bytes(bytes[18..22].try_into().unwrap()), 3);
        assert_eq!(i32::from_le_bytes(bytes[22..26].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(bytes[28..30].try_into().unwrap()), 24);
    }
}
