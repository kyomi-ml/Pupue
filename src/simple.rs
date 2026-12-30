//! Minimal board-owned trigger loop — Rust port of `core/simple.py`.
//!
//! The small path: capture the configured zone, run the one-rule RGB detector
//! and tell the board "colour present / colour gone". The board owns the
//! physical gate, the click delay/hold, the rate limit and the colour TTL.
//!
//! Safety invariants encoded in the pure state machine below:
//! * a colour state is only ever written while `!dry_run && armed`;
//! * a positive colour state is never written while the PC environment is
//!   resuming (the snapshot may be stale) and never while the PC keyboard gate
//!   is up;
//! * a deliberate disarm (toggle, pause, display change, observation) can never
//!   be auto-resumed after a reconnect — only a lost link / failed state write
//!   keeps the `auto_resume_after_reconnect` flag;
//! * re-arming after reconnect waits for the gate to be observably released and
//!   retries at human pace (`RECONNECT_S`), never on every tick.
//!
//! The orchestration (I/O, terminal, diagnostics) is added underneath the pure
//! policy types; unit tests for the policy run headless.

/// Exit codes shared with the Python launcher.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_NO_BOARD: i32 = 2;

/// Reconnect and automatic re-arm are retried at most once per this period.
pub const RECONNECT_S: f64 = 2.0;
/// Upper bound for the random tail of a `CMD_NOISE` packet.
pub const NOISE_TAIL_MAX: usize = 8;
/// While colour is present, refresh the board state at ~TTL/3.
pub const STATE_REFRESH_DIVISOR: f64 = 3000.0;

/// Why a controller session was disarmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisarmReason {
    Toggle,
    Pause,
    MouseObservation,
    BoardDisconnected,
    BoardStateWriteFailed,
    BoardStatusTimeout,
    HostLoopStall,
    BoardDisarmed,
    UsbHostUnavailable,
    MouseDisconnected,
    DisplayLayoutChanged,
    WindowsResumed,
    Stop,
}

impl DisarmReason {
    /// Text used in the user-facing `disarmed (<reason>)` line and the journal.
    pub fn label(self) -> &'static str {
        match self {
            DisarmReason::Toggle => "toggle",
            DisarmReason::Pause => "pause",
            DisarmReason::MouseObservation => "mouse observation",
            DisarmReason::BoardDisconnected => "board disconnected",
            DisarmReason::BoardStateWriteFailed => "board state write failed",
            DisarmReason::BoardStatusTimeout => "board status timeout",
            DisarmReason::HostLoopStall => "host loop stall",
            DisarmReason::BoardDisarmed => "board disarmed",
            DisarmReason::UsbHostUnavailable => "USB Host unavailable",
            DisarmReason::MouseDisconnected => "mouse disconnected",
            DisarmReason::DisplayLayoutChanged => "Display layout changed",
            DisarmReason::WindowsResumed => "Windows resumed from sleep",
            DisarmReason::Stop => "stop",
        }
    }

    /// Only a link loss or a failed state write may be resumed automatically
    /// after a reconnect. Everything else is an explicit user choice.
    pub fn preserves_auto_resume(self) -> bool {
        matches!(
            self,
            DisarmReason::BoardDisconnected | DisarmReason::BoardStateWriteFailed
        )
    }
}

/// The pure session flags of `SimpleTrigger`.
///
/// The I/O layer owns timers, links and the terminal; every flag transition
/// that decides whether the board may be armed or told "colour present" lives
/// here so it can be tested without a board, a screen or a clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionState {
    /// The main loop may keep going.
    pub running: bool,
    /// Paused sessions skip capture, hotkeys, link work and diagnostics.
    pub paused: bool,
    /// The board-side trigger is armed (the PC still needs `!dry_run`).
    pub armed: bool,
    /// Colour trigger requested by the terminal `T` toggle.
    pub trigger_on: bool,
    /// Diagnostics screen visible.
    pub diag_on: bool,
    /// No board traffic at all; capture only.
    pub dry_run: bool,
    /// A lost link may re-arm the session after it recovers.
    pub auto_resume_after_reconnect: bool,
    /// Pausing while armed remembers to restore arming when pause ends.
    pub resume_after_pause: bool,
    /// Human-readable reason for the current disarmed state.
    pub disarmed_reason: String,
}

