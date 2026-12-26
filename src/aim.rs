// SPDX-License-Identifier: GPL-3.0-or-later
// © 2026 vike256 — Unibot. https://github.com/vike256/Unibot
//
// This file is a derivative work: a clean-room Rust port of the Unibot aimbot
// core (src/screen.py, src/cheats.py, src/mouse/base_mouse.py and
// src/configReader.py). Unibot is free software distributed under the GNU
// General Public License v3.0 (GPL-3.0). See LICENSE-UNIBOT-GPL-3.0.txt in
// this repository and LICENSE.txt upstream; there is ABSOLUTELY NO WARRANTY.

//! Unibot-style colour aim core: BGRA -> HSV -> mask -> dilation -> components
//! -> nearest target, plus the smoothing/remainder controller and recoil helpers.
//!
//! This module is pure (no Win32/GDI imports), so it can be unit-tested and
//! reused by the runner. The pipeline mirrors Unibot's `Screen.get_target`,
//! `Cheats.calculate_aim` / `apply_recoil` and `BaseMouse.calculate_move_amount`
//! for the default config:
//!
//! 1. [`detect_target`] converts a top-down BGRA8 frame to an OpenCV-range HSV
//!    mask (H 0..=179, S/V 0..=255, inclusive [`inRange`](hsv_in_range)).
//! 2. [`dilate_mask`] applies `cv2.dilate(mask, ones((kw, kh)), iterations=5)`.
//! 3. [`bounding_rects`] returns one bounding box per 8-connected component.
//! 4. [`nearest_target`] picks the smallest integer squared distance over all
//!    rectangles; [`within_aim_fov`] gates Unibot's `target`.
//! 5. [`AimController::calculate_aim`] smooths, scales, adds the BaseMouse
//!    fractional remainder, truncates toward zero and clamps to `i16`.
//!
//! Coordinates: the capture frame is top-down BGRA8 with stride `width * 4`
//! (the layout of `screen::ScreenCapture::grab_into`). Target offsets are
//! relative to the centre of the frame that was actually captured:
//! `(width / 2, height / 2)`. A display can be narrower than the requested
//! `capture_fov_x/y` (the capture is clipped by `screen::zone_in_rect`), so
//! detection must not use the requested size as the centre. The legacy
//! public helpers ([`nearest_target`], [`select_target`], [`aim_offset`],
//! [`fov_center`]) keep taking the centre from `AimSettings` for callers that
//! inspect a full, unclipped frame. `screen_center_offset` and the recoil
//! offset are capture-geometry inputs: see [`AimSettings::screen_capture_offset`]
//! and [`RecoilState::capture_offset`].
//!
//! Short or inconsistent buffers never panic: they produce an empty mask /
//! result, i.e. no target.

/// Number of `cv2.dilate` iterations used by Unibot.
pub const DILATE_ITERATIONS: usize = 5;

/// Per-axis limit of one `CMD_AIM_MOVE` in the firmware (`AIM_MOVE_MAX` in
/// `firmware/src/main.cpp`). The host caps a quantized step to the same value
/// instead of sending counts the board would silently clamp.
pub const AIM_MOVE_MAX: i16 = 512;

/// Integer point / offset in frame coordinates (origin at the frame's top-left).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Bounding rectangle in frame pixels, equivalent to `cv2.boundingRect`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoundingRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl BoundingRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
}

/// A contour chosen by the detector, with both its absolute aim point and the
/// offset relative to the FOV centre that the controller consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// Bounding box of the 8-connected component after dilation.
    pub rect: BoundingRect,
    /// Aim point in frame coordinates: `(rect.x + rect.w / 2, floor(rect.y + rect.h * (1 - aim_height)))`.
    pub aim_point: Point,
    /// `aim_point - fov_center`; Unibot's `target (x, y)`.
    pub offset: Point,
    /// `offset.x^2 + offset.y^2`, computed in `u64`.
    pub distance_sq: u64,
}

/// Everything one detection pass yields. `closest` is the nearest contour
/// regardless of the aim FOV; `target` is `closest` only when its offset passes
/// [`within_aim_fov`]. Unibot updates `target` only for the closest contour, so
/// a closer out-of-FOV blob suppresses farther in-FOV blobs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detection {
    /// Bounding boxes of all external contours, in row-major discovery order.
    pub rects: Vec<BoundingRect>,
    /// Nearest bounding box by squared aim offset distance (may be outside aim FOV).
    pub closest: Option<Target>,
    /// `closest` if it lies inside the aim FOV; this is Unibot's `target`.
    pub target: Option<Target>,
}

impl Detection {
    /// Unibot's `target` offset, ready for [`AimController::calculate_aim`].
    pub fn aim_offset(&self) -> Option<Point> {
        self.target.map(|t| t.offset)
    }
}

/// Aim settings, field-for-field the Unibot `[screen]` / `[aim]` values used by
/// the detector and controller. Defaults are the upstream `config.ini` defaults.
///
/// `aim_smoothing_factor` is the raw 0..=1 config value; [`AimController`]
/// converts it to Unibot's `k = 1 - smooth / 1.25`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AimSettings {
    pub lower_color: [u8; 3],
    pub upper_color: [u8; 3],
    pub group_close_target_blobs_threshold: (u8, u8),
    pub capture_fov_x: u32,
    pub capture_fov_y: u32,
    pub aim_fov_x: u32,
    pub aim_fov_y: u32,
    pub aim_height: f64,
    pub speed: f64,
    pub aim_smoothing_factor: f64,
    pub y_speed_multiplier: f64,
    /// Unibot's `screen_center_offset`: positive values move the capture FOV up.
    pub screen_center_offset: i32,
    pub max_loops_per_sec: u32,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self {
            lower_color: [58, 210, 80],
            upper_color: [63, 255, 255],
            group_close_target_blobs_threshold: (3, 3),
            capture_fov_x: 256,
            capture_fov_y: 256,
            aim_fov_x: 256,
            aim_fov_y: 256,
            aim_height: 0.5,
            speed: 1.0,
            aim_smoothing_factor: 0.0,
            y_speed_multiplier: 1.0,
            screen_center_offset: 0,
            max_loops_per_sec: 60,
        }
    }
}

impl AimSettings {
    /// Unibot's loop limiter: `min_loop_time = 1000 // max_loops_per_sec + 1` ms.
    /// Returns 0 when the limit is zero (no pacing).
    pub fn min_loop_time_ms(&self) -> u64 {
        if self.max_loops_per_sec == 0 {
            0
        } else {
            1000 / u64::from(self.max_loops_per_sec) + 1
        }
    }

    /// Offset `(x, y)` relative to the display centre for
    /// `ScreenCapture::from_settings`. Unibot's capture rectangle is
    /// `x = screen_w / 2 - capture_fov_x / 2`,
    /// `y = screen_h / 2 - capture_fov_y / 2 - screen_center_offset - recoil_offset`.
    /// Pass `RecoilState::capture_offset()` as `recoil_offset` (or 0 when recoil
    /// is off / in Move mode).
    pub fn screen_capture_offset(&self, recoil_offset: i32) -> (i32, i32) {
        (
            0,
            self.screen_center_offset
                .saturating_add(recoil_offset)
                .saturating_neg(),
        )
    }
}

/// One OpenCV 8-bit HSV pixel: H in 0..=179, S and V in 0..=255.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hsv {
    pub h: u8,
    pub s: u8,
    pub v: u8,
}

impl Hsv {
    pub const fn new(h: u8, s: u8, v: u8) -> Self {
        Self { h, s, v }
    }
}

// OpenCV RGB2HSV_b fixed-point tables (color_hsv.simd.hpp). Table entries are
// round(255 * 4096 / i) and round(180 * 4096 / (6 * i)); none are exact halves,
// so integer half-up rounding reproduces cvRound. Keeping the same tables makes
// bgr_to_hsv bit-identical to cv2.cvtColor(BGR2HSV) for every 8-bit input.
const HSV_SHIFT: u32 = 12;

