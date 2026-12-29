//! Window-local interaction state. The development preference is separate
//! from the optional device session. Revealing the menu grants no permissions.
use crate::scene::{rect, Rect};

#[derive(Default)]
pub struct Gesture {
    count: u8,
    first: u64,
    last: u64,
}
impl Gesture {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn press(&mut self, now: u64) -> bool {
        if now < self.last
            || now.saturating_sub(self.last) > 650
            || now.saturating_sub(self.first) > 4200
        {
            self.reset()
        }
        if self.count == 0 {
            self.first = now
        }
        self.last = now;
        self.count += 1;
        if self.count == 10 {
            self.reset();
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
pub struct Lens {
    pub pos: Option<Rect>,
    pub target: Option<Rect>,
    speed: f32,
    resize: f32,
    at: u64,
    pub drag: Option<f32>,
}
impl Lens {
    pub fn settle(&mut self, goal: Option<Rect>, now: u64, still: bool) {
        self.target = goal;
        if still || self.pos.is_none() || goal.is_none() {
            self.pos = goal;
            self.at = now;
            self.speed = 0.;
            self.resize = 0.;
        }
    }
    pub fn tick(&mut self, now: u64) -> bool {
        let dt = now.saturating_sub(self.at).clamp(1, 32) as f32 / 1000.;
        self.at = now;
        let (Some(mut r), Some(g)) = (self.pos, self.target) else {
            return false;
        };
        if let Some(cx) = self.drag {
            self.pos = Some(rect(cx - g.w * 0.52, g.y, g.w * 1.04, g.h));
            self.speed = 0.;
            self.resize = 0.;
            return false;
        }
        if r == g {
            return false;
        }
        // Closed form of a critically damped spring, preserving the current
        // position and velocity during a rapid reversal.
        let advance = |x: f32, target: f32, v: &mut f32| {
            let omega = 30.;
            let d = x - target;
            let q = *v + omega * d;
            let e = (-omega * dt).exp();
            *v = (*v - omega * q * dt) * e;
            target + (d + q * dt) * e
        };
        let mid = advance(r.cx(), g.cx(), &mut self.speed);
        let w = advance(
            r.w,
            g.w + (self.speed.abs() * 0.008).min(15.),
            &mut self.resize,
        );
        r = rect(mid - w / 2., g.y, w, g.h);
        if (mid - g.cx()).abs() + (w - g.w).abs() < 0.12
            && self.speed.abs() + self.resize.abs() < 5.
        {
            r = g;
            self.speed = 0.;
            self.resize = 0.;
        }
        self.pos = Some(r);
        true
    }
    pub fn active(&self) -> bool {
        self.drag.is_none() && self.target != self.pos
    }
}

#[derive(Default)]
pub struct Interaction {
    pub hover: String,
    pub pressed: String,
    pub focus: String,
    pub keyboard: bool,
    pub pointer: Option<(f32, f32)>,
    pub chord: Option<usize>,
    pub gesture: Gesture,
    pub lens: Lens,
    pub cursor: usize,
    pub anchor: usize,
    pub surrogate: Option<u16>,
    pub held: Option<u16>,
    pub drag_start: Option<f32>,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timed_ten_click_gesture_only() {
        let mut g = Gesture::default();
        for x in 0..9 {
            assert!(!g.press(x * 100));
        }
        assert!(g.press(900));
        assert!(!g.press(900));
        for x in 0..15 {
            assert!(!g.press(2000 + x * 600));
        }
        g.reset();
        for x in 0..9 {
            assert!(!g.press(x * 90));
        }
        assert!(!g.press(1400));
        g.reset();
        assert!(!g.press(1));
    }
    #[test]
    fn interrupt_then_settle() {
        let mut l = Lens::default();
        let a = Some(rect(0., 2., 70., 32.));
        let b = Some(rect(300., 2., 100., 32.));
        l.settle(a, 0, false);
        l.settle(b, 0, false);
        l.tick(16);
        let pos = l.pos;
        l.settle(a, 16, false);
        assert_eq!(l.pos, pos);
        for i in 2..80 {
            l.tick(i * 16);
        }
        assert_eq!(l.pos, a);
        assert!(!l.active());
        l.settle(b, 1300, true);
        assert_eq!(l.pos, b);
    }
}
