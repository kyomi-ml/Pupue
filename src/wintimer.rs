//! Windows timer resolution helper (port of `core/wintimer.py`).
//!
//! Windows only guarantees a ~15.6 ms timer tick by default, so a 1 ms sleep
//! in the capture loop really sleeps ~15 ms and a `poll_ms` of 2 cannot be
//! honoured. `timeBeginPeriod(1)` asks the scheduler for 1 ms granularity for
//! the lifetime of the process; [`end`] releases the request so the machine is
//! left as it was found.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod, timeGetDevCaps, TIMECAPS};

/// Whether this module currently owns a granted timer-period request.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The period passed to the matching `timeBeginPeriod` call.
static ACTIVE_PERIOD_MS: AtomicU32 = AtomicU32::new(1);

/// Ask Windows for `period_ms` timer granularity. Returns `true` when the
/// request was granted.
///
/// Calling this while a request is already active is idempotent; asking for a
/// different period retunes the outstanding request so [`end`] remains balanced.
pub fn begin(period_ms: u32) -> bool {
    let period = period_ms.max(1);
    if ACTIVE.load(Ordering::SeqCst) {
        if ACTIVE_PERIOD_MS.load(Ordering::SeqCst) == period {
            return true;
        }
        end();
    }
    let rc = unsafe { timeBeginPeriod(period) };
    if rc == 0 {
        ACTIVE_PERIOD_MS.store(period, Ordering::SeqCst);
        ACTIVE.store(true, Ordering::SeqCst);
        true
    } else {
        false
    }
}

/// Release the request made by [`begin`]. Safe to call when `begin` failed or
/// was never called; a second `end` is a no-op.
pub fn end() {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        let period = ACTIVE_PERIOD_MS.swap(1, Ordering::SeqCst);
        // The request is released even if the system reports an error; there
        // is nothing else useful to do with a failed timeEndPeriod here.
        unsafe {
            let _ = timeEndPeriod(period);
        }
    }
}

/// True while a timer-period request is held by this module.
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Smallest timer period the system can provide, in milliseconds (`None` when
/// the query is unavailable).
pub fn min_resolution_ms() -> Option<f64> {
    unsafe {
        let mut caps = TIMECAPS {
            wPeriodMin: 0,
            wPeriodMax: 0,
        };
        let rc = timeGetDevCaps(&mut caps, std::mem::size_of::<TIMECAPS>() as u32);
        if rc == 0 {
            Some(caps.wPeriodMin as f64)
        } else {
            None
        }
    }
}

/// Per-thread high-resolution waitable timer (Windows 10 1803+).
/// A timer handle is not safe to share between threads: one waiter could
/// consume another's signal. Each thread creates its own handle lazily.
#[cfg(windows)]
fn waitable_timer() -> Option<usize> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        CreateWaitableTimerExW, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
    };
    fn create() -> Option<OwnedHandle> {
        // SAFETY: this creates a new, unnamed timer without borrowing
        // any security attributes. Its only owner is the calling thread.
        let handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if handle.is_null() {
            return None;
        }
        // SAFETY: CreateWaitableTimerExW returned a fresh, non-null handle
        // whose matching destructor is CloseHandle.
        Some(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
    thread_local! {
        static TIMER: Option<OwnedHandle> = create();
    }
    TIMER
        .try_with(|timer| timer.as_ref().map(|t| t.as_raw_handle() as usize))
        .ok()
        .flatten()
}

/// Sleep for a fractional number of seconds with the best timer Windows
/// offers. Uses a high-resolution waitable timer when available, then falls
/// back to a normal thread sleep (still aided by timeBeginPeriod(1)).
pub fn wait_seconds(seconds: f64) {
    if !seconds.is_finite() || seconds <= 0.0 {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{SetWaitableTimer, WaitForSingleObject};
        if let Some(address) = waitable_timer() {
            let due = -((seconds * 10_000_000.0).round().max(1.0) as i64);
            let handle = address as windows_sys::Win32::Foundation::HANDLE;
            let set = unsafe { SetWaitableTimer(handle, &due, 0, None, std::ptr::null(), 0) };
            if set != 0 {
                // INFINITE: the relative due time above is the only wake source.
                unsafe { WaitForSingleObject(handle, 0xFFFF_FFFF) };
                return;
            }
        }
    }
    std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
}

/// Monotonic, high-resolution seconds (Instant is backed by QPC on Windows).
pub fn precision_now() -> f64 {
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Run alone to count process handles after joined threads"]
    fn exiting_workers_release_their_waitable_timers() {
        let run = || {
            std::thread::spawn(|| super::wait_seconds(0.001))
                .join()
                .unwrap()
        };
        run();
        let before = crate::performance::sample().unwrap().handles;
        for _ in 0..64 {
            run();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        let after = crate::performance::sample().unwrap().handles;
        eprintln!("process handles at baseline {before}, after 64 workers {after}");
        assert!(after <= before + 2);
    }

    #[test]
    fn min_resolution_is_reported_on_windows() {
        // A normal Windows install reports 1 ms; assert only the contract.
        if let Some(min) = min_resolution_ms() {
            assert!(min >= 1.0, "min resolution {min} ms is not plausible");
        }
    }

    #[test]
    fn begin_and_end_are_balanced_and_idempotent() {
        // Keep any pre-existing request intact even if a parallel test owns one.
        let was_active = active();
        end();
        assert!(!active(), "end() must leave the module inactive");
        assert!(begin(1), "timeBeginPeriod(1) should succeed on Windows");
        assert!(active());
        assert!(begin(1), "begin(1) is idempotent while active");
        assert!(begin(2), "retuning to another period should succeed");
        assert_eq!(ACTIVE_PERIOD_MS.load(Ordering::SeqCst), 2);
        end();
        assert!(!active());
        end(); // second end is a no-op
        assert!(!active());
        if was_active {
            let _ = begin(1);
        }
    }

    #[test]
    fn precise_wait_is_short_and_not_early() {
        let started = std::time::Instant::now();
        wait_seconds(0.012);
        let elapsed = started.elapsed().as_secs_f64();
        assert!(elapsed >= 0.009, "wait returned too early: {elapsed}");
        assert!(elapsed < 0.5, "wait took implausibly long: {elapsed}");
        wait_seconds(-1.0);
        wait_seconds(0.0);
        let _ = precision_now();
    }
}
