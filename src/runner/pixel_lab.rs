//! The in-menu Lab surface supplies visual stimuli, never button events or a policy.
//! Only a fresh capture can assert colour. Lab may retire stale evidence
//! when it removes its own target, but cannot arm a session.
mod geometry;
mod paint;
mod trial;
mod window;

use super::{codec, hotkeys, Runner};
use geometry::Layout;
use serde_json::{json, Value};
use trial::{Stage, Trial};
use window::{Event, Window};

struct Run {
    id: u64,
    window: Window,
    trial: Trial,
    conditions: Value,
}

impl Run {
    fn tick(&mut self) -> Result<bool, &'static str> {
        let now = self.window.now();
        for event in self.window.events()? {
            match event {
                Event::Cancel => return Err("cancelled"),
                Event::Start => self.trial.start(now),
                Event::Click(when, queued) => self.trial.click(self.window.timestamp(when), queued),
                Event::Release => match self.trial.stage {
                    Stage::Release => return Ok(true),
                    Stage::Phase(_) => return Err("early"),
                    Stage::Ready => {}
                },
            }
        }
        if !self.window.focused() {
            return Err("cancelled");
        }
        if matches!(self.trial.stage, Stage::Phase(_)) && !self.window.safe_pad() {
            return Err("early");
        }
        self.trial.advance(self.window.now())?;
        Ok(false)
    }
}

#[derive(Default)]
pub(super) struct PixelLab {
    run: Option<Run>,
    last: Option<Value>,
    wait_for_release: bool,
}
impl PixelLab {
    pub fn busy(&self) -> bool {
        self.run.is_some() || self.wait_for_release
    }

    fn finish(&mut self, reason: Option<&'static str>) {
        if let Some(run) = self.run.take() {
            let mut result = run.trial.result();
            if let Some(reason) = reason {
                result["outcome"] = json!(reason);
            }
            result["conditions"] = run.conditions;
            self.last = Some(result);
            // Returning to a different application with the button still
            // held must not publish that application's pixels to the board.
            self.wait_for_release = hotkeys::is_down("xbutton2");
        }
    }

    pub fn frame(&mut self, pixels: &[u8], matches: usize) -> bool {
        let Some(run) = self.run.as_mut() else {
            return !self.wait_for_release;
        };
        if !matches!(run.trial.stage, Stage::Phase(_)) || !run.window.safe_pad() {
            return false;
        }
        run.trial.frame(
            run.window.now(),
            matches,
            run.window.layout.center_matches(pixels),
        )
    }
}