impl SessionState {
    /// Constructor mirroring `SimpleTrigger.__init__` flag defaults.
    pub fn new(
        dry_run: bool,
        start_armed: bool,
        start_paused: bool,
        resume_on_gate_release: bool,
        modes: Option<(bool, bool)>,
    ) -> Self {
        let (trigger_on, diag_on) = modes.unwrap_or((true, false));
        SessionState {
            running: true,
            paused: start_paused,
            armed: start_armed && !start_paused,
            trigger_on,
            diag_on,
            dry_run,
            auto_resume_after_reconnect: resume_on_gate_release && !start_paused,
            resume_after_pause: start_paused && start_armed,
            disarmed_reason: if start_armed {
                String::new()
            } else {
                "previous session was disarmed".to_string()
            },
        }
    }

    /// `_disarm(reason)`: returns true when the session was actually armed.
    ///
    /// The auto-resume flag is cleared for every deliberate reason, even when
    /// the session was already disarmed, so a stale flag can never survive a
    /// user action.
    pub fn disarm(&mut self, reason: DisarmReason) -> bool {
        if !reason.preserves_auto_resume() {
            self.auto_resume_after_reconnect = false;
        }
        if !self.armed {
            return false;
        }
        self.armed = false;
        self.disarmed_reason = reason.label().to_string();
        true
    }

    /// `_arm()` bookkeeping after the caller has pushed the policy (or is in
    /// dry-run). Clears the reconnect auto-resume flag and the disarm reason.
    pub fn mark_armed(&mut self) {
        self.armed = true;
        self.auto_resume_after_reconnect = false;
        self.disarmed_reason.clear();
    }

    /// A cable loss: remember whether this was an armed session, then disarm
    /// with the one reason that preserves automatic resume.
    pub fn note_link_lost(&mut self) {
        if self.armed && !self.paused {
            self.auto_resume_after_reconnect = true;
        }
        self.disarm(DisarmReason::BoardDisconnected);
    }

    /// `_report_state` failed: same auto-resume rule as a cable loss.
    pub fn note_state_write_failed(&mut self) {
        if self.armed && !self.paused {
            self.auto_resume_after_reconnect = true;
        }
        self.disarm(DisarmReason::BoardStateWriteFailed);
    }

    /// Enter pause: remember whether arming should be restored, then disarm
    /// (which clears the reconnect auto-resume flag).
    pub fn enter_pause(&mut self) -> bool {
        if self.paused {
            return false;
        }
        self.resume_after_pause = self.armed;
        self.paused = true;
        self.disarm(DisarmReason::Pause);
        true
    }

    /// Leave pause and compute whether the caller should attempt `_arm()`.
    ///
    /// `stop_confirmed` is `_stop_confirmed`: `Some(true)` only after a verified
    /// STOP, `Some(false)` when the board did not confirm, `None` before any
    /// attempt. A dry-run session needs no confirmation.
    pub fn leave_pause(
        &mut self,
        stop_confirmed: Option<bool>,
        link_connected: bool,
    ) -> PauseOutcome {
        if !self.paused {
            return PauseOutcome {
                restore_arm: false,
                stop_unconfirmed: stop_confirmed == Some(false),
            };
        }
        let mut restore_arm =
            self.resume_after_pause && (self.dry_run || stop_confirmed == Some(true));
        if restore_arm && !self.dry_run && !link_connected {
            restore_arm = false;
        }
        self.paused = false;
        self.resume_after_pause = false;
        PauseOutcome {
            restore_arm,
            stop_unconfirmed: stop_confirmed == Some(false),
        }
    }

    /// Apply the outcome of the resume-time arm attempt exactly as
    /// `_toggle_pause` does: a failed restore gets the `resume failed` reason;
    /// an unconfirmed STOP (without arming) keeps `board stop unconfirmed`.
    pub fn apply_pause_outcome(&mut self, outcome: PauseOutcome) {
        if outcome.restore_arm {
            if !self.armed {
                self.disarmed_reason = "resume failed".to_string();
            }
        } else if outcome.stop_unconfirmed {
            self.disarmed_reason = "board stop unconfirmed".to_string();
        }
    }

