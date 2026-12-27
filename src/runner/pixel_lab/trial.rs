//! Six timed phases in a single monotonic clock domain. Only client-area
//! button messages count as clicks. Nothing here emits mouse input.
use serde_json::{json, Value};

pub(super) const DURATION_MS: [u64; 6] = [1000, 940, 1160, 990, 1160, 980];
const SETTLE_MS: u64 = 120;
const MAX_WAIT_MS: u64 = 90_000;
const RELEASE_MS: u64 = 10_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stage {
    Ready,
    Phase(usize),
    Release,
}
impl Stage {
    pub fn center(self) -> bool {
        matches!(self, Self::Phase(2 | 4))
    }

    pub fn removal(self) -> bool {
        matches!(self, Self::Phase(3 | 5))
    }
}

#[derive(Default)]
struct Sample {
    clicks: u32,
    first: Option<u64>,
    last: Option<u64>,
    last_queue_ms: Option<u32>,
    duration_ms: Option<u64>,
    first_blank_ms: Option<u64>,
    clear_sent_ms: Option<u64>,
    stale_frames: u32,
    frames: u32,
    invalid: u32,
}

pub(super) struct Trial {
    pub stage: Stage,
    since: u64,
    samples: [Sample; 6],
    intervals: u32,
    interval_total: u64,
    min: u64,
    max: u64,
}

impl Default for Trial {
    fn default() -> Self {
        Self {
            stage: Stage::Ready,
            since: 0,
            samples: Default::default(),
            intervals: 0,
            interval_total: 0,
            min: u64::MAX,
            max: 0,
        }
    }
}

impl Trial {
    pub fn start(&mut self, now: u64) {
        if self.stage == Stage::Ready {
            self.stage = Stage::Phase(0);
            self.since = now;
        }
    }

    pub fn click(&mut self, now: u64, queue_ms: Option<u32>) {
        let (i, start) = match self.stage {
            Stage::Ready => return,
            Stage::Phase(i) => (i, self.since),
            // The final blank stays on screen until the physical release.
            Stage::Release => (
                5,
                self.since
                    .saturating_sub(self.samples[5].duration_ms.unwrap_or(0)),
            ),
        };
        let elapsed = now.saturating_sub(start);
        let sample = &mut self.samples[i];
        sample.clicks += 1;
        sample.last_queue_ms = queue_ms;
        sample.first.get_or_insert(elapsed);
        if let Some(last) = sample.last.replace(elapsed) {
            // Exclude the gap between target appearances and any false clicks.
            if self.stage.center() {
                let interval = elapsed.saturating_sub(last);
                self.intervals += 1;
                self.interval_total += interval;
                self.min = self.min.min(interval);
                self.max = self.max.max(interval);
            }
        }
    }

    // The host write has returned. This is not a board acknowledgement.
    pub fn cleared(&mut self, now: u64) {
        if let Stage::Phase(i @ (3 | 5)) = self.stage {
            self.samples[i].clear_sent_ms = Some(now.saturating_sub(self.since));
        }
    }

    // Consume the same fresh capture that the session's detector just read.
    // The short presentation allowance affects verification only, never the clicks.
    pub fn frame(&mut self, now: u64, matches: usize, exact_center: bool) -> bool {
        let Stage::Phase(i) = self.stage else {
            return false;
        };
        let elapsed = now.saturating_sub(self.since);
        let sample = &mut self.samples[i];
        if self.stage.removal() && sample.first_blank_ms.is_none() {
            if matches == 0 {
                sample.first_blank_ms = Some(elapsed);
            } else {
                sample.stale_frames += 1;
            }
        }
        if elapsed >= SETTLE_MS {
            let expected = self.stage.center();
            if matches == usize::from(expected) && (!expected || exact_center) {
                sample.frames += 1;
            } else {
                sample.invalid += 1;
            }
        }
        // A repainted window may still be showing the previous desktop
        // surface. Require one observed empty frame before accepting another
        // positive. All frames above and all button events remain in the audit.
        matches != 0 && (!self.stage.removal() || sample.first_blank_ms.is_some())
    }

