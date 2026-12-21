//! Read-only view of the mouse reports received by the board, plus the passive
//! direct-USB button test. Port of \`core/mouse_check.py\`.
//!
//! Nothing in this module arms the controller, captures the screen or injects
//! input: it only asks for status snapshots and listens to Windows Raw Input.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::Config;
use crate::diagnostics::{board_health_rows, print_rows, Row};
use crate::mouse_bench::{direct_mice, select_direct_mouse, RawMouseWindow};

/// Mouse button bits as reported by the firmware's physical button mask.
pub const BUTTONS: [(u16, &str); 5] = [
    (1, "Left"),
    (2, "Right"),
    (4, "Middle"),
    (8, "Back"),
    (16, "Forward"),
];
/// All five standard buttons.
pub const BUTTON_MASK: u16 = 31;
/// Guided physical test steps: five buttons, wheel up, wheel down.
pub const STEPS: [(&str, i32); 7] = [
    ("Left button", 1),
    ("Right button", 2),
    ("Middle button", 4),
    ("Back button", 8),
    ("Forward button", 16),
    ("Wheel up", 1),
    ("Wheel down", -1),
];
/// Windows Raw Input button flag pairs: (down, up) for each standard button.
pub const WINDOWS_BUTTON_FLAGS: [(u16, u16); 5] = [
    (0x001, 0x002),
    (0x004, 0x008),
    (0x010, 0x020),
    (0x040, 0x080),
    (0x100, 0x200),
];
pub const LONG_HOLD_S: f64 = 5.0;
pub const QUICK_PAIR_MS: u32 = 80;
pub const STATUS_GAP_S: f64 = 1.0;

fn row(label: &str, message: impl Into<String>, tone: Option<&'static str>) -> Row {
    (label.to_string(), message.into(), tone)
}

fn vb(board: &Value, key: &str) -> Option<bool> {
    board.get(key).and_then(Value::as_bool)
}

fn vu(board: &Value, key: &str) -> Option<u64> {
    board.get(key).and_then(Value::as_u64)
}

fn vi(board: &Value, key: &str) -> Option<i64> {
    board.get(key).and_then(Value::as_i64)
}

/// Render a button mask as \`Left, Back\` (or \`None\`).
pub fn buttons(mask: u16) -> String {
    let names: Vec<&str> = BUTTONS
        .iter()
        .filter(|(bit, _)| mask & *bit != 0)
        .map(|(_, name)| *name)
        .collect();
    if names.is_empty() {
        "None".to_string()
    } else {
        names.join(", ")
    }
}

/// The coverage row shared by the guided steps and the direct button test.
pub fn coverage_row(completed: u16) -> Row {
    let remaining = BUTTON_MASK & !completed;
    if remaining != 0 {
        row("Press and release", buttons(remaining), Some("muted"))
    } else {
        row("Button cycles", "All five observed", Some("good"))
    }
}

/// Explain why \`connect()\` failed, using the list of matching HID interfaces.
pub fn board_connect_issue(interfaces: &[String]) -> &'static str {
    if !interfaces.is_empty() {
        "The configured USB identity is present, but its controller interface could not be opened. Check the profile."
    } else {
        "The configured controller was not found. Check the board connection and USB profile."
    }
}

/// Explain a failed handshake from its JSON report.
pub fn board_handshake_issue(info: &Value) -> &'static str {
    if info.get("key_match").and_then(Value::as_bool) == Some(false) {
        "The controller key does not match the current profile."
    } else if info.get("proto").is_some_and(|value| !value.is_null()) {
        "The controller responded with an incompatible protocol. Check its firmware version."
    } else {
        "The controller interface opened, but the firmware did not answer the handshake."
    }
}

/// Human status for the USB Host Shield tiers present in the stats snapshot.
pub fn board_state(board: &Value) -> (&'static str, &'static str) {
    if !board.get("usb_host_ready").is_some() {
        return (
            "Board link confirmed; Host status requires newer telemetry",
            "muted",
        );
    }
    if vb(board, "usb_host_ready") != Some(true) {
        return ("USB Host Shield initialization failed", "warn");
    }
    if vb(board, "usb_host_running") != Some(true) {
        return ("USB Host Shield is ready; USB bus is not running", "warn");
    }
    if vb(board, "mouse_ready") != Some(true) {
        return ("USB Host bus is active; a mouse is not ready", "warn");
    }
    ("USB Host Shield and physical mouse are connected", "good")
}

/// Guided seven-step physical test: five buttons, then both wheel directions.
#[derive(Debug, Clone, Default)]
pub struct MouseSteps {
    pub completed: Vec<bool>,
    released: bool,
    wheel_count: Option<u32>,
    hint: String,
}

impl MouseSteps {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn restart(&mut self) {
        self.completed.clear();
        self.clear_baseline();
        self.hint.clear();
    }

    pub fn clear_baseline(&mut self) {
        self.released = false;
        self.wheel_count = None;
    }

    fn advance(&mut self, passed: bool) {
        if self.completed.len() < STEPS.len() {
            self.completed.push(passed);
            self.released = false;
            self.hint.clear();
        }
    }

    pub fn skip(&mut self) {
        self.advance(false);
        self.clear_baseline();
    }

    /// Feed one status snapshot. Buttons need a fresh release before a press
    /// counts; wheel steps need a new, matching wheel event.
    pub fn update(&mut self, board: &Value) {
        let step = self.completed.len();
        if step >= STEPS.len() || board.get("physical_buttons").is_none() {
            return;
        }
        let wheel_count = vu(board, "wheel_events").unwrap_or(0) as u32;
        let previous_wheel = self.wheel_count.replace(wheel_count);
        if vb(board, "mouse_ready") != Some(true) {
            self.clear_baseline();
            return;
        }
        if vb(board, "physical_recent") != Some(true) {
            return;
        }
        let action = STEPS[step].1;
        if step < BUTTONS.len() {
            let bit = action as u16;
            let held = vu(board, "physical_buttons").unwrap_or(0) as u16;
            if held & bit == 0 {
                self.released = true;
            } else if self.released {
                self.advance(true);
            }
        } else if let Some(previous) = previous_wheel {
            if wheel_count > previous {
                let last = vi(board, "last_wheel").unwrap_or(0);
                if last * action as i64 > 0 {
                    self.advance(true);
                } else {
                    self.hint = "The latest wheel report has the opposite direction.".to_string();
                }
                return;
            }
            if wheel_count == 65535 {
                self.hint =
                    "The board wheel counter is full. This step cannot be verified in this session."
                        .to_string();
            }
        }
    }