const fn round_div(num: u32, den: u32) -> i32 {
    ((num + den / 2) / den) as i32
}

const fn build_sdiv() -> [i32; 256] {
    let mut table = [0i32; 256];
    let mut i = 1usize;
    while i < 256 {
        table[i] = round_div(255u32 << HSV_SHIFT, i as u32);
        i += 1;
    }
    table
}

const fn build_hdiv180() -> [i32; 256] {
    let mut table = [0i32; 256];
    let mut i = 1usize;
    while i < 256 {
        table[i] = round_div(30u32 << HSV_SHIFT, i as u32);
        i += 1;
    }
    table
}

const SDIV: [i32; 256] = build_sdiv();
const HDIV180: [i32; 256] = build_hdiv180();

/// Convert one BGR8 pixel to OpenCV's 8-bit HSV (`cv2.COLOR_BGR2HSV`).
///
/// The integer math and tables are the same as OpenCV's scalar `RGB2HSV_b` path,
/// so this matches `cv2.cvtColor` bit for bit (including its rounding).
pub fn bgr_to_hsv(b: u8, g: u8, r: u8) -> Hsv {
    let v = b.max(g).max(r) as i32;
    let vmin = b.min(g).min(r) as i32;
    let diff = (v - vmin) as usize;

    let s = ((diff as i32 * SDIV[v as usize] + (1 << (HSV_SHIFT - 1))) >> HSV_SHIFT) as u8;

    let mut h = if v == i32::from(r) {
        i32::from(g) - i32::from(b)
    } else if v == i32::from(g) {
        i32::from(b) - i32::from(r) + 2 * diff as i32
    } else {
        i32::from(r) - i32::from(g) + 4 * diff as i32
    };
    h = (h * HDIV180[diff] + (1 << (HSV_SHIFT - 1))) >> HSV_SHIFT;
    if h < 0 {
        h += 180;
    }

    Hsv {
        h: h as u8,
        s,
        v: v as u8,
    }
}

/// `cv2.inRange` for one HSV pixel: every channel is inclusive on both ends.
pub fn hsv_in_range(hsv: Hsv, lower: [u8; 3], upper: [u8; 3]) -> bool {
    lower[0] <= hsv.h
        && hsv.h <= upper[0]
        && lower[1] <= hsv.s
        && hsv.s <= upper[1]
        && lower[2] <= hsv.v
        && hsv.v <= upper[2]
}

/// Build a binary mask (0 or 255 per pixel, row-major) from a top-down BGRA8
/// frame using `cv2.inRange(cv2.cvtColor(frame, BGR2HSV), lower, upper)`.
/// The alpha byte is ignored. Returns an empty mask for zero-sized or short
/// buffers.
pub fn bgra_to_mask(
    frame: &[u8],
    width: usize,
    height: usize,
    lower: [u8; 3],
    upper: [u8; 3],
) -> Vec<u8> {
    let Some(count) = pixel_count(width, height) else {
        return Vec::new();
    };
    let Some(need) = count.checked_mul(4) else {
        return Vec::new();
    };
    if frame.len() < need {
        return Vec::new();
    }
    let mut mask = Vec::with_capacity(count);
    for px in frame[..need].chunks_exact(4) {
        let hsv = bgr_to_hsv(px[0], px[1], px[2]);
        mask.push(if hsv_in_range(hsv, lower, upper) {
            255
        } else {
            0
        });
    }
    mask
}

fn pixel_count(width: usize, height: usize) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    width.checked_mul(height)
}

/// Dilation by an all-ones `kernel` for `iterations` passes, matching
/// `cv2.dilate(mask, np.ones((kh, kw), uint8), iterations=n)` with OpenCV's
/// default anchor `(kw / 2, kh / 2)` and default constant border (outside is
/// zero for dilation). Unibot calls this with `(3, 3)` and 5 iterations, which
/// is an 11x11 square window.
///
/// The implementation is a separable sliding-window OR: two O(width*height)
/// passes per iteration, instead of O(width*height*kw*kh). Any nonzero input
/// counts as foreground; output is normalised to 0/255. Zero iterations, a zero
/// kernel dimension, and short buffers are handled without panicking.
pub fn dilate_mask(
    mask: &[u8],
    width: usize,
    height: usize,
    kernel: (u8, u8),
    iterations: usize,
) -> Vec<u8> {
    let Some(count) = pixel_count(width, height) else {
        return Vec::new();
    };
    if mask.len() < count {
        return Vec::new();
    }
    let mut current: Vec<u8> = mask[..count]
        .iter()
        .map(|&v| if v != 0 { 255 } else { 0 })
        .collect();
    let kw = usize::from(kernel.0);
    let kh = usize::from(kernel.1);
    if iterations == 0 || kw == 0 || kh == 0 {
        return current;
    }

    let mut horizontal = vec![0u8; count];
    let mut next = vec![0u8; count];
    let left = kw / 2;
    let right = kw - 1 - left;
    let top = kh / 2;
    let bottom = kh - 1 - top;
    for _ in 0..iterations {
        dilate_horizontal(&current, &mut horizontal, width, height, left, right);
        dilate_vertical(&horizontal, &mut next, width, height, top, bottom);
        std::mem::swap(&mut current, &mut next);
    }
    current
}

fn dilate_horizontal(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    height: usize,
    left: usize,
    right: usize,
) {
    for y in 0..height {
        let row = &src[y * width..(y + 1) * width];
        let out = &mut dst[y * width..(y + 1) * width];
        let mut count = 0usize;
        for &p in &row[..=right.min(width - 1)] {
            if p != 0 {
                count += 1;
            }
        }
        for x in 0..width {
            out[x] = if count > 0 { 255 } else { 0 };
            if x >= left && row[x - left] != 0 {
                count -= 1;
            }
            let add = x + 1 + right;
            if add < width && row[add] != 0 {
                count += 1;
            }
        }
    }
}

fn dilate_vertical(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    height: usize,
    top: usize,
    bottom: usize,
) {
    for x in 0..width {
        let mut count = 0usize;
        for y in 0..=bottom.min(height - 1) {
            if src[y * width + x] != 0 {
                count += 1;
            }
        }
        for y in 0..height {
            dst[y * width + x] = if count > 0 { 255 } else { 0 };
            if y >= top && src[(y - top) * width + x] != 0 {
                count -= 1;
            }
            let add = y + 1 + bottom;
            if add < height && src[add * width + x] != 0 {
                count += 1;
            }
        }
    }
}

/// Bounding boxes of all 8-connected foreground components, equivalent to
/// taking `cv2.boundingRect` over `cv2.findContours(..., RETR_EXTERNAL, ...)`
/// of a binary mask. Each component is visited from its first pixel in row-major
/// order, so the result order is deterministic. Short buffers and zero-sized
/// images yield no rectangles.
pub fn bounding_rects(mask: &[u8], width: usize, height: usize) -> Vec<BoundingRect> {
    let Some(count) = pixel_count(width, height) else {
        return Vec::new();
    };
    if mask.len() < count || width > i32::MAX as usize || height > i32::MAX as usize {
        return Vec::new();
    }

    let mut seen = vec![false; count];
    let mut stack: Vec<usize> = Vec::new();
    let mut rects = Vec::new();
    for start in 0..count {
        if mask[start] == 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut min_x = width;
        let mut max_x = 0usize;
        let mut min_y = height;
        let mut max_y = 0usize;
        while let Some(index) = stack.pop() {
            let x = index % width;
            let y = index / width;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let ni = ny as usize * width + nx as usize;
                    if mask[ni] != 0 && !seen[ni] {
                        seen[ni] = true;
                        stack.push(ni);
                    }
                }
            }
        }
        rects.push(BoundingRect::new(
            min_x as i32,
            min_y as i32,
            (max_x - min_x + 1) as i32,
            (max_y - min_y + 1) as i32,
        ));
    }
    rects
}

