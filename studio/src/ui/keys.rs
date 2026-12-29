//! Only explicit, non-repeating combinations while the Studio panel is open.
use super::model::Control;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Set {
    #[default]
    Off,
    ControlAlt,
    ControlShift,
}
impl Set {
    fn group(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::ControlAlt => 2000,
            Self::ControlShift => 2100,
        }
    }
}
const BINDINGS: [(VIRTUAL_KEY, Control); 3] = [
    (VK_F8, Control::Primary),
    (VK_F9, Control::Pause),
    (VK_F10, Control::Snapshot),
];

pub struct Keys {
    owner: HWND,
    active: Set,
    registered: usize,
}

impl Keys {
    pub fn new(w: HWND) -> Self {
        Self {
            owner: w,
            active: Set::Off,
            registered: 0,
        }
    }
    pub fn action(&self, id: usize) -> Option<Control> {
        let index = id.checked_sub(self.active.group() as usize)?;
        (index < self.registered).then(|| BINDINGS[index].1)
    }
    pub fn set(&mut self, choice: Set) -> Result<()> {
        if self.active == choice {
            return Ok(());
        }
        let mut next = Keys::new(self.owner);
        next.active = choice;
        if choice != Set::Off {
            let mods = MOD_NOREPEAT
                | MOD_CONTROL
                | if choice == Set::ControlAlt {
                    MOD_ALT
                } else {
                    MOD_SHIFT
                };
            for (i, (key, _)) in BINDINGS.iter().enumerate() {
                // SAFETY: unique IDs per group, same GUI thread throughout.
                // On conflict next drops its partial set, leaving self intact.
                unsafe {
                    RegisterHotKey(
                        Some(self.owner),
                        choice.group() + i as i32,
                        mods,
                        key.0.into(),
                    )
                }
                .with_context(|| format!("F{} · Shortcut in use", i + 8))?;
                next.registered += 1;
            }
        }
        *self = next;
        Ok(())
    }
}
impl Drop for Keys {
    fn drop(&mut self) {
        for i in 0..self.registered {
            // SAFETY: only remove registrations owned by this panel.
            unsafe {
                let _ = UnregisterHotKey(Some(self.owner), self.active.group() + i as i32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_keys_cannot_dispatch_or_accept_stale_ids() {
        let keys = Keys::new(HWND::default());
        assert_eq!(keys.action(0), None);
        assert_eq!(keys.action(2000), None);
        assert_eq!(keys.action(usize::MAX), None);
        assert_ne!(Set::ControlAlt.group(), Set::ControlShift.group());
    }
}