    /// Rows for the current guided step. \`confirmed\` is the button mask whose
    /// complete release cycle was actually seen by the board button health.
    pub fn rows(&self, confirmed: Option<u16>) -> Vec<Row> {
        let passed = self.completed.iter().filter(|&&value| value).count();
        let skipped = self.completed.len() - passed;
        let mut items = vec![row(
            "Steps passed",
            format!("{passed}/{} · skipped {skipped}", STEPS.len()),
            None,
        )];
        let step = self.completed.len();
        if step == STEPS.len() {
            let invalid_confirmation = confirmed.is_some() && confirmed != Some(BUTTON_MASK);
            if skipped > 0 || invalid_confirmation {
                items.push(row("Physical test", "Incomplete", Some("warn")));
            } else {
                items.push(row("Physical test", "Complete", Some("good")));
            }
            return items;
        }
        let action = STEPS[step].0;
        let advice = if step < BUTTONS.len() {
            "Release, then press and hold until confirmed"
        } else {
            "Scroll one step"
        };
        items.push(row(
            &format!("Step {}", step + 1),
            format!("{action} · {advice}"),
            Some("brand"),
        ));
        if !self.hint.is_empty() {
            items.push(row("Test note", self.hint.clone(), Some("warn")));
        }
        items
    }
}

/// Session-only physical button coverage built from fresh board snapshots.
#[derive(Debug, Clone, Default)]
pub struct BoardButtonHealth {
    mask: u16,
    baseline: bool,
    pending: u16,
    pub completed: u16,
    since: BTreeMap<u16, f64>,
    unverified: Option<(u16, String)>,
}

impl BoardButtonHealth {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn interrupt(&mut self, reason: &str) {
        if self.mask != 0 {
            self.unverified = Some((self.mask, reason.to_string()));
        }
        self.mask = 0;
        self.baseline = false;
        self.pending = 0;
        self.completed = 0;
        self.since.clear();
    }

    pub fn update(&mut self, now: f64, board: &Value) {
        if vb(board, "mouse_ready") != Some(true) {
            self.interrupt("mouse disconnected");
            return;
        }
        if vb(board, "physical_recent") != Some(true) {
            self.since.clear();
            return;
        }
        // buttons_seen is cumulative since boot. A session needs a fresh
        // released -> held -> released sequence for each physical button.
        let mask = (vu(board, "physical_buttons").unwrap_or(0) as u16) & BUTTON_MASK;
        if self.baseline {
            self.completed |= self.pending & !mask;
            self.pending |= mask & !self.mask;
            self.pending &= mask;
        }
        self.baseline = true;
        self.mask = mask;
        self.since = BUTTONS
            .iter()
            .filter(|(bit, _)| mask & *bit != 0)
            .map(|(bit, _)| (*bit, *self.since.get(bit).unwrap_or(&now)))
            .collect();
    }

    pub fn rows(&self, now: f64, disconnected: bool, fresh: bool) -> Vec<Row> {
        let mut items = Vec::new();
        let unverified: Option<(u16, &str)> = if disconnected && self.mask != 0 {
            Some((self.mask, "board status replies stopped"))
        } else {
            self.unverified
                .as_ref()
                .map(|(mask, reason)| (*mask, reason.as_str()))
        };
        if let Some((mask, reason)) = unverified {
            items.push(row(
                "Last release check",
                format!("{} · release not seen before {reason}", buttons(mask)),
                Some("warn"),
            ));
        }
        if !disconnected && fresh {
            let holds: Vec<String> = BUTTONS
                .iter()
                .filter_map(|(bit, name)| {
                    self.since
                        .get(bit)
                        .filter(|&&at| now - at >= LONG_HOLD_S)
                        .map(|&at| format!("{name} {:.1} s", now - at))
                })
                .collect();
            if !holds.is_empty() {
                items.push(row(
                    "Long hold",
                    format!("{} · release the button to check", holds.join(", ")),
                    Some("warn"),
                ));
            }
        } else if !disconnected && self.mask != 0 {
            items.push(row(
                "Live button check",
                "Held in last fresh report · move mouse to verify release",
                Some("muted"),
            ));
        }
        items
    }
}

/// Passive observation of the board's mouse telemetry (used by diagnostics).
#[derive(Debug, Default)]
pub struct MouseObservation {
    board: Option<Value>,
    last_at: Option<f64>,
    rate: Option<f64>,
    dropped: u64,
    steps: Option<MouseSteps>,
    button_health: BoardButtonHealth,
}

impl MouseObservation {
    pub fn new(guided: bool) -> Self {
        Self {
            board: None,
            last_at: None,
            rate: None,
            dropped: 0,
            steps: if guided {
                Some(MouseSteps::new())
            } else {
                None
            },
            button_health: BoardButtonHealth::new(),
        }
    }

    pub fn skip_step(&mut self) {
        if let Some(steps) = self.steps.as_mut() {
            steps.skip();
        }
    }

    pub fn restart_steps(&mut self) {
        if let Some(steps) = self.steps.as_mut() {
            steps.restart();
        }
        self.button_health = BoardButtonHealth::new();
    }

    /// Close any open hold without inventing a release. \`reason\` is shown in
    /// the "Last release check" row.
    pub fn finish(&mut self, reason: &str) {
        let reason = if reason.is_empty() {
            "observation ended"
        } else {
            reason
        };
        self.button_health.interrupt(reason);
    }

