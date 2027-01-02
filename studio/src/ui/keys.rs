//! Named, opt-in shortcuts. Windows delivers keyboard presses without repeat.
//! Only selected side buttons and currently held chords are sampled. No hooks,
//! injection, system-wide keyboard scan or input history.
use crate::shortcut::Chord;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::*,
    WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY},
};

/// Persisted by versions before the per-action editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Set {
    #[default]
    Off,
    ControlAlt,
    ControlShift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Record,
    Pause,
    Snapshot,
    Clip,
    CopyLast,
    Mark,
    Scene,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gesture {
    Press,
    Hold,
    WhileHeld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub command: Command,
    pub key: u16,
    /// Alt = 1, Control = 2, Shift = 4. No Windows key combinations.
    pub modifiers: u8,
    pub gesture: Gesture,
    pub hold_ms: u16,
    pub seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<crate::scenes::Id>,
}
impl Binding {
    fn chord(self) -> Chord {
        Chord(self.key, self.modifiers)
    }
    fn validate(self) -> Result<()> {
        self.chord().validate()?;
        ensure!(
            matches!((self.command, self.scene), (Command::Scene, Some(1..)))
                || (self.command != Command::Scene && self.scene.is_none()),
            "Select a scene for this shortcut"
        );
        ensure!(
            match self.gesture {
                Gesture::Press => self.hold_ms == 0,
                Gesture::Hold => (100..=5000).contains(&self.hold_ms),
                Gesture::WhileHeld => self.command == Command::Record && self.hold_ms <= 5000,
            },
            "Choose a hold threshold between 100 and 5000 ms"
        );
        if let Some(seconds) = self.seconds {
            ensure!(
                self.command == Command::Clip && (15..=1200).contains(&seconds),
                "Only clips can have a duration of 15 to 1200 seconds"
            );
        }
        Ok(())
    }
}
pub fn legacy(standard: Set, clips: Set) -> Vec<Binding> {
    use Command::*;
    let mut list = Vec::new();
    for (set, keys) in [
        (
            standard,
            [
                (119, Record, None),
                (120, Pause, None),
                (121, Snapshot, None),
            ],
        ),
        (
            clips,
            [(116, Clip, Some(15)), (117, Clip, None), (118, Mark, None)],
        ),
    ] {
        let modifiers = match set {
            Set::Off => continue,
            Set::ControlAlt => 3,
            Set::ControlShift => 6,
        };
        for (key, command, seconds) in keys {
            list.push(Binding {
                command,
                key,
                modifiers,
                gesture: Gesture::Press,
                hold_ms: 0,
                seconds,
                scene: None,
            });
        }
    }
    list
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Fire(Binding),
    ReleaseRecord(Binding),
}

struct Button {
    chord: Chord,
    tap: Option<Binding>,
    hold: Option<Binding>,
    pressed: Option<Instant>,
    fired: bool,
    require_up: bool,
}

