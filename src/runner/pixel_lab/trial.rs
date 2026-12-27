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
}

#[derive(Default)]
struct Sample {
    clicks: u32,
    first: Option<u64>,
    last: Option<u64>,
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

    pub fn click(&mut self, now: u64) {
        let Stage::Phase(i) = self.stage else { return };
        let elapsed = now.saturating_sub(self.since);
        let sample = &mut self.samples[i];
        sample.clicks += 1;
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

    // Consume the same fresh capture that the session's detector just read.
    // The short presentation allowance affects verification only, never the clicks.
    pub fn frame(&mut self, now: u64, matches: usize, exact_center: bool) {
        let Stage::Phase(i) = self.stage else { return };
        if now.saturating_sub(self.since) < SETTLE_MS {
            return;
        }
        let expected = self.stage.center();
        let sample = &mut self.samples[i];
        if matches == usize::from(expected) && (!expected || exact_center) {
            sample.frames += 1;
        } else {
            sample.invalid += 1;
        }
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
            "interval":interval,"frames":self.samples.each_ref().map(|s|s.frames),
            "invalid":self.samples.each_ref().map(|s|s.invalid),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(steps: [&[u64]; 6], bad_frame: bool) -> Value {
        let mut trial = Trial::default();
        trial.click(13);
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
                trial.click(t + ms);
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
    fn interrupted_or_stale_trial_is_not_completed() {
        let mut trial = Trial::default();
        assert_eq!(trial.advance(MAX_WAIT_MS), Err("expired"));
        trial.start(1);
        assert_eq!(trial.advance(1400), Err("interrupted"));
    }
}