    pub fn update(&mut self, now: f64, board: &Value) {
        let previous = self.board.clone();
        let elapsed = self.last_at.map(|last| now - last);
        self.rate = None;
        let window_ok = matches!(elapsed, Some(value) if value > 0.0 && value <= STATUS_GAP_S);
        if window_ok {
            if let Some(prev) = previous.as_ref() {
                let elapsed = elapsed.unwrap_or(0.0);
                let count = (vu(board, "reports").unwrap_or(0) as u16)
                    .wrapping_sub(vu(prev, "reports").unwrap_or(0) as u16);
                let losses = (vu(board, "dropped").unwrap_or(0) as u16)
                    .wrapping_sub(vu(prev, "dropped").unwrap_or(0) as u16);
                if count as f64 <= 10000.0 * elapsed {
                    self.rate = Some(count as f64 / elapsed);
                }
                if losses as f64 <= 10000.0 * elapsed {
                    self.dropped += losses as u64;
                }
            }
        }
        let interrupted = previous.is_some() && !window_ok;
        let disconnected = previous.as_ref().is_some_and(|prev| {
            ["mouse_disconnects", "usb_disconnects"].iter().any(|name| {
                let left = prev.get(*name).unwrap_or(&Value::Null);
                let right = board.get(*name).unwrap_or(&Value::Null);
                left != right
            })
        });
        self.board = Some(board.clone());
        self.last_at = Some(now);
        if disconnected {
            self.button_health.interrupt("USB connection changed");
        } else if interrupted {
            self.button_health
                .interrupt("board status resumed after a gap");
        }
        if board.get("physical_buttons").is_some() {
            self.button_health.update(now, board);
        } else {
            self.button_health
                .interrupt("button telemetry became unavailable");
        }
        if let Some(steps) = self.steps.as_mut() {
            if interrupted || disconnected {
                steps.clear_baseline();
            }
            steps.update(board);
        }
    }

    pub fn rows(&self, now: f64) -> Vec<Row> {
        let mut items = vec![row(
            "Mode",
            "Only status requests · automatic input is disabled in this session",
            Some("good"),
        )];
        let board = match self.board.as_ref() {
            Some(board) if self.last_at.is_some_and(|last| now - last <= STATUS_GAP_S) => board,
            other => {
                items.push(row("Status", "Waiting for board data", Some("warn")));
                if other.is_some() {
                    items.push(row("Board link", "Status replies stopped", Some("warn")));
                }
                items.extend(self.button_health.rows(now, true, true));
                return items;
            }
        };
        let (status, tone) = board_state(board);
        items.push(row("Connection", status, Some(tone)));
        let rate = match self.rate {
            Some(rate) => format!("{rate:.0}/s"),
            None => "—".to_string(),
        };
        let size = match vu(board, "mouse_len") {
            Some(length) if length != 0 => length.to_string(),
            _ => "—".to_string(),
        };
        items.push(row("Reports", format!("{rate} · size {size} bytes"), None));
        items.push(row(
            "Dropped",
            format!(
                "{} during this check · {} from board",
                self.dropped,
                vu(board, "dropped").unwrap_or(0)
            ),
            None,
        ));
        if board.get("physical_buttons").is_none() {
            items.push(row(
                "Details",
                "Update board firmware for button and wheel telemetry",
                Some("warn"),
            ));
            items.push(row(
                "Click timing",
                "Use the direct USB button test for Windows event intervals",
                Some("muted"),
            ));
            return items;
        }
        let fresh =
            vb(board, "mouse_ready") == Some(true) && vb(board, "physical_recent") == Some(true);
        items.push(row(
            if fresh {
                "Buttons held"
            } else {
                "Stale button mask"
            },
            buttons(vu(board, "physical_buttons").unwrap_or(0) as u16),
            if fresh { None } else { Some("muted") },
        ));
        items.push(row(
            "Buttons seen",
            buttons(vu(board, "buttons_seen").unwrap_or(0) as u16),
            None,
        ));
        if vb(board, "mouse_ready") == Some(true) {
            items.push(coverage_row(self.button_health.completed));
        }
        items.push(row(
            "Wheel",
            format!(
                "last {:+} · {} events since boot",
                vi(board, "last_wheel").unwrap_or(0),
                vu(board, "wheel_events").unwrap_or(0)
            ),
            None,
        ));
        if vb(board, "physical_recent") != Some(true) {
            items.push(row(
                "Input",
                "Waiting for a fresh physical report",
                Some("muted"),
            ));
        }
        if let Some(steps) = self.steps.as_ref() {
            items.extend(steps.rows(Some(self.button_health.completed)));
        }
        items.extend(
            self.button_health
                .rows(self.last_at.unwrap_or(now), false, fresh),
        );
        items.push(row(
            "Click timing",
            "Board snapshots can miss clicks · use the direct USB button test",
            Some("muted"),
        ));
        items.extend(board_health_rows(board));
        items
    }
}

/// Timing statistics for one physical button in the direct USB test.
#[derive(Debug, Clone)]
pub struct ButtonTiming {
    pub pressed_at: Option<f64>,
    pub last_down_ms: Option<u32>,
    pub presses: u32,
    pub quick_pairs: u32,
    pub repeated_down: u32,
    pub first_event: bool,
    pub unmatched_up: u32,
    pub last_interval_ms: Option<u32>,
    pub last_quick_ms: Option<u32>,
}

impl Default for ButtonTiming {
    fn default() -> Self {
        Self {
            pressed_at: None,
            last_down_ms: None,
            presses: 0,
            quick_pairs: 0,
            repeated_down: 0,
            first_event: true,
            unmatched_up: 0,
            last_interval_ms: None,
            last_quick_ms: None,
        }
    }
}

/// Per-button press/hold/quick-pair state derived from Windows Raw Input flags.
#[derive(Debug, Clone)]
pub struct DirectButtonTiming {
    pub buttons: BTreeMap<u16, ButtonTiming>,
    pub completed: u16,
    pub leading_up: u16,
    pub unverified: u16,
    pub ambiguous: u32,
}