impl Button {
    fn groups(list: &[Binding]) -> Result<Vec<Self>> {
        ensure!(list.len() <= 24, "At most 24 shortcuts");
        let mut groups = Vec::<Self>::new();
        for &b in list {
            b.validate()?;
            let chord = b.chord();
            let slot = if let Some(g) = groups.iter_mut().find(|g| g.chord == chord) {
                g
            } else {
                groups.push(Self {
                    chord,
                    tap: None,
                    hold: None,
                    pressed: None,
                    fired: false,
                    require_up: false,
                });
                groups.last_mut().context("Shortcut group unavailable")?
            };
            let target = if b.gesture == Gesture::Press {
                &mut slot.tap
            } else {
                &mut slot.hold
            };
            ensure!(
                target.replace(b).is_none(),
                "Only one press and one hold per shortcut"
            );
            ensure!(
                !(slot.tap.is_some() && slot.hold.is_some_and(|h| h.hold_ms == 0)),
                "Use a hold delay when short and long presses share one key"
            );
        }
        Ok(groups)
    }
    fn hotkey(&mut self, now: Instant) -> Option<Event> {
        // MOD_NOREPEAT gives us a new keyboard press even when the thread
        // missed a brief release between polls. Each clip-only hold needs
        // its own start time. Never combine two short holds into one.
        if self.pressed.is_some()
            && !self.require_up
            && self
                .tap
                .iter()
                .chain(&self.hold)
                .all(|b| b.command == Command::Clip)
        {
            let previous = if self.fired {
                None
            } else {
                self.tap.map(Event::Fire)
            };
            self.pressed = None;
            return self.press(now).or(previous);
        }
        self.press(now)
    }
    fn press(&mut self, now: Instant) -> Option<Event> {
        if self.require_up || self.pressed.is_some() {
            return None;
        }
        self.pressed = Some(now);
        self.fired = false;
        if self.hold.is_none() {
            self.fired = true;
            return self.tap.map(Event::Fire);
        }
        self.sample(now, true)
    }
    fn sample(&mut self, now: Instant, down: bool) -> Option<Event> {
        if self.require_up {
            self.require_up = down;
            return None;
        }
        let Some(start) = self.pressed else {
            return if down && self.chord.mouse() {
                self.press(now)
            } else {
                None
            };
        };
        let elapsed = now.saturating_duration_since(start).as_millis();
        if down {
            if let Some(hold) = self.hold {
                if !self.fired && elapsed >= u128::from(hold.hold_ms) {
                    self.fired = true;
                    return Some(Event::Fire(hold));
                }
            }
        } else {
            self.pressed = None;
            if self.fired {
                if let Some(b) = self.hold.filter(|h| h.gesture == Gesture::WhileHeld) {
                    return Some(Event::ReleaseRecord(b));
                }
            } else if let Some(hold) = self.hold.filter(|h| elapsed >= u128::from(h.hold_ms)) {
                // The first sample beyond the threshold can be a release.
                // A momentary recording must never be started in that case.
                return (hold.gesture == Gesture::Hold).then_some(Event::Fire(hold));
            } else {
                return self.tap.map(Event::Fire);
            }
        }
        None
    }
}
pub fn validate(list: &[Binding]) -> Result<()> {
    Button::groups(list).map(drop)
}
pub fn check_buffer(list: &[Binding], seconds: Option<u32>) -> Result<()> {
    if let Some(limit) = seconds {
        ensure!(
            list.iter().filter_map(|b| b.seconds).all(|s| s <= limit),
            "Increase the replay buffer or shorten the clip in Shortcuts"
        );
    }
    Ok(())
}