/// Unibot's FOV centre: integer division of the configured capture size.
pub fn fov_center(settings: &AimSettings) -> Point {
    Point::new(
        (settings.capture_fov_x / 2) as i32,
        (settings.capture_fov_y / 2) as i32,
    )
}

/// Centre of the frame that was actually grabbed: integer `width / 2` and
/// `height / 2`. Use this (not `capture_fov_x/y`) when the captured window may
/// be clipped by the display edges.
fn frame_center(width: usize, height: usize) -> Point {
    Point::new(
        (width / 2).min(i32::MAX as usize) as i32,
        (height / 2).min(i32::MAX as usize) as i32,
    )
}

fn clamp_unit(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

/// Unibot's aim point for a bounding rectangle, in frame coordinates:
/// `x = rect.x + rect.w / 2`, `y = floor(rect.y + rect.h * (1 - aim_height))`.
/// The floor matches Python's `int(...)` for the validated 0..=1 aim_height;
/// out-of-range or non-finite aim_height is clamped (NaN falls back to 0.5).
pub fn aim_point(rect: BoundingRect, settings: &AimSettings) -> Point {
    let aim_height = clamp_unit(settings.aim_height, 0.5);
    let y = (f64::from(rect.y) + f64::from(rect.h.max(0)) * (1.0 - aim_height)).floor() as i32;
    Point::new(rect.x + rect.w / 2, y)
}

/// Unibot's `target (x, y)` for a rectangle: aim point minus the FOV centre.
pub fn aim_offset(rect: BoundingRect, settings: &AimSettings) -> Point {
    aim_offset_at(rect, settings, fov_center(settings))
}

fn aim_offset_at(rect: BoundingRect, settings: &AimSettings, center: Point) -> Point {
    let point = aim_point(rect, settings);
    Point::new(point.x - center.x, point.y - center.y)
}

fn squared_distance(offset: Point) -> u64 {
    let x = u64::from(offset.x.unsigned_abs());
    let y = u64::from(offset.y.unsigned_abs());
    x * x + y * y
}

/// Unibot's `_is_within_aim_fov`: inclusive `-fov <= x <= fov` on both axes.
pub fn within_aim_fov(offset: Point, settings: &AimSettings) -> bool {
    i64::from(offset.x).abs() <= i64::from(settings.aim_fov_x)
        && i64::from(offset.y).abs() <= i64::from(settings.aim_fov_y)
}

/// Pick the nearest rectangle over **all** rectangles by integer squared
/// distance. Ties keep the first rectangle in slice order. The result is
/// returned even when it is outside the aim FOV (see [`Detection::closest`]).
pub fn nearest_target(rects: &[BoundingRect], settings: &AimSettings) -> Option<Target> {
    nearest_target_at(rects, settings, fov_center(settings))
}

fn nearest_target_at(
    rects: &[BoundingRect],
    settings: &AimSettings,
    center: Point,
) -> Option<Target> {
    let mut best: Option<Target> = None;
    for &rect in rects {
        let point = aim_point(rect, settings);
        let offset = Point::new(point.x - center.x, point.y - center.y);
        let distance_sq = squared_distance(offset);
        if best.is_none_or(|b| distance_sq < b.distance_sq) {
            best = Some(Target {
                rect,
                aim_point: point,
                offset,
                distance_sq,
            });
        }
    }
    best
}

/// Choose the nearest target **inside** the aim FOV. Unlike the original
/// Unibot flow, an out-of-FOV blob cannot suppress a valid in-FOV target: the
/// FOV is applied before distance is compared. Ties keep slice order.
pub fn select_target(rects: &[BoundingRect], settings: &AimSettings) -> Option<Target> {
    select_target_at(rects, settings, fov_center(settings))
}

fn select_target_at(
    rects: &[BoundingRect],
    settings: &AimSettings,
    center: Point,
) -> Option<Target> {
    let mut best: Option<Target> = None;
    for &rect in rects {
        let point = aim_point(rect, settings);
        let offset = Point::new(point.x - center.x, point.y - center.y);
        if !within_aim_fov(offset, settings) {
            continue;
        }
        let distance_sq = squared_distance(offset);
        if best.is_none_or(|b| distance_sq < b.distance_sq) {
            best = Some(Target {
                rect,
                aim_point: point,
                offset,
                distance_sq,
            });
        }
    }
    best
}

/// Run dilation, component bounding boxes and target selection on an already
/// built binary mask. See [`detect_target`] for the BGRA entry point.
pub fn detect_target_from_mask(
    mask: &[u8],
    width: usize,
    height: usize,
    settings: &AimSettings,
) -> Detection {
    let Some(count) = pixel_count(width, height) else {
        return Detection::default();
    };
    if mask.len() < count {
        return Detection::default();
    }
    let dilated = dilate_mask(
        mask,
        width,
        height,
        settings.group_close_target_blobs_threshold,
        DILATE_ITERATIONS,
    );
    let rects = bounding_rects(&dilated, width, height);
    let center = frame_center(width, height);
    let closest = nearest_target_at(&rects, settings, center);
    let target = select_target_at(&rects, settings, center);
    Detection {
        rects,
        closest,
        target,
    }
}

/// Full Unibot detection pass over a top-down BGRA8 frame (`width * height * 4`
/// bytes): HSV mask -> 3x3 dilation x5 -> 8-connected component rectangles ->
/// FOV-filtered nearest contour. Returns an empty [`Detection`] for empty,
/// zero-sized or short buffers. The FOV centre is taken from the actual frame
/// dimensions (`width / 2`, `height / 2`), not from the requested
/// `settings.capture_fov_x/y`: a window clipped by the display edge is smaller
/// than requested and the target must still be chosen around its real centre.
pub fn detect_target(
    frame: &[u8],
    width: usize,
    height: usize,
    settings: &AimSettings,
) -> Detection {
    let Some(count) = pixel_count(width, height) else {
        return Detection::default();
    };
    let Some(need) = count.checked_mul(4) else {
        return Detection::default();
    };
    if frame.len() < need {
        return Detection::default();
    }
    let mask = bgra_to_mask(
        frame,
        width,
        height,
        settings.lower_color,
        settings.upper_color,
    );
    detect_target_from_mask(&mask, width, height, settings)
}

/// Aim smoothing, scaling and BaseMouse-compatible remainder state.
///
/// At `smoothing = 0`, `speed = 1`, `y_speed_multiplier = 1` the smoothed move
/// equals the target offset; adding the remainder and truncating yields the
/// exact integer target (fractional pieces are carried to the next call).
/// Each quantized step is capped at [`AIM_MOVE_MAX`] counts per axis because
/// the firmware clamps `CMD_AIM_MOVE` to the same limit. Whole counts above
/// the cap are not carried: the next captured target offset already includes
/// the movement that was performed, so carrying them would overshoot.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AimController {
    pub previous_x: f64,
    pub previous_y: f64,
    pub remainder_x: f64,
    pub remainder_y: f64,
    /// True when the last [`apply_move`](Self::apply_move) clamped an axis to
    /// ±[`AIM_MOVE_MAX`]. Cleared by the next call or by [`reset`](Self::reset).
    pub last_saturated: bool,
}

impl AimController {
    pub const fn new() -> Self {
        Self {
            previous_x: 0.0,
            previous_y: 0.0,
            remainder_x: 0.0,
            remainder_y: 0.0,
            last_saturated: false,
        }
    }

    /// Clear previous smoothed position and fractional remainder (Unibot's
    /// `toggle_aim(False)` resets `previous_x/y`; the remainder has no upstream
    /// equivalent, clearing both keeps a re-arm deterministic).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Drop only the pending fractional remainder, keeping the smoothed
    /// previous position. Used when a target is lost or motion is not
    /// authorized so a later engagement cannot replay stale sub-count motion.
    pub fn clear_remainder(&mut self) {
        self.remainder_x = 0.0;
        self.remainder_y = 0.0;
        self.last_saturated = false;
    }

