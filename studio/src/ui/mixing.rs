//! Session-owned audio permissions. Only mix levels, delay, mono and DSP for
//! standard roles survive restart. Device IDs, process choices, routing,
//! monitoring and microphone permissions do not enter the preferences file.
use super::{keys::Binding, model::Model};
use crate::{
    audio::{Mixer, Strip, MAX_INPUTS},
    wasapi::{self, catalog::Choice, Endpoint, Source},
    worker::Action,
};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const ROLES: [&str; 4] = ["System", "Application", "Other", "Microphone"];

#[derive(Default, Clone)]
pub(super) struct MixState {
    pub extra: Vec<(String, Source)>,
    pub adjustments: BTreeMap<String, Strip>,
    pub headphones: Option<(String, String)>,
}

pub(super) fn validate_saved(saved: &BTreeMap<String, Strip>) -> Result<()> {
    for (name, strip) in saved {
        strip.validate()?;
        ensure!(
            ROLES.contains(&name.as_str())
                && &strip.name == name
                && !strip.monitor
                && strip.ptt.is_none()
                && strip.routes.is_none()
                && strip.filters.sidechain.is_none(),
            "Invalid saved audio controls"
        );
    }
    Ok(())
}

pub(super) fn check_chords(inputs: &[Source], keys: &[Binding]) -> Result<()> {
    for s in inputs {
        if let Some(chord) = s.strip.ptt {
            ensure!(
                !keys
                    .iter()
                    .any(|b| b.key == chord.0 && b.modifiers == chord.1),
                "Push-to-talk is already assigned to a recording action"
            );
        }
    }
    Ok(())
}

pub(super) fn layout(inputs: &[Source]) -> Result<Vec<String>> {
    Mixer::layout(
        &inputs.iter().map(|s| s.strip.clone()).collect::<Vec<_>>(),
        true,
    )
}

impl Model {
    pub(super) fn resolved_sources(&self, mut standard: Vec<Source>) -> Result<Vec<Source>> {
        ensure!(
            standard.len() + self.mix.extra.len() <= MAX_INPUTS,
            "Select at most five audio sources"
        );
        standard.extend(self.mix.extra.iter().map(|(_, s)| s.clone()));
        for s in &mut standard {
            if let Some(strip) = self
                .mix
                .adjustments
                .get(&s.strip.name)
                .or_else(|| self.prefs.audio.get(&s.strip.name))
            {
                s.strip = strip.clone();
            }
        }
        Ok(standard)
    }
    pub(super) fn mixer_view(&self, inputs: &[Source]) -> Value {
        let start = inputs.len().saturating_sub(self.mix.extra.len());
        let strips = inputs.iter().map(|s| s.strip.clone()).collect::<Vec<_>>();
        let routes = Mixer::routes(&strips, true).unwrap_or_default();
        let channels=inputs.iter().enumerate().map(|(i,s)|{
            let kind=match s.endpoint {Endpoint::Input{..}=>"input",Endpoint::Output{..}=>"output",
                Endpoint::Application{..}=>"application",Endpoint::OtherApplications{..}=>"other"};
            let extra=i.checked_sub(start).and_then(|n|self.mix.extra.get(n));
            json!({"input":kind,"label":extra.map(|(label,_)|label),"settings":s.strip,"extra":extra.is_some(),"assigned":routes.get(i)})
        }).collect::<Vec<_>>();
        json!({"channels":channels,"outputs":Mixer::layout(&strips, true).unwrap_or_default(),"headphones":self.mix.headphones.as_ref().map(|(label,_)|label)})
    }
    pub(super) fn monitor_device(&self, inputs: &[Source]) -> Option<String> {
        if inputs.iter().any(|s| s.strip.monitor) {
            self.mix.headphones.as_ref().map(|(_, id)| id.clone())
        } else {
            None
        }
    }