struct Registration {
    chord: Chord,
    id: i32,
}
impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: owned by the registering thread, one successful registration.
        unsafe {
            let _ = UnregisterHotKey(None, self.id);
        }
    }
}
#[derive(Default)]
pub struct Keys {
    buttons: Vec<Button>,
    registered: Vec<Registration>,
    next_id: i32,
}
impl Keys {
    pub fn install(&mut self, list: &[Binding], save: impl FnOnce() -> Result<()>) -> Result<()> {
        // Keep legacy scene assignments on disk, but never reserve a global
        // shortcut for a control absent from the recording interface.
        let mut buttons = Button::groups(list)?;
        buttons.retain(|button| {
            button
                .tap
                .iter()
                .chain(&button.hold)
                .any(|b| b.command != Command::Scene)
        });
        let mut added = Vec::new();
        for button in &mut buttons {
            let chord = button.chord;
            button.require_up = chord.down();
            if chord.mouse() || self.registered.iter().any(|r| r.chord == chord) {
                continue;
            }
            loop {
                self.next_id = (self.next_id % 0xbfff) + 1;
                if !self.registered.iter().any(|r| r.id == self.next_id) {
                    break;
                }
            }
            // SAFETY: each ID belongs to this thread and modifiers were
            // validated. An incomplete group is unregistered via Drop.
            unsafe {
                RegisterHotKey(
                    None,
                    self.next_id,
                    HOT_KEY_MODIFIERS(u32::from(chord.1)) | MOD_NOREPEAT,
                    u32::from(chord.0),
                )
            }
            .with_context(|| format!("Shortcut unavailable (key {})", chord.0))?;
            added.push(Registration {
                chord,
                id: self.next_id,
            });
        }
        // Keep every previous registration until settings are durable.
        save()?;
        self.registered
            .retain(|r| buttons.iter().any(|b| b.chord == r.chord));
        self.registered.extend(added);
        self.buttons = buttons;
        Ok(())
    }
    pub fn delay(&self) -> Option<u64> {
        if self.buttons.is_empty() {
            None
        } else if self
            .buttons
            .iter()
            .any(|b| b.chord.mouse() || b.pressed.is_some() || b.require_up)
        {
            Some(6)
        } else {
            Some(20)
        }
    }
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        if !self.registered.is_empty() {
            let mut msg = MSG::default();
            // SAFETY: only WM_HOTKEY from this thread's message queue.
            while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() }
            {
                let Some(key) = self
                    .registered
                    .iter()
                    .find(|k| k.id as usize == msg.wParam.0)
                else {
                    continue;
                };
                if let Some(button) = self.buttons.iter_mut().find(|b| b.chord == key.chord) {
                    // A very quick release may already be queued when the
                    // control thread wakes. Never begin a momentary recording
                    // for a key that has already been released.
                    if button
                        .hold
                        .is_some_and(|b| b.gesture == Gesture::WhileHeld && b.hold_ms == 0)
                        && !button.chord.down()
                    {
                        continue;
                    }
                    events.extend(button.hotkey(Instant::now()));
                }
            }
        }
        let now = Instant::now();
        for button in &mut self.buttons {
            if button.pressed.is_some() || button.require_up || button.chord.mouse() {
                events.extend(button.sample(now, button.chord.down()));
            }
        }
        // A release between the two polls must not leave the recorder on.
        events.retain(|e| !matches!(e,Event::Fire(b) if b.gesture==Gesture::WhileHeld && !self.buttons.iter().any(|g|g.pressed.is_some() && g.hold==Some(*b))));
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn clip(hold_ms: u16) -> Binding {
        Binding {
            command: Command::Clip,
            key: 116,
            modifiers: 3,
            hold_ms,
            gesture: if hold_ms == 0 {
                Gesture::Press
            } else {
                Gesture::Hold
            },
            scene: None,
            seconds: Some(if hold_ms == 0 { 15 } else { 90 }),
        }
    }
    #[test]
    fn inactive_scene_keys_do_not_poll_or_reserve_shortcuts() {
        let scene = Binding {
            command: Command::Scene,
            scene: Some(1),
            seconds: None,
            ..clip(0)
        };
        let mut keys = Keys::default();
        keys.install(&[scene], || Ok(())).unwrap();
        assert_eq!(keys.delay(), None);
        assert!(keys.registered.is_empty());
    }
    #[test]
    fn clip_holds_never_accumulate_across_key_presses() {
        let hold = Binding {
            key: 120,
            modifiers: 0,
            seconds: None,
            ..clip(500)
        };
        let tap = Binding {
            key: 120,
            modifiers: 0,
            ..clip(0)
        };
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        for pair in [false, true] {
            let mut list = vec![hold];
            if pair {
                list.push(tap);
            }
            let mut b = Button::groups(&list).unwrap().remove(0);
            assert_eq!(b.hotkey(now), None);
            assert_eq!(b.sample(at(480), true), None);
            assert_eq!(b.hotkey(at(490)), pair.then_some(Event::Fire(tap)));
            assert_eq!(b.sample(at(500), true), None);
            assert_eq!(b.sample(at(989), true), None);
            assert_eq!(b.sample(at(990), true), Some(Event::Fire(hold)));
            assert_eq!(b.sample(at(999), false), None);
        }
    }

    #[test]
    fn repeated_keyboard_replay_presses_rearm_even_if_release_was_between_polls() {
        let tap = Binding {
            seconds: None,
            ..clip(0)
        };
        let hold = Binding {
            seconds: None,
            ..clip(600)
        };
        let mut b = Button::groups(&[tap]).unwrap().remove(0);
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        assert_eq!(b.hotkey(now), Some(Event::Fire(tap)));
        assert_eq!(b.sample(at(50), true), None);
        assert_eq!(b.hotkey(at(56)), Some(Event::Fire(tap)));
        assert_eq!(b.sample(at(60), false), None);

        let mut b = Button::groups(&[hold]).unwrap().remove(0);
        assert_eq!(b.hotkey(now), None);
        assert_eq!(b.sample(at(600), true), Some(Event::Fire(hold)));
        assert_eq!(b.sample(at(900), true), None);
        assert_eq!(b.hotkey(at(905)), None);
        assert_eq!(b.sample(at(1504), true), None);
        assert_eq!(b.sample(at(1505), true), Some(Event::Fire(hold)));
        assert_eq!(b.sample(at(1540), false), None);
    }
    #[test]
    fn tap_and_hold_are_exclusive_and_never_repeat() {
        let tap = clip(0);
        let hold = clip(600);
        let mut groups = Button::groups(&[tap, hold]).unwrap();
        assert_eq!(groups.len(), 1);
        let b = &mut groups[0];
        let t = Instant::now();
        let at = |n| t + Duration::from_millis(n);
        assert_eq!(b.press(t), None);
        assert_eq!(b.press(at(40)), None);
        assert_eq!(b.sample(at(599), false), Some(Event::Fire(tap)));
        assert_eq!(b.sample(at(600), false), None);
        assert_eq!(b.press(at(700)), None);
        assert_eq!(b.sample(at(1299), true), None);
        assert_eq!(b.sample(at(1300), true), Some(Event::Fire(hold)));
        assert_eq!(b.sample(at(4300), true), None);
        assert_eq!(b.sample(at(4400), false), None);
        assert_eq!(b.press(at(4500)), None);
        assert_eq!(b.sample(at(5099), true), None);
        assert_eq!(b.sample(at(5100), false), Some(Event::Fire(hold)));
        assert_eq!(b.sample(at(5200), false), None);
    }
    #[test]
    fn late_release_never_starts_a_momentary_recording_or_a_short_clip() {
        let binding = Binding {
            gesture: Gesture::WhileHeld,
            command: Command::Record,
            seconds: None,
            ..clip(600)
        };
        let mut b = Button::groups(&[clip(0), binding]).unwrap().remove(0);
        let t = Instant::now();
        assert_eq!(b.press(t), None);
        assert_eq!(b.sample(t + Duration::from_millis(603), false), None);
        assert!(b.pressed.is_none());
    }
    #[test]
    fn held_record_ends_exactly_once_and_ignores_initially_held_keys() {
        let binding = Binding {
            gesture: Gesture::WhileHeld,
            command: Command::Record,
            seconds: None,
            ..clip(0)
        };
        let mut b = Button::groups(&[binding]).unwrap().remove(0);
        let t = Instant::now();
        b.require_up = true;
        assert_eq!(b.press(t), None);
        assert_eq!(b.sample(t, false), None);
        assert_eq!(b.press(t), Some(Event::Fire(binding)));
        assert_eq!(b.sample(t, true), None);
        assert_eq!(b.sample(t, false), Some(Event::ReleaseRecord(binding)));
        assert_eq!(b.sample(t, false), None);
    }
    #[test]
    fn invalid_or_duplicate_combinations_are_rejected() {
        let b = clip(0);
        assert!(validate(&[b, b]).is_err());
        assert!(check_buffer(&[b, clip(600)], Some(89)).is_err());
        assert!(check_buffer(&[b, clip(600)], Some(90)).is_ok());
        assert!(check_buffer(&[b, clip(600)], None).is_ok());
        assert!(validate(&[clip(100), clip(200)]).is_err());
        for v in [
            Binding { key: 123, ..b },
            Binding {
                key: 65,
                modifiers: 0,
                ..b
            },
            Binding { modifiers: 8, ..b },
            Binding { key: 115, ..b },
            Binding { key: 0, ..b },
            clip(99),
            clip(5001),
            Binding {
                seconds: Some(1201),
                ..b
            },
        ] {
            assert!(validate(&[v]).is_err(), "{v:?}");
        }
        assert!(validate(&legacy(Set::ControlShift, Set::ControlAlt)).is_ok());
        assert_eq!(Keys::default().delay(), None);
    }
    #[test]
    #[ignore = "temporarily registers a shortcut on the disposable Windows runner"]
    fn windows_shortcut_registration_and_message_queue() -> Result<()> {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            System::Threading::GetCurrentThreadId,
            UI::WindowsAndMessaging::PostThreadMessageW,
        };
        let b = Binding {
            key: VK_F24.0,
            modifiers: 7,
            ..clip(0)
        };
        let mut keys = Keys::default();
        keys.install(&[b], || Ok(()))?;
        assert!(keys.poll().is_empty());
        let id = keys.registered[0].id;
        // SAFETY: this test posts only to its own initialized thread queue.
        // No physical input is generated, and no other window is targeted.
        unsafe {
            PostThreadMessageW(
                GetCurrentThreadId(),
                WM_HOTKEY,
                WPARAM(id as usize),
                LPARAM((isize::from(b.key as i16) << 16) | isize::from(b.modifiers)),
            )?;
        }
        assert_eq!(keys.poll(), [Event::Fire(b)]);
        assert!(keys.poll().is_empty());
        keys.install(&[], || Ok(()))?;
        assert!(keys.registered.is_empty());
        let mut again = Keys::default();
        again.install(&[b], || Ok(()))?;
        Ok(())
    }
    #[test]
    fn side_buttons_are_passive_and_failed_save_preserves_previous_map() {
        let b = Binding {
            key: 5,
            modifiers: 0,
            ..clip(0)
        };
        let mut button = Button::groups(&[b]).unwrap().remove(0);
        let t = Instant::now();
        assert_eq!(button.sample(t, true), Some(Event::Fire(b)));
        assert_eq!(button.sample(t, true), None);
        assert_eq!(button.sample(t, false), None);
        let mut keys = Keys::default();
        keys.install(&[b], || Ok(())).unwrap();
        assert!(keys.install(&[], || anyhow::bail!("disk full")).is_err());
        assert_eq!(keys.buttons.len(), 1);
        keys.install(&[], || Ok(())).unwrap();
        assert_eq!(keys.delay(), None);
    }
}
