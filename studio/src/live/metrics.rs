use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering::Relaxed};

pub(super) const CONNECT: u8 = 0;
pub(super) const READY: u8 = 1;
pub(super) const SENDING: u8 = 2;
pub(super) const BACKOFF: u8 = 3;
pub(super) const FAILED: u8 = 4;
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Status {
    pub state: String,
    pub sent: u64,
    pub frames: u64,
    pub dropped: u64,
    pub video_dropped: u64,
    pub retries: u64,
    pub total_bytes: u64,
    pub elapsed_ms: u64,
    pub kbps: u64,
    pub target_kbps: u64,
    pub adaptive: bool,
    pub retransmits: u64,
    pub srt_dropped: u64,
    pub rtt_ms: u64,
    pub backlog: usize,
    pub separate: bool,
    pub audio: bool,
    pub encrypted: bool,
    pub reason: u8,
}
#[derive(Default)]
pub(super) struct Metrics {
    pub state: AtomicU8,
    pub generation: AtomicU64,
    pub sent: AtomicU64,
    pub frames: AtomicU64,
    pub dropped: AtomicU64,
    pub video_dropped: AtomicU64,
    pub retries: AtomicU64,
    pub bytes: AtomicU64,
    pub kbps: AtomicU64,
    pub retransmits: AtomicU64,
    pub srt_dropped: AtomicU64,
    pub rtt: AtomicU64,
    pub buffered: AtomicUsize,
    pub reason: AtomicU8,
    pub stress: AtomicU64,
}
impl Metrics {
    pub fn discard(&self, video: bool) {
        self.dropped.fetch_add(1, Relaxed);
        if video {
            self.video_dropped.fetch_add(1, Relaxed);
        }
    }
    pub fn status(&self) -> Status {
        Status {
            state: match self.state.load(Relaxed) {
                CONNECT => "connecting",
                READY => "waiting",
                SENDING => "live",
                BACKOFF => "retry",
                _ => "failed",
            }
            .into(),
            sent: self.sent.load(Relaxed),
            frames: self.frames.load(Relaxed),
            dropped: self.dropped.load(Relaxed),
            video_dropped: self.video_dropped.load(Relaxed),
            retries: self.retries.load(Relaxed),
            total_bytes: self.bytes.load(Relaxed),
            kbps: self.kbps.load(Relaxed),
            retransmits: self.retransmits.load(Relaxed),
            srt_dropped: self.srt_dropped.load(Relaxed),
            rtt_ms: self.rtt.load(Relaxed),
            backlog: self.buffered.load(Relaxed),
            reason: self.reason.load(Relaxed),
            ..Default::default()
        }
    }
}
/// Multiplicative decrease with a slow, bounded recovery. Never change the
/// recording encoder or react to two reports of the same incident.
pub(super) struct Controller {
    pub current: u32,
    pub adaptive: bool,
    cap: u32,
    floor: u32,
    previous: u64,
    next: u64,
}
impl Controller {
    pub fn new(cap: u32, adaptive: bool) -> Self {
        Self {
            current: cap,
            adaptive,
            cap,
            floor: 256.max(cap / 4),
            previous: 0,
            next: 0,
        }
    }
    pub fn adjust(&mut self, ms: u64, pressure: u64) -> Option<u32> {
        if !self.adaptive || ms < self.next {
            return None;
        }
        let down = self.previous != pressure;
        self.previous = pressure;
        let old = self.current;
        self.current = if down {
            (old * 3 / 4).max(self.floor)
        } else {
            (old + (self.cap / 12).max(64)).min(self.cap)
        };
        self.next = ms
            + if down {
                2500
            } else if old < self.cap {
                6000
            } else {
                1000
            };
        (self.current != old).then_some(self.current)
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn changing_network_pressure_has_a_floor_and_no_impact_on_shared_video() {
        let mut c = super::Controller::new(6000, true);
        assert_eq!(c.adjust(0, 1), Some(4500));
        assert_eq!(c.adjust(250, 2), None);
        for n in 2..12 {
            c.adjust(3000 * n, n);
        }
        assert_eq!(c.current, 1500);
        for n in 0..15 {
            c.adjust(40000 + 6000 * n, 11);
        }
        assert_eq!(c.current, 6000);
        assert_eq!(super::Controller::new(6000, false).adjust(45000, 12), None);
    }
}