    /// Unibot's `Cheats.calculate_aim(state, target)`: return the integer mouse
    /// step for this frame. When `state` is false or `target` is `None`, returns
    /// `(0, 0)` and leaves previous/remainder untouched. Otherwise:
    ///
    /// ```text
    /// x = target.x * speed
    /// y = target.y * speed * y_speed_multiplier
    /// k = 1 - aim_smoothing_factor / 1.25
    /// x = (1-k)*previous_x + k*x;  y = (1-k)*previous_y + k*y
    /// previous = (x, y)
    /// move = trunc(x + remainder_x), trunc(y + remainder_y)  // Python int()
    /// ```
    ///
    /// Each axis of the result is clamped to ±[`AIM_MOVE_MAX`] counts (the
    /// firmware limit); [`AimController::last_saturated`] tells whether that
    /// happened. Only the fractional part (`total - trunc(total)`) is kept as
    /// remainder, exactly like `BaseMouse.calculate_move_amount`. A zero move
    /// is skipped without consuming a pending remainder.
    pub fn calculate_aim(
        &mut self,
        state: bool,
        target: Option<Point>,
        settings: &AimSettings,
    ) -> (i16, i16) {
        self.calculate_aim_with_recoil(state, target, settings, (0.0, 0.0))
    }

    /// Same as [`calculate_aim`](Self::calculate_aim), with an extra fractional
    /// recoil move added after smoothing and before the remainder/truncation.
    /// This matches Unibot's order: `calculate_aim`, then `apply_recoil` adds
    /// floats to `move_x/y`, then `mouse.move` does remainder + `int()`. It also
    /// lets recoil move the mouse while aim is inactive (`state = false`,
    /// `target = None`), as Unibot does when the recoil toggle is on.
    /// The result is limited to ±[`AIM_MOVE_MAX`] per axis; whole counts above
    /// the firmware limit are dropped, not queued as a catch-up tail.
    pub fn calculate_aim_with_recoil(
        &mut self,
        state: bool,
        target: Option<Point>,
        settings: &AimSettings,
        recoil_move: (f64, f64),
    ) -> (i16, i16) {
        let mut move_x = 0.0f64;
        let mut move_y = 0.0f64;
        if state {
            if let Some(target) = target {
                let k = 1.0 - clamp_unit(settings.aim_smoothing_factor, 0.0) / 1.25;
                let x = f64::from(target.x) * settings.speed;
                let y = f64::from(target.y) * settings.speed * settings.y_speed_multiplier;
                let smoothed_x = (1.0 - k) * self.previous_x + k * x;
                let smoothed_y = (1.0 - k) * self.previous_y + k * y;
                self.previous_x = smoothed_x;
                self.previous_y = smoothed_y;
                move_x = smoothed_x;
                move_y = smoothed_y;
            }
        }
        move_x += recoil_move.0;
        move_y += recoil_move.1;
        self.apply_move(move_x, move_y)
    }

    /// Unibot's `BaseMouse.calculate_move_amount`: add the pending fractional
    /// remainder, truncate toward zero (Python `int()`), store the new fractional
    /// remainder and clamp each axis to ±[`AIM_MOVE_MAX`]. `last_saturated`
    /// records whether the clamp dropped whole counts. When both inputs are
    /// exactly zero the call is a no-op returning `(0, 0)` (Unibot skips
    /// `mouse.move`), preserving any pending fractional remainder.
    pub fn apply_move(&mut self, move_x: f64, move_y: f64) -> (i16, i16) {
        self.last_saturated = false;
        if move_x == 0.0 && move_y == 0.0 {
            return (0, 0);
        }
        let (x, saturated_x) = quantize_axis(move_x + self.remainder_x, &mut self.remainder_x);
        let (y, saturated_y) = quantize_axis(move_y + self.remainder_y, &mut self.remainder_y);
        self.last_saturated = saturated_x || saturated_y;
        (x, y)
    }
}

fn quantize_axis(total: f64, remainder: &mut f64) -> (i16, bool) {
    if !total.is_finite() {
        *remainder = 0.0;
        return (0, false);
    }
    let truncated = total.trunc();
    *remainder = total - truncated;
    let limit = f64::from(AIM_MOVE_MAX);
    let step = truncated.clamp(-limit, limit);
    (step as i16, step != truncated)
}

/// Unibot recoil mode (`[recoil] mode`): add the recoil vector to the mouse move
/// (`Move`), or shift the capture region instead (`Offset`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RecoilMode {
    #[default]
    Move,
    Offset,
}

/// `[recoil]` settings. Defaults are the upstream `config.ini` defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecoilSettings {
    pub mode: RecoilMode,
    pub recoil_x: f64,
    pub recoil_y: f64,
    pub max_offset: f64,
    pub recover: f64,
}

impl Default for RecoilSettings {
    fn default() -> Self {
        Self {
            mode: RecoilMode::Move,
            recoil_x: 0.0,
            recoil_y: 0.0,
            max_offset: 100.0,
            recover: 0.0,
        }
    }
}

/// Recoil state: Unibot's `recoil_offset` for `Offset` mode. The per-frame
/// `Move` vector is returned by [`RecoilState::update`] instead of being stored.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RecoilState {
    /// Vertical capture shift in pixels (fractional; Unibot truncates when it
    /// builds the screenshot region via `int(recoil_offset)`).
    pub offset: f64,
}

impl RecoilState {
    pub const fn new() -> Self {
        Self { offset: 0.0 }
    }

    pub fn reset(&mut self) {
        self.offset = 0.0;
    }

    /// Advance one frame (Unibot's `Cheats.apply_recoil` +
    /// `_update_recoil_offset`).
    ///
    /// `active` is the recoil toggle, `lmb_down` is the left mouse button, `dt`
    /// is seconds since the previous frame. Inactive or `dt == 0` resets the
    /// offset to zero and returns `(0, 0)`.
    ///
    /// * `Move`: while `lmb_down`, returns `(recoil_x * dt, recoil_y * dt)`
    ///   (add it via [`AimController::calculate_aim_with_recoil`]); offset stays 0.
    /// * `Offset`: returns `(0, 0)`; with `lmb_down`, `offset = min(offset +
    ///   recoil_y * dt, max_offset)` clamped to `0..=max_offset`; otherwise
    ///   `offset = clamp(offset - recover * dt, 0, max_offset)`. Apply
    ///   `-capture_offset()` to the capture rectangle's vertical
    ///   position (or pass it to [`AimSettings::screen_capture_offset`]).
    pub fn update(
        &mut self,
        active: bool,
        lmb_down: bool,
        dt: f64,
        cfg: &RecoilSettings,
    ) -> (f64, f64) {
        if !active || dt == 0.0 {
            self.offset = 0.0;
            return (0.0, 0.0);
        }
        match cfg.mode {
            RecoilMode::Move => {
                if lmb_down {
                    (cfg.recoil_x * dt, cfg.recoil_y * dt)
                } else {
                    (0.0, 0.0)
                }
            }
            RecoilMode::Offset => {
                let max_offset = cfg.max_offset.max(0.0);
                if lmb_down {
                    self.offset = (self.offset + cfg.recoil_y * dt).clamp(0.0, max_offset);
                } else {
                    self.offset = (self.offset - cfg.recover * dt).clamp(0.0, max_offset);
                }
                (0.0, 0.0)
            }
        }
    }

