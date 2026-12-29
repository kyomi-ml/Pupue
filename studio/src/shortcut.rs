//! The only key state read by a recording session belongs to an explicitly
//! configured shortcut or push-to-talk button.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Chord(pub u16, pub u8);
impl Chord {
    pub fn mouse(self) -> bool {
        matches!(self.0, 5 | 6)
    }
    pub fn validate(self) -> Result<()> {
        let Self(key, mods) = self;
        let function = matches!(key,112..=122|124..=135);
        let typing = matches!(key,48..=57|65..=90|96..=105);
        ensure!(
            mods <= 7 && (self.mouse() || function || (typing && mods & 3 != 0)),
            "Use F1–F11, F13–F24, a side button, or Ctrl/Alt with a letter or digit"
        );
        ensure!(!(key == 115 && mods & 1 != 0), "Alt + F4 is reserved");
        Ok(())
    }
    pub fn down(self) -> bool {
        // SAFETY: VK values are validated before registration. Only the
        // physical down flag is used, never the global key history bit.
        let held = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
        held(self.0)
            && [(1, VK_MENU), (2, VK_CONTROL), (4, VK_SHIFT)]
                .into_iter()
                .all(|(m, k)| held(k.0) == (self.1 & m != 0))
            && !held(VK_LWIN.0)
            && !held(VK_RWIN.0)
    }
}