impl Default for DirectButtonTiming {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectButtonTiming {
    pub fn new() -> Self {
        let mut buttons = BTreeMap::new();
        for (bit, _) in BUTTONS {
            buttons.insert(bit, ButtonTiming::default());
        }
        Self {
            buttons,
            completed: 0,
            leading_up: 0,
            unverified: 0,
            ambiguous: 0,
        }
    }

    pub fn interrupt(&mut self) {
        for (bit, item) in self.buttons.iter_mut() {
            if item.pressed_at.is_some() {
                self.unverified |= *bit;
            }
            item.pressed_at = None;
            item.last_down_ms = None;
            item.first_event = true;
        }
    }

    /// Feed one Raw Input transition. \`message_ms\` is the Windows queued
    /// timestamp (\`MSG.time\`), which wraps at 32 bits.
    pub fn update(&mut self, now: f64, message_ms: u32, flags: Option<u16>) {
        let flags = match flags {
            Some(flags) => flags,
            None => {
                self.interrupt();
                return;
            }
        };
        for ((bit, item), (down_flag, up_flag)) in
            self.buttons.iter_mut().zip(WINDOWS_BUTTON_FLAGS.iter())
        {
            let down = flags & down_flag != 0;
            let up = flags & up_flag != 0;
            if !(down || up) {
                continue;
            }
            let first = item.first_event;
            item.first_event = false;
            if down && up {
                self.ambiguous += 1;
                if item.pressed_at.is_some() {
                    self.unverified |= *bit;
                }
                item.pressed_at = None;
                item.last_down_ms = None;
            } else if up {
                if item.pressed_at.is_some() {
                    self.completed |= *bit;
                } else if first {
                    // The press may predate this measurement or a polling gap.
                    self.leading_up |= *bit;
                } else {
                    item.unmatched_up += 1;
                    item.last_down_ms = None;
                }
                item.pressed_at = None;
            } else if down {
                if item.pressed_at.is_some() {
                    item.repeated_down += 1;
                    continue;
                }
                if let Some(last) = item.last_down_ms {
                    let interval = message_ms.wrapping_sub(last);
                    item.last_interval_ms = Some(interval);
                    if interval <= QUICK_PAIR_MS {
                        item.quick_pairs += 1;
                        item.last_quick_ms = Some(interval);
                    }
                }
                item.pressed_at = Some(now);
                item.last_down_ms = Some(message_ms);
                item.presses += 1;
            }
        }
    }

    pub fn rows(&self, now: f64) -> Vec<Row> {
        let mut items = vec![coverage_row(self.completed)];
        if self.leading_up != 0 {
            items.push(row(
                "Initial release",
                format!("{} · press not observed", buttons(self.leading_up)),
                Some("muted"),
            ));
        }
        for (bit, name) in BUTTONS {
            let Some(item) = self.buttons.get(&bit) else {
                continue;
            };
            let elapsed = item.pressed_at.map(|at| now - at);
            let mut text = format!(
                "{} presses · {} quick pairs",
                item.presses, item.quick_pairs
            );
            if let Some(quick) = item.last_quick_ms {
                text.push_str(&format!(" · last quick {quick} ms"));
            } else if let Some(interval) = item.last_interval_ms {
                text.push_str(&format!(" · last interval {interval} ms"));
            }
            if item.repeated_down != 0 {
                text.push_str(&format!(
                    " · {} repeats without release",
                    item.repeated_down
                ));
            }
            if item.unmatched_up != 0 {
                text.push_str(&format!(" · {} releases without press", item.unmatched_up));
            }
            if let Some(elapsed) = elapsed {
                text.push_str(&format!(" · held {elapsed:.1} s"));
            }
            let warn = item.quick_pairs != 0
                || item.repeated_down != 0
                || item.unmatched_up != 0
                || elapsed.is_some_and(|value| value >= LONG_HOLD_S);
            items.push(row(name, text, if warn { Some("warn") } else { None }));
        }
        if self.unverified != 0 {
            items.push(row(
                "Release check",
                format!(
                    "{} · release not seen before an interruption",
                    buttons(self.unverified)
                ),
                Some("warn"),
            ));
        }
        if self.ambiguous != 0 {
            items.push(row(
                "Ambiguous packets",
                format!(
                    "{} simultaneous down and up markers omitted",
                    self.ambiguous
                ),
                Some("muted"),
            ));
        }
        items
    }
}

/// Monotonic seconds shared by the passive measurement loops.
pub(crate) fn monotonic_seconds() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

const WATCH_KEYS: [(i32, char); 4] = [(0x44, 'd'), (0x53, 's'), (0x52, 'r'), (0x1B, '\x1b')];

/// Edge-triggered physical key watcher. Physical virtual-key codes cover both
/// Latin and Cyrillic layouts (D/в, S/ы, R/к, Esc).
struct KeyWatcher {
    down: [bool; 4],
}

impl KeyWatcher {
    fn new() -> Self {
        Self { down: [false; 4] }
    }

    fn poll(&mut self) -> Option<char> {
        let mut hit = None;
        for (index, (vk, ch)) in WATCH_KEYS.iter().enumerate() {
            let is_down = unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(*vk) as u16
                    & 0x8000
                    != 0
            };
            let was_down = self.down[index];
            self.down[index] = is_down;
            if is_down && !was_down && hit.is_none() {
                hit = Some(*ch);
            }
        }
        hit
    }
}

/// Direct USB mouse name list in the same order as the direct benchmark.
pub fn direct_button_devices(cfg: &Config) -> Result<Vec<String>, String> {
    Ok(direct_mice(Some(cfg))?
        .into_iter()
        .map(|item| item.name)
        .collect())
}

/// Observe button transitions from one direct USB mouse without generating any
/// input. The callback comes from the Raw Input window.
pub struct DirectButtonTest {
    pub name: String,
    pub timing: Rc<RefCell<DirectButtonTiming>>,
    last_poll: f64,
    window: RawMouseWindow,
    clock: Rc<dyn Fn() -> f64>,
}