    pub fn advance(&mut self, now: u64) -> Result<(), &'static str> {
        let elapsed = now.saturating_sub(self.since);
        match self.stage {
            Stage::Ready if elapsed >= MAX_WAIT_MS => return Err("expired"),
            Stage::Release if elapsed >= RELEASE_MS => return Err("expired"),
            Stage::Phase(i) if elapsed >= DURATION_MS[i] => {
                if elapsed > DURATION_MS[i] + 250 {
                    return Err("interrupted");
                }
                self.samples[i].duration_ms = Some(elapsed);
                self.since = now;
                self.stage = if i + 1 == DURATION_MS.len() {
                    Stage::Release
                } else {
                    Stage::Phase(i + 1)
                };
            }
            _ => {}
        }
        Ok(())
    }

    pub fn result(&self) -> Value {
        // Use the actual transition time, including scheduler drift. A click
        // at the beginning of a blank phase is a real zero, not missing data.
        let removals = [2, 4].map(|i| {
            let shown = &self.samples[i];
            let cleared = &self.samples[i + 1];
            let last = cleared
                .last
                .map(|ms| ms as i64)
                .or_else(|| Some(shown.last? as i64 - shown.duration_ms? as i64));
            let queue = if cleared.last.is_some() {
                cleared.last_queue_ms
            } else {
                shown.last_queue_ms
            };
            json!({"lastClickMs": last, "queueMs": queue, "firstBlankMs": cleared.first_blank_ms,
                "clearSentMs": cleared.clear_sent_ms, "staleFrames": cleared.stale_frames})
        });
        let clicks = self.samples.each_ref().map(|s| s.clicks);
        let false_clicks = clicks[0] + clicks[1] + clicks[3] + clicks[5];
        let verified = self.samples.iter().all(|s| s.invalid == 0 && s.frames >= 3);
        let outcome = if !verified {
            "unverified"
        } else if false_clicks > 0 {
            "falseClicks"
        } else if clicks[2] == 0 || clicks[4] == 0 {
            "missed"
        } else {
            "pass"
        };
        let interval = (self.intervals != 0).then(|| {
            json!({
                "count":self.intervals,
                "meanMs":(self.interval_total as f64 * 100.0 / self.intervals as f64).round()/100.0,
                "minMs":self.min,"maxMs":self.max,
            })
        });
        json!({
            "outcome":outcome,"clicks":clicks,"falseClicks":false_clicks,
            "firstMs":[self.samples[2].first, self.samples[4].first],
            "interval":interval,"removals":removals,"frames":self.samples.each_ref().map(|s|s.frames),
            "invalid":self.samples.each_ref().map(|s|s.invalid),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(steps: [&[u64]; 6], bad_frame: bool) -> Value {
        let mut trial = Trial::default();
        trial.click(13, None);
        let mut t = 1000;
        trial.start(t);
        for (i, duration) in DURATION_MS.into_iter().enumerate() {
            assert_eq!(trial.stage, Stage::Phase(i));
            trial.frame(t + 11, 99, false);
            let center = i == 2 || i == 4;
            for k in 2..6 {
                trial.frame(t + k * 100, usize::from(center), center && !bad_frame);
            }
            for ms in steps[i] {
                trial.click(t + ms, None);
            }
            t += duration;
            trial.advance(t).unwrap();
        }
        assert_eq!(trial.stage, Stage::Release);
        trial.result()
    }
    #[test]
    fn replay_700_pixel_check_measures_only_consecutive_target_clicks() {
        // Relative event times from the two live appearances in 7.0.0.
        let first = [10, 113, 216, 319, 424, 526, 631, 733, 835, 939, 1041, 1144];
        let second = [9, 115, 216, 318, 420, 523, 627, 730, 833, 935, 1038, 1142];
        let data = run([&[], &[], &first, &[], &second, &[]], false);
        assert_eq!(data["outcome"], "pass");
        assert_eq!(data["clicks"], json!([0, 0, 12, 0, 12, 0]));
        assert_eq!(data["firstMs"], json!([10, 9]));
        assert_eq!(
            data["interval"],
            json!({"count":22,"meanMs":103.05,"minMs":101,"maxMs":106})
        );
    }
    #[test]
    fn last_click_is_relative_to_each_removal_and_late_clicks_still_fail() {
        let report = run([&[], &[], &[34, 1059], &[0, 7], &[60, 1085], &[]], false);
        assert_eq!(report["outcome"], "falseClicks");
        assert_eq!(report["clicks"], json!([0, 0, 2, 2, 2, 0]));
        assert_eq!(report["falseClicks"], 2);
        assert_eq!(report["removals"][0]["lastClickMs"], 7);
        assert_eq!(report["removals"][1]["lastClickMs"], -75);
        let boundary = run([&[], &[], &[1144], &[0], &[], &[]], false);
        assert_eq!(boundary["removals"][0]["lastClickMs"], 0);
        assert!(boundary["removals"][1]["lastClickMs"].is_null());
        assert_eq!(boundary["falseClicks"], 1);
    }

    #[test]
    fn same_millisecond_clicks_keep_their_side_of_the_transition() {
        let report = run([&[], &[], &[1160], &[], &[1140], &[0]], false);
        assert_eq!(report["removals"][0]["lastClickMs"], 0);
        assert_eq!(report["removals"][1]["lastClickMs"], 0);
        assert_eq!(report["clicks"], json!([0, 0, 1, 0, 1, 1]));
        assert_eq!(report["falseClicks"], 1);
        assert_eq!(report["outcome"], "falseClicks");
    }

    #[test]
    fn retired_target_cannot_reassert_presence_while_the_screen_is_still_changing() {
        let mut trial = Trial::default();
        trial.start(0);
        trial.advance(1000).unwrap();
        trial.advance(1940).unwrap();
        assert!(trial.frame(3099, 1, true));
        trial.advance(3100).unwrap();
        assert!(
            !trial.frame(3101, 1, true),
            "old target in the first captured frame"
        );
        assert!(
            !trial.frame(3117, 1, true),
            "a second copy of the old target"
        );
        assert!(!trial.frame(3120, 0, false));
        // A subsequent real detection is still reported even during a blank
        // step. It must not be hidden just because the test expects zero.
        assert!(trial.frame(3240, 1, true));
        trial.click(3244, Some(11));
        assert_eq!(trial.result()["falseClicks"], 1);
        assert_eq!(trial.result()["removals"][0]["queueMs"], 11);
        assert_eq!(trial.result()["invalid"][3], 1);
    }

    #[test]
    fn removal_tracks_stale_frames_and_the_first_empty_capture_even_during_settle() {
        let mut trial = Trial::default();
        trial.start(0);
        trial.advance(1000).unwrap();
        trial.advance(1940).unwrap();
        trial.click(3084, Some(5));
        trial.advance(3106).unwrap(); // the tick ran 6 ms late
        trial.frame(3109, 1, true);
        trial.frame(3116, 1, true);
        trial.frame(3123, 0, false);
        trial.frame(3125, 0, false);
        trial.frame(3240, 1, true); // a new, contradictory frame
        let report = trial.result();
        let edge = &report["removals"][0];
        assert_eq!(edge["lastClickMs"], -22);
        assert_eq!(edge["queueMs"], 5);
        assert_eq!(edge["firstBlankMs"], 17);
        assert_eq!(edge["staleFrames"], 2);
        assert_eq!(report["invalid"][3], 1);
        assert_eq!(report["outcome"], "unverified");
        assert!(report["removals"][1]["firstBlankMs"].is_null());
    }

    #[test]
    fn anomalies_and_empty_samples_cannot_pass() {
        let data = run([&[5], &[117], &[10], &[45], &[9], &[100]], false);
        assert_eq!(data["outcome"], "falseClicks");
        assert_eq!(data["falseClicks"], 4);
        assert!(data["interval"].is_null());
        let missed = run([&[], &[], &[], &[], &[90], &[]], false);
        assert_eq!(missed["outcome"], "missed");
        assert_eq!(missed["firstMs"], json!([null, 90]));
        assert_eq!(
            run([&[], &[], &[1], &[], &[2], &[]], true)["outcome"],
            "unverified"
        );
        assert_eq!(Trial::default().result()["outcome"], "unverified");
    }
    #[test]
    fn clicks_while_waiting_for_button_release_still_count_against_the_last_removal() {
        let mut trial = Trial::default();
        trial.start(0);
        for at in [1000, 1940, 3100, 4090, 5250, 6230] {
            trial.advance(at).unwrap();
        }
        assert_eq!(trial.stage, Stage::Release);
        trial.click(6265, None);
        let report = trial.result();
        assert_eq!(report["falseClicks"], 1);
        assert_eq!(report["removals"][1]["lastClickMs"], 1015);
    }

    #[test]
    fn interrupted_or_stale_trial_is_not_completed() {
        let mut trial = Trial::default();
        assert_eq!(trial.advance(MAX_WAIT_MS), Err("expired"));
        trial.start(1);
        assert_eq!(trial.advance(1400), Err("interrupted"));
    }
}