    /// Terminal `T`: turn the colour trigger on/off without touching arming.
    /// Returns the new state.
    pub fn toggle_trigger(&mut self) -> bool {
        self.trigger_on = !self.trigger_on;
        self.trigger_on
    }

    /// Terminal `D`: switch the diagnostics screen. Returns the new state.
    pub fn toggle_diag(&mut self) -> bool {
        self.diag_on = !self.diag_on;
        self.diag_on
    }

    /// True while the capture loop should run in background (disarmed or
    /// dry-run) cadence. Mirrors `_background_monitoring`.
    pub fn background_monitoring(&self) -> bool {
        self.dry_run || !self.armed
    }
}

/// Result of leaving pause: whether the caller should try to re-arm, and
/// whether the last board STOP was explicitly unconfirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseOutcome {
    pub restore_arm: bool,
    pub stop_unconfirmed: bool,
}

/// `_gate_held()` result: `Some(true)` held, `Some(false)` released, `None`
/// unknown (e.g. the board did not answer a stats request).
pub type GateHeld = Option<bool>;

/// True only when the gate is observably released; an unknown gate blocks
/// arming and blocks automatic re-arm.
pub fn gate_released(gate_held: GateHeld) -> bool {
    gate_held == Some(false)
}

/// Derived gate policy: a mouse gate is enforced by the board, a keyboard
/// gate is read by the PC, and `always_enabled` removes both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatePolicy {
    /// Passed to `CMD_SET_GATE` as `gate_required`.
    pub board_gate: bool,
    /// Key name sampled with `hotkeys::is_down`; `None` when there is no PC gate.
    pub pc_gate: Option<&'static str>,
    /// Canonical gate name forwarded to the board.
    pub gate_button: String,
}

impl GatePolicy {
    /// Build from `cfg.gate_button()` and `cfg.get("always_enabled")`.
    pub fn from_gate(gate_button: &str, always_enabled: bool) -> Self {
        let kind = crate::codec::gate_kind(gate_button, crate::codec::GateKind::Mouse(4));
        let gated = !always_enabled;
        let board_gate = gated && matches!(kind, crate::codec::GateKind::Mouse(_));
        let pc_gate = if gated && matches!(kind, crate::codec::GateKind::Key(_)) {
            crate::codec::gate_hotkey_name(gate_button)
        } else {
            None
        };
        GatePolicy {
            board_gate,
            pc_gate,
            gate_button: gate_button.to_string(),
        }
    }

    /// A keyboard gate is only a hard stop when the configured key is down.
    pub fn pc_gate_down(&self, is_down: impl Fn(&str) -> bool) -> bool {
        match self.pc_gate {
            Some(key) => is_down(key),
            None => true,
        }
    }
}

/// `_report_state` dedupe state: last value accepted by the board and when.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColorTracker {
    pub last_sent: Option<bool>,
    pub sent_at: f64,
}

impl ColorTracker {
    pub fn reset(&mut self) {
        self.last_sent = None;
        self.sent_at = 0.0;
    }

    /// While colour is present, refresh at least every `max(50 ms, ttl/3)`
    /// (TTL is clamped to 50..5000 ms by the config accessor).
    pub fn refresh_window(ttl_ms: i64) -> f64 {
        // The board expires its colour state after ttl_ms. Refreshing at the
        // same instant risks a second rising edge on a continuous colour, so
        // keep the window strictly below half the TTL. Long TTLs retain the
        // original ttl/3 cadence; short (legal) TTLs get a 20 ms floor that is
        // still well inside the 50 ms minimum.
        let ttl_s = (ttl_ms.max(1) as f64 / 1000.0).max(0.001);
        (ttl_s / 3.0).max(0.02).min(ttl_s * 0.5)
    }

