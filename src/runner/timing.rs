//! Fixed-size timings for the host. A completed HID write cannot prove when
//! the physical switch changed or when a game received a click.
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const WINDOW_S: u64 = 300;
const HISTORY: usize = 12;
pub(super) const MAX_AGE_MS: i64 = 100;

#[derive(Default)]
struct Stat {
    n: u64,
    sum_us: f64,
    peak_us: f64,
}
impl Stat {
    fn observe(&mut self, ms: f64) {
        if ms.is_finite() && ms >= 0.0 {
            self.n += 1;
            self.sum_us += ms * 1000.0;
            self.peak_us = self.peak_us.max(ms * 1000.0);
        }
    }
    fn summary(&self) -> Value {
        if self.n == 0 {
            return Value::Null;
        }
        json!({"samples":self.n,"mean_ms":(self.sum_us/self.n as f64).round()/1000.0,
               "max_ms":self.peak_us.round()/1000.0})
    }
}
#[derive(Default)]
pub(super) struct Window {
    at: u64,
    pub(super) expired: u64,
    age: Stat,
    onset_write: Stat,
    status: Stat,
    gap: Stat,
}
impl Window {
    fn summary(&self) -> Value {
        json!({"start_s":self.at,"frame_age":self.age.summary(),"gap":self.gap.summary(),
        "onset_write":self.onset_write.summary(),"status_rtt":self.status.summary(),"expired":self.expired})
    }
}
#[derive(Debug, Clone, Copy)]
struct Stall {
    stage: &'static str,
    end: f64,
    duration: Duration,
}
impl Stall {
    fn summary(self) -> Value {
        json!({"stage":self.stage,"at_ms":(self.end*1000.0).round() as u64,
        "duration_ms":self.duration.as_micros() as f64/1000.0})
    }
}

pub(super) struct Timing {
    phase: &'static str,
    changed: Instant,
    longest: Option<Stall>,
    last: Option<Stall>,
    count: u64,
    first: Window,
    recent: VecDeque<Window>,
    pub(super) expired: u64,
}
impl Timing {
    pub(super) fn new() -> Self {
        Self {
            phase: "startup",
            changed: Instant::now(),
            longest: None,
            last: None,
            count: 0,
            first: Window::default(),
            recent: VecDeque::with_capacity(HISTORY),
            expired: 0,
        }
    }
    pub(super) fn enter(&mut self, phase: &'static str, started: Instant) {
        let now = Instant::now();
        let duration = now.saturating_duration_since(self.changed);
        if duration >= Duration::from_millis(MAX_AGE_MS as u64) {
            let stall = Stall {
                stage: self.phase,
                end: now.saturating_duration_since(started).as_secs_f64(),
                duration,
            };
            self.last = Some(stall);
            if self.longest.is_none_or(|s| s.duration < duration) {
                self.longest = Some(stall);
            }
            self.count += 1;
        }
        self.phase = phase;
        self.changed = now;
    }
    fn window(&mut self, now: f64) -> &mut Window {
        let at = now as u64 / WINDOW_S * WINDOW_S;
        if at == 0 {
            return &mut self.first;
        }
        if self.recent.back().is_none_or(|w| w.at != at) {
            if self.recent.len() >= HISTORY {
                self.recent.pop_front();
            }
            self.recent.push_back(Window {
                at,
                ..Window::default()
            });
        }
        self.recent.back_mut().expect("window just inserted")
    }
    pub(super) fn frame(&mut self, now: f64, age_ms: f64, gap: Option<f64>, expired: bool) {
        self.expired += u64::from(expired);
        let window = self.window(now);
        window.age.observe(age_ms);
        if let Some(gap) = gap {
            window.gap.observe(gap);
        }
        window.expired += u64::from(expired);
    }
    pub(super) fn onset(&mut self, now: f64, elapsed_ms: f64) {
        self.window(now).onset_write.observe(elapsed_ms);
    }
    pub(super) fn status(&mut self, now: f64, ms: f64) {
        self.window(now).status.observe(ms);
    }
    pub(super) fn report(&self) -> Value {
        json!({"window_s":WINDOW_S,"slow_steps":self.count,"longest_step":self.longest.map(Stall::summary),
        "last_slow_step":self.last.map(Stall::summary),"windows":std::iter::once(&self.first).chain(&self.recent).map(Window::summary).collect::<Vec<_>>()})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_windows_keep_startup_and_the_last_hour_separate() {
        let mut t = Timing::new();
        for n in 0..200 {
            let now = (n * 300) as f64;
            t.frame(now, 8.0, Some(12.0), false);
            t.onset(now, n as f64 + 0.125);
            t.status(now, 4.0);
        }
        t.frame(59701.0, 1200.0, Some(1210.0), true);
        let r = t.report();
        let w = r["windows"].as_array().unwrap();
        assert_eq!(w.len(), 13);
        assert_eq!(w[0]["onset_write"]["mean_ms"], 0.125);
        assert_eq!(w[12]["onset_write"]["mean_ms"], 199.125);
        assert_eq!(w[12]["frame_age"]["max_ms"], 1200.0);
        assert_eq!(w[12]["expired"], 1);
    }
    #[test]
    fn slow_step_is_attributed_to_the_work_that_just_finished() {
        let mut t = Timing::new();
        let start = Instant::now() - Duration::from_secs(10);
        t.enter("capture", start);
        t.changed -= Duration::from_millis(1350);
        t.enter("detect", start);
        t.changed -= Duration::from_millis(420);
        t.enter("metrics", start);
        let r = t.report();
        assert_eq!(r["longest_step"]["stage"], "capture");
        assert_eq!(r["last_slow_step"]["stage"], "detect");
        assert_eq!(r["slow_steps"], 2);
    }
}