impl DirectButtonTest {
    pub fn new(
        cfg: &Config,
        device: Option<i32>,
        expected_name: Option<&str>,
    ) -> Result<Self, String> {
        let devices = direct_mice(Some(cfg))?;
        let mouse = select_direct_mouse(&devices, device)?.clone();
        if let Some(expected) = expected_name {
            if mouse.name != expected {
                return Err(
                    "The direct USB mouse list changed. Select the device again.".to_string(),
                );
            }
        }
        let timing = Rc::new(RefCell::new(DirectButtonTiming::new()));
        let clock: Rc<dyn Fn() -> f64> = Rc::new(monotonic_seconds);
        let callback_timing = Rc::clone(&timing);
        let callback_clock = Rc::clone(&clock);
        let window = RawMouseWindow::new(
            &mouse,
            Some(Box::new(move |message_ms, flags| {
                callback_timing
                    .borrow_mut()
                    .update(callback_clock(), message_ms, flags);
            })),
        )?;
        let last_poll = clock();
        Ok(Self {
            name: mouse.name,
            timing,
            last_poll,
            window,
            clock,
        })
    }

    #[allow(dead_code)]
    fn with_parts(
        name: String,
        timing: Rc<RefCell<DirectButtonTiming>>,
        window: RawMouseWindow,
        clock: Rc<dyn Fn() -> f64>,
        last_poll: f64,
    ) -> Self {
        Self {
            name,
            timing,
            last_poll,
            window,
            clock,
        }
    }

    pub fn poll(&mut self, timeout: f64) -> bool {
        let now = (self.clock)();
        if now - self.last_poll > STATUS_GAP_S {
            self.timing.borrow_mut().interrupt();
        }
        self.last_poll = now;
        let _ = self.window.poll(timeout);
        if self.window.removed() {
            self.timing.borrow_mut().interrupt();
            return false;
        }
        true
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut items = vec![
            row("Direct USB", self.name.clone(), Some("brand")),
            row("Instructions", "Release all buttons first, then press one at a time.", Some("muted")),
            row(
                "Quick pairs",
                format!("Same button pressed twice within {QUICK_PAIR_MS} ms · verify one deliberate press"),
                Some("muted"),
            ),
            row(
                "Long holds",
                format!("Hold warning begins after {LONG_HOLD_S} s · release the button to check"),
                Some("muted"),
            ),
        ];
        items.extend(self.timing.borrow().rows((self.clock)()));
        items
    }

    /// Close any open hold without inventing a release.
    pub fn finish(&mut self) {
        self.timing.borrow_mut().interrupt();
    }

    pub fn close(&mut self) {
        self.window.close();
    }
}

/// Run the direct USB button test loop. \`interactive\` is true when a console
/// is attached (D/в/Esc exits; otherwise the test runs for \`seconds\` or 3 s).
pub fn run_direct_button_test_loop(
    test: &mut DirectButtonTest,
    seconds: Option<f64>,
    interactive: bool,
) -> i32 {
    let now = monotonic_seconds();
    let deadline = match seconds {
        Some(value) => Some(now + value),
        None => {
            if interactive {
                None
            } else {
                Some(now + 3.0)
            }
        }
    };
    let mut draw_at = 0.0_f64;
    let mut keys = KeyWatcher::new();
    let mut disconnected = false;
    loop {
        let now = monotonic_seconds();
        if deadline.is_some_and(|value| now >= value) {
            break;
        }
        if interactive {
            if let Some(key) = keys.poll() {
                if key == 'd' || key == '\x1b' {
                    break;
                }
            }
        }
        if !test.poll(0.05) {
            disconnected = true;
            break;
        }
        if now >= draw_at {
            let rows = test.rows();
            if interactive {
                println!("Direct USB button test");
                println!("[D] Back  [Esc] Back");
            }
            print_rows(&rows);
            draw_at = now + 1.0;
        }
    }
    test.finish();
    if disconnected {
        print_rows(&test.rows());
        eprintln!("The selected USB mouse disconnected.");
        return 2;
    }
    print_rows(&test.rows());
    0
}

/// Measure physical button holds and quick pairs on a direct USB mouse.
pub fn run_direct_button_test(cfg: &Config, seconds: Option<f64>, device: Option<i32>) -> i32 {
    let mut test = match DirectButtonTest::new(cfg, device, None) {
        Ok(test) => test,
        Err(error) => {
            eprintln!("Direct USB mouse test unavailable. {error}");
            return 2;
        }
    };
    let interactive = std::io::stdin().is_terminal();
    let result = run_direct_button_test_loop(&mut test, seconds, interactive);
    test.close();
    result
}

/// Minimal link interface used by the passive mouse checks. It mirrors the
/// subset of \`RawHidLink\` these flows use, so tests can supply a synthetic
/// board without any HID device.
pub trait BoardLink {
    fn connect(&mut self) -> bool;
    fn list_interfaces(&self) -> Vec<String>;
    fn handshake(&mut self) -> Value;
    fn poll_stats(&mut self, request: bool) -> Option<Value>;
    fn stats_timeout_count(&self) -> usize;
    fn close(&mut self);
}

impl BoardLink for crate::hidlink::RawHidLink {
    fn connect(&mut self) -> bool {
        crate::hidlink::RawHidLink::connect(self)
    }

    fn list_interfaces(&self) -> Vec<String> {
        crate::hidlink::RawHidLink::list_interfaces(self)
            .into_iter()
            .map(|item| item.path)
            .collect()
    }

    fn handshake(&mut self) -> Value {
        crate::hidlink::RawHidLink::handshake(self).to_json()
    }

    fn poll_stats(&mut self, request: bool) -> Option<Value> {
        crate::hidlink::RawHidLink::poll_stats(self, request).map(|stats| stats.to_json())
    }

