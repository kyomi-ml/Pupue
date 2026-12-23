//! Screen acquisition state, stall attribution and recovery, ported from
//! `core/runtime/capture.py`.
//!
//! The Python class was a mixin over `SimpleTrigger`. Here the bookkeeping is a
//! plain struct ([`CaptureMonitor`]) that owns every capture counter and timer;
//! the owner (`simple.rs`) performs the actual I/O and calls the methods below:
//!
//! * `new` / `apply_capture_limit` / `reset_frame_gap` — setup and pause/gate resets;
//! * [`CaptureMonitor::frame_processed`] — gap histogram, slow-stage attribution,
//!   peak-frame capture and relief accounting for one completed frame;
//! * [`CaptureMonitor::capture_fault`], [`CaptureMonitor::empty_frame`],
//!   [`CaptureMonitor::detector_failed`] — the three failure branches;
//! * [`CaptureMonitor::retry_capture_failed`] / [`CaptureMonitor::retry_capture_succeeded`]
//!   and [`CaptureMonitor::environment_change`] — retry and wake/display recovery;
//! * [`CaptureMonitor::capture_health`] / [`CaptureMonitor::capture_result`] —
//!   diagnostics and the `PUPUE_CAPTURE <json>` exit report.
//!
//! Side effects that belong to the trigger (`_report_state`, `_warn`, `_record`,
//! releasing the capture backend) are surfaced explicitly: log lines are queued
//! as [`CaptureEvent`]s for [`CaptureMonitor::take_events`], and faults return a
//! [`CaptureFault`] telling the caller whether to report `False` and release the
//! backend. No clock, device or thread is touched from this module.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pacing::FramePacer;

/// First retry delay after a failed capture reopen, in seconds.
pub const CAPTURE_RETRY_S: f64 = 1.0;
/// Upper bound for the exponential reopen backoff, in seconds.
pub const MAX_CAPTURE_RETRY_S: f64 = 5.0;
/// Passive (disarmed / dry-run) capture cadence: 30 Hz.
pub const BACKGROUND_CAPTURE_S: f64 = 1.0 / 30.0;
/// Two consecutive ticks without a frame at least this old trigger an immediate reopen.
pub const SILENT_FRAME_REOPEN_S: f64 = 0.15;
/// 0.1 ms bins from 0 to 200 ms; the last bin also contains all longer gaps.
pub const INTERVAL_BINS: usize = 2001;
/// Number of consecutive failures before the capture handle is released (25/50/100/200 ms).
pub const CAPTURE_RELEASE_AFTER: u64 = 3;
/// No-frame duration after which the capture pipeline is declared faulty.
pub const EMPTY_FRAME_FAULT_S: f64 = 0.5;

/// Cumulative slow-gap attribution counters. Field names match the Python dict.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowCounts {
    pub capture: u64,
    pub detector: u64,
    pub before_capture: u64,
    pub between_ticks: u64,
}

impl SlowCounts {
    /// Total number of attributed slow intervals across all stages.
    pub fn total(&self) -> u64 {
        self.capture + self.detector + self.before_capture + self.between_ticks
    }
}

/// The worst frame interval seen so far, with enough detail to explain it.
///
/// `at_ms` is milliseconds since `started_at` (or `None` before the watchdog
/// started), `limit` is the effective rate (relief when limited, 30 in passive
/// mode), `start_late_ms` measures scheduling lateness against the previous
/// grab's deadline and is `None` for interrupted or passive gaps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeakFrame {
    pub at_ms: Option<u64>,
    pub gap_ms: f64,
    pub limit: u32,
    pub between_ticks_ms: f64,
    pub before_capture_ms: f64,
    pub capture_ms: f64,
    pub detect_ms: f64,
    pub start_late_ms: Option<f64>,
    pub interrupted: bool,
}

/// A loop-health watchdog observation: the main loop did not advance for >=1 s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stall {
    pub phase: String,
    pub ms: u64,
}

/// Log lines queued by bookkeeping for the owner to forward to `_record`/`_warn`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureEvent {
    /// Timeline/journal record (`_record`).
    Record(String),
    /// Rate-limited user warning (`_warn`).
    Warn(String),
}

/// What the caller must do after [`CaptureMonitor::capture_fault`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CaptureFault {
    /// Always true: call `_report_state(False, now)` next.
    pub report_false: bool,
    /// True once three consecutive failures released the backend; call `_release_capture()`.
    pub release_capture: bool,
    /// When set, capture will be reopened at this time (`_capture_retry_at`).
    pub retry_at: Option<f64>,
}

/// Frame timing sink implemented by `diagnostics::Measurements`.
///
/// `summary(true)` must return an object keyed by stage (like
/// `diagnostics::summary_json`), each value `{samples, p50_ms, p95_ms, p99_ms?}`.
/// `capture_result` reads `frame_gap.p99_ms`; `performance::Performance` reads
/// `series("frame_gap", limit)`.
pub trait FrameMeasurements {
    /// Publish one completed frame (capture, detector and optional gap sample).
    fn observe_frame(&mut self, capture_ms: f64, detect_ms: f64, gap_ms: Option<f64>);
    /// Record one standalone stage measurement, in milliseconds.
    fn observe(&mut self, stage: &str, duration_ms: f64);
    /// The most recent `limit` samples of a stage (oldest first).
    fn series(&self, stage: &str, limit: usize) -> Vec<f64>;
    /// Stage summaries; with `include_p99` each stage includes `p99_ms`.
    fn summary(&self, include_p99: bool) -> Value;
}

/// Per-window capture health; serialized inside every `capture_result`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureHealth {
    pub backend: String,
    pub capture_limited: bool,
    pub limited_frames: u64,
    pub switches: u64,
    pub fallback_failures: u64,
    pub fallback_timeouts: u64,
    pub diagnosis: String,
    pub slow_stage: String,
    pub slow_ms: f64,
    pub slow_counts: SlowCounts,
}

