//! Acquisition rate limiting, ported from `core/runtime/pacing.py`.
//!
//! The pacer is deliberately independent of USB, input polling and the terminal:
//! it only decides when the next screen grab may start and lowers the cap when
//! screen reads persistently consume most of the requested frame period.
//!
//! Time is `f64` seconds from a monotonic clock supplied by the caller. Keeping
//! the clock external makes the whole contract testable without waiting.

/// Supported `capture_fps` values (see `core/config.py::CAPTURE_RATES`).
pub const CAPTURE_RATES: [u32; 7] = [30, 60, 75, 90, 120, 144, 240];
/// Default capture rate when the configured value is missing or invalid.
pub const CAPTURE_HZ: u32 = 60;
/// Nominal frame period at the default capture rate, in seconds.
pub const FRAME_PERIOD: f64 = 1.0 / CAPTURE_HZ as f64;
/// Relief floor for caps at or below 120 Hz.
pub const RELIEF_HZ: u32 = 60;
/// Relief floor for caps above 120 Hz (very high caps keep a high relief floor).
pub const HIGH_RELIEF_HZ: u32 = 120;

const READ_WINDOW: u32 = 16;
/// A read is slow when it uses at least 80% of the requested frame period.
const SLOW_READ_SHARE: f64 = 800.0;

/// Validate a configured capture rate. Only the listed values are accepted;
/// anything else (wrong type, unsupported rate) falls back to 60 Hz.
///
/// Mirrors Python's `type(value) is int and value in CAPTURE_RATES` check:
/// pass `None` (or use [`capture_rate_opt`]) when the field is absent.
pub fn capture_rate(fps: i64) -> u32 {
    match u32::try_from(fps) {
        Ok(value) if CAPTURE_RATES.contains(&value) => value,
        _ => CAPTURE_HZ,
    }
}

/// Convenience wrapper for `Option<i64>` configuration values.
pub fn capture_rate_opt(fps: Option<i64>) -> u32 {
    fps.map(capture_rate).unwrap_or(CAPTURE_HZ)
}

/// Lower the cap while the screen is slow. Caps up to 120 Hz fall back to 60 Hz;
/// higher caps fall back to 120 Hz so a very high requested rate does not end up
/// with a lower floor than a 120 Hz setting.
pub fn relief_rate(fps: u32) -> u32 {
    if fps <= 120 {
        RELIEF_HZ
    } else {
        HIGH_RELIEF_HZ
    }
}

/// Start-time limiter with hysteresis under sustained slow reads.
///
/// `deadline` is the earliest permitted time for the next grab. `take(now)`
/// sets it from the *actual* start time, so a late frame never earns credit for
/// a catch-up burst. Entering relief extends the current deadline exactly once;
/// leaving relief removes that extension exactly once.
#[derive(Debug, Clone, PartialEq)]
pub struct FramePacer {
    /// Earliest permitted start of the next grab, in seconds (external clock).
    /// Public so callers/tests can inspect or pin the schedule like Python.
    pub deadline: Option<f64>,
    /// Configured (selected) capture rate. Load relief never changes this.
    pub rate: u32,
    /// Relief rate currently selected for this cap (60 or 120 Hz).
    pub relief: u32,
    /// Whether the temporary relief cap is active.
    pub limited: bool,
    /// Rolling 16-read slow/fast bit history.
    history: u16,
    /// Remaining observations to hold relief after entry.
    hold: u32,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new(CAPTURE_HZ)
    }
}

impl FramePacer {
    /// Create a pacer at a configured rate (invalid rates fall back to 60 Hz).
    pub fn new(fps: u32) -> Self {
        let mut pacer = FramePacer {
            deadline: None,
            rate: CAPTURE_HZ,
            relief: relief_rate(CAPTURE_HZ),
            limited: false,
            history: 0,
            hold: 0,
        };
        pacer.configure(fps);
        pacer
    }

    /// Change the configured cap, preserving the existing phase.
    ///
    /// Switching rates discards old load evidence; an active relief extension is
    /// removed before the slot is shifted to the new nominal period.
    pub fn configure(&mut self, fps: u32) {
        let fps = capture_rate(fps as i64);
        if fps != self.rate {
            self.reset_load();
            if let Some(deadline) = self.deadline.as_mut() {
                *deadline += 1.0 / fps as f64 - 1.0 / self.rate as f64;
            }
            self.rate = fps;
            self.relief = relief_rate(fps);
        }
    }