    /// Unibot's `int(recoil_offset)`: truncation toward zero, used as the
    /// vertical screenshot shift. At runtime subtract this from the capture
    /// rectangle's top edge (top = base_top - capture_offset).
    pub fn capture_offset(&self) -> i32 {
        self.offset.trunc() as i32
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default, clippy::useless_vec)]

    use super::*;

    const GREEN: [u8; 3] = [0, 255, 0];

    /// Put BGR pixels into a top-down BGRA frame; alpha is set to 255.
    fn bgra_frame(
        width: usize,
        height: usize,
        blocks: &[(usize, usize, usize, usize, [u8; 3])],
    ) -> Vec<u8> {
        let mut frame = vec![0u8; width * height * 4];
        for &(bx, by, bw, bh, bgr) in blocks {
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let i = (y * width + x) * 4;
                    frame[i] = bgr[0];
                    frame[i + 1] = bgr[1];
                    frame[i + 2] = bgr[2];
                    frame[i + 3] = 255;
                }
            }
        }
        frame
    }

    fn small_mask(width: usize, height: usize, points: &[(usize, usize)]) -> Vec<u8> {
        let mut mask = vec![0u8; width * height];
        for &(x, y) in points {
            mask[y * width + x] = 255;
        }
        mask
    }

    #[test]
    fn defaults_match_unibot_config_ini() {
        let s = AimSettings::default();
        assert_eq!(s.lower_color, [58, 210, 80]);
        assert_eq!(s.upper_color, [63, 255, 255]);
        assert_eq!(s.group_close_target_blobs_threshold, (3, 3));
        assert_eq!(s.capture_fov_x, 256);
        assert_eq!(s.capture_fov_y, 256);
        assert_eq!(s.aim_fov_x, 256);
        assert_eq!(s.aim_fov_y, 256);
        assert_eq!(s.aim_height, 0.5);
        assert_eq!(s.speed, 1.0);
        assert_eq!(s.aim_smoothing_factor, 0.0);
        assert_eq!(s.y_speed_multiplier, 1.0);
        assert_eq!(s.screen_center_offset, 0);
        assert_eq!(s.max_loops_per_sec, 60);
        assert_eq!(s.min_loop_time_ms(), 17);

        let r = RecoilSettings::default();
        assert_eq!(r.mode, RecoilMode::Move);
        assert_eq!(r.recoil_x, 0.0);
        assert_eq!(r.recoil_y, 0.0);
        assert_eq!(r.max_offset, 100.0);
        assert_eq!(r.recover, 0.0);
    }

    #[test]
    fn hsv_matches_opencv_bgr_to_hsv() {
        // Expected values obtained from cv2.cvtColor(..., cv2.COLOR_BGR2HSV).
        let cases = [
            ((0, 0, 255), (0, 255, 255)),
            ((0, 255, 0), (60, 255, 255)),
            ((255, 0, 0), (120, 255, 255)),
            ((255, 255, 255), (0, 0, 255)),
            ((0, 0, 0), (0, 0, 0)),
            ((128, 128, 128), (0, 0, 128)),
            ((5, 5, 5), (0, 0, 5)),
            ((80, 240, 80), (60, 170, 240)),
            ((58, 210, 80), (56, 185, 210)),
            ((100, 200, 150), (45, 127, 200)),
            ((20, 255, 20), (60, 235, 255)),
            ((0, 220, 0), (60, 255, 220)),
            ((254, 0, 0), (120, 255, 254)),
        ];
        for ((b, g, r), (h, s, v)) in cases {
            assert_eq!(bgr_to_hsv(b, g, r), Hsv::new(h, s, v), "BGR({b},{g},{r})");
        }
    }

    #[test]
    fn hsv_thresholds_are_inclusive_and_accept_bright_green() {
        let d = AimSettings::default();
        // Pure green is H=60, S=255, V=255; it passes the default 58..63 range.
        let green = bgr_to_hsv(0, 255, 0);
        assert_eq!(green, Hsv::new(60, 255, 255));
        assert!(hsv_in_range(green, d.lower_color, d.upper_color));
        assert!(hsv_in_range(
            bgr_to_hsv(20, 255, 20),
            d.lower_color,
            d.upper_color
        ));
        assert!(hsv_in_range(
            bgr_to_hsv(0, 220, 0),
            d.lower_color,
            d.upper_color
        ));
        // The lower and upper bounds themselves are accepted.
        assert!(hsv_in_range(
            Hsv::new(58, 210, 80),
            d.lower_color,
            d.upper_color
        ));
        assert!(hsv_in_range(
            Hsv::new(63, 255, 255),
            d.lower_color,
            d.upper_color
        ));
        // One step outside either bound is rejected.
        for bad in [
            Hsv::new(57, 255, 255),
            Hsv::new(64, 255, 255),
            Hsv::new(60, 209, 255),
            Hsv::new(60, 255, 79),
        ] {
            assert!(!hsv_in_range(bad, d.lower_color, d.upper_color), "{bad:?}");
        }
        // Saturated-ish light green (S=170) and red/blue are outside the range.
        assert!(!hsv_in_range(
            bgr_to_hsv(80, 240, 80),
            d.lower_color,
            d.upper_color
        ));
        assert!(!hsv_in_range(
            bgr_to_hsv(0, 0, 255),
            d.lower_color,
            d.upper_color
        ));
        assert!(!hsv_in_range(
            bgr_to_hsv(255, 0, 0),
            d.lower_color,
            d.upper_color
        ));
    }

    #[test]
    fn bgra_mask_uses_bgr_byte_order_and_ignores_alpha() {
        // 4x2 frame; only pure green, (20,255,20) and (0,220,0) pass default HSV.
        let frame = bgra_frame(
            4,
            2,
            &[
                (0, 0, 1, 1, GREEN),
                (1, 0, 1, 1, [0, 0, 255]),     // red
                (2, 0, 1, 1, [255, 0, 0]),     // blue
                (3, 0, 1, 1, [255, 255, 255]), // white
                (0, 1, 1, 1, [20, 255, 20]),
                (1, 1, 1, 1, [0, 220, 0]),
                (2, 1, 1, 1, [80, 240, 80]),
                (3, 1, 1, 1, [58, 210, 80]),
            ],
        );
        let d = AimSettings::default();
        let mask = bgra_to_mask(&frame, 4, 2, d.lower_color, d.upper_color);
        assert_eq!(mask, vec![255, 0, 0, 0, 255, 255, 0, 0]);

        // Alpha is not part of cv2.cvtColor(BGR2HSV) and must not affect matching.
        let mut alpha_zero = frame.clone();
        alpha_zero[3] = 0;
        assert_eq!(
            bgra_to_mask(&alpha_zero, 4, 2, d.lower_color, d.upper_color)[0],
            255
        );
    }

    #[test]
    fn dilation_3x3_five_iterations_is_an_11x11_square() {
        let mut mask = vec![0u8; 32 * 24];
        mask[10 * 32 + 10] = 255;
        let d = dilate_mask(&mask, 32, 24, (3, 3), DILATE_ITERATIONS);
        let count = d.iter().filter(|&&v| v != 0).count();
        assert_eq!(count, 121);
        for y in 0..24 {
            for x in 0..32 {
                let expected = (5..=15).contains(&x) && (5..=15).contains(&y);
                assert_eq!(d[y * 32 + x] != 0, expected, "pixel ({x},{y})");
            }
        }
        assert_eq!(
            bounding_rects(&d, 32, 24),
            vec![BoundingRect::new(5, 5, 11, 11)]
        );

        // At the top-left border the 11x11 window is clipped, as in OpenCV.
        let edge = small_mask(32, 24, &[(0, 0)]);
        let d = dilate_mask(&edge, 32, 24, (3, 3), DILATE_ITERATIONS);
        assert_eq!(d.iter().filter(|&&v| v != 0).count(), 36);
        assert_eq!(
            bounding_rects(&d, 32, 24),
            vec![BoundingRect::new(0, 0, 6, 6)]
        );
    }

    #[test]
    fn dilation_glues_close_blobs_but_not_distant_ones() {
        // Each pixel becomes a radius-5 square. Points 10 px apart touch at x=15
        // and merge into one component; points 12 px apart keep a one-column gap.
        let close = small_mask(32, 32, &[(10, 10), (20, 10)]);
        let d = dilate_mask(&close, 32, 32, (3, 3), DILATE_ITERATIONS);
        assert_eq!(
            bounding_rects(&d, 32, 32),
            vec![BoundingRect::new(5, 5, 21, 11)]
        );

        let far = small_mask(32, 32, &[(10, 10), (22, 10)]);
        let d = dilate_mask(&far, 32, 32, (3, 3), DILATE_ITERATIONS);
        assert_eq!(
            bounding_rects(&d, 32, 32),
            vec![
                BoundingRect::new(5, 5, 11, 11),
                BoundingRect::new(17, 5, 11, 11),
            ]
        );
    }

    #[test]
    fn components_are_eight_connected() {
        let diagonal = small_mask(8, 8, &[(2, 2), (3, 3)]);
        assert_eq!(
            bounding_rects(&diagonal, 8, 8),
            vec![BoundingRect::new(2, 2, 2, 2)]
        );
        let separated = small_mask(8, 8, &[(2, 2), (4, 4)]);
        assert_eq!(
            bounding_rects(&separated, 8, 8),
            vec![BoundingRect::new(2, 2, 1, 1), BoundingRect::new(4, 4, 1, 1),]
        );
    }

    #[test]
    fn even_and_rectangular_kernels_match_opencv_anchor() {
        // Expected boxes from cv2.dilate on the same 32x32 single-pixel mask.
        let mask = small_mask(32, 32, &[(10, 10)]);
        let cases = [
            ((2, 2), 5, BoundingRect::new(10, 10, 6, 6), 36),
            ((4, 3), 5, BoundingRect::new(5, 5, 16, 11), 176),
            ((1, 5), 5, BoundingRect::new(10, 0, 1, 21), 21),
            ((3, 3), 1, BoundingRect::new(9, 9, 3, 3), 9),
        ];
        for (kernel, iterations, rect, count) in cases {
            let d = dilate_mask(&mask, 32, 32, kernel, iterations);
            assert_eq!(bounding_rects(&d, 32, 32), vec![rect], "{kernel:?}");
            assert_eq!(d.iter().filter(|&&v| v != 0).count(), count, "{kernel:?}");
        }
        // Degenerate kernel or zero iterations: normalised input, unchanged.
        assert_eq!(dilate_mask(&mask, 32, 32, (0, 3), 5), mask);
        assert_eq!(dilate_mask(&mask, 32, 32, (3, 3), 0), mask);
    }

    #[test]
    fn aim_point_center_and_aim_height() {
        let mut s = AimSettings::default(); // capture 256x256 -> centre (128,128)
        let rect = BoundingRect::new(100, 50, 20, 10);
        assert_eq!(aim_point(rect, &s), Point::new(110, 55));
        assert_eq!(aim_offset(rect, &s), Point::new(-18, -73));
        assert_eq!(
            nearest_target(&[rect], &s).unwrap().distance_sq,
            18 * 18 + 73 * 73
        );

        s.aim_height = 0.0; // bottom edge of the rectangle
        assert_eq!(aim_point(rect, &s), Point::new(110, 60));
        s.aim_height = 1.0; // top edge
        assert_eq!(aim_point(rect, &s), Point::new(110, 50));
        s.aim_height = 1.5; // clamped to the valid 0..=1 range
        assert_eq!(aim_point(rect, &s), Point::new(110, 50));

        // Python int(0 + 5 * 0.5) == 2: fractional y is floored.
        s = AimSettings::default();
        assert_eq!(
            aim_point(BoundingRect::new(0, 0, 2, 5), &s),
            Point::new(1, 2)
        );
        // The FOV centre is capture_fov / 2 with integer division.
        s.capture_fov_x = 65;
        s.capture_fov_y = 33;
        assert_eq!(fov_center(&s), Point::new(32, 16));
    }

    #[test]
    fn two_blobs_nearest_is_selected_end_to_end() {
        let mut s = AimSettings::default();
        s.capture_fov_x = 64;
        s.capture_fov_y = 64;
        s.aim_fov_x = 32;
        s.aim_fov_y = 32;
        // Solid 4x4 green blocks; dilation grows each to a 14x14 box.
        let frame = bgra_frame(64, 64, &[(10, 10, 4, 4, GREEN), (40, 40, 4, 4, GREEN)]);
        let det = detect_target(&frame, 64, 64, &s);
        assert_eq!(
            det.rects,
            vec![
                BoundingRect::new(5, 5, 14, 14),
                BoundingRect::new(35, 35, 14, 14),
            ]
        );
        // Contour A: aim (12,12) -> offset (-20,-20), distance 800.
        // Contour B: aim (42,42) -> offset (10,10), distance 200: nearest.
        let t = det.target.expect("the nearer blob must be the target");
        assert_eq!(t.rect, BoundingRect::new(35, 35, 14, 14));
        assert_eq!(t.aim_point, Point::new(42, 42));
        assert_eq!(t.offset, Point::new(10, 10));
        assert_eq!(t.distance_sq, 200);
        assert_eq!(det.closest, Some(t));
        assert_eq!(det.aim_offset(), Some(Point::new(10, 10)));
    }

    #[test]
    fn aim_fov_is_inclusive_and_cuts_the_target() {
        let mut s = AimSettings::default();
        s.capture_fov_x = 64;
        s.capture_fov_y = 64;
        s.aim_fov_x = 10;
        s.aim_fov_y = 10;
        let frame = bgra_frame(64, 64, &[(10, 10, 4, 4, GREEN), (40, 40, 4, 4, GREEN)]);
        // Nearest offset is (10,10): exactly on both inclusive boundaries.
        let det = detect_target(&frame, 64, 64, &s);
        assert_eq!(det.target.unwrap().offset, Point::new(10, 10));

        s.aim_fov_x = 9;
        let det = detect_target(&frame, 64, 64, &s);
        assert_eq!(det.closest.unwrap().offset, Point::new(10, 10));
        assert!(det.target.is_none(), "x=10 is outside aim_fov_x=9");

        s.aim_fov_x = 10;
        s.aim_fov_y = 9;
        let det = detect_target(&frame, 64, 64, &s);
        assert!(det.target.is_none(), "y=10 is outside aim_fov_y=9");

        // Negative included boundary: aim offset (-10, 0) with aim_fov 10.
        let mut edge = AimSettings::default();
        edge.capture_fov_x = 64;
        edge.capture_fov_y = 64;
        edge.aim_fov_x = 10;
        edge.aim_fov_y = 10;
        let rect = BoundingRect::new(20, 31, 4, 2); // aim (22, 32) -> offset (-10, 0)
        let t = select_target(&[rect], &edge).expect("inclusive negative boundary");
        assert_eq!(t.offset, Point::new(-10, 0));
        edge.aim_fov_x = 9;
        assert!(select_target(&[rect], &edge).is_none());
    }

    #[test]
    fn farther_in_fov_blob_is_selected_when_closest_is_outside_fov() {
        // The FOV is applied before comparing distances: an out-of-FOV blob
        // must not suppress a valid in-FOV target. `nearest_target` (overall
        // nearest) and `Detection::closest` keep their diagnostic meaning.
        let mut s = AimSettings::default();
        s.capture_fov_x = 64;
        s.capture_fov_y = 64;
        s.aim_fov_x = 10;
        s.aim_fov_y = 20;
        s.aim_height = 0.0;
        let near_outside = BoundingRect::new(43, 31, 2, 1); // offset (12, 0), d=144
        let far_inside = BoundingRect::new(30, 47, 2, 1); // offset (-1, 16), d=257
        assert!(within_aim_fov(Point::new(-1, 16), &s));
        assert_eq!(
            nearest_target(&[near_outside, far_inside], &s)
                .unwrap()
                .offset,
            Point::new(12, 0)
        );
        assert_eq!(
            select_target(&[near_outside, far_inside], &s)
                .unwrap()
                .offset,
            Point::new(-1, 16)
        );
    }

    #[test]
    fn aim_controller_smoothing_zero_moves_exactly() {
        let s = AimSettings::default();
        let mut c = AimController::new();
        // Disabled / no target: no move and no state change.
        assert_eq!(c.calculate_aim(false, Some(Point::new(10, 20)), &s), (0, 0));
        assert_eq!(c.calculate_aim(true, None, &s), (0, 0));
        assert_eq!(
            c.calculate_aim_with_recoil(false, None, &s, (0.0, 0.0)),
            (0, 0)
        );
        assert_eq!(c, AimController::new());

        // smoothing=0, speed=1, y_speed_multiplier=1: move == target offset.
        assert_eq!(
            c.calculate_aim(true, Some(Point::new(10, -7)), &s),
            (10, -7)
        );
        assert_eq!(c.previous_x, 10.0);
        assert_eq!(c.previous_y, -7.0);
        assert_eq!(c.calculate_aim(true, Some(Point::new(-3, 4)), &s), (-3, 4));
        assert_eq!(c.previous_x, -3.0);
        assert_eq!(c.previous_y, 4.0);
        assert_eq!(c.remainder_x, 0.0);
        assert_eq!(c.remainder_y, 0.0);

        // Inactive returns (0,0) and keeps previous/remainder for re-engagement.
        let mut d = AimController::new();
        d.apply_move(0.5, 0.0);
        assert_eq!(d.calculate_aim(false, Some(Point::new(10, 10)), &s), (0, 0));
        assert_eq!(d.remainder_x, 0.5);
        assert_eq!(d.calculate_aim(true, None, &s), (0, 0));
        assert_eq!(d.remainder_x, 0.5);
    }

    #[test]
    fn aim_controller_keeps_fractional_remainder() {
        // speed 0.5: target 5 -> 2.5; int() gives 2 and carries 0.5 to next call.
        let mut s = AimSettings::default();
        s.speed = 0.5;
        let mut c = AimController::new();
        assert_eq!(c.calculate_aim(true, Some(Point::new(5, 0)), &s), (2, 0));
        assert_eq!(c.remainder_x, 0.5);
        assert_eq!(c.calculate_aim(true, Some(Point::new(5, 0)), &s), (3, 0));
        assert_eq!(c.remainder_x, 0.0);

        // Negative amounts also truncate toward zero; remainder keeps the sign.
        let mut c = AimController::new();
        assert_eq!(c.calculate_aim(true, Some(Point::new(-5, 0)), &s), (-2, 0));
        assert_eq!(c.remainder_x, -0.5);
        assert_eq!(c.calculate_aim(true, Some(Point::new(-5, 0)), &s), (-3, 0));
        assert_eq!(c.remainder_x, 0.0);

        // A zero move leaves a pending remainder alone (Unibot skips mouse.move).
        let mut c = AimController::new();
        assert_eq!(c.apply_move(0.4, -0.4), (0, 0));
        assert_eq!((c.remainder_x, c.remainder_y), (0.4, -0.4));
        assert_eq!(c.apply_move(0.0, 0.0), (0, 0));
        assert_eq!((c.remainder_x, c.remainder_y), (0.4, -0.4));
        assert_eq!(c.apply_move(0.7, 0.0), (1, 0));
        assert!((c.remainder_x - 0.1).abs() < 1e-12);
        assert_eq!(c.remainder_y, -0.4);
    }

    #[test]
    fn aim_controller_smoothing_formula_speed_and_y_multiplier() {
        // smoothing_factor=1.0 -> k = 1 - 1/1.25 = 0.2.
        let mut s = AimSettings::default();
        s.aim_smoothing_factor = 1.0;
        let mut c = AimController::new();
        assert_eq!(
            c.calculate_aim(true, Some(Point::new(10, -10)), &s),
            (1, -1)
        );
        assert!((c.previous_x - 2.0).abs() < 1e-12);
        assert!((c.previous_y + 2.0).abs() < 1e-12);
        // next: 0.8 * 2 + 0.2 * 10 = 3.6 -> int 3, remainder 0.6
        assert_eq!(
            c.calculate_aim(true, Some(Point::new(10, -10)), &s),
            (4, -4)
        );
        assert!((c.previous_x - 3.6).abs() < 1e-12);
        assert!((c.previous_y + 3.6).abs() < 1e-12);
        assert!((c.remainder_x - 0.6).abs() < 1e-12);
        assert!((c.remainder_y + 0.6).abs() < 1e-12);

        // speed=2, y_speed_multiplier=0.5: x doubles, y keeps its target value.
        let mut s = AimSettings::default();
        s.speed = 2.0;
        s.y_speed_multiplier = 0.5;
        let mut c = AimController::new();
        assert_eq!(c.calculate_aim(true, Some(Point::new(3, -4)), &s), (6, -4));
        // reset clears previous and remainder.
        c.remainder_x = 0.25;
        c.reset();
        assert_eq!(c, AimController::new());
    }

    #[test]
    fn apply_move_caps_at_firmware_limit_without_carrying_whole_counts() {
        let mut c = AimController::new();
        // 2560 px: the host sends the firmware maximum 512 and does not queue
        // 2048 for a catch-up tail. The next frame's target offset already
        // accounts for the movement that was performed.
        assert_eq!(c.apply_move(2560.0, 0.0), (512, 0));
        assert!(c.last_saturated);
        assert_eq!((c.remainder_x, c.remainder_y), (0.0, 0.0));
        // A fresh offset of 2048 is again clamped to 512, without accumulation.
        assert_eq!(c.apply_move(2048.0, 0.0), (512, 0));
        assert!(c.last_saturated);
        assert_eq!(c.remainder_x, 0.0);

        // The fractional part is still carried, including on a clamped axis.
        let mut c = AimController::new();
        assert_eq!(c.apply_move(-2560.75, 16.25), (-512, 16));
        assert!(c.last_saturated);
        assert!((c.remainder_x + 0.75).abs() < 1e-12);
        assert!((c.remainder_y - 0.25).abs() < 1e-12);
        assert_eq!(c.apply_move(0.0, 0.0), (0, 0));
        assert!(!c.last_saturated, "a zero no-op clears the flag");
        assert!(
            (c.remainder_x + 0.75).abs() < 1e-12,
            "fraction is preserved"
        );

        // Exactly 512 is the limit and is not saturation.
        let mut c = AimController::new();
        assert_eq!(c.apply_move(512.0, -512.0), (512, -512));
        assert!(!c.last_saturated);
        // A clamped 1024 is not added to the next fresh target (2048 -> 512).
        assert_eq!(c.apply_move(1024.0, 0.0), (512, 0));
        assert!(c.last_saturated);
        assert_eq!(
            c.calculate_aim(true, Some(Point::new(2048, 0)), &AimSettings::default()),
            (512, 0)
        );
        assert_eq!(c.remainder_x, 0.0);
        assert!(c.last_saturated);

        // Non-finite totals reset the remainder and never saturate.
        let mut c = AimController::new();
        assert_eq!(c.apply_move(f64::NAN, f64::INFINITY), (0, 0));
        assert!(!c.last_saturated);
        assert_eq!((c.remainder_x, c.remainder_y), (0.0, 0.0));
    }

    #[test]
    fn clear_remainder_drops_fraction_but_keeps_previous_position() {
        let mut c = AimController::new();
        c.previous_x = 10.0;
        c.apply_move(0.4, -0.4);
        c.clear_remainder();
        assert_eq!((c.remainder_x, c.remainder_y), (0.0, 0.0));
        assert_eq!(c.previous_x, 10.0);
        assert!(!c.last_saturated);
    }

    #[test]
    fn recoil_move_mode_returns_recoil_only_while_lmb_down() {
        let cfg = RecoilSettings {
            mode: RecoilMode::Move,
            recoil_x: 2.0,
            recoil_y: 4.0,
            ..RecoilSettings::default()
        };
        let mut st = RecoilState::new();
        assert_eq!(st.update(false, true, 0.5, &cfg), (0.0, 0.0));
        assert_eq!(st.update(true, true, 0.0, &cfg), (0.0, 0.0));
        assert_eq!(st.update(true, false, 0.5, &cfg), (0.0, 0.0));
        assert_eq!(st.update(true, true, 0.5, &cfg), (1.0, 2.0));
        assert_eq!(st.offset, 0.0);
    }

    #[test]
    fn recoil_offset_mode_clamps_recovers_and_resets() {
        let cfg = RecoilSettings {
            mode: RecoilMode::Offset,
            recoil_x: 0.0,
            recoil_y: 30.0,
            max_offset: 50.0,
            recover: 10.0,
        };
        let mut st = RecoilState::new();
        assert_eq!(st.update(true, true, 1.0, &cfg), (0.0, 0.0));
        assert_eq!(st.offset, 30.0);
        st.update(true, true, 1.0, &cfg); // 60 clamped to max_offset
        assert_eq!(st.offset, 50.0);
        st.update(true, false, 1.0, &cfg); // recover while LMB is up
        assert_eq!(st.offset, 40.0);
        st.update(true, false, 10.0, &cfg); // recover to at least zero
        assert_eq!(st.offset, 0.0);
        st.update(true, true, 0.5, &cfg);
        assert_eq!(st.offset, 15.0);
        st.offset = 19.9;
        assert_eq!(st.capture_offset(), 19); // int(recoil_offset)

        // A negative recoil rate must not push the capture offset below zero.
        let mut st = RecoilState::new();
        let negative = RecoilSettings {
            mode: RecoilMode::Offset,
            recoil_x: 0.0,
            recoil_y: -30.0,
            max_offset: 50.0,
            recover: 0.0,
        };
        assert_eq!(st.update(true, true, 1.0, &negative), (0.0, 0.0));
        assert_eq!(st.offset, 0.0);
        // Recovery is clamped to max_offset as well (offset 80 -> 50, not 70).
        st.offset = 80.0;
        st.update(true, false, 1.0, &cfg);
        assert_eq!(st.offset, 50.0);

        // Inactive and dt == 0 both reset the offset.
        st.offset = 15.0;
        assert_eq!(st.update(false, true, 1.0, &cfg), (0.0, 0.0));
        assert_eq!(st.offset, 0.0);
        st.offset = 15.0;
        assert_eq!(st.update(true, true, 0.0, &cfg), (0.0, 0.0));
        assert_eq!(st.offset, 0.0);
    }

    #[test]
    fn recoil_move_is_added_before_remainder_rounding() {
        let s = AimSettings::default();
        let mut c = AimController::new();
        // Aim is inactive, but recoil is enabled: 0.5 + 0.5 = 1 over two frames.
        assert_eq!(
            c.calculate_aim_with_recoil(false, None, &s, (0.5, 0.0)),
            (0, 0)
        );
        assert_eq!(c.remainder_x, 0.5);
        assert_eq!(
            c.calculate_aim_with_recoil(false, None, &s, (0.5, 0.0)),
            (1, 0)
        );
        assert_eq!(c.remainder_x, 0.0);

        // With aim active, recoil is added to the smoothed target before int().
        let mut c = AimController::new();
        assert_eq!(
            c.calculate_aim_with_recoil(true, Some(Point::new(2, 3)), &s, (0.25, -0.25)),
            (2, 2)
        );
        assert!((c.remainder_x - 0.25).abs() < 1e-12);
        assert!((c.remainder_y - 0.75).abs() < 1e-12);
    }

    #[test]
    fn short_and_empty_buffers_are_safe_and_produce_no_target() {
        let s = AimSettings::default();
        assert_eq!(detect_target(&[], 0, 0, &s), Detection::default());
        assert_eq!(detect_target(&[0u8; 15], 2, 2, &s), Detection::default());
        assert_eq!(
            bgra_to_mask(&[], 64, 64, s.lower_color, s.upper_color),
            Vec::<u8>::new()
        );
        assert_eq!(dilate_mask(&[], 0, 0, (3, 3), 5), Vec::<u8>::new());
        assert!(bounding_rects(&[], 0, 0).is_empty());
        assert!(bounding_rects(&[1, 1, 1], 4, 1).is_empty());
        // A correct all-black frame is processed normally and yields no target.
        let det = detect_target(&vec![0u8; 16], 2, 2, &s);
        assert!(det.rects.is_empty());
        assert!(det.closest.is_none());
        assert!(det.target.is_none());
    }

    #[test]
    fn default_settings_detect_a_256x256_green_blob() {
        let s = AimSettings::default();
        let frame = bgra_frame(256, 256, &[(150, 100, 4, 4, GREEN), (50, 50, 4, 4, GREEN)]);
        let det = detect_target(&frame, 256, 256, &s);
        let t = det
            .target
            .expect("nearest blob is inside the 256x256 aim FOV");
        // (150..=153, 100..=103) dilated by 5 -> rect (145,95,14,14);
        // aim (152,102), centre (128,128) -> offset (24,-26).
        assert_eq!(t.rect, BoundingRect::new(145, 95, 14, 14));
        assert_eq!(t.aim_point, Point::new(152, 102));
        assert_eq!(t.offset, Point::new(24, -26));
        assert_eq!(t.distance_sq, 24 * 24 + 26 * 26);
        assert_eq!(det.rects.len(), 2);
    }

    #[test]
    fn target_center_uses_actual_frame_size_not_requested_capture_size() {
        // Requested 1024x1024, but the display clips the capture to 1366x768
        // (`screen::zone_in_rect`): the real centre is (683, 384), not (512, 512).
        let mut s = AimSettings::default();
        s.capture_fov_x = 1024;
        s.capture_fov_y = 1024;
        s.aim_fov_x = 32;
        s.aim_fov_y = 32;
        let frame = bgra_frame(
            1366,
            768,
            &[(690, 390, 4, 4, GREEN), (510, 510, 4, 4, GREEN)],
        );
        let det = detect_target(&frame, 1366, 768, &s);
        let t = det
            .target
            .expect("the blob near the actual centre must be selected");
        // Blob A dilated: rect (685,385,14,14), aim (692,392), offset (9,8).
        assert_eq!(t.rect, BoundingRect::new(685, 385, 14, 14));
        assert_eq!(t.aim_point, Point::new(692, 392));
        assert_eq!(t.offset, Point::new(9, 8));
        assert_eq!(t.distance_sq, 9 * 9 + 8 * 8);
        assert_eq!(det.closest.unwrap().rect, t.rect);
        // The legacy settings-centre API would pick blob B around (512,512):
        // detection must not. Public APIs keep their old semantics.
        assert_eq!(fov_center(&s), Point::new(512, 512));
        let legacy = nearest_target(&det.rects, &s).expect("legacy nearest");
        assert_eq!(legacy.rect, BoundingRect::new(505, 505, 14, 14));
        assert_eq!(legacy.offset, Point::new(0, 0));
        // Blob B is outside the 32 px aim FOV around the actual centre.
        assert!(!within_aim_fov(Point::new(-171, 128), &s));
        // The same applies to the mask entry point.
        let mut mask = vec![0u8; 1366 * 768];
        for y in 390..394 {
            for x in 690..694 {
                mask[y * 1366 + x] = 255;
            }
        }
        let from_mask = detect_target_from_mask(&mask, 1366, 768, &s);
        assert_eq!(from_mask.target.unwrap().offset, Point::new(9, 8));
    }

    #[test]
    fn screen_capture_offset_matches_unibot_geometry() {
        let mut s = AimSettings::default();
        s.screen_center_offset = 25;
        // ScreenCapture offsets are relative to the display centre; Unibot
        // subtracts screen_center_offset and recoil_offset from the screen centre.
        assert_eq!(s.screen_capture_offset(0), (0, -25));
        assert_eq!(s.screen_capture_offset(10), (0, -35));
        assert_eq!(AimSettings::default().screen_capture_offset(7), (0, -7));
        s.screen_center_offset = -25;
        assert_eq!(s.screen_capture_offset(0), (0, 25));
    }
}