    /// True when `_report_state(present, now)` would write a frame.
    ///
    /// A loss is sent once, immediately; a positive state is sent on the first
    /// frame and then refreshed every `refresh_window`; every edge is immediate.
    pub fn due(&self, present: bool, now: f64, ttl_ms: i64) -> bool {
        if self.last_sent == Some(present) {
            if !present {
                return false;
            }
            return now - self.sent_at >= Self::refresh_window(ttl_ms);
        }
        true
    }

    /// Record a frame accepted by the board.
    pub fn mark(&mut self, present: bool, now: f64) {
        self.last_sent = Some(present);
        self.sent_at = now;
    }
}

/// Decide whether `_report_state(present, now)` should write to the board.
///
/// This is the single authorisation point for colour state: `None` means no
/// write at all. `resume_pending` suppresses a positive state (the snapshot
/// may be stale), never a loss. The caller applies the PC gate by passing
/// `present = false` from the capture gate.
pub fn report_decision(
    dry_run: bool,
    armed: bool,
    present: bool,
    resume_pending: bool,
    tracker: &ColorTracker,
    now: f64,
    ttl_ms: i64,
) -> Option<bool> {
    if dry_run || !armed {
        return None;
    }
    if present && resume_pending {
        return None;
    }
    if tracker.due(present, now, ttl_ms) {
        Some(present)
    } else {
        None
    }
}

/// What `_capture_tick` must do before reaching the capture backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureGate {
    /// Call `_report_state(false)` (which no-ops while disarmed/dry-run) and
    /// skip grabbing this tick. Used when the trigger is off or the PC gate is up.
    ReportGone,
    /// Capture (subject to pacer and stale-frame watchdog).
    Capture,
}

/// Pure capture gate: trigger off or a raised PC keyboard gate is a hard stop.
/// A background session (disarmed or dry-run) never evaluates the PC gate, as
/// in `_capture_tick`.
pub fn capture_gate_decision(
    trigger_on: bool,
    background: bool,
    pc_gate: Option<&str>,
    pc_gate_down: bool,
) -> CaptureGate {
    if !trigger_on {
        return CaptureGate::ReportGone;
    }
    if !background && pc_gate.is_some() && !pc_gate_down {
        return CaptureGate::ReportGone;
    }
    CaptureGate::Capture
}

/// Reconnect / automatic re-arm pacing. Both deadlines are stored as absolute
/// clock seconds and are only ever moved forward by a full `RECONNECT_S`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReconnectSchedule {
    pub next_reconnect: f64,
    pub next_auto_arm: f64,
}

impl Default for ReconnectSchedule {
    fn default() -> Self {
        ReconnectSchedule {
            next_reconnect: 0.0,
            next_auto_arm: 0.0,
        }
    }
}

impl ReconnectSchedule {
    pub fn reconnect_due(&self, now: f64) -> bool {
        now >= self.next_reconnect
    }

    /// Call when a reconnect attempt is started.
    pub fn note_reconnect_attempt(&mut self, now: f64) {
        self.next_reconnect = now + RECONNECT_S;
    }

    /// After a verified reconnect with auto-resume allowed: schedule the first
    /// automatic arm attempt `RECONNECT_S` from now (at human pace).
    pub fn schedule_auto_arm(&mut self, now: f64) {
        self.next_auto_arm = now + RECONNECT_S;
    }

    pub fn auto_arm_due(&self, now: f64) -> bool {
        now >= self.next_auto_arm
    }
}

/// Decide whether a recovered link may be armed automatically right now.
///
/// Requires: auto-resume was requested by a link loss, the session is not
/// paused, and the gate is observably released. An explicit disarm clears
/// `auto_resume_after_reconnect`, so it can never satisfy this function.
pub fn auto_arm_ready(state: &SessionState, gate_held: GateHeld) -> bool {
    state.auto_resume_after_reconnect && !state.paused && gate_released(gate_held)
}