    /// Apply a relief transition, shifting an existing deadline by the delta
    /// between the relief period and the configured period.
    fn set_limited(&mut self, limited: bool) {
        if limited != self.limited {
            if let Some(deadline) = self.deadline.as_mut() {
                let delta = 1.0 / self.relief as f64 - 1.0 / self.rate as f64;
                *deadline += if limited { delta } else { -delta };
            }
            self.limited = limited;
        }
    }

    /// Forget all accumulated load evidence and leave relief.
    /// Used on pause, capture fault and explicit rate changes.
    pub fn reset_load(&mut self) {
        self.history = 0;
        self.hold = 0;
        self.set_limited(false);
    }

    /// Record the duration of one screen read, in milliseconds.
    ///
    /// Only reads are measured here; terminal, input and sleep time never
    /// influence the load cap. At rates at or below the relief floor there is
    /// nothing to relieve, so the observation is ignored.
    pub fn observe_read(&mut self, duration_ms: f64) {
        if self.rate <= RELIEF_HZ {
            return;
        }
        let slow = duration_ms * self.rate as f64 >= SLOW_READ_SHARE;
        self.history = (self.history << 1) | u16::from(slow);
        if self.limited {
            if self.hold > 0 {
                self.hold -= 1;
            }
            if self.hold == 0 && self.history.count_ones() <= 2 {
                self.set_limited(false);
            }
        } else if slow && self.history.count_ones() >= 8 {
            // Enter as soon as eight of the last sixteen reads are slow; a
            // single spike cannot change the cap and blocks are never split.
            self.hold = READ_WINDOW;
            self.set_limited(true);
        }
    }

    /// Time until the next grab slot opens (0 when due or not yet scheduled).
    pub fn remaining(&self, now: f64) -> f64 {
        self.deadline
            .map_or(0.0, |deadline| (deadline - now).max(0.0))
    }

    /// How long the main loop may sleep before its next tick.
    ///
    /// While a frame slot remains, sleep only until that deadline. Once the
    /// slot is due, a completed frame taken at the normal rate yields briefly
    /// (250 µs) so the next grab starts promptly; idle or failed ticks and
    /// relief-limited frames keep the configured poll interval.
    pub fn sleep_delay(&self, now: f64, poll_s: f64, completed: bool) -> f64 {
        let remaining = self.remaining(now);
        if remaining > 0.0 {
            poll_s.min(remaining)
        } else if completed && !self.limited {
            poll_s.min(0.00025)
        } else {
            poll_s
        }
    }