/// Exit report printed as `PUPUE_CAPTURE <json>` after a bounded dry run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureResult {
    pub frames: u64,
    pub errors: u64,
    pub duration_s: f64,
    pub fps_limit: u32,
    pub frames_per_s: Option<f64>,
    pub peak_frame: Option<PeakFrame>,
    pub last_frame_ms: Option<f64>,
    pub max_gap_ms: f64,
    pub gaps_over_100ms: u64,
    pub reopens: u64,
    pub stalls: u64,
    pub recent_gap_p99_ms: Option<f64>,
    pub intervals: u64,
    pub over_60hz_budget: u64,
    pub over_120hz_budget: u64,
    pub gap_p50_ms: Option<f64>,
    pub gap_p95_ms: Option<f64>,
    pub gap_p99_ms: Option<f64>,
    pub backend: String,
    pub capture_limited: bool,
    pub limited_frames: u64,
    pub switches: u64,
    pub fallback_failures: u64,
    pub fallback_timeouts: u64,
    pub diagnosis: String,
    pub slow_stage: String,
    pub slow_ms: f64,
    pub slow_counts: SlowCounts,
    pub ok: bool,
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// All capture bookkeeping of the simple trigger, with no I/O.
#[derive(Debug, Clone)]
pub struct CaptureMonitor {
    // --- frame counters and health ------------------------------------------------
    pub frames: u64,
    pub errors: u64,
    pub loop_stalls: u64,
    pub reopens: u64,
    pub gap_count: u64,
    pub capture_failures: u64,
    /// Current reopen delay (starts at 1 s, doubles to 5 s on consecutive failures).
    pub reopen_delay: f64,
    /// Stage of the latest attributed slow interval, or empty when none.
    pub slow_stage: String,
    pub slow_ms: f64,
    pub slow_at: Option<f64>,
    pub slow_counts: SlowCounts,
    /// Frame pacer when the run loop has created one (paused/gate resets its load).
    pub frame_pacer: Option<FramePacer>,
    /// Frames processed while the pacer was in relief (cumulative, survives pause).
    pub limited_frames: u64,
    pub sample_started: Option<f64>,
    pub last_grab_at: Option<f64>,
    pub last_grab_end: Option<f64>,
    pub silent_ticks: u32,
    /// Selected capture cap (never the temporary relief rate).
    pub capture_hz: u32,
    /// Gap budget in ms: `max(1500 / hz, 2 * poll_ms)`.
    pub gap_budget_ms: f64,
    /// Empty when the pipeline is healthy; `capture error` / `detector error` otherwise.
    pub pipeline_fault: String,
    pub longest_gap_ms: f64,
    pub peak_frame: Option<PeakFrame>,
    pub last_processed: Option<f64>,
    pub last_stall: Option<Stall>,
    /// Current tick phase (`environment`, `USB`, `capture`, ...) for the watchdog.
    pub phase: String,
    /// 2001-bin frame-gap histogram (0.1 ms bins).
    pub intervals: Vec<u64>,
    pub interval_count: u64,
    pub slow_60: u64,
    pub slow_120: u64,
    pub last_tick: Option<f64>,
    pub started_at: Option<f64>,
    pub last_sample: Option<f64>,
    pub empty_since: Option<f64>,
    pub capture_error: bool,
    pub capture_retry_at: Option<f64>,
    /// Last reported colour state (`None` before the first frame or after a fault).
    pub last_present: Option<bool>,
    /// Next 30 Hz passive capture deadline (0 means due immediately).
    pub next_background_capture: f64,
    events: Vec<CaptureEvent>,
}

impl CaptureMonitor {
    /// Create monitor state for a configured rate and poll period.
    pub fn new(capture_hz: u32, poll_ms: i64) -> Self {
        let capture_hz = crate::pacing::capture_rate(capture_hz as i64);
        let gap_budget_ms = (1500.0 / capture_hz as f64).max(2.0 * poll_ms.max(0) as f64);
        CaptureMonitor {
            frames: 0,
            errors: 0,
            loop_stalls: 0,
            reopens: 0,
            gap_count: 0,
            capture_failures: 0,
            reopen_delay: CAPTURE_RETRY_S,
            slow_stage: String::new(),
            slow_ms: 0.0,
            slow_at: None,
            slow_counts: SlowCounts::default(),
            frame_pacer: None,
            limited_frames: 0,
            sample_started: None,
            last_grab_at: None,
            last_grab_end: None,
            silent_ticks: 0,
            capture_hz,
            gap_budget_ms,
            pipeline_fault: String::new(),
            longest_gap_ms: 0.0,
            peak_frame: None,
            last_processed: None,
            last_stall: None,
            phase: "startup".to_string(),
            intervals: vec![0; INTERVAL_BINS],
            interval_count: 0,
            slow_60: 0,
            slow_120: 0,
            last_tick: None,
            started_at: None,
            last_sample: None,
            empty_since: None,
            capture_error: false,
            capture_retry_at: None,
            last_present: None,
            next_background_capture: 0.0,
            events: Vec::new(),
        }
    }

    /// Drain queued log lines for the owner's `_record`/`_warn`.
    pub fn take_events(&mut self) -> Vec<CaptureEvent> {
        std::mem::take(&mut self.events)
    }

    /// Apply a changed capture limit, keeping the pacer phase and input polling.
    /// The owner also clears its diagnostics FPS window after calling this.
    pub fn apply_capture_limit(&mut self, capture_hz: u32, poll_ms: i64) {
        self.capture_hz = crate::pacing::capture_rate(capture_hz as i64);
        if let Some(pacer) = self.frame_pacer.as_mut() {
            pacer.configure(self.capture_hz);
        }
        self.gap_budget_ms = (1500.0 / self.capture_hz as f64).max(2.0 * poll_ms.max(0) as f64);
        self.reset_frame_gap();
    }

    /// Forget the previous frame and clear transient load pressure.
    /// Called on pause, gate blocks, trigger-off, zone moves and environment changes;
    /// no synthetic gap is created across the break.
    pub fn reset_frame_gap(&mut self) {
        if self.last_sample.is_some() {
            if let Some(pacer) = self.frame_pacer.as_mut() {
                pacer.reset_load();
            }
        }
        self.last_sample = None;
        self.empty_since = None;
        self.last_grab_at = None;
        self.last_grab_end = None;
    }

    /// Start the loop-health watchdog baseline (`_start_watch`).
    pub fn start_watch(&mut self, now: f64) {
        self.started_at = Some(now);
        self.last_tick = Some(now);
    }

    /// One observe-only watchdog poll.
    ///
    /// `last_tick_snapshot` is the value of `last_tick` read before `now` was
    /// sampled; `observed` remembers the last reported tick so a stall is
    /// recorded once. Returns the stall when the loop has not advanced for at
    /// least one second and the session is not paused.
    pub fn watch_step(
        &mut self,
        last_tick_snapshot: f64,
        now: f64,
        paused: bool,
        observed: &mut Option<f64>,
    ) -> Option<Stall> {
        if paused || *observed == Some(last_tick_snapshot) {
            return None;
        }
        if self.last_tick != Some(last_tick_snapshot) {
            return None;
        }
        if now - last_tick_snapshot < 1.0 {
            return None;
        }
        self.loop_stalls += 1;
        *observed = Some(last_tick_snapshot);
        let stall = Stall {
            phase: self.phase.clone(),
            ms: ((now - last_tick_snapshot) * 1000.0).round().max(0.0) as u64,
        };
        self.last_stall = Some(stall.clone());
        self.events.push(CaptureEvent::Record(format!(
            "Loop stalled · {}",
            self.phase
        )));
        Some(stall)
    }