impl Runner<'_> {
    fn pixel_blocker(&self) -> Option<&'static str> {
        if self.session.dry_run || !self.connected || self.cfg.profile_restricted {
            Some("offline")
        } else if self.pixels.wait_for_release {
            Some("release")
        } else if self.session.paused
            || !self.session.armed
            || !self.session.trigger_on
            || self.stop_confirmed == Some(false)
        {
            Some("inactive")
        } else if !self.gate.board_gate || codec::gate_bit_for(&self.gate.gate_button, 255) != 4 {
            Some("gate")
        } else if self.environment.resume_pending()
            || self.capture_monitor.capture_error
            || self.watchdog.tripped()
        {
            Some("interrupted")
        } else {
            None
        }
    }

    fn pixel_conditions(&self) -> Value {
        let (x, y, w, h) = self.capture.box_rect();
        let [r, g, b] = self.detector.color;
        json!({"width":w,"height":h,"x":x+w/2,"y":y+h/2,"monitor":self.cfg.monitor(),
            "rgb":format!("#{r:02X}{g:02X}{b:02X}"),"tolerance":self.detector.tol.max(1),
            "captureFps": self.capture_rate()})
    }

    pub(super) fn pixel_state(&self) -> Value {
        json!({
            "active": self.pixels.run.as_ref().map(|run|run.id),
            "blocked": self.pixel_blocker(), "conditions":self.pixel_conditions(),
            "last": self.pixels.last,
        })
    }

    pub(super) fn open_pixel_lab(&mut self, id: u64, lang: String) -> Result<(), String> {
        if self.pixels.busy() || self.pixel_blocker().is_some() || self.desktop.is_none() {
            return Err("Состояние сеанса изменилось. Проверьте подключение.".into());
        }
        if hotkeys::is_down("xbutton2") {
            return Err("Отпустите кнопку активации и повторите проверку.".into());
        }
        let monitor = self.cfg.monitor().saturating_sub(1) as usize;
        let display = crate::screen::display_layout()
            .map(crate::screen::primary_first)
            .and_then(|list| list.get(monitor).map(|d| d.rect()));
        let conditions = self.pixel_conditions();
        let frame = self
            .desktop
            .as_ref()
            .and_then(|ui| ui.frame())
            .ok_or("Откройте главное окно Silune.")?;
        let layout = display.ok_or("geometry").and_then(|rect| {
            let client = window::visible_area(frame, rect).ok_or("geometry")?;
            Layout::new(
                client,
                self.capture.box_rect(),
                window::dpi(rect),
                &self.detector,
            )
        });
        let layout = match layout {
            Ok(layout) => layout,
            Err(reason) => {
                self.pixels.last = Some(json!({"outcome":reason,"conditions":conditions}));
                return Ok(());
            }
        };
        // Do not carry a positive from the user's desktop into a new test.
        if !self.send_colour(false, self.now()) {
            return Err("Не удалось сбросить состояние цвета. Проверьте подключение.".into());
        }
        let window = Window::open(frame, layout, lang)
            .ok_or("Не удалось показать проверку в Silune Lab.")?;
        self.pixels.run = Some(Run {
            id,
            window,
            trial: Trial::default(),
            conditions,
        });
        self.pixels.last = None;
        Ok(())
    }

    pub(super) fn cancel_pixel_lab(&mut self, id: Option<u64>) {
        if self
            .pixels
            .run
            .as_ref()
            .is_some_and(|run| id.is_none_or(|value| value == run.id))
        {
            self.finish_pixel_lab(Some("cancelled"));
        }
    }

    fn finish_pixel_lab(&mut self, reason: Option<&'static str>) {
        if self.connected && self.session.armed && !self.session.paused {
            let _ = self.send_colour(false, self.now());
        }
        self.pixels.finish(reason);
    }

    pub(super) fn poll_pixel_lab(&mut self) {
        if self.pixels.wait_for_release && !hotkeys::is_down("xbutton2") {
            self.pixels.wait_for_release = false;
        }
        if self.pixels.run.is_none() {
            return;
        }
        if self.pixel_blocker().is_some() || self.desktop.is_none() {
            self.finish_pixel_lab(Some("interrupted"));
            return;
        }
        if let Some(run) = self.pixels.run.as_mut() {
            let before = run.trial.stage;
            match run.tick() {
                Err(reason) => self.finish_pixel_lab(Some(reason)),
                Ok(true) => self.finish_pixel_lab(None),
                Ok(false) if run.trial.stage != before => self.present_pixel_stage(),
                Ok(false) => {}
            }
        }
    }

    fn present_pixel_stage(&mut self) {
        let Some(run) = self.pixels.run.as_ref() else {
            return;
        };
        // Retire the last positive on the owning thread *before* synchronous
        // painting, without waiting a capture period or changing the gate.
        let clear = (run.trial.stage.removal() || run.trial.stage == Stage::Release)
            && self.last_present != Some(false);
        if clear && !self.send_colour(false, self.now()) {
            self.finish_pixel_lab(Some("interrupted"));
            return;
        }
        if let Some(run) = &mut self.pixels.run {
            if clear && self.last_present == Some(false) {
                run.trial.cleared(run.window.now());
            }
            run.window.display(run.trial.stage);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{defaults, Config};

    fn attach_hidden_test(runner: &mut Runner<'_>) {
        let layout =
            Layout::new((0, 0, 1920, 1080), (958, 536, 5, 8), 96, &runner.detector).unwrap();
        let mut trial = Trial::default();
        trial.start(0);
        trial.advance(1000).unwrap();
        trial.advance(1940).unwrap();
        runner.pixels.run = Some(Run {
            id: 1,
            window: Window::create_hidden(layout, "ru".into()).unwrap(),
            trial,
            conditions: Value::Null,
        });
    }

    #[test]
    fn failed_removal_write_interrupts_instead_of_reporting_a_clean_trial() {
        let _guard = window::TEST_CLASS.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::new("unused.json", defaults());
        let (mut runner, board) = super::super::tests::simulated_session(&mut cfg);
        attach_hidden_test(&mut runner);
        assert!(runner.send_colour(true, runner.now()));
        runner
            .pixels
            .run
            .as_mut()
            .unwrap()
            .trial
            .advance(3100)
            .unwrap();
        board.fail_next_write();
        runner.present_pixel_stage();
        let state = runner.pixel_state();
        assert!(state["active"].is_null());
        assert_eq!(state["last"]["outcome"], "interrupted");
        assert!(state["last"]["removals"][0]["clearSentMs"].is_null());
        assert!(!runner.connected && !runner.session.armed);
    }

    #[test]
    fn both_removals_revoke_the_positive_hid_state_without_another_capture() {
        let _guard = window::TEST_CLASS.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::new("unused.json", defaults());
        let (mut runner, board) = super::super::tests::simulated_session(&mut cfg);
        attach_hidden_test(&mut runner);
        assert!(runner.send_colour(true, runner.now()));
        assert_eq!(board.colours(), [true]);
        for at in [3100, 4090, 5250] {
            runner
                .pixels
                .run
                .as_mut()
                .unwrap()
                .trial
                .advance(at)
                .unwrap();
            runner.present_pixel_stage();
            if at == 4090 {
                assert_eq!(board.colours(), [true, false]); // no invented positive
                assert!(runner.send_colour(true, runner.now()));
            } else {
                assert_eq!(
                    board.colours().last(),
                    Some(&false),
                    "still asserted at {at}"
                );
            }
        }
        assert_eq!(board.colours(), [true, false, true, false]);
        assert!(board.armed());
        assert!(runner.pixel_state()["active"].is_number());
        let result = runner.pixels.run.as_ref().unwrap().trial.result();
        for i in [0, 1] {
            assert!(result["removals"][i]["clearSentMs"].is_number());
        }
    }
}
