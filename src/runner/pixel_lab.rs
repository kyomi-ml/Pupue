//! Lab is an observer of the regular capture/board path. Its window supplies
//! visual stimuli, never button events or a policy. It cannot arm a session.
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
        let before = self.trial.stage;
        for event in self.window.events()? {
            match event {
                Event::Cancel => return Err("cancelled"),
                Event::Start => self.trial.start(now),
                Event::Click(when) => self.trial.click(self.window.timestamp(when)),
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
        self.trial.advance(now)?;
        if self.trial.stage != before {
            self.window.display(self.trial.stage);
        }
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
        );
        true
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
        let layout = display.ok_or("geometry").and_then(|rect| {
            Layout::new(
                rect,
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
        let window = Window::open(layout, lang).ok_or("Не удалось открыть окно теста.")?;
        self.pixels.run = Some(Run {
            id,
            window,
            trial: Trial::default(),
            conditions,
        });
        self.pixels.last = None;
        self.tracker_reset();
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
            match run.tick() {
                Err(reason) => self.finish_pixel_lab(Some(reason)),
                Ok(true) => self.finish_pixel_lab(None),
                Ok(false) => {}
            }
        }
    }
}
