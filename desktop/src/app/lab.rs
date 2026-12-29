//! Measure delivered client events only. No global input hook or USB polling.
use crate::scene::Rect;
use serde_json::{json, Value};
#[derive(Default, Clone, Copy)]
struct Button {
    count: u32,
    pairs: u32,
    repeats: u32,
    total: u64,
    longest: u64,
    down: Option<u64>,
    last: Option<u64>,
}
impl Button {
    fn change(&mut self, ms: u64, down: bool) {
        if down {
            if self.count == 1_000_000 || self.down.is_some() {
                return;
            }
            if let Some(gap) = self.last.and_then(|t| ms.checked_sub(t)) {
                self.pairs += u32::from(gap <= 250);
                self.repeats += u32::from(gap <= 40);
            }
            self.count += 1;
            self.down = Some(ms);
            self.last = Some(ms);
        } else if let Some(t) = self.down.take() {
            let hold = ms.saturating_sub(t);
            self.total += hold;
            self.longest = self.longest.max(hold);
        }
    }
}
pub(crate) struct Run {
    pub at: u64,
    created: i64,
    pub limit: u64,
    pub moves: u32,
    pub tied: u32,
    pub bins: [u32; 7],
    pub wheel: [u32; 4],
    samples: u32,
    total_us: u64,
    hist: Vec<u32>,
    last: Option<u64>,
    buttons: [Button; 5],
    pub trace: Vec<[u32; 3]>,
    step: u64,
    conditions: Value,
}
impl Run {
    pub fn start(now: u64, limit: u64, conditions: Value) -> Self {
        Self {
            at: now,
            created: chrono::Utc::now().timestamp_millis(),
            limit,
            moves: 0,
            tied: 0,
            bins: [0; 7],
            wheel: [0; 4],
            samples: 0,
            total_us: 0,
            hist: vec![0; 50001],
            last: None,
            buttons: Default::default(),
            trace: vec![],
            step: 16,
            conditions,
        }
    }
    pub fn elapsed(&self, now: u64) -> u64 {
        now.saturating_sub(self.at).min(self.limit)
    }
    pub fn position(&mut self, us: u64, x: f32, y: f32, r: Rect) {
        let ms = self.elapsed(us / 1000);
        if !r.contains(x, y) {
            self.leave(ms);
            return;
        }
        if self.moves >= 1_000_000 || ms >= self.limit {
            return;
        }
        self.moves += 1;
        if let Some(prev) = self.last {
            let dt = us.saturating_sub(prev);
            match dt {
                0 => self.tied += 1,
                1..=50_000 => {
                    self.samples += 1;
                    self.total_us += dt;
                    self.hist[dt as usize] += 1;
                    let b =
                        [1000, 2000, 4000, 8000, 16000, 50000].partition_point(|bound| *bound < dt);
                    self.bins[b] += 1;
                }
                _ => self.bins[6] += 1,
            }
        }
        self.last = Some(us);
        if self
            .trace
            .last()
            .is_none_or(|a| ms >= a[0] as u64 + self.step)
        {
            if self.trace.len() >= 240 {
                self.trace = self.trace.iter().copied().step_by(2).collect();
                self.step *= 2;
            }
            let unit = |z: f32| (z.clamp(0., 1.) * 1000.).round() as u32;
            self.trace
                .push([ms as u32, unit((x - r.x) / r.w), unit((y - r.y) / r.h)]);
        }
    }
    pub fn button(&mut self, now: u64, index: usize, down: bool) {
        let ms = self.elapsed(now);
        if let Some(b) = self.buttons.get_mut(index) {
            b.change(ms, down)
        }
    }
    pub fn wheel(&mut self, positive: bool, horizontal: bool) {
        let i = if horizontal {
            2 + usize::from(positive)
        } else {
            usize::from(!positive)
        };
        self.wheel[i] = (self.wheel[i] + 1).min(1_000_000);
    }
    fn leave(&mut self, ms: u64) {
        self.last = None;
        for b in &mut self.buttons {
            b.change(ms, false);
            b.last = None;
        }
    }
    pub fn hz(&self) -> Option<f64> {
        (self.samples > 0).then(|| (self.samples as f64 * 1e7 / self.total_us as f64).round() / 10.)
    }
    pub fn counts(&self) -> [u32; 5] {
        self.buttons.map(|b| b.count)
    }
    pub fn finish(mut self, now: u64, end: &str) -> Value {
        let duration = self.elapsed(now).max(1);
        self.leave(duration);
        let mut ranks = [None; 4];
        let mut sum = 0;
        let mut pos = 0;
        if self.samples != 0 {
            for (i, num) in self.hist.iter().enumerate() {
                sum += num;
                while pos < 4 && sum * 1000 >= self.samples * [500, 950, 990, 999][pos] {
                    ranks[pos] = Some(i as f64 / 1000.);
                    pos += 1;
                }
            }
        }
        self.conditions["ended"] = json!(end);
        self.conditions["activeMs"] = json!(((self.total_us + 500) / 1000).min(duration));
        self.conditions["repeats"] = json!(self.buttons.map(|b| b.repeats));
        json!({"created":self.created,"duration":duration,"moves":self.moves,"tied":self.tied,"gaps":self.bins[6],"hz":self.hz(),
     "intervals":ranks,"bins":self.bins,"buttons":self.buttons.map(|b|[b.count as u64,b.pairs as u64,b.total.min(duration),b.longest.min(duration)]),
     "wheel":self.wheel,"trace":self.trace,"conditions":self.conditions})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval_ranks_ignore_pauses_and_ties() {
        let mut r = Run::start(0, 10000, json!({}));
        let area = crate::scene::rect(0., 0., 100., 100.);
        for us in [0, 1000, 1000, 4000, 120000] {
            r.position(us, 10., 30., area);
        }
        r.button(120, 4, true);
        r.button(150, 4, false);
        r.button(160, 4, true);
        r.button(164, 4, false);
        r.position(170000, 120., 30., area);
        r.position(200000, 13., 30., area);
        let v = r.finish(250, "stopped");
        assert_eq!(v["intervals"], json!([1., 3., 3., 3.]));
        assert_eq!(v["gaps"], 1);
        assert_eq!(v["tied"], 1);
        assert_eq!(v["buttons"][4], json!([2, 1, 34, 30]));
        assert_eq!(v["conditions"]["repeats"][4], 1);
    }
    #[test]
    fn bounded_trace() {
        let mut r = Run::start(0, 60000, json!({}));
        for i in 0..60000 {
            r.position(i * 1000, 25., 20., crate::scene::rect(0., 0., 80., 90.));
        }
        assert!(r.trace.len() <= 240);
        assert_eq!(r.hz(), Some(1000.));
    }
}
