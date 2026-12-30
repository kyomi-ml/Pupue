//! Manual, game and local speech highlights share a monotonic debounce.
//! A highlight can only be saved from an active local recording.
use super::{gsi, model::Model};
use crate::{capture::Target, wasapi::catalog::process_image};
use anyhow::Result;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Moments {
    speech: Option<crate::speech::Listener>,
    cs2: Option<gsi::Server>,
    running: Option<Session>,
    recent: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Session {
    capture: u64,
    target: Option<Target>,
}

impl Session {
    fn current(m: &Model) -> Option<Self> {
        if !m.active() || !m.started || m.stats.paused || m.uplink || m.camera_only {
            return None;
        }
        // Standalone scenes can record without using the selected window.
        // Only a captured CS2 window is eligible for game notifications.
        let target = m
            .source
            .as_ref()
            .filter(|_| m.game.is_some() || m.scene.as_ref().is_none_or(|s| s.requires_capture()))
            .map(|s| s.target);
        Some(Self {
            capture: m.capture_id,
            target,
        })
    }
}

fn is_cs2(target: Target) -> bool {
    let Target::Window { pid, .. } = target else {
        return false;
    };
    target.check().is_ok()
        && process_image(pid).is_ok_and(|(path, _)| {
            std::path::Path::new(&path)
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("cs2.exe"))
        })
}
impl Moments {
    pub fn view(&self, m: &Model) -> Value {
        json!({"auto":m.prefs.clip_markers,"gsi":m.prefs.cs2,"configured":m.prefs.cs2_key.is_some(),"listening":self.cs2.is_some(),
            "voice":self.speech.is_some(),"ready":self.speech.as_ref().is_some_and(|s|s.ready)})
    }
    fn can_listen(&self, model: &Model) -> bool {
        !model.pending && self.running.is_some() && self.running == Session::current(model)
    }
    pub fn voice(&mut self, model: &Model, phrase: Option<&str>) -> Result<()> {
        if let Some(phrase) = phrase {
            anyhow::ensure!(
                self.can_listen(model),
                "Start recording before enabling local voice control"
            );
            anyhow::ensure!(self.speech.is_none(), "Voice control is already running");
            self.speech = Some(crate::speech::Listener::start(phrase.trim())?);
        } else {
            self.speech = None;
        }
        Ok(())
    }
    pub fn mark(&mut self, model: &mut Model, auto: bool) -> Result<()> {
        model.mark()?;
        if (auto || model.prefs.clip_markers)
            && model.prefs.replay.is_some()
            && self.due(Instant::now())
        {
            model.clip(None)?;
        }
        Ok(())
    }
    fn due(&mut self, now: Instant) -> bool {
        if self
            .recent
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(3))
        {
            return false;
        }
        self.recent = Some(now);
        true
    }
    pub fn release_if_ended(&mut self, m: &Model) {
        if self.running.is_some() && self.running != Session::current(m) {
            *self = Self::default();
        }
    }
    pub fn tick(&mut self, m: &mut Model) -> Result<bool> {
        let running = Session::current(m);
        if self.running != running {
            *self = Self {
                running,
                ..Self::default()
            };
            if m.prefs.cs2 && running.and_then(|s| s.target).is_some_and(is_cs2) {
                if let Some(key) = m.prefs.cs2_key {
                    self.cs2 = Some(gsi::Server::new(key)?);
                }
            }
            return Ok(true);
        }
        let mut changed = false;
        if let Some(ref mut speech) = self.speech {
            let ready = speech.ready;
            match speech.poll() {
                Ok(fired) => {
                    changed = ready != speech.ready;
                    if fired && !m.pending {
                        self.mark(m, true)?;
                        changed = true;
                    }
                }
                Err(_) => {
                    self.speech = None;
                    anyhow::bail!(if m.ru {
                        "Голосовое управление недоступно. Проверьте локальное распознавание речи Windows и микрофон."
                    } else {
                        "Voice commands unavailable. Check Windows offline speech recognition and microphone access."
                    })
                }
            }
        }
        if !m.pending && self.cs2.as_ref().is_some_and(gsi::Server::take) {
            self.mark(m, true)?;
            return Ok(true);
        }
        Ok(changed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Menu;
    #[test]
    fn replay_worker_disconnect_releases_listeners_before_idle() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut menu = Menu::new(dir.path())?;
        assert!(menu.delay().is_none());
        menu.model.prefs.replay = Some(Default::default());
        let writer = menu.model.simulated_capture();
        menu.tick()?;
        assert!(menu.moments.can_listen(&menu.model));
        let (server, halted) = gsi::Server::simulated();
        menu.moments.cs2 = Some(server);
        drop(writer);
        assert!(menu.tick().is_err());
        assert!(menu.delay().is_none() && menu.model.recovery.is_none());
        assert!(menu.moments.running.is_none());
        assert!(halted.load(std::sync::atomic::Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn speech_is_scoped_to_local_capture_even_without_an_input_window() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut menu = Menu::new(dir.path())?;
        let _writer = menu.model.simulated_capture();
        menu.model.source = Some(crate::capture::Source {
            label: "Fixture".into(),
            target: Target::Window {
                pid: 321,
                handle: 10,
            },
        });
        menu.model.camera_only = true;
        menu.tick()?;
        assert!(menu.moments.running.is_none());
        menu.model.camera_only = false;
        menu.model.uplink = true;
        menu.tick()?;
        assert!(menu.moments.running.is_none());
        menu.model.uplink = false;
        let mut book = crate::scenes::Book::default();
        book.change(crate::scenes::Edit::Add {
            name: "Card".into(),
            media: crate::scenes::Media::Color { rgb: 0x112233 },
        })?;
        menu.model.scene = Some(Box::new(book.program()?));
        menu.tick()?;
        assert!(menu.moments.running.is_some_and(|s| s.target.is_none()));
        menu.model.source = None;
        assert!(menu.moments.can_listen(&menu.model));
        menu.model.capture_id += 1;
        assert!(!menu.moments.can_listen(&menu.model));
        menu.tick()?;
        assert!(menu.moments.can_listen(&menu.model));
        menu.model.stats.paused = true;
        menu.tick()?;
        assert!(menu.moments.running.is_none());
        Ok(())
    }

    #[test]
    fn closely_spaced_events_get_individual_marks_but_one_replay() {
        let mut moments = Moments::default();
        let now = Instant::now();
        for ms in [0, 5, 1000, 2999, 3000, 3500, 5999, 6000] {
            assert_eq!(moments.due(now + Duration::from_millis(ms)), ms % 3000 == 0);
        }
    }
}
