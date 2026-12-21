//! Temporary Windows process priority for an armed trigger session
//! (port of `core/runtime/priority.py`).
//!
//! The colour path and terminal draw are latency sensitive while the trigger is
//! armed. The scheduling class is raised for that period and restored to its
//! previous value on disarm or shutdown. Failures are silent: priority is an
//! optimisation, never a prerequisite for clicking or stopping.

use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetPriorityClass, SetPriorityClass, HIGH_PRIORITY_CLASS,
};

const REALTIME_PRIORITY_CLASS: u32 = 0x0000_0100;

/// Owns one temporary priority elevation for the current process.
#[derive(Debug, Default)]
pub struct ProcessPriority {
    /// Scheduling class to restore, or `None` when nothing was raised.
    previous: Option<u32>,
}

impl ProcessPriority {
    /// Create an idle guard that has not changed the process priority.
    pub fn new() -> Self {
        Self { previous: None }
    }

    /// True while a priority elevation owned by this value is in effect.
    pub fn raised(&self) -> bool {
        self.previous.is_some()
    }

    /// Raise the process to HIGH_PRIORITY_CLASS for the armed session.
    ///
    /// Returns `true` only when this call changed the class. A current class of
    /// zero (query failed) or REALTIME-or-higher is never lowered: a deliberately
    /// higher priority is left alone and REALTIME is never taken from the system.
    pub fn raise_for_trigger(&mut self) -> bool {
        if self.previous.is_some() {
            return true;
        }
        let handle = unsafe { GetCurrentProcess() };
        let current = unsafe { GetPriorityClass(handle) };
        if current == 0 || current >= REALTIME_PRIORITY_CLASS {
            return false;
        }
        let ok = unsafe { SetPriorityClass(handle, HIGH_PRIORITY_CLASS) } != 0;
        if ok {
            self.previous = Some(current);
        }
        ok
    }

    /// Restore the scheduling class captured by [`raise_for_trigger`]. Returns
    /// `true` when a previous class was restored.
    pub fn restore(&mut self) -> bool {
        let Some(previous) = self.previous.take() else {
            return false;
        };
        let handle = unsafe { GetCurrentProcess() };
        (unsafe { SetPriorityClass(handle, previous) }) != 0
    }
}

/// Pure decision used by [`ProcessPriority::raise_for_trigger`]: a class of 0
/// or one already at/above REALTIME must not be changed. Exposed for unit tests.
#[allow(dead_code)]
fn should_raise(current: u32) -> bool {
    current != 0 && current < REALTIME_PRIORITY_CLASS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_lowers_or_takes_realtime() {
        assert!(!should_raise(0));
        assert!(!should_raise(REALTIME_PRIORITY_CLASS));
        assert!(!should_raise(0x0000_0100 | 0x0000_0020)); // REALTIME + IDLE
        assert!(should_raise(0x0000_0020)); // NORMAL_PRIORITY_CLASS
        assert!(!should_raise(0x0000_4000)); // Python's numeric guard treats this as above REALTIME
        assert!(should_raise(HIGH_PRIORITY_CLASS));
    }

    #[test]
    fn raise_and_restore_round_trip() {
        let original = unsafe { GetPriorityClass(GetCurrentProcess()) };
        if original == 0 || original >= REALTIME_PRIORITY_CLASS {
            return; // environment already above HIGH, nothing to prove here
        }
        let mut priority = ProcessPriority::new();
        assert!(!priority.raised());
        assert!(priority.raise_for_trigger());
        assert!(priority.raised());
        assert_eq!(
            unsafe { GetPriorityClass(GetCurrentProcess()) },
            HIGH_PRIORITY_CLASS
        );
        // A second raise is a no-op that keeps the original class.
        assert!(priority.raise_for_trigger());
        assert_eq!(priority.previous, Some(original));
        assert!(priority.restore());
        assert!(!priority.raised());
        assert_eq!(unsafe { GetPriorityClass(GetCurrentProcess()) }, original);
        assert!(!priority.restore()); // idempotent after restore
    }
}