    /// Reserve the next frame slot if `now` has reached it.
    ///
    /// Returns `false` while the slot is still in the future; a rejected attempt
    /// never moves the deadline. A late frame sets the next deadline from the
    /// actual start (`now`), never from the missed deadline.
    pub fn take(&mut self, now: f64) -> bool {
        if let Some(deadline) = self.deadline {
            if now < deadline {
                return false;
            }
        }
        let rate = if self.limited { self.relief } else { self.rate };
        self.deadline = Some(now + 1.0 / rate as f64);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64, tolerance: f64, what: &str) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{what}: expected {expected}, got {actual}"
        );
    }

    #[test]
    fn constants_match_the_python_contract() {
        assert_eq!(CAPTURE_HZ, 60);
        assert_eq!(CAPTURE_RATES, [30, 60, 75, 90, 120, 144, 240]);
        near(FRAME_PERIOD, 1.0 / 60.0, 1e-12, "default period");
        assert_eq!(RELIEF_HZ, 60);
        for fps in [30u32, 60, 75, 90, 120] {
            assert_eq!(relief_rate(fps), 60, "relief for {fps}");
        }
        for fps in [144u32, 240] {
            assert_eq!(relief_rate(fps), 120, "relief for {fps}");
        }
    }

    #[test]
    fn capture_rate_accepts_only_the_supported_table() {
        for fps in [30i64, 60, 75, 90, 120, 144, 240] {
            assert_eq!(capture_rate(fps), fps as u32);
            assert_eq!(capture_rate_opt(Some(fps)), fps as u32);
        }
        for bad in [0i64, 1, 29, 59, 61, 100, 121, 300, -60] {
            assert_eq!(capture_rate(bad), CAPTURE_HZ, "invalid rate {bad}");
        }
        assert_eq!(capture_rate_opt(None), CAPTURE_HZ);
        // Values above u32::MAX also fall back rather than wrapping.
        assert_eq!(capture_rate(i64::MAX), CAPTURE_HZ);
    }

    #[test]
    fn slots_are_start_based_without_catch_up_credit() {
        let mut pacer = FramePacer::new(30);
        assert!(pacer.take(0.0), "first frame is immediate");
        assert!(!pacer.take(0.016), "no repeated capture within a slot");
        near(
            pacer.remaining(0.016),
            1.0 / 30.0 - 0.016,
            1e-12,
            "rejected attempt keeps the deadline",
        );
        assert!(
            !pacer.take(1.0 / 60.0),
            "the previous 60 Hz slot is no longer available"
        );
        assert!(pacer.take(1.0 / 30.0), "exact boundary permits a frame");
        assert!(pacer.take(12.345), "resume after long scheduler delay");
        assert!(!pacer.take(12.346), "no catch-up burst after long delay");
        near(
            pacer.remaining(12.345),
            1.0 / 30.0,
            1e-10,
            "next deadline based on actual recovery",
        );
    }

    #[test]
    fn idle_before_first_capture_uses_the_poll_interval() {
        let mut pacer = FramePacer::new(75);
        assert_eq!(pacer.sleep_delay(1.0, 0.002, false), 0.002);
        assert!(pacer.take(1.0));
        near(
            pacer.sleep_delay(1.013, 0.002, true),
            1.0 / 75.0 - 0.013,
            1e-10,
            "sleep bounded by deadline",
        );
        assert!(!pacer.take(1.013), "no early frame");
        assert_eq!(
            pacer.sleep_delay(1.04, 0.002, false),
            0.002,
            "failed capture keeps the poll wait"
        );
        assert_eq!(
            pacer.sleep_delay(10.0, 0.002, false),
            0.002,
            "idle waits stay normal after stalls"
        );
    }

    #[test]
    fn overdue_completed_frame_yields_only_a_quarter_millisecond() {
        let mut pacer = FramePacer::new(75);
        assert!(pacer.take(0.0));
        assert_eq!(pacer.sleep_delay(1.0, 0.002, true), 0.00025);
        assert_eq!(pacer.sleep_delay(1.0, 0.0001, true), 0.0001);
        assert_eq!(pacer.sleep_delay(1.0, 0.002, false), 0.002);
    }

    #[test]
    fn pressure_matrix_matches_the_pinned_rates() {
        // Ported from test_capture313.py::_pressure. 30/60 never enter relief
        // (observe_read returns early); 75+ enter on sustained slow reads.
        for fps in [30u32, 60, 75, 90, 120, 144, 240] {
            let mut pacer = FramePacer::new(fps);
            let mut now = 0.0;
            for (count, limited_expected) in
                [(1u32, false), (7, false), (8, true), (3, true), (2, false)]
            {
                for i in 0..16 {
                    assert!(pacer.take(now), "deadline missed at {fps} FPS");
                    pacer.observe_read(if i < count { 681.0 } else { 1.0 });
                    now = pacer.deadline.expect("deadline is always set after take");
                }
                let active = limited_expected && fps > 60;
                assert_eq!(
                    pacer.limited, active,
                    "{fps} FPS pressure after {count} slow samples"
                );
                assert_eq!(pacer.rate, fps, "selected rate remains unchanged");
                assert_eq!(
                    pacer.sleep_delay(now + 0.1, 0.002, true),
                    if active { 0.002 } else { 0.00025 },
                    "{fps} FPS sleep policy after block {count}"
                );
            }
        }
    }

    #[test]
    fn relief_extends_the_current_slot_once_and_manual_rate_wins() {
        let mut pacer = FramePacer::new(75);
        assert!(pacer.take(0.0));
        near(
            pacer.deadline.unwrap(),
            1.0 / 75.0,
            1e-12,
            "nominal first slot",
        );
        for i in 0..8 {
            if i > 0 {
                let due = pacer.deadline.unwrap();
                assert!(pacer.take(due));
            }
            pacer.observe_read(11.0);
        }
        assert!(pacer.limited, "eighth slow read enters relief");
        near(
            pacer.deadline.unwrap(),
            7.0 / 75.0 + 1.0 / 60.0,
            1e-10,
            "current slot extended on entry",
        );
        pacer.configure(90);
        assert!(
            !pacer.limited,
            "switching rates discards previous slow samples"
        );
        near(
            pacer.deadline.unwrap(),
            7.0 / 75.0 + 1.0 / 90.0,
            1e-10,
            "manual cap wins immediately without granting a burst",
        );
        assert_eq!(pacer.rate, 90);
        assert_eq!(pacer.relief, 60);
    }

    #[test]
    fn high_caps_use_the_120hz_relief_floor() {
        let mut pacer = FramePacer::new(240);
        assert_eq!(pacer.relief, 120);
        assert!(pacer.take(0.0));
        for _ in 0..8 {
            pacer.observe_read(4.5); // 4.5 ms * 240 = 1080 >= 800
        }
        assert!(pacer.limited);
        near(
            pacer.deadline.unwrap(),
            1.0 / 120.0,
            1e-12,
            "240 FPS relief runs at 120 Hz",
        );
        assert!(!pacer.take(1.0 / 120.0 - 1e-9));
        assert!(pacer.take(1.0 / 120.0));
        // 144 Hz: 6.0 ms * 144 = 864 >= 800 is slow; 5.4 ms is not.
        let mut pacer = FramePacer::new(144);
        for _ in 0..8 {
            pacer.observe_read(5.4);
        }
        assert!(
            !pacer.limited,
            "5.4 ms reads are below the 80% threshold at 144 Hz"
        );
        for _ in 0..8 {
            pacer.observe_read(6.0);
        }
        assert!(pacer.limited);
        assert_eq!(pacer.relief, 120);
    }

    #[test]
    fn relief_window_is_independent_of_phase() {
        // Ported from test_jitter314.py::_window.
        for offset in 0..16 {
            let mut pacer = FramePacer::new(75);
            for _ in 0..offset + 7 {
                pacer.observe_read(3.0);
            }
            for _ in 0..7 {
                pacer.observe_read(11.0);
            }
            assert!(!pacer.limited, "no early change, phase {offset}");
            pacer.observe_read(11.0);
            assert!(
                pacer.limited,
                "eighth slow read changes the cap, phase {offset}"
            );
            for _ in 0..15 {
                pacer.observe_read(1.0);
            }
            assert!(
                pacer.limited,
                "hold at least a full recovery window, phase {offset}"
            );
            pacer.observe_read(1.0);
            assert!(
                !pacer.limited,
                "light workload returns to the saved cap, phase {offset}"
            );
        }
        let mut pacer = FramePacer::new(75);
        for _ in 0..500 {
            pacer.observe_read(3.0);
        }
        pacer.observe_read(681.0);
        assert!(!pacer.limited, "a single long read cannot lower the cap");
        for _ in 0..6 {
            pacer.observe_read(12.0);
        }
        pacer.reset_load();
        pacer.observe_read(12.0);
        assert!(!pacer.limited, "idle boundaries clear previous evidence");
    }

    #[test]
    fn reset_load_removes_the_relief_extension_from_the_deadline() {
        let mut pacer = FramePacer::new(75);
        for _ in 0..8 {
            pacer.take(pacer.deadline.unwrap_or(0.0));
            pacer.observe_read(11.0);
        }
        assert!(pacer.limited);
        let extended = pacer.deadline.unwrap();
        pacer.reset_load();
        assert!(!pacer.limited);
        near(
            pacer.deadline.unwrap(),
            extended - (1.0 / 60.0 - 1.0 / 75.0),
            1e-12,
            "relief extension removed exactly once",
        );
        pacer.reset_load();
        near(
            pacer.deadline.unwrap(),
            extended - (1.0 / 60.0 - 1.0 / 75.0),
            1e-12,
            "repeated reset is idempotent",
        );
    }

    #[test]
    fn low_rates_ignore_read_observations() {
        for fps in [30u32, 60] {
            let mut pacer = FramePacer::new(fps);
            assert!(pacer.take(0.0));
            for _ in 0..64 {
                pacer.observe_read(1000.0);
            }
            assert!(!pacer.limited, "{fps} FPS has no lower relief cap");
            assert_eq!(pacer.deadline.unwrap(), 1.0 / fps as f64);
        }
    }

    #[test]
    fn configure_invalid_rate_falls_back_without_corrupting_the_schedule() {
        let mut pacer = FramePacer::new(75);
        assert!(pacer.take(1.0));
        pacer.configure(999);
        assert_eq!(pacer.rate, 60);
        near(
            pacer.deadline.unwrap(),
            1.0 + 1.0 / 60.0,
            1e-12,
            "phase preserved at the fallback rate",
        );
        pacer.configure(60);
        near(
            pacer.deadline.unwrap(),
            1.0 + 1.0 / 60.0,
            1e-12,
            "same-rate configure is a no-op",
        );
    }
}