    /// Keep a failed edit atomic even if another application has just closed.
    pub(super) fn rebuild_audio(
        &mut self,
        change: impl FnOnce(&mut Model) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.busy(), "Stop recording before changing audio sources");
        let previous = self.sources()?;
        let before = (self.mix.clone(), self.mic, self.sound);
        let result = change(self).and_then(|_| {
            let inputs = self.sources()?;
            let added = inputs.iter().any(|s| {
                !previous
                    .iter()
                    .any(|old| old.endpoint == s.endpoint && old.created == s.created)
            });
            wasapi::validate_config(&inputs, added)?;
            check_chords(&inputs, &self.prefs.bindings())?;
            wasapi::monitor::validate(&inputs, self.monitor_device(&inputs).as_deref())?;
            let tracks = layout(&inputs)?;
            if let Some(o) = self.prefs.replay {
                o.validate(self.prefs.video, tracks.len())?;
            }
            Ok(())
        });
        if result.is_err() {
            (self.mix, self.mic, self.sound) = before;
        }
        result
    }
    pub(super) fn add_audio(&mut self, choice: Choice, voice: bool) -> Result<()> {
        let inputs = self.sources()?;
        let root = match choice.endpoint {
            Endpoint::Output { .. } => "Output",
            Endpoint::Application { .. } if voice => "Voice",
            Endpoint::Application { .. } => "App",
            Endpoint::Input { .. } => "Mic",
            Endpoint::OtherApplications { .. } => bail!("Select a single application"),
        };
        let name = (1..=MAX_INPUTS)
            .map(|i| format!("{root} {i}"))
            .find(|name| inputs.iter().all(|s| &s.strip.name != name))
            .context("Select at most five sources")?;
        let mut src = Source::new(name, choice.endpoint);
        src.created = choice.created;
        self.mix.extra.push((choice.label, src));
        Ok(())
    }
    pub(super) fn remove_audio(&mut self, index: usize) -> Result<()> {
        let n = self.sources()?.len();
        let k = index
            .checked_sub(n - self.mix.extra.len())
            .filter(|j| *j < self.mix.extra.len())
            .context("Use the sound or microphone control")?;
        let (_, input) = self.mix.extra.remove(k);
        self.mix.adjustments.remove(&input.strip.name);
        // Reusing the same automatic display name must not transfer a detector.
        for strip in self.mix.adjustments.values_mut() {
            if strip.filters.sidechain.as_ref() == Some(&input.strip.name) {
                strip.filters.sidechain = None;
            }
        }
        Ok(())
    }
    pub(super) fn change_output(&mut self, choice: Option<Choice>) -> Result<()> {
        self.mix.headphones = match choice {
            Some(Choice {
                endpoint: Endpoint::Output { id: Some(id) },
                label,
                ..
            }) => Some((label, id)),
            Some(_) => bail!("Choose an output device"),
            None => {
                for s in self.mix.adjustments.values_mut() {
                    s.monitor = false;
                }
                None
            }
        };
        Ok(())
    }
    pub(super) fn change_audio(&mut self, index: usize, settings: Strip) -> Result<()> {
        ensure!(!self.pending && !self.lab, "Wait for the current operation");
        let mut inputs = self.sources()?;
        let current = inputs.get_mut(index).context("Select a mixer channel")?;
        ensure!(
            settings.name == current.strip.name,
            "Mixer channel has changed"
        );
        settings.validate()?;
        if self.active() {
            ensure!(
                current.strip.routes == settings.routes
                    && current.strip.ptt == settings.ptt
                    && current.strip.monitor == settings.monitor,
                "Stop recording to change routing"
            );
        }
        current.strip = settings.clone();
        check_chords(&inputs, &self.prefs.bindings())?;
        if !self.active() {
            wasapi::validate_config(&inputs, false)?;
        }
        wasapi::monitor::validate(&inputs, self.monitor_device(&inputs).as_deref())?;
        let tracks = layout(&inputs)?;
        if let Some(o) = self.prefs.replay {
            o.validate(self.prefs.video, tracks.len())?;
        }
        if let Some(client) = &mut self.client {
            let seq = client.command(Action::Strip {
                index,
                settings: settings.clone(),
            })?;
            self.pending_channel = Some((seq, settings));
            self.ack = Some(seq);
            self.pending = true;
        } else {
            self.accept_channel(settings)?;
        }
        Ok(())
    }
    pub(super) fn accept_channel(&mut self, settings: Strip) -> Result<()> {
        let mut result = Ok(());
        if ROLES.contains(&settings.name.as_str()) {
            let saved = Strip {
                filters: crate::audio::Dynamics {
                    sidechain: None,
                    ..settings.filters.clone()
                },
                monitor: false,
                ptt: None,
                routes: None,
                ..settings.clone()
            };
            let old = self.prefs.audio.clone();
            self.prefs.audio.insert(saved.name.clone(), saved);
            if let Err(e) = self.persist() {
                self.prefs.audio = old;
                if !self.active() {
                    return Err(e);
                }
                result = Err(e.context("Mixer updated for this recording only"));
            }
        }
        self.mix.adjustments.insert(settings.name.clone(), settings);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{shortcut::Chord, ui::model::Sound};
    #[test]
    fn two_stale_applications_can_be_removed_individually() {
        let d = tempfile::tempdir().unwrap();
        let mut m = Model::new(d.path(), false).unwrap();
        for pid in [u32::MAX - 1, u32::MAX] {
            let mut s = Source::new(format!("App {pid}"), Endpoint::Application { pid });
            s.created = Some(42);
            m.mix.extra.push(("App".to_string(), s));
        }
        assert!(wasapi::validate(&m.sources().unwrap()).is_err());
        m.rebuild_audio(|m| m.remove_audio(0)).unwrap();
        let mut last = m.sources().unwrap()[0].strip.clone();
        last.mute = true;
        m.change_audio(0, last).unwrap();
        assert!(wasapi::validate(&m.sources().unwrap()).is_err());
        m.rebuild_audio(|m| m.remove_audio(0)).unwrap();
        assert!(m.sources().unwrap().is_empty());
    }
    #[test]
    fn permission_is_transient_and_monitoring_never_enabled_by_default() {
        let d = tempfile::tempdir().unwrap();
        let mut m = Model::new(d.path(), false).unwrap();
        m.rebuild_audio(|m| {
            m.mic = true;
            Ok(())
        })
        .unwrap();
        let mut strip = m.sources().unwrap()[0].strip.clone();
        strip.mute = true;
        strip.delay_ms = 55;
        strip.ptt = Some(Chord(111 + 3, 0));
        strip.monitor = true;
        assert!(m.change_audio(0, strip.clone()).is_err());
        strip.monitor = false;
        m.change_audio(0, strip.clone()).unwrap();
        assert!(m.sources().unwrap()[0].strip.ptt.is_some());
        m.rebuild_audio(|m| {
            m.sound = Sound::Output;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            layout(&m.sources().unwrap()).unwrap(),
            ["Mix", "System", "Microphone"]
        );
        let mut r = Model::new(d.path(), false).unwrap();
        assert!(r.sources().unwrap().is_empty());
        r.mic = true;
        let s = r.sources().unwrap().remove(0).strip;
        assert!(s.mute && !s.monitor && s.ptt.is_none());
        assert_eq!(s.delay_ms, 55);
    }
    #[test]
    fn failed_insertion_does_not_change_track_order() {
        let d = tempfile::tempdir().unwrap();
        let mut m = Model::new(d.path(), false).unwrap();
        let choice = Choice {
            label: "Device".into(),
            endpoint: Endpoint::Input {
                id: Some("mic".into()),
            },
            created: None,
        };
        m.rebuild_audio(|m| m.add_audio(choice.clone(), false))
            .unwrap();
        assert!(m
            .rebuild_audio(|m| m.add_audio(choice.clone(), false))
            .is_err());
        assert_eq!(m.mix.extra.len(), 1);
        m.rebuild_audio(|m| m.remove_audio(0)).unwrap();
        assert!(m.sources().unwrap().is_empty());
    }
}