/// Decide whether `_arm()` may proceed (before pushing any policy).  Mirrors
/// the early returns of `_arm`: already armed, observation active, pending
/// display resume, pending capture retry, paused, or a held/unknown gate.
pub fn arm_blocked(
    state: &SessionState,
    mouse_observation_active: bool,
    resume_pending: bool,
    capture_retry_pending: bool,
    link_connected: bool,
    gate_held: GateHeld,
) -> bool {
    if state.armed || mouse_observation_active {
        return true;
    }
    if !state.dry_run && (resume_pending || capture_retry_pending) {
        return true;
    }
    if state.paused {
        return true;
    }
    if !state.dry_run && link_connected && !gate_released(gate_held) {
        return true;
    }
    false
}

/// `_recover()` bookkeeping: a reconnect resets the edge dedupe, clears the
/// last observed colour, and reschedules noise. Returns whether the caller
/// still has to verify STOP (true) before allowing any (auto-)arming.
pub fn begin_recovery(tracker: &mut ColorTracker, last_present: &mut Option<bool>) -> bool {
    tracker.reset();
    *last_present = None;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> SessionState {
        SessionState::new(false, true, false, false, None)
    }

    #[test]
    fn constructor_defaults_match_python() {
        let s = SessionState::new(false, true, false, false, None);
        assert!(s.armed && s.running && !s.paused && s.trigger_on && !s.diag_on);
        assert_eq!(s.disarmed_reason, "");

        let paused = SessionState::new(false, true, true, false, None);
        assert!(!paused.armed && paused.paused && paused.resume_after_pause);
        assert!(!paused.auto_resume_after_reconnect);

        let disarmed = SessionState::new(false, false, false, false, None);
        assert!(!disarmed.armed);
        assert_eq!(disarmed.disarmed_reason, "previous session was disarmed");

        let resume = SessionState::new(false, false, false, true, Some((false, true)));
        assert!(resume.auto_resume_after_reconnect);
        assert!(!resume.trigger_on && resume.diag_on);
    }

    #[test]
    fn deliberate_disarm_clears_auto_resume() {
        let mut s = base();
        s.auto_resume_after_reconnect = true;
        assert!(s.disarm(DisarmReason::Toggle));
        assert!(!s.armed && !s.auto_resume_after_reconnect);
        assert_eq!(s.disarmed_reason, "toggle");

        // Even a no-op disarm still clears the flag.
        s.auto_resume_after_reconnect = true;
        assert!(!s.disarm(DisarmReason::Pause));
        assert!(!s.auto_resume_after_reconnect);
    }

    #[test]
    fn only_link_loss_and_failed_write_preserve_auto_resume() {
        for reason in [
            DisarmReason::BoardDisconnected,
            DisarmReason::BoardStateWriteFailed,
        ] {
            let mut s = base();
            assert!(s.disarm(reason));
            assert!(!s.armed);
            assert_eq!(s.disarmed_reason, reason.label());
        }
        for reason in [
            DisarmReason::Toggle,
            DisarmReason::Pause,
            DisarmReason::MouseObservation,
            DisarmReason::BoardStatusTimeout,
            DisarmReason::HostLoopStall,
            DisarmReason::BoardDisarmed,
            DisarmReason::UsbHostUnavailable,
            DisarmReason::MouseDisconnected,
            DisarmReason::DisplayLayoutChanged,
            DisarmReason::WindowsResumed,
        ] {
            let mut s = base();
            s.auto_resume_after_reconnect = true;
            assert!(s.disarm(reason));
            assert!(
                !s.auto_resume_after_reconnect,
                "{:?} must clear auto-resume",
                reason
            );
        }
    }

    #[test]
    fn cable_loss_remembers_armed_session_and_manual_disarm_does_not() {
        let mut s = base();
        s.note_link_lost();
        assert!(s.auto_resume_after_reconnect);
        assert!(!s.armed);
        assert_eq!(s.disarmed_reason, "board disconnected");

        let mut manual = base();
        manual.disarm(DisarmReason::Toggle);
        manual.note_link_lost();
        assert!(!manual.auto_resume_after_reconnect);

        // Already disarmed by something else: no auto-resume invented.
        let mut idle = SessionState::new(false, false, false, false, None);
        idle.note_link_lost();
        assert!(!idle.auto_resume_after_reconnect);

        // Paused sessions were already disarmed and must not auto-resume.
        let mut paused = SessionState::new(false, true, true, true, None);
        paused.note_link_lost();
        assert!(!paused.auto_resume_after_reconnect);
    }

    #[test]
    fn failed_state_write_preserves_auto_resume_like_a_loss() {
        let mut s = base();
        s.note_state_write_failed();
        assert!(!s.armed);
        assert!(s.auto_resume_after_reconnect);
        assert_eq!(s.disarmed_reason, "board state write failed");
        s.mark_armed();
        assert!(s.armed && !s.auto_resume_after_reconnect && s.disarmed_reason.is_empty());
    }

    #[test]
    fn pause_round_trip_restores_only_with_verified_stop() {
        let mut s = base();
        assert!(s.enter_pause());
        assert!(!s.enter_pause(), "double pause is a no-op");
        assert!(!s.armed && s.paused && s.resume_after_pause);
        assert_eq!(s.disarmed_reason, "pause");

        let out = s.leave_pause(Some(true), true);
        assert!(out.restore_arm && !out.stop_unconfirmed);
        assert!(!s.paused && !s.resume_after_pause);
        s.apply_pause_outcome(out);
        // Caller did not restore: the reason becomes resume failed.
        assert_eq!(s.disarmed_reason, "resume failed");

        let mut ok = base();
        ok.enter_pause();
        let out = ok.leave_pause(Some(true), true);
        ok.mark_armed();
        ok.apply_pause_outcome(out);
        assert!(ok.armed && ok.disarmed_reason.is_empty());
    }

    #[test]
    fn pause_never_restores_without_verified_stop_or_link() {
        let mut unconfirmed = base();
        unconfirmed.enter_pause();
        let out = unconfirmed.leave_pause(Some(false), true);
        assert!(!out.restore_arm && out.stop_unconfirmed);
        unconfirmed.apply_pause_outcome(out);
        assert_eq!(unconfirmed.disarmed_reason, "board stop unconfirmed");

        let mut unknown = base();
        unknown.enter_pause();
        let out = unknown.leave_pause(None, true);
        assert!(!out.restore_arm);
        unknown.apply_pause_outcome(out);
        assert_eq!(unknown.disarmed_reason, "pause");

        let mut disconnected = base();
        disconnected.enter_pause();
        let out = disconnected.leave_pause(Some(true), false);
        assert!(!out.restore_arm);
        disconnected.apply_pause_outcome(out);

        // Dry run needs no STOP confirmation and no link.
        let mut dry = SessionState::new(true, true, false, false, None);
        dry.enter_pause();
        let out = dry.leave_pause(None, false);
        assert!(out.restore_arm);
    }

    #[test]
    fn pausing_an_already_disarmed_session_does_not_restore_arming() {
        let mut s = SessionState::new(false, false, false, false, None);
        assert!(s.enter_pause());
        assert!(!s.resume_after_pause);
        let out = s.leave_pause(Some(true), true);
        assert!(!out.restore_arm);
        assert!(!s.armed);
    }

    #[test]
    fn pause_clears_pending_auto_resume() {
        let mut s = base();
        s.disarm(DisarmReason::BoardDisconnected);
        s.auto_resume_after_reconnect = true;
        s.enter_pause();
        assert!(!s.auto_resume_after_reconnect);
    }

    #[test]
    fn trigger_and_diag_toggles_are_independent_of_arming() {
        let mut s = base();
        assert!(!s.toggle_trigger());
        assert!(s.armed, "T must keep the board armed");
        assert!(s.toggle_trigger());
        assert!(s.toggle_diag());
        assert!(!s.toggle_diag());
    }

    #[test]
    fn gate_policy_separates_board_keyboard_and_always_enabled() {
        let mouse = GatePolicy::from_gate("xbutton2", false);
        assert!(mouse.board_gate);
        assert_eq!(mouse.pc_gate, None);

        let key = GatePolicy::from_gate("lalt", false);
        assert!(!key.board_gate);
        assert_eq!(key.pc_gate, Some("lalt"));
        assert!(!key.pc_gate_down(|name| name == "ralt"));
        assert!(key.pc_gate_down(|name| name == "lalt"));

        let always = GatePolicy::from_gate("lalt", true);
        assert!(!always.board_gate && always.pc_gate.is_none());
        assert!(always.pc_gate_down(|_| false));
        let always_mouse = GatePolicy::from_gate("xbutton2", true);
        assert!(!always_mouse.board_gate);

        let none = GatePolicy::from_gate("none", false);
        assert!(!none.board_gate && none.pc_gate.is_none());
    }

    #[test]
    fn colour_tracker_sends_edges_immediately_and_dedupes_losses() {
        let mut t = ColorTracker::default();
        assert_eq!(
            report_decision(false, true, true, false, &t, 1.0, 300),
            Some(true)
        );
        t.mark(true, 1.0);
        // Within TTL/3 (300/3000 = 0.1 s) -> no refresh.
        assert_eq!(
            report_decision(false, true, true, false, &t, 1.05, 300),
            None
        );
        // At/after the refresh window -> refresh.
        assert_eq!(
            report_decision(false, true, true, false, &t, 1.1, 300),
            Some(true)
        );
        t.mark(true, 1.1);
        // Every loss edge is immediate, then deduped.
        assert_eq!(
            report_decision(false, true, false, false, &t, 1.11, 300),
            Some(false)
        );
        t.mark(false, 1.11);
        assert_eq!(
            report_decision(false, true, false, false, &t, 5.0, 300),
            None
        );
        // A fresh appearance is immediate even right after a loss.
        assert_eq!(
            report_decision(false, true, true, false, &t, 1.12, 300),
            Some(true)
        );
    }

    #[test]
    fn colour_tracker_refresh_stays_safely_below_ttl() {
        // F-03: refresh must never coincide with the board's TTL expiry.
        assert!((ColorTracker::refresh_window(50) - 0.02).abs() < 1e-12);
        assert!((ColorTracker::refresh_window(100) - 1.0 / 30.0).abs() < 1e-12);
        assert!((ColorTracker::refresh_window(150) - 0.05).abs() < 1e-12);
        assert!((ColorTracker::refresh_window(300) - 0.1).abs() < 1e-12);
        assert!((ColorTracker::refresh_window(900) - 0.3).abs() < 1e-12);
        for ttl in [50, 75, 100, 149, 150, 300, 1000, 5000] {
            assert!(
                ColorTracker::refresh_window(ttl) < ttl as f64 / 2000.0,
                "ttl={ttl}"
            );
        }
        let mut t = ColorTracker::default();
        t.mark(true, 1.0);
        let window = ColorTracker::refresh_window(50);
        assert_eq!(
            report_decision(false, true, true, false, &t, 1.0 + window - 0.001, 50),
            None
        );
        assert_eq!(
            report_decision(false, true, true, false, &t, 1.0 + window + 0.001, 50),
            Some(true)
        );
    }

    #[test]
    fn no_colour_state_without_arming_or_with_dry_run() {
        let t = ColorTracker::default();
        assert_eq!(report_decision(true, true, true, false, &t, 0.0, 300), None);
        assert_eq!(
            report_decision(false, false, true, false, &t, 0.0, 300),
            None
        );
        assert_eq!(
            report_decision(false, false, false, false, &t, 0.0, 300),
            None
        );
        // A positive report is suppressed while a sleep resume is pending,
        // but a loss may still be reported.
        let mut sent = ColorTracker::default();
        sent.mark(true, 1.0);
        assert_eq!(
            report_decision(false, true, true, true, &sent, 2.0, 300),
            None
        );
        assert_eq!(
            report_decision(false, true, false, true, &sent, 2.0, 300),
            Some(false)
        );
    }

    #[test]
    fn capture_gate_is_a_hard_stop_while_trigger_off_or_pc_gate_up() {
        assert_eq!(
            capture_gate_decision(false, true, None, true),
            CaptureGate::ReportGone
        );
        assert_eq!(
            capture_gate_decision(true, false, Some("lalt"), false),
            CaptureGate::ReportGone
        );
        assert_eq!(
            capture_gate_decision(true, false, Some("lalt"), true),
            CaptureGate::Capture
        );
        assert_eq!(
            capture_gate_decision(true, false, None, false),
            CaptureGate::Capture
        );
        // Background (disarmed/dry-run) does not sample the PC gate.
        assert_eq!(
            capture_gate_decision(true, true, Some("lalt"), false),
            CaptureGate::Capture
        );
    }

    #[test]
    fn arming_requires_a_released_gate_and_no_pending_recovery() {
        let s = SessionState::new(false, false, false, false, None);
        assert!(!arm_blocked(&s, false, false, false, true, Some(false)));
        assert!(arm_blocked(&s, false, false, false, true, Some(true)));
        assert!(arm_blocked(&s, false, false, false, true, None));
        assert!(arm_blocked(&s, true, false, false, true, Some(false)));
        assert!(arm_blocked(&s, false, true, false, true, Some(false)));
        assert!(arm_blocked(&s, false, false, true, true, Some(false)));

        let mut paused = s.clone();
        paused.paused = true;
        assert!(arm_blocked(&paused, false, false, false, true, Some(false)));

        // Dry run never touches a gate (and is often constructed without a link).
        let dry = SessionState::new(true, false, false, false, None);
        assert!(!arm_blocked(&dry, false, false, false, false, None));
    }

    #[test]
    fn auto_arm_waits_for_a_released_gate_and_only_after_link_loss() {
        let mut s = base();
        s.note_link_lost();
        assert!(!auto_arm_ready(&s, Some(true)));
        assert!(!auto_arm_ready(&s, None));
        assert!(auto_arm_ready(&s, Some(false)));
        s.mark_armed();
        assert!(
            !auto_arm_ready(&s, Some(false)),
            "arming clears auto resume"
        );

        let mut manual = base();
        manual.disarm(DisarmReason::Toggle);
        assert!(!auto_arm_ready(&manual, Some(false)));
    }

    #[test]
    fn reconnect_and_auto_arm_are_paced_not_spun() {
        let mut schedule = ReconnectSchedule::default();
        assert!(schedule.reconnect_due(0.0));
        schedule.note_reconnect_attempt(0.0);
        assert!(!schedule.reconnect_due(1.999));
        assert!(schedule.reconnect_due(2.0));
        schedule.note_reconnect_attempt(2.0);
        assert!(!schedule.reconnect_due(3.9));

        schedule.schedule_auto_arm(10.0);
        assert!(!schedule.auto_arm_due(11.5));
        assert!(schedule.auto_arm_due(12.0));
        schedule.schedule_auto_arm(12.0);
        assert!(!schedule.auto_arm_due(13.0));
    }

    #[test]
    fn recovery_resets_the_colour_edge_dedupe() {
        let mut tracker = ColorTracker::default();
        tracker.mark(true, 5.0);
        let mut last_present = Some(true);
        begin_recovery(&mut tracker, &mut last_present);
        assert_eq!(tracker.last_sent, None);
        assert_eq!(last_present, None);
        assert_eq!(
            report_decision(false, true, true, false, &tracker, 6.0, 300),
            Some(true)
        );
    }

    #[test]
    fn reconnect_after_loss_does_not_storm_arm_when_gate_stays_held() {
        // Simulate tick-level decisions around a reconnect without any I/O.
        let mut s = base();
        let mut sched = ReconnectSchedule::default();
        s.note_link_lost();
        sched.note_reconnect_attempt(10.0);
        // Link comes back, gate is held: no arm, retry is scheduled at human pace.
        sched.schedule_auto_arm(12.0);
        assert!(!auto_arm_ready(&s, Some(true)));
        assert!(!auto_arm_ready(&s, None));
        assert!(!sched.auto_arm_due(12.5));
        assert!(sched.auto_arm_due(14.0));
        // Still held at 14.0: caller reschedules instead of arming.
        assert!(!auto_arm_ready(&s, Some(true)));
        sched.schedule_auto_arm(14.0);
        // Gate released at 16.0: exactly one arm path becomes available.
        assert!(auto_arm_ready(&s, Some(false)));
        s.mark_armed();
        assert!(!auto_arm_ready(&s, Some(false)));
        assert!(s.armed && !s.auto_resume_after_reconnect);
    }
}