    /// Account for one completed frame (`_frame_processed`).
    ///
    /// Call after the detector produced `(present, ratio)`, with `now` from the
    /// clock after detection, `tick` the tick-start timestamp, and `started` the
    /// grab-start timestamp (used only for scheduling lateness). When the pacer is
    /// limited this also counts the frame in `limited_frames`; the owner must
    /// call `pacer.observe_read(capture_ms)` immediately afterwards (as Python
    /// does) so the count reflects the state *before* this read is evaluated.
    #[allow(clippy::too_many_arguments)]
    pub fn frame_processed<M: FrameMeasurements + ?Sized>(
        &mut self,
        now: f64,
        tick: f64,
        capture_ms: f64,
        detect_ms: f64,
        background: bool,
        started: Option<f64>,
        measurements: &mut M,
    ) {
        let previous_sample = self.last_sample;
        let gap = previous_sample.map(|sample| (now - sample) * 1000.0);
        measurements.observe_frame(capture_ms, detect_ms, gap);
        if let Some(gap) = gap {
            if gap >= 0.0 {
                let index = ((gap * 10.0).round() as usize).min(INTERVAL_BINS - 1);
                self.intervals[index] += 1;
                self.interval_count += 1;
                if gap > 1000.0 / 60.0 {
                    self.slow_60 += 1;
                }
                if gap > 1000.0 / 120.0 {
                    self.slow_120 += 1;
                }
            }
            let mut budget = if background {
                self.gap_budget_ms.max(1500.0 * BACKGROUND_CAPTURE_S)
            } else {
                self.gap_budget_ms
            };
            if let Some(pacer) = self.frame_pacer.as_ref() {
                if pacer.limited {
                    budget = budget.max(1500.0 / pacer.relief as f64);
                }
            }
            let record = gap > self.longest_gap_ms;
            if gap > budget || record {
                let prior = previous_sample.unwrap_or(tick);
                // Time between ticks includes normal waiting; lateness is
                // measured separately against the previous grab's deadline.
                let between = ((tick - prior) * 1000.0).max(0.0);
                let before = (gap - between - capture_ms - detect_ms).max(0.0);
                let interrupted = self.capture_error || self.empty_since.is_some();
                if record {
                    self.longest_gap_ms = gap;
                    let mut limit = match self.frame_pacer.as_ref() {
                        Some(pacer) if pacer.limited => pacer.relief,
                        _ => self.capture_hz,
                    };
                    if background {
                        let background_limit = (1.0 / BACKGROUND_CAPTURE_S).round() as u32;
                        limit = limit.min(background_limit);
                    }
                    let late = if !interrupted
                        && !background
                        && self.frame_pacer.is_some()
                        && started.is_some()
                        && self.last_grab_at.is_some()
                    {
                        let started = started.unwrap_or(tick);
                        let last_grab = self.last_grab_at.unwrap_or(started);
                        Some(((started - last_grab) * 1000.0 - 1000.0 / limit as f64).max(0.0))
                    } else {
                        None
                    };
                    let elapsed = self
                        .started_at
                        .map(|started_at| ((now - started_at) * 1000.0).round().max(0.0) as u64);
                    self.peak_frame = Some(PeakFrame {
                        at_ms: elapsed,
                        gap_ms: round3(gap),
                        limit,
                        between_ticks_ms: round3(between),
                        before_capture_ms: round3(before),
                        capture_ms: round3(capture_ms),
                        detect_ms: round3(detect_ms),
                        start_late_ms: late.map(round3),
                        interrupted,
                    });
                }
                if gap > budget && !interrupted {
                    // The largest stage wins; ties keep the earlier stage
                    // (capture, detector, before_capture, between_ticks).
                    let mut stage = "capture";
                    let mut value = capture_ms;
                    if detect_ms > value {
                        stage = "detector";
                        value = detect_ms;
                    }
                    if before > value {
                        stage = "before_capture";
                        value = before;
                    }
                    if between > value {
                        stage = "between_ticks";
                        value = between;
                    }
                    self.slow_stage = stage.to_string();
                    self.slow_ms = value;
                    match stage {
                        "capture" => self.slow_counts.capture += 1,
                        "detector" => self.slow_counts.detector += 1,
                        "before_capture" => self.slow_counts.before_capture += 1,
                        _ => self.slow_counts.between_ticks += 1,
                    }
                    self.slow_at = Some(now);
                }
            }
            if gap > 100.0 {
                self.gap_count += 1;
                let reason = if self.slow_at == Some(now) {
                    format!(" · {}", self.slow_stage.replace('_', " "))
                } else {
                    String::new()
                };
                self.events.push(CaptureEvent::Record(format!(
                    "Frame interval {gap:.0} ms{reason}"
                )));
            }
        }
        self.last_processed = Some(now);
        self.last_sample = Some(now);
        self.capture_failures = 0;
        if self.frame_pacer.as_ref().is_some_and(|pacer| pacer.limited) {
            self.limited_frames += 1;
        }
    }

    /// `_capture_fault`: account for a failed grab, detector-independent step.
    ///
    /// Resets load/present/grab timing, increments errors and failure count,
    /// queues the 'Screen capture failed' record once per fault run and the
    /// warning `reason`, and after three consecutive failures returns
    /// `release_capture = true` with a 0.25 s -> 5 s exponential retry delay.
    /// The caller must call `_report_state(False, now)`. Pass
    /// `now.max(clock())` so a blocking graphics call cannot land the retry in
    /// the past.
    pub fn capture_fault(&mut self, now: f64, reason: &str) -> CaptureFault {
        if let Some(pacer) = self.frame_pacer.as_mut() {
            pacer.reset_load();
        }
        self.last_present = None;
        self.last_grab_end = None;
        self.silent_ticks = 0;
        self.errors += 1;
        if !self.capture_error {
            self.events
                .push(CaptureEvent::Record("Screen capture failed".to_string()));
        }
        self.capture_error = true;
        self.pipeline_fault = "capture error".to_string();
        self.events.push(CaptureEvent::Warn(reason.to_string()));
        self.capture_failures += 1;
        let mut fault = CaptureFault {
            report_false: true,
            release_capture: false,
            retry_at: self.capture_retry_at,
        };
        if self.capture_failures >= CAPTURE_RELEASE_AFTER {
            let exponent = (self.capture_failures - CAPTURE_RELEASE_AFTER).min(5);
            let delay = (0.25 * 2f64.powi(exponent as i32)).min(MAX_CAPTURE_RETRY_S);
            let retry_at = now + delay;
            self.capture_retry_at = Some(retry_at);
            self.empty_since = None;
            fault.release_capture = true;
            fault.retry_at = Some(retry_at);
        }
        fault
    }

    /// The `frame is None` branch: remember the first empty frame and raise the
    /// 500 ms no-frame fault. The caller reports `False` before calling this.
    pub fn empty_frame(&mut self, now: f64) -> Option<CaptureFault> {
        self.last_present = None;
        match self.empty_since {
            None => {
                self.empty_since = Some(now);
                None
            }
            Some(since) if now - since >= EMPTY_FRAME_FAULT_S => {
                Some(self.capture_fault(now, "Capture returned no frames for 500 ms"))
            }
            Some(_) => None,
        }
    }