    fn stats_timeout_count(&self) -> usize {
        crate::hidlink::RawHidLink::stats_timeout_count(self)
    }

    fn close(&mut self) {
        crate::hidlink::RawHidLink::close(self)
    }
}

/// Poll status without arming, capturing the screen or sending mouse input.
/// \`interactive\` enables the keyboard shortcuts; tests pass false.
pub fn run_mouse_check_with(
    link: &mut dyn BoardLink,
    seconds: Option<f64>,
    guided: bool,
    interactive: bool,
) -> i32 {
    if !link.connect() {
        eprintln!("{}", board_connect_issue(&link.list_interfaces()));
        link.close();
        return 2;
    }
    let identity = link.handshake();
    if identity.get("ok").and_then(Value::as_bool) != Some(true) {
        eprintln!("{}", board_handshake_issue(&identity));
        link.close();
        return 2;
    }
    let mut observation = MouseObservation::new(guided);
    let date = monotonic_seconds();
    let deadline = match seconds {
        Some(value) => Some(date + value),
        None => {
            if interactive {
                None
            } else {
                Some(date + 3.0)
            }
        }
    };
    let heading = if guided {
        "Physical mouse test"
    } else {
        "Mouse observation"
    };
    let mut shortcuts: Vec<&str> = vec!["[D] Back", "[Esc] Back"];
    if guided {
        shortcuts.push("[S] Skip step");
        shortcuts.push("[R] Restart steps");
    }
    let mut poll_at = date;
    let mut draw_at = date;
    let mut received = false;
    let mut user_exit = false;
    let mut keys = KeyWatcher::new();
    let mut result = 0;
    loop {
        let now = monotonic_seconds();
        if deadline.is_some_and(|value| now >= value) {
            break;
        }
        let key = if interactive {
            keys.poll().unwrap_or('\0')
        } else {
            '\0'
        };
        if key == 'd' || key == '\x1b' {
            user_exit = true;
            break;
        }
        if guided && key == 's' {
            observation.skip_step();
        } else if guided && key == 'r' {
            observation.restart_steps();
        }
        let request = now >= poll_at;
        if request {
            poll_at = now + if guided { 0.125 } else { 0.25 };
        }
        if let Some(stats) = link.poll_stats(request) {
            let trigger = stats
                .get("trigger_on")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let state = stats.get("state").and_then(Value::as_i64).unwrap_or(0);
            if trigger || state != 0 {
                eprintln!("Observation stopped because the board is armed or busy.");
                result = 2;
                break;
            }
            received = true;
            observation.update(now, &stats);
        }
        if now >= draw_at {
            let rows = observation.rows(now);
            if interactive {
                println!("{heading}");
                println!("{}", shortcuts.join("  "));
            }
            print_rows(&rows);
            draw_at = now + 1.0;
        }
        std::thread::sleep(Duration::from_secs_f64(0.01));
    }
    if !received && !user_exit && result == 0 {
        eprintln!(
            "The controller answered the handshake, but returned no status replies during observation."
        );
        result = 2;
    }
    link.close();
    result
}

