//! Restore explicit capture choices once per process. Never promote a crop to
//! a full display or restore a microphone, scene, window or app permission.
use super::*;
use capture::display::Saved;
use std::sync::mpsc::{sync_channel, TryRecvError};

#[derive(Default)]
pub(super) struct State {
    initialized: bool,
    pub bound: Option<(Target, Option<Crop>)>,
    pending: Option<Receiver<bool>>,
    pub denied: bool,
    pub audio_reset: bool,
}

fn allowed(m: &Model) -> bool {
    m.valid_settings
        && m.game.is_none()
        && m.scene.is_none()
        && !m.overlay.enabled()
        && !m.mic
        && m.mix.extra.is_empty()
        && matches!(m.sound, Sound::Off | Sound::Output)
        && m.prefs.replay.is_some_and(|o| !o.also_record)
}

impl State {
    pub fn view(&self, m: &Model) -> Value {
        let saved = m.prefs.remembered.as_ref();
        json!({"options":m.prefs.capture,"remember":saved.is_some(),"startup":saved.is_some_and(|s|s.startup),
            "canStart":allowed(m)&&self.bound.is_some(),"unavailable":saved.is_some() && self.bound.is_none(),
            "audioReset":self.audio_reset,"pending":self.pending.is_some(),"denied":self.denied})
    }
    pub fn restore(&mut self, m: &mut Model, size: &mut Option<(u32, u32)>) {
        if std::mem::replace(&mut self.initialized, true)
            || !m.valid_settings
            || m.source.is_some()
            || m.busy()
        {
            return;
        }
        let Some(saved) = m.prefs.remembered.clone() else {
            return;
        };
        let result = (|| -> Result<()> {
            let (source, dimensions, crop) = saved.resolve()?;
            let target = source.target;
            m.bind(source, crop)?;
            self.bound = Some((target, crop));
            *size = Some(dimensions);
            if saved.startup {
                ensure!(
                    allowed(m),
                    "Select replay-only mode to enable automatic buffering"
                );
                m.sound = if saved.system_audio {
                    Sound::Output
                } else {
                    Sound::Off
                };
                m.start(false)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            m.fail(e.to_string());
        }
    }
    pub fn remember(&mut self, m: &mut Model, enabled: bool) -> Result<()> {
        ensure!(
            m.valid_settings && m.game.is_none(),
            "Settings are unavailable"
        );
        if enabled {
            let source = m.source.as_ref().context("Select a single display")?;
            let saved = Saved::from_source(source, m.crop)?;
            ensure!(
                saved.resolve()?.0.target == source.target,
                "Check the selected display"
            );
            self.bound = Some((source.target, m.crop));
            m.prefs.remembered = Some(saved);
        } else {
            self.bound = None;
            m.prefs.remembered = None;
        }
        Ok(())
    }
    pub fn startup(&self, m: &mut Model, enabled: bool) -> Result<()> {
        if enabled {
            ensure!(
                allowed(m) && self.bound.is_some(),
                "Remember a monitor and select replay only, without additional audio inputs"
            );
            let saved = m
                .prefs
                .remembered
                .as_ref()
                .context("Remember a display first")?;
            let (source, _, crop) = saved.resolve()?;
            ensure!(
                self.bound == Some((source.target, crop))
                    && m.source.as_ref().map(|s| (s.target, m.crop)) == self.bound,
                "Display changed"
            );
        }
        let saved = m
            .prefs
            .remembered
            .as_mut()
            .context("Remember a display first")?;
        saved.startup = enabled;
        saved.system_audio = enabled && m.sound == Sound::Output;
        Ok(())
    }
    pub fn revoke_if_changed(&mut self, m: &mut Model) -> bool {
        if m.game.is_some() {
            return false;
        }
        if (self.bound.is_some() || m.prefs.remembered.is_some())
            && m.source.as_ref().map(|s| (s.target, m.crop)) != self.bound
        {
            self.bound = None;
            return m.prefs.remembered.take().is_some();
        }
        if m.prefs.remembered.as_ref().is_some_and(|s| {
            s.startup
                && (!allowed(m)
                    || (self.bound.is_some() && s.system_audio != (m.sound == Sound::Output)))
        }) {
            return self.startup(m, false).is_ok();
        }
        false
    }
    pub fn ask(&mut self) -> Result<()> {
        ensure!(self.pending.is_none(), "Permission request in progress");
        let (tx, rx) = sync_channel(1);
        std::thread::Builder::new()
            .name("capture-consent".into())
            .spawn(move || {
                let _ = tx.send(capture::request_borderless().unwrap_or(false));
            })?;
        self.pending = Some(rx);
        self.denied = false;
        Ok(())
    }
    pub fn delay(&self) -> Option<Duration> {
        self.pending.as_ref().map(|_| Duration::from_millis(100))
    }
    pub fn poll(&mut self, m: &mut Model) -> Result<bool> {
        let Some(rx) = &self.pending else {
            return Ok(false);
        };
        if m.game.is_some() {
            return Ok(false);
        }
        let granted = match rx.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => return Ok(false),
        };
        self.pending = None;
        self.denied = !granted;
        if granted {
            m.prefs.capture.borderless = true;
            if let Err(e) = m.persist() {
                m.prefs.capture.borderless = false;
                return Err(e);
            }
        }
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permission_requires_an_explicit_success() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = Model::new(dir.path(), false)?;
        let mut screen = State::default();
        for success in [false, true] {
            let (tx, rx) = sync_channel(1);
            screen.pending = Some(rx);
            assert!(!screen.poll(&mut m)?);
            tx.send(success)?;
            assert!(screen.poll(&mut m)?);
            assert_eq!(screen.denied, !success);
            assert_eq!(m.prefs.capture.borderless, success);
            assert!(screen.delay().is_none());
        }
        Ok(())
    }
    #[test]
    fn disabling_replay_revokes_startup_even_when_monitor_is_missing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = Model::new(dir.path(), false)?;
        m.prefs.replay = Some(Default::default());
        m.prefs.remembered = Some(serde_json::from_value(json!({
            "id":vec![1u8;32], "method":"auto", "dimensions":[1920,1080],
            "crop":null,"startup":true,"system_audio":true
        }))?);
        let mut screen = State::default();
        assert!(!screen.revoke_if_changed(&mut m));
        m.prefs.replay = None;
        assert!(screen.revoke_if_changed(&mut m));
        let saved = m.prefs.remembered.unwrap();
        assert!(!saved.startup && !saved.system_audio);
        Ok(())
    }
    #[test]
    fn startup_never_expands_audio_or_makes_a_full_recording() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = Model::new(dir.path(), false)?;
        assert!(!allowed(&m));
        m.prefs.replay = Some(Default::default());
        assert!(allowed(&m));
        assert!(State::default().startup(&mut m, true).is_err());
        m.mic = true;
        assert!(!allowed(&m));
        m.mic = false;
        m.sound = Sound::App;
        assert!(!allowed(&m));
        m.sound = Sound::Output;
        assert!(allowed(&m));
        m.prefs.replay.as_mut().unwrap().also_record = true;
        assert!(!allowed(&m));
        Ok(())
    }
}