    /// The detector-exception branch (`pipeline_fault = "detector error"`).
    /// The capture backend stays open; the caller reports `False` afterwards.
    pub fn detector_failed<M: FrameMeasurements + ?Sized>(
        &mut self,
        capture_ms: f64,
        detail: &str,
        measurements: &mut M,
    ) {
        self.errors += 1;
        if !self.capture_error {
            self.events
                .push(CaptureEvent::Record("Colour detector failed".to_string()));
        }
        self.capture_error = true;
        measurements.observe("capture", capture_ms);
        self.pipeline_fault = "detector error".to_string();
        self.events
            .push(CaptureEvent::Warn(format!("detect failed: {detail}")));
        self.reset_frame_gap();
    }

    /// A reopen attempt failed: back off (1 s, 2 s, 4 s, 5 s) and stay in error.
    /// `failed_at` must be `max(now, clock())`. Returns the new retry time.
    pub fn retry_capture_failed(&mut self, failed_at: f64, error_type: &str) -> f64 {
        let retry_at = failed_at + self.reopen_delay;
        self.capture_retry_at = Some(retry_at);
        self.reopen_delay = (2.0 * self.reopen_delay).min(MAX_CAPTURE_RETRY_S);
        self.errors += 1;
        self.capture_error = true;
        self.events.push(CaptureEvent::Warn(format!(
            "Screen capture recovery failed ({error_type})"
        )));
        retry_at
    }

    /// A reopen attempt succeeded: clear the pending retry and count the reopen.
    pub fn retry_capture_succeeded(&mut self) {
        self.capture_retry_at = None;
        self.reopen_delay = CAPTURE_RETRY_S;
        self.reopens += 1;
        self.events
            .push(CaptureEvent::Record("Screen capture reopened".to_string()));
    }

