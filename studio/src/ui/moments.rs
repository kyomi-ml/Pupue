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
    running: Option<Target>,
    recent: Option<Instant>,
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
    pub fn voice(&mut self, model: &Model, phrase: Option<&str>) -> Result<()> {
        if let Some(phrase) = phrase {
            anyhow::ensure!(
                model.active()
                    && model.started
                    && !model.stats.paused
                    && !model.pending
                    && self.running.is_some(),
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
    pub fn tick(&mut self, m: &mut Model) -> Result<bool> {
        let target = m
            .source
            .as_ref()
            .map(|s| s.target)
            .filter(|_| m.active() && m.started && !m.stats.paused);
        if self.running != target {
            self.speech = None;
            self.cs2 = None;
            self.recent = None;
            self.running = target;
            if m.prefs.cs2 && target.is_some_and(is_cs2) {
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
    #[test]
    fn closely_spaced_events_get_individual_marks_but_one_replay() {
        let mut moments = Moments::default();
        let now = Instant::now();
        for ms in [0, 5, 1000, 2999, 3000, 3500, 5999, 6000] {
            assert_eq!(moments.due(now + Duration::from_millis(ms)), ms % 3000 == 0);
        }
    }
}
