//! A short above-normal scheduling boost for a late media thread. Never
//! change the process, GPU or game priority and never elevate encoder stalls.
use super::Stats;
use windows::Win32::System::Threading::*;

#[derive(Default)]
struct Window {
    frames: u64,
    lost: u64,
    stalls: u64,
    pressure: u8,
    stable: u8,
}
impl Window {
    fn sample(&mut self, s: &Stats) -> bool {
        let lost = s.missed.saturating_sub(self.lost);
        let frames = s.frames.saturating_sub(self.frames);
        let stalls = s.slow_encode.saturating_sub(self.stalls);
        self.lost = s.missed;
        self.frames = s.frames;
        self.stalls = s.slow_encode;
        if s.paused || frames == 0 || stalls * 5 >= frames {
            self.pressure = 0;
            self.stable = 0;
        } else if lost > 0 && lost * 50 >= frames {
            self.pressure = self.pressure.saturating_add(1);
            self.stable = 0;
        } else {
            self.stable = self.stable.saturating_add(1);
            if self.stable >= 8 || self.pressure < 2 {
                self.pressure = 0;
            }
        }
        self.pressure >= 2
    }
}
#[derive(Default)]
pub(super) struct Adaptive {
    window: Window,
    boosted: bool,
    // Restoration must happen on this same thread.
    _local: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl Adaptive {
    pub fn update(&mut self, stats: &Stats) {
        let wanted = self.window.sample(stats);
        self.set(wanted);
    }
    fn set(&mut self, wanted: bool) {
        if wanted == self.boosted {
            return;
        }
        // SAFETY: the pseudo handle stays on this thread. Respect priorities
        // assigned externally and only undo a boost we actually applied.
        unsafe {
            let thread = GetCurrentThread();
            let current = GetThreadPriority(thread);
            if wanted && current != THREAD_PRIORITY_NORMAL.0 {
                return;
            }
            if !wanted && current != THREAD_PRIORITY_ABOVE_NORMAL.0 {
                self.boosted = false;
                return;
            }
            if SetThreadPriority(
                thread,
                if wanted {
                    THREAD_PRIORITY_ABOVE_NORMAL
                } else {
                    THREAD_PRIORITY_NORMAL
                },
            )
            .is_ok()
            {
                self.boosted = wanted;
            }
        }
    }
}
impl Drop for Adaptive {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_spikes_are_ignored_and_recovery_releases_boost() {
        let mut policy = Window::default();
        let mut s = Stats::default();
        for n in 1..=12 {
            s.frames += 15;
            if n <= 2 {
                s.missed += 1;
            }
            assert_eq!(policy.sample(&s), (2..10).contains(&n));
        }
        for _ in 0..4 {
            s.frames += 15;
            s.missed += 3;
            s.slow_encode += 5;
            assert!(!policy.sample(&s));
        }
        s.paused = true;
        assert!(!policy.sample(&s));
    }
}