    /// `_handle_environment_change` state part.
    ///
    /// Clears present/grab/gap state and schedules an immediate reopen; wake
    /// always restarts the retry delay, a display change during an outage keeps
    /// the pending retry (so geometry bursts are coalesced). The caller releases
    /// the backend and handles disarm/link policy, then says `<reason>. Reopening
    /// capture.`. Returns the reason label.
    pub fn environment_change(&mut self, now: f64, resumed: bool) -> &'static str {
        let reason = if resumed {
            "Windows resumed from sleep"
        } else {
            "Display layout changed"
        };
        self.events.push(CaptureEvent::Record(reason.to_string()));
        self.last_present = None;
        self.last_grab_at = None;
        self.last_grab_end = None;
        self.silent_ticks = 0;
        self.capture_failures = 0;
        self.reset_frame_gap();
        if resumed || self.capture_retry_at.is_none() {
            self.capture_retry_at = Some(now);
            self.reopen_delay = CAPTURE_RETRY_S;
        }
        self.next_background_capture = 0.0;
        reason
    }

    /// `_background_monitoring`: dry-run or disarmed sessions capture at 30 Hz.
    pub fn background_monitoring(dry_run: bool, armed: bool) -> bool {
        !dry_run && !armed
    }

    /// Whether the passive 30 Hz deadline has been reached.
    pub fn background_due(&self, now: f64) -> bool {
        now >= self.next_background_capture
    }

    /// Advance the 30 Hz passive deadline by whole missed slots (no catch-up).
    /// Call after `pacer.take` accepted the grab.
    pub fn advance_background(&mut self, now: f64) {
        let deadline = if self.next_background_capture == 0.0 {
            now
        } else {
            self.next_background_capture
        };
        let missed = ((now - deadline) / BACKGROUND_CAPTURE_S).floor();
        self.next_background_capture = deadline + (missed + 1.0) * BACKGROUND_CAPTURE_S;
    }

    /// `_capture_health`: explain the latest slow interval without guessing.
    ///
    /// Precedence: paused, capture off, reopening display, pipeline fault, slow
    /// stage within the last 5 s, then healthy / waiting for frame.
    pub fn capture_health(
        &self,
        now: f64,
        paused: bool,
        trigger_on: bool,
        backend: &str,
    ) -> CaptureHealth {
        let diagnosis = if paused {
            "paused".to_string()
        } else if !trigger_on {
            "capture off".to_string()
        } else if self.capture_retry_at.is_some() {
            "reopening display".to_string()
        } else if !self.pipeline_fault.is_empty() {
            self.pipeline_fault.clone()
        } else if let Some(slow_at) = self.slow_at {
            if now - slow_at <= 5.0 {
                let prefix = if self.slow_stage == "capture" || self.slow_stage == "detector" {
                    "slow "
                } else {
                    "delay "
                };
                format!("{prefix}{}", self.slow_stage.replace('_', " "))
            } else if self.frames > 0 {
                "healthy".to_string()
            } else {
                "waiting for frame".to_string()
            }
        } else if self.frames > 0 {
            "healthy".to_string()
        } else {
            "waiting for frame".to_string()
        };
        CaptureHealth {
            backend: backend.to_string(),
            capture_limited: self.frame_pacer.as_ref().is_some_and(|pacer| pacer.limited),
            limited_frames: self.limited_frames,
            switches: 0,
            fallback_failures: 0,
            fallback_timeouts: 0,
            diagnosis,
            slow_stage: self.slow_stage.clone(),
            slow_ms: round3(self.slow_ms),
            slow_counts: self.slow_counts,
        }
    }

    /// Nearest-rank percentile from the 0.1 ms gap histogram.
    fn gap_percentile(&self, level: f64) -> Option<f64> {
        if self.interval_count == 0 {
            return None;
        }
        let mut seen: u64 = 0;
        for (index, count) in self.intervals.iter().enumerate() {
            seen += *count;
            if 100 * seen >= (level * self.interval_count as f64) as u64 {
                return Some(index as f64 / 10.0);
            }
        }
        None
    }

    /// `capture_result`: the bounded report printed as `PUPUE_CAPTURE <json>`.
    pub fn capture_result<M: FrameMeasurements + ?Sized>(
        &self,
        now: f64,
        paused: bool,
        trigger_on: bool,
        backend: &str,
        measurements: &M,
    ) -> CaptureResult {
        let age = self
            .last_processed
            .map(|last| round3((now - last) * 1000.0));
        let duration = match self.started_at {
            Some(started_at) => now - started_at,
            None => 0.0,
        };
        let summary = measurements.summary(true);
        let recent_p99 = summary
            .get("frame_gap")
            .and_then(|stage| stage.get("p99_ms"))
            .and_then(Value::as_f64);
        let health = self.capture_health(now, paused, trigger_on, backend);
        let ok = self.frames > 0
            && age.is_some_and(|age| age <= 1000.0)
            && !self.capture_error
            && self.capture_retry_at.is_none()
            && self.errors <= self.frames / 100;
        CaptureResult {
            frames: self.frames,
            errors: self.errors,
            duration_s: round3(duration),
            fps_limit: self.capture_hz,
            frames_per_s: if duration > 0.0 {
                Some(round2(self.frames as f64 / duration))
            } else {
                None
            },
            peak_frame: self.peak_frame.clone(),
            last_frame_ms: age,
            max_gap_ms: round3(self.longest_gap_ms),
            gaps_over_100ms: self.gap_count,
            reopens: self.reopens,
            stalls: self.loop_stalls,
            recent_gap_p99_ms: recent_p99.map(round3),
            intervals: self.interval_count,
            over_60hz_budget: self.slow_60,
            over_120hz_budget: self.slow_120,
            gap_p50_ms: self.gap_percentile(50.0),
            gap_p95_ms: self.gap_percentile(95.0),
            gap_p99_ms: self.gap_percentile(99.0),
            backend: health.backend,
            capture_limited: health.capture_limited,
            limited_frames: health.limited_frames,
            switches: health.switches,
            fallback_failures: health.fallback_failures,
            fallback_timeouts: health.fallback_timeouts,
            diagnosis: health.diagnosis,
            slow_stage: health.slow_stage,
            slow_ms: health.slow_ms,
            slow_counts: health.slow_counts,
            ok,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// In-memory `Measurements` matching the `diagnostics::Measurements` contract.
    #[derive(Default)]
    struct TestMeasurements {
        samples: BTreeMap<String, Vec<f64>>,
    }

    impl TestMeasurements {
        fn push(&mut self, stage: &str, value: f64) {
            if value.is_finite() && value >= 0.0 {
                self.samples
                    .entry(stage.to_string())
                    .or_default()
                    .push(value);
            }
        }
    }

    impl FrameMeasurements for TestMeasurements {
        fn observe_frame(&mut self, capture_ms: f64, detect_ms: f64, gap_ms: Option<f64>) {
            self.push("capture", capture_ms);
            self.push("detect", detect_ms);
            if let Some(gap) = gap_ms {
                self.push("frame_gap", gap);
            }
        }

        fn observe(&mut self, stage: &str, duration_ms: f64) {
            self.push(stage, duration_ms);
        }

        fn series(&self, stage: &str, limit: usize) -> Vec<f64> {
            let values = self.samples.get(stage).map(Vec::as_slice).unwrap_or(&[]);
            let start = values.len().saturating_sub(limit);
            values[start..].to_vec()
        }

        fn summary(&self, include_p99: bool) -> Value {
            let mut stages = serde_json::Map::new();
            for (stage, values) in &self.samples {
                if values.is_empty() {
                    continue;
                }
                let mut ranked = values.clone();
                ranked.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let n = ranked.len();
                let rank = |level: f64| ((level * n as f64).ceil() as usize).saturating_sub(1);
                let mut object = serde_json::Map::new();
                object.insert("samples".into(), n.into());
                object.insert("p50_ms".into(), ranked[rank(0.5)].into());
                object.insert("p95_ms".into(), ranked[rank(0.95)].into());
                if include_p99 {
                    object.insert("p99_ms".into(), ranked[rank(0.99)].into());
                }
                stages.insert(stage.clone(), Value::Object(object));
            }
            Value::Object(stages)
        }
    }

    fn mon(hz: u32) -> CaptureMonitor {
        let mut monitor = CaptureMonitor::new(hz, 2);
        monitor.started_at = Some(9.0);
        monitor.frame_pacer = Some(FramePacer::new(hz));
        monitor
    }

    #[test]
    fn peak_frame_records_capture_dominance_and_scheduling_lateness() {
        let mut m = mon(75);
        let mut measurements = TestMeasurements::default();
        // First frame establishes the baseline; no synthetic gap.
        m.frame_processed(10.0, 9.99, 2.0, 0.03, false, None, &mut measurements);
        assert_eq!(m.interval_count, 0);
        assert!(m.peak_frame.is_none());
        m.last_grab_at = Some(9.995);
        m.frame_processed(
            10.0638,
            10.010,
            52.0,
            0.3,
            false,
            Some(10.0115),
            &mut measurements,
        );
        let peak = m
            .capture_result(10.1, false, true, "fake", &measurements)
            .peak_frame
            .unwrap();
        assert_eq!(
            peak,
            PeakFrame {
                at_ms: Some(1064),
                gap_ms: 63.8,
                limit: 75,
                between_ticks_ms: 10.0,
                before_capture_ms: 1.5,
                capture_ms: 52.0,
                detect_ms: 0.3,
                start_late_ms: Some(3.167),
                interrupted: false,
            }
        );
        m.frame_processed(10.098, 10.096, 1.0, 0.03, false, None, &mut measurements);
        assert_eq!(
            m.capture_result(10.1, false, true, "fake", &measurements)
                .peak_frame,
            Some(peak.clone()),
            "a later slow tick cannot overwrite the peak"
        );
        // No gap spans a pause.
        m.reset_frame_gap();
        m.frame_processed(100.0, 99.99, 1.0, 0.1, false, None, &mut measurements);
        assert_eq!(
            m.capture_result(100.0, false, true, "fake", &measurements)
                .peak_frame,
            Some(peak.clone()),
            "reset_frame_gap does not create a synthetic gap"
        );
        // A gap across missing frames is marked and never claims scheduling delay.
        m.empty_since = Some(100.01);
        m.frame_processed(
            100.2,
            100.19,
            9.0,
            0.1,
            false,
            Some(100.19),
            &mut measurements,
        );
        let missing = m
            .capture_result(100.2, false, true, "fake", &measurements)
            .peak_frame
            .unwrap();
        assert!(missing.interrupted, "a gap across missing frames is marked");
        assert_eq!(
            missing.start_late_ms, None,
            "missing frames do not measure scheduling delay"
        );
        assert_eq!(missing.gap_ms, 200.0);
        m.empty_since = None;
        // Passive monitoring reports its own effective limit and no active deadline.
        m.frame_processed(
            100.5,
            100.49,
            9.0,
            0.1,
            true,
            Some(100.49),
            &mut measurements,
        );
        let idle = m
            .capture_result(100.5, false, true, "fake", &measurements)
            .peak_frame
            .unwrap();
        assert_eq!(
            idle.limit, 30,
            "passive monitoring reports its own effective limit"
        );
        assert_eq!(
            idle.start_late_ms, None,
            "passive schedule does not claim an active deadline"
        );
    }

    #[test]
    fn slow_gaps_are_attributed_to_the_largest_stage() {
        // 60 Hz + 2 ms poll: budget = max(25, 4) = 25 ms.
        let mut m = CaptureMonitor::new(60, 2);
        assert_eq!(m.gap_budget_ms, 25.0);
        let mut measurements = TestMeasurements::default();
        m.frame_processed(0.0, 0.0, 1.0, 0.1, false, Some(0.0), &mut measurements);
        // 50 ms gap: 35 ms capture, 5 ms detector, 5 ms between ticks, 10 ms before.
        m.frame_processed(
            0.05,
            0.005,
            35.0,
            5.0,
            false,
            Some(0.001),
            &mut measurements,
        );
        assert_eq!(m.slow_stage, "capture");
        assert_eq!(m.slow_ms, 35.0);
        assert_eq!(m.slow_counts.capture, 1);
        assert_eq!(m.slow_at, Some(0.05));
        assert_eq!(m.longest_gap_ms.round(), 50.0);
        assert_eq!(m.intervals[500], 1, "50 ms lands in the 500th 0.1 ms bin");
        assert_eq!((m.slow_60, m.slow_120, m.interval_count), (1, 1, 1));
        assert_eq!(m.last_stall, None);
        let events = m.take_events();
        assert!(
            events.is_empty(),
            "a 50 ms gap is below the 100 ms record threshold"
        );
        // Next gap is 120 ms with the detector dominating; it is recorded and counted.
        m.frame_processed(0.17, 0.10, 1.0, 100.0, false, Some(0.14), &mut measurements);
        assert_eq!(m.slow_stage, "detector");
        assert_eq!(m.slow_counts.detector, 1);
        assert_eq!(m.slow_counts.capture, 1);
        assert_eq!(m.gap_count, 1);
        let events = m.take_events();
        assert_eq!(
            events,
            vec![CaptureEvent::Record(
                "Frame interval 120 ms · detector".into()
            )]
        );
        // The 200 ms bin also collects every longer gap.
        m.frame_processed(0.50, 0.49, 1.0, 1.0, false, Some(0.48), &mut measurements);
        assert_eq!(m.intervals[2000], 1);
        assert_eq!(m.intervals.iter().sum::<u64>(), m.interval_count);
        // Peak is the longest gap and the stage counters are independent.
        assert_eq!(m.peak_frame.as_ref().unwrap().gap_ms, 330.0);
        assert_eq!(m.slow_counts.total(), 3);
    }

    #[test]
    fn tie_between_stages_keeps_the_earlier_stage() {
        let mut m = CaptureMonitor::new(60, 2);
        let mut measurements = TestMeasurements::default();
        m.frame_processed(0.0, 0.0, 1.0, 0.1, false, None, &mut measurements);
        // gap 50, between 15, capture 15, detector 15, before 5 -> three-way
        // tie; Python max() keeps the first key (capture).
        m.frame_processed(
            0.05,
            0.015,
            15.0,
            15.0,
            false,
            Some(0.02),
            &mut measurements,
        );
        assert_eq!(m.slow_stage, "capture");
        assert_eq!(m.slow_ms, 15.0);
    }

    #[test]
    fn relief_budget_avoids_labeling_regular_60hz_frames_as_delays() {
        // Ported from test_capture313.py lines 100-116.
        let mut m = CaptureMonitor::new(120, 2);
        m.frame_pacer = Some(FramePacer::new(120));
        for _ in 0..16 {
            m.frame_pacer.as_mut().unwrap().observe_read(8.0);
        }
        assert!(
            m.frame_pacer.as_ref().unwrap().limited,
            "slow 120 FPS reads enter the lower cap"
        );
        let delays = m.slow_counts.total();
        let before_count = m.interval_count;
        let mut measurements = TestMeasurements::default();
        let mut t = 20.0;
        for _ in 0..17 {
            m.frame_processed(
                t,
                t - 0.005,
                5.0,
                0.0,
                false,
                Some(t - 0.002),
                &mut measurements,
            );
            t += 1.0 / 60.0;
        }
        assert_eq!(
            m.slow_counts.total(),
            delays,
            "regular 60 FPS relief frames are not labeled delays"
        );
        assert_eq!(
            m.interval_count - before_count,
            16,
            "raw histogram still counts every interval"
        );
        m.frame_processed(
            t + 0.030,
            t + 0.025,
            5.0,
            0.0,
            false,
            Some(t + 0.02),
            &mut measurements,
        );
        assert_eq!(
            m.slow_counts.total(),
            delays + 1,
            "real late frames still count during relief"
        );
    }

    #[test]
    fn limited_frames_are_counted_before_each_read_is_evaluated() {
        // Mirrors test_capture313.py: 8 slow frames enter relief on the eighth
        // read; 14 more frames are processed before the window recovers.
        let mut m = CaptureMonitor::new(75, 2);
        m.frame_pacer = Some(FramePacer::new(75));
        let mut measurements = TestMeasurements::default();
        for i in 0..32 {
            let tick = i as f64 * 0.02;
            m.frame_processed(
                tick,
                tick - 0.005,
                11.0,
                0.0,
                false,
                Some(tick),
                &mut measurements,
            );
            let slow = if i < 16 { 11.0 } else { 3.0 };
            m.frame_pacer.as_mut().unwrap().observe_read(slow);
        }
        assert_eq!(m.frames, 0, "frame counting belongs to the owner");
        assert_eq!(m.interval_count, 31);
        assert_eq!(
            m.limited_frames,
            8 + 14,
            "only reads under relief are counted"
        );
        assert!(
            !m.frame_pacer.as_ref().unwrap().limited,
            "normal reads restore the original rate"
        );
    }

    #[test]
    fn faults_are_counted_once_and_release_after_three_failures_with_backoff() {
        let mut m = CaptureMonitor::new(60, 2);
        m.last_present = Some(true);
        m.last_grab_end = Some(0.5);
        m.silent_ticks = 2;
        let first = m.capture_fault(1.0, "capture failed: Boom: nope");
        assert!(first.report_false);
        assert!(!first.release_capture);
        assert_eq!(first.retry_at, None);
        assert_eq!((m.errors, m.capture_failures), (1, 1));
        assert!(m.capture_error);
        assert_eq!(m.pipeline_fault, "capture error");
        assert_eq!(m.last_present, None);
        assert_eq!(m.last_grab_end, None);
        assert_eq!(m.silent_ticks, 0);
        assert_eq!(
            m.take_events(),
            vec![
                CaptureEvent::Record("Screen capture failed".into()),
                CaptureEvent::Warn("capture failed: Boom: nope".into()),
            ]
        );
        let second = m.capture_fault(1.1, "again");
        assert!(!second.release_capture, "two failures keep the same handle");
        assert_eq!(
            m.take_events(),
            vec![CaptureEvent::Warn("again".into())],
            "the record is emitted once per fault run"
        );
        let third = m.capture_fault(1.2, "third");
        assert!(third.release_capture, "three failures release the handle");
        assert_eq!(
            third.retry_at,
            Some(1.45),
            "first release backoff is 0.25 s"
        );
        assert_eq!(m.capture_retry_at, Some(1.45));
        assert_eq!(m.empty_since, None);
        // 0.5, 1, 2, 4, 5, 5 seconds for the following consecutive failures.
        for (now, expected) in [
            (1.45, 1.95),
            (2.0, 3.0),
            (3.0, 5.0),
            (5.0, 9.0),
            (9.0, 14.0),
            (14.0, 19.0),
        ] {
            let fault = m.capture_fault(now, "x");
            assert_eq!(fault.retry_at, Some(expected), "backoff from {now}");
        }
    }

    #[test]
    fn empty_frames_raise_the_fault_only_after_half_a_second() {
        let mut m = CaptureMonitor::new(60, 2);
        m.last_present = Some(true);
        assert_eq!(m.empty_frame(1.0), None);
        assert_eq!(m.empty_since, Some(1.0));
        assert_eq!(m.last_present, None);
        assert_eq!(m.empty_frame(1.2), None);
        let fault = m
            .empty_frame(1.5)
            .expect("500 ms without frames raises the fault");
        assert!(fault.report_false);
        assert_eq!(m.errors, 1);
        assert_eq!(
            m.take_events(),
            vec![
                CaptureEvent::Record("Screen capture failed".into()),
                CaptureEvent::Warn("Capture returned no frames for 500 ms".into()),
            ]
        );
    }

    #[test]
    fn detector_failure_keeps_the_backend_open_and_records_once() {
        let mut m = CaptureMonitor::new(60, 2);
        let mut measurements = TestMeasurements::default();
        m.frame_processed(0.0, 0.0, 1.0, 0.1, false, None, &mut measurements);
        m.detector_failed(25.5, "Boom: bad frame", &mut measurements);
        assert_eq!(m.errors, 1);
        assert!(m.capture_error);
        assert_eq!(m.pipeline_fault, "detector error");
        assert_eq!(
            m.last_sample, None,
            "the frame gap resets after a detector error"
        );
        assert_eq!(m.capture_retry_at, None, "the capture handle stays open");
        assert_eq!(measurements.series("capture", 1), vec![25.5]);
        assert_eq!(
            m.take_events(),
            vec![
                CaptureEvent::Record("Colour detector failed".into()),
                CaptureEvent::Warn("detect failed: Boom: bad frame".into()),
            ]
        );
        m.detector_failed(26.0, "Boom again", &mut measurements);
        assert_eq!(m.errors, 2);
        let events = m.take_events();
        assert_eq!(events.len(), 1, "record once per error run");
        assert!(matches!(events[0], CaptureEvent::Warn(_)));
    }

    #[test]
    fn reopen_backoff_doubles_to_five_seconds_and_resets_on_success() {
        let mut m = CaptureMonitor::new(60, 2);
        assert_eq!(m.reopen_delay, 1.0);
        assert_eq!(m.retry_capture_failed(10.0, "OSError"), 11.0);
        assert_eq!(m.reopen_delay, 2.0);
        assert_eq!(m.retry_capture_failed(11.0, "OSError"), 13.0);
        assert_eq!(m.reopen_delay, 4.0);
        assert_eq!(m.retry_capture_failed(13.0, "OSError"), 17.0);
        assert_eq!(m.reopen_delay, 5.0);
        assert_eq!(m.retry_capture_failed(17.0, "OSError"), 22.0);
        assert_eq!(m.reopen_delay, 5.0);
        assert_eq!((m.errors, m.capture_error), (4, true));
        let warnings = m.take_events();
        assert_eq!(warnings.len(), 4);
        assert!(
            matches!(&warnings[0], CaptureEvent::Warn(text) if text == "Screen capture recovery failed (OSError)")
        );
        m.retry_capture_succeeded();
        assert_eq!(m.capture_retry_at, None);
        assert_eq!(m.reopen_delay, 1.0);
        assert_eq!(m.reopens, 1);
        assert_eq!(
            m.take_events(),
            vec![CaptureEvent::Record("Screen capture reopened".into())]
        );
        assert_eq!(
            m.retry_capture_failed(30.0, "E"),
            31.0,
            "backoff restarts at one second"
        );
    }

    #[test]
    fn environment_change_schedules_reopen_and_coalesces_display_events() {
        let mut m = CaptureMonitor::new(75, 2);
        m.last_present = Some(true);
        m.last_grab_at = Some(2.0);
        m.last_grab_end = Some(2.01);
        m.last_sample = Some(2.0);
        m.capture_failures = 2;
        m.silent_ticks = 3;
        m.capture_fault(2.5, "fault");
        m.capture_fault(2.6, "fault");
        m.capture_fault(2.7, "fault");
        m.take_events();
        assert_eq!(m.capture_retry_at, Some(3.7));
        // During an outage, a display change must not postpone the pending retry.
        assert_eq!(m.environment_change(2.8, false), "Display layout changed");
        assert_eq!(m.capture_retry_at, Some(3.7));
        assert_eq!(m.capture_failures, 0);
        assert_eq!(m.last_present, None);
        assert_eq!(m.last_grab_at, None);
        assert_eq!(m.last_grab_end, None);
        assert_eq!(m.last_sample, None);
        assert_eq!(m.silent_ticks, 0);
        assert_eq!(m.reopen_delay, 1.0);
        assert_eq!(
            m.take_events(),
            vec![CaptureEvent::Record("Display layout changed".into())]
        );
        // A wake always restarts the retry delay and reopens immediately.
        assert_eq!(
            m.environment_change(9.0, true),
            "Windows resumed from sleep"
        );
        assert_eq!(m.capture_retry_at, Some(9.0));
        assert_eq!(m.reopen_delay, 1.0);
        // With no retry pending, a display change schedules one immediately.
        m.capture_retry_at = None;
        assert_eq!(m.environment_change(10.0, false), "Display layout changed");
        assert_eq!(m.capture_retry_at, Some(10.0));
    }

    #[test]
    fn passive_schedule_uses_exact_30hz_slots_without_catching_up() {
        let mut m = CaptureMonitor::new(60, 2);
        assert!(m.background_due(0.0));
        m.advance_background(0.0);
        assert!((m.next_background_capture - 1.0 / 30.0).abs() < 1e-12);
        assert!(!m.background_due(0.01));
        // A long stall skips missed slots: the next deadline is one slot after
        // the recorded grid point, never a cascade of immediate grabs.
        m.advance_background(2.0);
        let next = m.next_background_capture;
        assert!(next > 2.0 && next <= 2.0 + 1.0 / 30.0, "next={next}");
        let missed: f64 = ((2.0_f64 - 1.0 / 30.0) / (1.0 / 30.0)).floor();
        assert!((next - (1.0 / 30.0 + (missed + 1.0) / 30.0)).abs() < 1e-9);
        assert!(!m.background_due(2.0) || next <= 2.0);
    }

    #[test]
    fn health_diagnosis_precedence_and_result_ok_rules() {
        let mut m = CaptureMonitor::new(60, 2);
        let mut measurements = TestMeasurements::default();
        assert_eq!(
            m.capture_health(0.0, false, true, "gdi").diagnosis,
            "waiting for frame"
        );
        m.frames = 1;
        assert_eq!(
            m.capture_health(0.0, false, true, "gdi").diagnosis,
            "healthy"
        );
        assert_eq!(m.capture_health(0.0, true, true, "gdi").diagnosis, "paused");
        assert_eq!(
            m.capture_health(0.0, false, false, "gdi").diagnosis,
            "capture off"
        );
        m.capture_retry_at = Some(1.0);
        assert_eq!(
            m.capture_health(0.0, false, true, "gdi").diagnosis,
            "reopening display"
        );
        m.capture_retry_at = None;
        m.pipeline_fault = "detector error".into();
        assert_eq!(
            m.capture_health(0.0, false, true, "gdi").diagnosis,
            "detector error"
        );
        m.pipeline_fault.clear();
        m.slow_stage = "between_ticks".into();
        m.slow_ms = 35.0;
        m.slow_at = Some(10.0);
        assert_eq!(
            m.capture_health(12.0, false, true, "gdi").diagnosis,
            "delay between ticks"
        );
        m.slow_stage = "capture".into();
        assert_eq!(
            m.capture_health(15.0, false, true, "gdi").diagnosis,
            "slow capture"
        );
        assert_eq!(
            m.capture_health(15.01, false, true, "gdi").diagnosis,
            "healthy"
        );
        let health = m.capture_health(15.01, false, true, "gdi");
        assert_eq!(health.backend, "gdi");
        assert_eq!(health.slow_ms, 35.0);
        // Result health: fresh frame, no error -> ok; stale frame or errors -> not ok.
        m.slow_at = None;
        m.last_processed = Some(9.5);
        m.frames = 1000;
        m.errors = 10;
        m.started_at = Some(0.0);
        measurements.observe_frame(1.0, 0.1, Some(5.0));
        m.frame_processed(10.0, 9.99, 2.0, 0.1, false, None, &mut measurements);
        let result = m.capture_result(10.2, false, true, "gdi", &measurements);
        assert!(result.ok, "fresh healthy capture is ok");
        assert_eq!(result.frames_per_s, Some(98.04));
        assert!(result.recent_gap_p99_ms.is_some());
        assert_eq!(result.diagnosis, "healthy");
        let stale = m.capture_result(12.0, false, true, "gdi", &measurements);
        assert!(!stale.ok, "a frame older than one second is unhealthy");
        assert_eq!(stale.last_frame_ms, Some(2000.0));
        let errored = m.capture_result(10.2, false, true, "gdi", &measurements);
        m.capture_error = true;
        assert!(!m.capture_result(10.2, false, true, "gdi", &measurements).ok);
        assert!(
            errored.ok,
            "previous state was healthy before the error flag"
        );
        m.capture_error = false;
        m.errors = 11; // > frames / 100 (10)
        assert!(!m.capture_result(10.2, false, true, "gdi", &measurements).ok);
        let json = serde_json::to_value(m.capture_result(10.2, false, true, "gdi", &measurements))
            .unwrap();
        for key in [
            "frames",
            "errors",
            "duration_s",
            "fps_limit",
            "frames_per_s",
            "peak_frame",
            "last_frame_ms",
            "max_gap_ms",
            "gaps_over_100ms",
            "reopens",
            "stalls",
            "recent_gap_p99_ms",
            "intervals",
            "over_60hz_budget",
            "over_120hz_budget",
            "gap_p50_ms",
            "gap_p95_ms",
            "gap_p99_ms",
            "backend",
            "capture_limited",
            "limited_frames",
            "switches",
            "fallback_failures",
            "fallback_timeouts",
            "diagnosis",
            "slow_stage",
            "slow_ms",
            "slow_counts",
            "ok",
        ] {
            assert!(json.get(key).is_some(), "capture result misses {key}");
        }
        assert_eq!(json["slow_counts"]["between_ticks"], 0);
    }

    #[test]
    fn histogram_percentiles_match_nearest_rank() {
        let mut m = CaptureMonitor::new(60, 2);
        let mut measurements = TestMeasurements::default();
        m.frame_processed(0.0, 0.0, 1.0, 0.1, false, None, &mut measurements);
        // 56 gaps of 16.7 ms, 3 of 20 ms, 1 of 35 ms.
        let mut t = 0.0;
        for _ in 0..56 {
            t += 0.0167;
            m.frame_processed(
                t,
                t - 0.002,
                1.0,
                0.1,
                false,
                Some(t - 0.001),
                &mut measurements,
            );
        }
        for _ in 0..3 {
            t += 0.020;
            m.frame_processed(
                t,
                t - 0.002,
                1.0,
                0.1,
                false,
                Some(t - 0.001),
                &mut measurements,
            );
        }
        t += 0.035;
        m.frame_processed(
            t,
            t - 0.002,
            1.0,
            0.1,
            false,
            Some(t - 0.001),
            &mut measurements,
        );
        let result = m.capture_result(t, false, true, "gdi", &measurements);
        assert_eq!(
            (result.gap_p50_ms, result.gap_p95_ms, result.gap_p99_ms),
            (Some(16.7), Some(20.0), Some(35.0))
        );
        assert!(result.over_60hz_budget >= 14, "gaps above 16.67 ms count");
        assert_eq!(result.intervals, 60);
    }

    #[test]
    fn watchdog_records_a_stall_once_per_observation() {
        let mut m = CaptureMonitor::new(60, 2);
        m.start_watch(5.0);
        m.phase = "console".into();
        let mut observed = None;
        assert_eq!(
            m.watch_step(5.0, 5.5, false, &mut observed),
            None,
            "under one second"
        );
        let stall = m
            .watch_step(5.0, 6.25, false, &mut observed)
            .expect("stall recorded");
        assert_eq!(
            stall,
            Stall {
                phase: "console".into(),
                ms: 1250
            }
        );
        assert_eq!(m.last_stall.as_ref(), Some(&stall));
        assert_eq!(m.loop_stalls, 1);
        assert_eq!(
            m.watch_step(5.0, 7.0, false, &mut observed),
            None,
            "same tick only once"
        );
        assert_eq!(
            m.take_events(),
            vec![CaptureEvent::Record("Loop stalled · console".into())]
        );
        // The main loop advancing during the poll means no stall.
        assert_eq!(m.watch_step(5.0, 8.0, false, &mut observed), None);
        m.last_tick = Some(8.0);
        assert_eq!(
            m.watch_step(8.0, 9.5, false, &mut observed).unwrap().ms,
            1500
        );
        // Paused sessions never report loop stalls.
        assert_eq!(m.watch_step(8.0, 10.5, true, &mut observed), None);
        assert_eq!(m.loop_stalls, 2);
    }
}
