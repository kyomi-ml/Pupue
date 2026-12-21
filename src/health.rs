//! Connection-quality tracker retained from the Python runtime health module.
//!
//! The native runner keeps its counters inline for the hot path; this small
//! value object is available to diagnostics/tests and mirrors the original
//! reply/late/timeout/miss accounting.

use serde_json::{json, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnectionHealth {
    pub replies: u64,
    pub late_replies: u64,
    pub timeouts: u64,
    pub sync_timeouts: u64,
    pub io_errors: u64,
    pub reconnect_attempts: u64,
    pub consecutive_misses: u64,
    pub last_reply_at: Option<f64>,
    pub last_reply_latency_ms: Option<f64>,
}

impl ConnectionHealth {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reply(&mut self, now: f64, latency_ms: Option<f64>, late: bool) {
        self.replies += 1;
        if late {
            self.late_replies += 1;
        }
        self.consecutive_misses = 0;
        self.last_reply_at = Some(now);
        if let Some(latency_ms) = latency_ms {
            self.last_reply_latency_ms = Some(latency_ms);
        }
    }

    pub fn miss(&mut self) -> u64 {
        self.consecutive_misses += 1;
        self.consecutive_misses
    }

    pub fn timeout(&mut self) {
        self.timeouts += 1;
        self.miss();
    }

    pub fn sync_timeout(&mut self) {
        self.sync_timeouts += 1;
    }

    pub fn io_error(&mut self) {
        self.io_errors += 1;
    }

    pub fn reconnect(&mut self) {
        self.reconnect_attempts += 1;
    }

    pub fn reply_age_s(&self, now: f64) -> Option<f64> {
        self.last_reply_at.map(|at| (now - at).max(0.0))
    }

    pub fn snapshot(&self, now: f64) -> Value {
        json!({
            "replies": self.replies,
            "late_replies": self.late_replies,
            "timeouts": self.timeouts,
            "sync_timeouts": self.sync_timeouts,
            "io_errors": self.io_errors,
            "reconnect_attempts": self.reconnect_attempts,
            "consecutive_misses": self.consecutive_misses,
            "last_reply_age_s": self.reply_age_s(now),
            "last_reply_latency_ms": self.last_reply_latency_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_resets_misses_and_reports_age() {
        let mut health = ConnectionHealth::new();
        health.miss();
        health.miss();
        assert_eq!(health.consecutive_misses, 2);
        health.reply(10.0, Some(2.5), false);
        assert_eq!(health.consecutive_misses, 0);
        assert_eq!(health.replies, 1);
        assert_eq!(health.reply_age_s(12.0), Some(2.0));
        health.reply(11.0, None, true);
        assert_eq!(health.late_replies, 1);
        assert_eq!(health.last_reply_latency_ms, Some(2.5));
        health.timeout();
        health.sync_timeout();
        health.io_error();
        health.reconnect();
        let snapshot = health.snapshot(12.0);
        assert_eq!(snapshot["timeouts"], 1);
        assert_eq!(snapshot["sync_timeouts"], 1);
        assert_eq!(snapshot["io_errors"], 1);
    }
}