/// Observe the board's physical mouse telemetry without arming it.
pub fn run_mouse_check(cfg: &Config, seconds: Option<f64>, guided: bool) -> i32 {
    let mut link = crate::hidlink::RawHidLink::new(cfg);
    let interactive = std::io::stdin().is_terminal();
    run_mouse_check_with(&mut link, seconds, guided, interactive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    fn base_board() -> Value {
        json!({
            "mouse_ready": true, "physical_recent": true, "physical_buttons": 0,
            "wheel_events": 7, "last_wheel": 0
        })
    }

    #[test]
    fn guided_steps_need_fresh_presses_and_matching_wheel_directions() {
        let info = base_board();
        let mut steps = MouseSteps::new();
        steps.update(&json!({"physical_buttons": 1, "physical_recent": true, "mouse_ready": true, "wheel_events": 7, "last_wheel": 0}));
        assert!(
            steps.completed.is_empty(),
            "a button held before testing cannot pass"
        );
        steps.update(&info);
        steps.update(&json!({"physical_buttons": 1, "physical_recent": false, "mouse_ready": true, "wheel_events": 7, "last_wheel": 0}));
        steps.update(&json!({"physical_buttons": 1, "physical_recent": true, "mouse_ready": true, "wheel_events": 7, "last_wheel": 0}));
        assert_eq!(steps.completed, vec![true]);
        for bit in [2u16, 4, 8, 16] {
            steps.update(&info);
            steps.update(&json!({"physical_buttons": bit, "physical_recent": true, "mouse_ready": true, "wheel_events": 7, "last_wheel": 0}));
        }
        assert_eq!(steps.completed, vec![true; 5]);
        steps.update(&json!({"physical_buttons": 0, "physical_recent": true, "mouse_ready": true, "wheel_events": 8, "last_wheel": -1}));
        assert_eq!(steps.completed.len(), 5);
        assert!(steps
            .rows(None)
            .iter()
            .any(|(_, message, _)| message.contains("opposite direction")));
        steps.update(&json!({"physical_buttons": 0, "physical_recent": true, "mouse_ready": true, "wheel_events": 9, "last_wheel": 1}));
        steps.update(&json!({"physical_buttons": 0, "physical_recent": true, "mouse_ready": true, "wheel_events": 9, "last_wheel": -1}));
        assert_eq!(
            steps.completed.len(),
            6,
            "an unchanged wheel counter cannot replay the event"
        );
        steps.update(&json!({"physical_buttons": 0, "physical_recent": true, "mouse_ready": true, "wheel_events": 10, "last_wheel": -1}));
        assert_eq!(steps.completed, vec![true; 7]);
        assert_eq!(steps.rows(Some(15)).last().unwrap().1, "Incomplete");
        assert_eq!(
            steps.rows(Some(31)).last().unwrap(),
            &(
                "Physical test".to_string(),
                "Complete".to_string(),
                Some("good")
            )
        );

        steps.restart();
        steps.skip();
        assert_eq!(steps.completed, vec![false]);
        for _ in 0..6 {
            steps.skip();
        }
        assert_eq!(steps.rows(Some(31)).last().unwrap().1, "Incomplete");
    }

    #[test]
    fn board_state_and_handshake_messages() {
        let state =
            json!({"usb_host_ready": false, "usb_host_running": false, "mouse_ready": false});
        assert!(board_state(&state).0.contains("initialization failed"));
        let state =
            json!({"usb_host_ready": true, "usb_host_running": false, "mouse_ready": false});
        assert!(board_state(&state).0.contains("bus is not running"));
        let state = json!({"usb_host_ready": true, "usb_host_running": true, "mouse_ready": false});
        assert!(board_state(&state).0.contains("mouse is not ready"));
        let state = json!({"usb_host_ready": true, "usb_host_running": true, "mouse_ready": true});
        assert_eq!(board_state(&state).1, "good");
        assert_eq!(board_state(&json!({"mouse_ready": true})).1, "muted");
        assert!(
            board_handshake_issue(&json!({"key_match": false, "proto": 5}))
                .contains("does not match")
        );
        assert!(board_handshake_issue(&json!({"proto": 4})).contains("incompatible protocol"));
        assert!(board_handshake_issue(&json!({"proto": null})).contains("did not answer"));
        assert!(board_connect_issue(&["x".into()]).contains("could not be opened"));
        assert!(board_connect_issue(&[]).contains("was not found"));
    }

    #[test]
    fn board_button_health_tracks_holds_and_unseen_releases() {
        let ready = json!({"mouse_ready": true, "physical_recent": true, "physical_buttons": 1});
        let mut health = BoardButtonHealth::new();
        health.update(10.0, &ready);
        health.update(14.9, &ready);
        assert!(health.rows(14.9, false, true).is_empty());
        health.update(15.1, &ready);
        assert!(health.rows(15.1, false, true)[0].1.contains("Left 5.1 s"));
        health.update(
            15.2,
            &json!({"mouse_ready": true, "physical_recent": false, "physical_buttons": 0}),
        );
        assert!(health.rows(15.2, false, false)[0]
            .1
            .contains("Held in last fresh report"));
        assert!(health.rows(16.3, true, true)[0]
            .1
            .contains("release not seen before board status replies stopped"));
        health.interrupt("USB connection changed");
        health.update(
            17.0,
            &json!({"mouse_ready": true, "physical_recent": true, "physical_buttons": 8}),
        );
        let rows: BTreeMap<String, String> = health
            .rows(17.0, false, true)
            .into_iter()
            .map(|(l, m, _)| (l, m))
            .collect();
        assert!(!rows.contains_key("Long hold"));
        assert!(rows["Last release check"].contains("Left"));
    }

    #[test]
    fn direct_button_pairs_holds_and_interruptions() {
        let mut timing = DirectButtonTiming::new();
        timing.update(20.0, 0xFFFF_FFFD, Some(1));
        timing.update(20.01, 0xFFFF_FFFF, Some(2));
        timing.update(20.02, 10, Some(1));
        assert_eq!(timing.buttons[&1].last_quick_ms, Some(13));
        timing.update(20.03, 20, Some(1));
        let left = &timing.buttons[&1];
        assert_eq!(
            (left.presses, left.quick_pairs, left.repeated_down),
            (2, 1, 1)
        );
        timing.update(20.04, 25, Some(4));
        timing.update(20.05, 29, Some(1 | 2));
        assert_eq!((timing.ambiguous, timing.buttons[&1].presses), (1, 2));
        let rows: BTreeMap<String, (String, Option<&'static str>)> = timing
            .rows(25.24)
            .into_iter()
            .map(|(l, m, t)| (l, (m, t)))
            .collect();
        assert!(
            rows["Right"].0.contains("held 5.2 s"),
            "{:?}",
            rows["Right"]
        );
        assert_eq!(rows["Right"].1, Some("warn"));
        timing.update(25.3, 32, None);
        timing.update(25.31, 33, Some(4));
        assert_eq!(timing.buttons[&2].quick_pairs, 0);
        assert_eq!(timing.unverified, 3);
    }

    #[test]
    fn button_coverage_and_leading_release() {
        let all_names = "Left, Right, Middle, Back, Forward";
        let mut timing = DirectButtonTiming::new();
        assert_eq!(timing.rows(0.0)[0].0, "Press and release");
        assert_eq!(timing.rows(0.0)[0].1, all_names);
        timing.update(1.0, 1000, Some(2));
        assert_eq!(
            timing.rows(1.0)[1],
            (
                "Initial release".to_string(),
                "Left · press not observed".to_string(),
                Some("muted")
            )
        );
        assert_eq!((timing.completed, timing.buttons[&1].unmatched_up), (0, 0));
        timing.update(1.01, 1010, Some(1));
        timing.update(1.02, 1020, Some(2));
        timing.update(1.03, 1030, Some(0x40 | 0x100));
        timing.update(1.04, 1040, Some(0x80 | 0x200));
        assert_eq!(timing.rows(1.04)[0].1, "Right, Middle");
        timing.update(1.05, 1050, Some(2));
        assert_eq!(timing.buttons[&1].unmatched_up, 1);
        timing.update(1.06, 1060, Some(4));
        timing.interrupt();
        timing.update(1.07, 1070, Some(8));
        timing.update(1.08, 1080, Some(0x10 | 0x20));
        assert_eq!(timing.completed, 25);
        timing.update(1.09, 1090, Some(4 | 0x10));
        timing.update(1.1, 1100, Some(8 | 0x20));
        assert_eq!(
            timing.rows(1.1)[0],
            (
                "Button cycles".to_string(),
                "All five observed".to_string(),
                Some("good")
            )
        );
    }

    #[test]
    fn observation_rates_wraps_and_stale_status() {
        let mut view = MouseObservation::new(false);
        let first = json!({"reports": 65530, "dropped": 65535, "mouse_len": 8});
        view.update(10.0, &first);
        let rows: BTreeMap<String, String> = view
            .rows(10.0)
            .into_iter()
            .map(|(l, m, _)| (l, m))
            .collect();
        assert!(rows["Details"].contains("Update board firmware"));
        let second = json!({
            "reports": 4, "dropped": 1, "mouse_len": 8, "physical_buttons": 9,
            "physical_recent": true, "buttons_seen": 25, "last_wheel": -1, "wheel_events": 3,
            "reset_flags": 12, "usb_host_ready": true, "usb_host_running": true,
            "mouse_ready": true, "usb_disconnects": 2, "mouse_disconnects": 3,
            "eeprom_source": 3, "eeprom_generation": 17,
        });
        view.update(10.25, &second);
        let rows: BTreeMap<String, String> = view
            .rows(10.25)
            .into_iter()
            .map(|(l, m, _)| (l, m))
            .collect();
        assert!(rows["Reports"].starts_with("40/s"), "{:?}", rows["Reports"]);
        assert!(rows["Dropped"].starts_with("2 during this check"));
        assert_eq!(rows["Buttons held"], "Left, Back");
        assert_eq!(rows["Buttons seen"], "Left, Back, Forward");
        assert!(rows["Wheel"].starts_with("last -1"));
        assert_eq!(rows["Last reset"], "Brownout, Watchdog");
        assert!(rows["USB Host"].ends_with("losses 2/3"));
        assert_eq!(rows["Board settings"], "Slot B · generation 17");
        assert_eq!(
            view.rows(11.5)
                .into_iter()
                .find(|(l, _, _)| l == "Status")
                .unwrap()
                .1,
            "Waiting for board data"
        );
        view.update(
            11.6,
            &json!({
                "reports": 5, "dropped": 1, "mouse_len": 8, "physical_buttons": 9,
                "physical_recent": true, "buttons_seen": 25, "last_wheel": -1, "wheel_events": 3,
                "reset_flags": 0, "usb_host_ready": true, "usb_host_running": true,
                "mouse_ready": true, "usb_disconnects": 2, "mouse_disconnects": 3,
            }),
        );
        let rows: BTreeMap<String, String> = view
            .rows(11.6)
            .into_iter()
            .map(|(l, m, _)| (l, m))
            .collect();
        assert!(rows["Reports"].starts_with("—"));
        assert_eq!(rows["Last reset"], "Unavailable through the bootloader");
    }

    #[test]
    fn observation_button_cycles_are_session_only() {
        let mut view = MouseObservation::new(false);
        let mut sample =
            |now: f64, mask: u16, fresh: bool, disconnects: u16| -> BTreeMap<String, String> {
                let board = json!({
                    "physical_buttons": mask, "physical_recent": fresh, "buttons_seen": 31,
                    "mouse_ready": true, "mouse_disconnects": disconnects, "mouse_len": 8,
                    "last_wheel": 0, "wheel_events": 0, "reports": 10, "dropped": 0,
                });
                let mut local = &mut view;
                local.update(now, &board);
                local
                    .rows(now)
                    .into_iter()
                    .map(|(l, m, _)| (l, m))
                    .collect()
            };
        let _ = sample(1.0, 31, true, 0);
        let rows = sample(1.1, 0, true, 0);
        assert_eq!(rows["Buttons seen"], "Left, Right, Middle, Back, Forward");
        assert_eq!(
            rows["Press and release"],
            "Left, Right, Middle, Back, Forward"
        );
        let _ = sample(1.2, 25, true, 0);
        let rows = sample(1.3, 0, false, 0);
        assert_eq!(
            rows["Press and release"],
            "Left, Right, Middle, Back, Forward"
        );
        let rows = sample(1.4, 0, true, 0);
        assert_eq!(rows["Press and release"], "Right, Middle");
        let _ = sample(1.5, 6, true, 0);
        let rows = sample(3.0, 0, true, 0);
        assert_eq!(
            rows["Press and release"],
            "Left, Right, Middle, Back, Forward"
        );
        let _ = sample(3.1, 31, true, 0);
        let rows = sample(3.2, 0, true, 0);
        assert_eq!(rows["Button cycles"], "All five observed");
        let rows = sample(3.3, 0, true, 1);
        assert_eq!(
            rows["Press and release"],
            "Left, Right, Middle, Back, Forward"
        );
    }

    #[test]
    fn direct_button_test_detects_poll_gaps_and_closes_holds() {
        use crate::mouse_bench::RawMouseWindow;
        use std::collections::VecDeque;

        let timing = Rc::new(RefCell::new(DirectButtonTiming::new()));
        let now = Rc::new(Cell::new(10.0_f64));
        let clock: Rc<dyn Fn() -> f64> = {
            let now = Rc::clone(&now);
            Rc::new(move || now.get())
        };
        let callback_timing = Rc::clone(&timing);
        let callback_clock = Rc::clone(&clock);
        let window = RawMouseWindow::synthetic(
            33,
            Box::new(|_, _, _, _, _| 0),
            Box::new(|_, _, _, _| 0),
            Some(Box::new(move |message_ms, flags| {
                callback_timing
                    .borrow_mut()
                    .update(callback_clock(), message_ms, flags);
            })),
        );
        let mut test = DirectButtonTest::with_parts(
            "New device".to_string(),
            Rc::clone(&timing),
            window,
            Rc::clone(&clock),
            10.0,
        );
        // Press the left button at t=10.0 through the window callback.
        test.window.synthetic_button_event(100, Some(1));
        now.set(15.0);
        assert!(
            test.poll(0.05),
            "mouse observation resumes after a polling interruption"
        );
        assert_eq!(test.timing.borrow().unverified, 1);
        test.window.synthetic_button_event(130, Some(1));
        let timing = test.timing.borrow();
        assert_eq!(
            (
                timing.buttons[&1].presses,
                timing.buttons[&1].quick_pairs,
                timing.unverified
            ),
            (2, 0, 1)
        );
        drop(timing);
        test.finish();
        test.close();
    }
}
