//! The default player hears a full mix. Each chosen endpoint has its own
//! edit track when there is more than one, with a stable channel assignment.
use crate::{
    encode::Encoder,
    mf,
    mux::{Mux, Sink},
    shortcut::Chord,
    video::{ticks, AAC_FRAMES, RATE},
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

mod dynamics;
pub use dynamics::Dynamics;
pub const CHANNELS: usize = 2;
pub const BLOCK: usize = AAC_FRAMES as usize * CHANNELS;
pub type AudioBlock = [f32; BLOCK];
pub const MAX_INPUTS: usize = 5;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Strip {
    pub name: String,
    pub volume: f32,
    pub mute: bool,
    pub mono: bool,
    pub delay_ms: u16,
    /// None selects automatic splitting. Bit 0 is Mix, bits 1..5 are buses A..E.
    pub routes: Option<u8>,
    pub ptt: Option<Chord>,
    pub monitor: bool,
    #[serde(skip_serializing_if = "Dynamics::is_default")]
    pub filters: Dynamics,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            name: "Audio".into(),
            volume: 1.0,
            mute: false,
            mono: false,
            delay_ms: 0,
            routes: None,
            ptt: None,
            monitor: false,
            filters: Default::default(),
        }
    }
}
impl Strip {
    fn audible(&self) -> bool {
        !self.mute && self.volume > 0.
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && self.name.len() <= 160 && !self.name.contains('\0'),
            "Invalid track title"
        );
        ensure!(
            self.volume.is_finite() && (0.0..=4.0).contains(&self.volume),
            "Invalid audio level"
        );
        ensure!(self.delay_ms <= 2000, "Audio delay must be 0–2000 ms");
        ensure!(
            self.routes.is_none_or(|m| (1..=63).contains(&m)),
            "Select one or more output tracks"
        );
        self.filters.check(&self.name)?;
        if let Some(key) = self.ptt {
            key.validate()?;
        }
        Ok(())
    }
}

/// Outputs are compacted in order (Mix, A...E). An auto track follows
/// one input. An explicitly shared bus carries the sum of routed inputs.
struct Plan {
    tracks: Vec<String>,
    routes: Vec<u8>,
}
impl Plan {
    fn new(inputs: &[Strip], separate: bool) -> Result<Self> {
        ensure!(
            inputs.len() <= MAX_INPUTS,
            "Select at most {MAX_INPUTS} independent sources"
        );
        let source_masks = Mixer::routes(inputs, separate)?;
        let all = source_masks.iter().fold(0u8, |mask, bits| mask | bits);
        ensure!(
            inputs.is_empty() || all & 1 != 0,
            "Select at least one source for Mix"
        );
        let mut tracks = Vec::new();
        let mut routes = vec![0; inputs.len()];
        for slot in 0..=MAX_INPUTS {
            let bit = 1 << slot;
            if all & bit == 0 {
                continue;
            }
            let mut first = None;
            let mut shared = false;
            for (i, mask) in source_masks.iter().enumerate() {
                if mask & bit != 0 {
                    shared |= first.replace(i).is_some();
                    routes[i] |= 1 << tracks.len();
                }
            }
            let name = if slot == 0 {
                "Mix".into()
            } else if shared {
                format!("Bus {}", char::from(b'A' + slot as u8 - 1))
            } else {
                inputs[first.unwrap_or_default()].name.clone()
            };
            tracks.push(name);
        }
        Ok(Self { tracks, routes })
    }
}
/// Read the input before fader, delay and filters, but only after the privacy
/// gates. Times are counted in admitted audio frames, excluding pauses.
#[derive(Default)]
struct InputMeter {
    quiet_frames: u32,
    clip_hold: u32,
}
impl InputMeter {
    fn observe(&mut self, peak: f32) {
        self.quiet_frames = if peak < 0.001 {
            self.quiet_frames.saturating_add(AAC_FRAMES)
        } else {
            0
        };
        self.clip_hold = if peak >= 0.999 {
            RATE
        } else {
            self.clip_hold.saturating_sub(AAC_FRAMES)
        };
    }
}

#[derive(Default)]
struct Channel {
    fifo: Vec<f32>,
    head: usize,
    open_since: Option<u64>,
    dirty: bool,
    meter: InputMeter,
}
impl Channel {
    fn new(strip: &Strip) -> Self {
        Self {
            fifo: vec![0.; usize::from(strip.delay_ms) * CHANNELS * (RATE / 1000) as usize],
            open_since: (strip.ptt.is_none() && strip.audible()).then_some(0),
            ..Default::default()
        }
    }
    fn clear(&mut self) {
        self.meter = InputMeter::default();
        if self.dirty {
            self.fifo.fill(0.);
            self.head = 0;
            self.dirty = false;
        }
    }
    fn delay(&mut self, value: f32) -> f32 {
        if self.fifo.is_empty() {
            return value;
        }
        self.dirty = true;
        let old = std::mem::replace(&mut self.fifo[self.head], value);
        self.head += 1;
        if self.head == self.fifo.len() {
            self.head = 0;
        }
        old
    }
}
pub struct Mixer {
    inputs: Vec<Strip>,
    tracks: Vec<String>,
    routes: Vec<u8>,
    channels: Vec<Channel>,
    blocks: Vec<Box<AudioBlock>>,
    levels: Vec<f32>,
    headphones: Option<Box<AudioBlock>>,
    cursor: u64,
    dynamics: Option<dynamics::Bus>,
}

impl Mixer {
    /// Reserve manual buses before assigning stems. Removing or reordering
    /// applications must not fold an automatic stem into a private channel.
    pub fn routes(inputs: &[Strip], separate: bool) -> Result<Vec<u8>> {
        ensure!(inputs.len() <= MAX_INPUTS, "Too many audio sources");
        let mut taken = inputs
            .iter()
            .filter_map(|s| s.routes)
            .fold(1u8, |a, b| a | b);
        let mut masks = Vec::with_capacity(inputs.len());
        for (i, s) in inputs.iter().enumerate() {
            s.validate()?;
            let mask = if let Some(mask) = s.routes {
                ensure!(
                    separate || mask == 1,
                    "Manual tracks require split recording"
                );
                mask
            } else if separate && inputs.len() > 1 {
                let free = !taken & 0x3e;
                ensure!(free != 0, "Free one output for each automatic track");
                let preferred = 2 << i;
                let bit = if preferred & free != 0 {
                    preferred
                } else {
                    1 << free.trailing_zeros()
                };
                taken |= bit;
                1 | bit
            } else {
                1
            };
            masks.push(mask);
        }
        Ok(masks)
    }
    pub fn layout(inputs: &[Strip], separate: bool) -> Result<Vec<String>> {
        Ok(Plan::new(inputs, separate)?.tracks)
    }
    pub fn new(inputs: Vec<Strip>, separate: bool) -> Result<Self> {
        let Plan { tracks, routes } = Plan::new(&inputs, separate)?;
        let blocks = (0..tracks.len()).map(|_| Box::new([0.; BLOCK])).collect();
        let levels = vec![0.; inputs.len()];
        let channels = inputs.iter().map(Channel::new).collect();
        let headphones = inputs
            .iter()
            .any(|s| s.monitor)
            .then(|| Box::new([0.; BLOCK]));
        Ok(Self {
            dynamics: dynamics::Bus::for_strips(&inputs),
            inputs,
            tracks,
            routes,
            channels,
            blocks,
            levels,
            headphones,
            cursor: 0,
        })
    }
    pub fn tracks(&self) -> &[String] {
        &self.tracks
    }
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }
    pub(crate) fn mic_status(&self, index: usize) -> (bool, bool) {
        self.channels.get(index).map_or((false, false), |c| {
            (c.meter.clip_hold > 0, c.meter.quiet_frames >= 3 * RATE)
        })
    }
    pub fn headphones(&self) -> Option<&AudioBlock> {
        self.headphones.as_deref()
    }
    pub fn update(&mut self, idx: usize, settings: Strip) -> Result<()> {
        settings.validate()?;
        let old = self
            .inputs
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("Audio input unavailable"))?;
        ensure!(
            old.name == settings.name
                && old.routes == settings.routes
                && old.monitor == settings.monitor
                && old.ptt == settings.ptt,
            "Stop recording to change routing, monitoring or push-to-talk"
        );
        if old.delay_ms != settings.delay_ms
            || old.mute != settings.mute
            || settings.volume == 0.
            || old.mono != settings.mono
            || old.filters != settings.filters
        {
            // A second edit before the next audio poll must not reopen an
            // earlier block. Preserve the last gate (or keep it closed).
            let since = self.channels[idx].open_since;
            self.channels[idx] = Channel::new(&settings);
            if settings.audible() {
                self.channels[idx].open_since = since;
            }
            self.levels[idx] = 0.;
            if let Some(bus) = &mut self.dynamics {
                bus.reset(idx);
            }
        }
        let rebuild = old.filters != settings.filters;
        self.inputs[idx] = settings;
        if rebuild {
            self.dynamics = dynamics::Bus::for_strips(&self.inputs);
        }
        Ok(())
    }
    pub fn reset(&mut self) {
        for (i, c) in self.channels.iter_mut().enumerate() {
            if let Some(bus) = &mut self.dynamics {
                bus.reset(i);
            }
            c.clear();
            let s = &self.inputs[i];
            c.open_since = (s.ptt.is_none() && s.audible()).then_some(self.cursor);
        }
        if let Some(out) = &mut self.headphones {
            out.fill(0.);
        }
        self.levels.fill(0.);
    }
    /// Poll on the capture clock. Input buffered before a key press, unmute or
    /// volume restoration must stay silent even when WASAPI delivers it late.
    pub fn gates(&mut self, at: u64, mut down: impl FnMut(Chord) -> bool) -> bool {
        let mut flush_monitor = false;
        for (i, (s, c)) in self.inputs.iter().zip(&mut self.channels).enumerate() {
            if s.audible() && s.ptt.is_none_or(&mut down) {
                c.open_since.get_or_insert(at);
            } else if c.open_since.take().is_some() {
                flush_monitor |= s.monitor;
                if let Some(bus) = &mut self.dynamics {
                    bus.reset(i);
                }
                c.clear();
                self.levels[i] = 0.;
            }
        }
        flush_monitor
    }
    pub fn mix(&mut self, signals: &[Option<&AudioBlock>]) -> Result<&[Box<AudioBlock>]> {
        ensure!(
            signals.len() == self.inputs.len(),
            "Source count does not match the live mixer"
        );
        for out in &mut self.blocks {
            out.fill(0.);
        }
        if let Some(out) = &mut self.headphones {
            out.fill(0.);
        }
        self.levels.fill(0.);
        for (i, (signal, strip)) in signals.iter().zip(&self.inputs).enumerate() {
            let c = &mut self.channels[i];
            // Offline mixers without a capture clock admit unmuted non-PTT
            // inputs at their current block. Live gates carry the QPC boundary.
            let allowed = strip.audible()
                && c.open_since
                    .map_or(strip.ptt.is_none(), |s| self.cursor >= s);
            let Some(input) = signal.filter(|_| allowed) else {
                if let Some(bus) = &mut self.dynamics {
                    bus.reset(i);
                }
                c.clear();
                continue;
            };
            let clean = |v: f32| if v.is_finite() { v.clamp(-1., 1.) } else { 0. };
            let mut peak = 0f32;
            let mut input_peak = 0f32;
            for k in (0..BLOCK).step_by(2) {
                let mut l = clean(input[k]);
                let mut r = clean(input[k + 1]);
                input_peak = input_peak.max(l.abs()).max(r.abs());
                if strip.mono {
                    l = (l + r) * 0.5;
                    r = l;
                }
                for (idx, x) in [(k, l), (k + 1, r)] {
                    let raw = c.delay(x) * strip.volume;
                    if let Some(bus) = &mut self.dynamics {
                        bus.channel(i)[idx] = raw;
                        continue;
                    }
                    let val = raw.clamp(-1., 1.);
                    let mut mask = self.routes[i];
                    while mask != 0 {
                        self.blocks[mask.trailing_zeros() as usize][idx] += val;
                        mask &= mask - 1;
                    }
                    if strip.monitor {
                        if let Some(out) = &mut self.headphones {
                            out[idx] += val;
                        }
                    }
                    peak = peak.max(val.abs());
                }
            }
            c.meter.observe(input_peak);
            self.levels[i] = peak;
        }
        if let Some(bus) = &mut self.dynamics {
            bus.sum(
                &self.inputs,
                &self.routes,
                &mut self.blocks,
                self.headphones.as_deref_mut(),
                &mut self.levels,
            );
        }
        self.cursor += u64::from(AAC_FRAMES);
        Ok(&self.blocks)
    }
}

pub struct AudioEncoders {
    tracks: Vec<Encoder>,
    pub position: u64,
    pcm: [u8; BLOCK * 2],
}

impl AudioEncoders {
    pub fn new(count: usize) -> Result<Self> {
        ensure!(count <= MAX_INPUTS + 1, "Too many audio tracks");
        Ok(Self {
            tracks: (0..count)
                .map(|_| Encoder::audio())
                .collect::<Result<_>>()?,
            position: 0,
            pcm: [0; BLOCK * 2],
        })
    }
    pub fn push<S: Sink>(&mut self, blocks: &[Box<AudioBlock>], mux: &mut Mux<S>) -> Result<()> {
        ensure!(blocks.len() == self.tracks.len(), "Invalid audio frame");
        let time = ticks(self.position, RATE);
        self.position += u64::from(AAC_FRAMES);
        for (i, (encoder, block)) in self.tracks.iter_mut().zip(blocks).enumerate() {
            for (dst, sample) in self.pcm.chunks_exact_mut(2).zip(block.iter()) {
                dst.copy_from_slice(
                    &((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes(),
                );
            }
            let s = mf::sample_bytes(&self.pcm)?;
            for p in encoder.push(&s, time, ticks(self.position, RATE) - time)? {
                mux.audio(i, p)?;
            }
        }
        Ok(())
    }
    pub fn finish<S: Sink>(self, mux: &mut Mux<S>) -> Result<()> {
        for (i, e) in self.tracks.into_iter().enumerate() {
            for p in e.finish()? {
                mux.audio(i, p)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unmute_excludes_buffered_audio_on_all_routes_and_meters() {
        let mic = Strip {
            monitor: true,
            ..Strip::new("Mic")
        };
        for muted in [
            Strip {
                mute: true,
                ..mic.clone()
            },
            Strip {
                volume: 0.,
                ..mic.clone()
            },
        ] {
            let mut mixer = Mixer::new(vec![mic.clone(), Strip::new("Other")], true).unwrap();
            let sound = [1.; BLOCK];
            let inputs = [Some(&sound), None];
            mixer.gates(64, |_| false);
            assert_eq!(mixer.mix(&inputs).unwrap()[0][0], 1.);
            mixer.update(0, muted).unwrap();
            mixer.update(0, mic.clone()).unwrap();
            // Both toggles can arrive while a single WASAPI packet is queued.
            mixer.gates(2100, |_| false);
            for _ in 0..2 {
                assert!(mixer
                    .mix(&inputs)
                    .unwrap()
                    .iter()
                    .all(|block| **block == [0.; BLOCK]));
                assert_eq!(mixer.headphones(), Some(&[0.; BLOCK]));
                assert_eq!(mixer.mic_status(0), (false, false));
            }
            assert_eq!(mixer.mix(&inputs).unwrap()[1][0], 1.);
            assert_eq!(mixer.headphones(), Some(&sound));
        }
    }

    #[test]
    fn microphone_diagnostics_respect_privacy_and_measure_before_the_fader() {
        let mic = Strip {
            volume: 0.1,
            ptt: Some(Chord(118, 0)),
            ..Strip::default()
        };
        let mut m = Mixer::new(vec![mic.clone()], false).unwrap();
        let mut signal = [0.; BLOCK];
        signal[3] = -1.;
        m.mix(&[Some(&signal)]).unwrap();
        assert_eq!(m.mic_status(0), (false, false));
        m.gates(0, |_| true);
        m.mix(&[Some(&signal)]).unwrap();
        assert_eq!(m.mic_status(0), (true, false));
        assert_eq!(m.levels(), [0.1]);
        signal.fill(0.0005);
        for _ in 0..(3 * RATE / AAC_FRAMES) {
            m.mix(&[Some(&signal)]).unwrap();
        }
        assert_eq!(m.mic_status(0), (false, false));
        m.mix(&[Some(&signal)]).unwrap();
        assert_eq!(m.mic_status(0), (false, true));
        m.gates(m.cursor, |_| false);
        assert_eq!(m.mic_status(0), (false, false));
        m.gates(m.cursor, |_| true);
        signal.fill(1.);
        m.mix(&[Some(&signal)]).unwrap();
        m.mix(&[None]).unwrap();
        assert_eq!(m.mic_status(0), (false, false));
        m.update(0, Strip { mute: true, ..mic }).unwrap();
        m.mix(&[Some(&signal)]).unwrap();
        assert_eq!(m.mic_status(0), (false, false));
    }
    #[test]
    fn automatic_stems_never_share_manual_buses_on_reorder() {
        let auto = Strip::new("Game");
        let private = Strip {
            routes: Some(2),
            ..Strip::new("Voice")
        };
        let both = [auto.clone(), private.clone()];
        assert_eq!(Mixer::routes(&both, true).unwrap(), [5, 2]);
        let mut m = Mixer::new(both.to_vec(), true).unwrap();
        let audio = m.mix(&[Some(&[0.2; BLOCK]), Some(&[0.4; BLOCK])]).unwrap();
        assert_eq!([audio[0][0], audio[1][0], audio[2][0]], [0.2, 0.4, 0.2]);
        assert_eq!(
            Mixer::routes(&[private, auto.clone()], true).unwrap(),
            [2, 5]
        );
        assert!(Mixer::new(
            vec![
                auto,
                Strip {
                    routes: Some(63),
                    ..Strip::default()
                }
            ],
            true
        )
        .is_err());
    }
    #[test]
    fn release_of_monitored_ptt_requests_exactly_one_device_flush() {
        let mic = Strip {
            monitor: true,
            ptt: Some(Chord(118, 0)),
            ..Strip::default()
        };
        let mut m = Mixer::new(vec![mic], true).unwrap();
        assert!(!m.gates(0, |_| false));
        assert!(!m.gates(200, |_| true));
        assert!(m.gates(300, |_| false));
        assert!(!m.gates(400, |_| false));
    }
    #[test]
    fn buses_compact_in_order_and_mute_cannot_leak_to_headphones() {
        let a = Strip {
            routes: Some(1 | 32),
            ..Strip::new("Game")
        };
        let b = Strip {
            routes: Some(32),
            monitor: true,
            ..Strip::new("Voice")
        };
        let c = Strip {
            routes: Some(1 | 8),
            ..Strip::new("Mic")
        };
        let signal = |v| [v; BLOCK];
        let (game, voice, mic) = (signal(0.125), signal(0.25), signal(0.5));
        let sources = [Some(&game), Some(&voice), Some(&mic)];
        let mut m = Mixer::new(vec![a, b.clone(), c], true).unwrap();
        assert_eq!(m.tracks(), ["Mix", "Mic", "Bus E"]);
        let tracks = m.mix(&sources).unwrap();
        assert_eq!(tracks[0][3], 0.625);
        assert_eq!(tracks[1][3], 0.5);
        assert_eq!(tracks[2][3], 0.375);
        assert_eq!(m.headphones(), Some(&voice));
        assert!(m
            .update(
                1,
                Strip {
                    routes: Some(1),
                    ..b.clone()
                }
            )
            .is_err());
        m.update(1, Strip { mute: true, ..b }).unwrap();
        assert_eq!(m.mix(&sources).unwrap()[2][3], 0.125);
        assert_eq!(m.levels(), [0.125, 0., 0.5]);
        assert_eq!(m.headphones(), Some(&[0.; BLOCK]));
    }
    #[test]
    fn push_to_talk_excludes_older_wasapi_blocks_and_flushes_delayed_audio() {
        let key = Chord(118, 0);
        let mut m = Mixer::new(
            vec![Strip {
                ptt: Some(key),
                delay_ms: 1,
                mono: true,
                ..Strip::new("Voice")
            }],
            true,
        )
        .unwrap();
        let mut input = [0.25; BLOCK];
        input[0] = 0.5;
        input[1] = 0.;
        let check = |m: &mut Mixer, expected| {
            let out = m.mix(&[Some(&input)]).unwrap();
            assert_eq!(out[0][..96], [0.; 96]);
            assert_eq!(out[0][96], expected);
            assert_eq!(out[0][97], expected);
        };
        check(&mut m, 0.);
        m.gates(1300, |k| k == key);
        check(&mut m, 0.);
        check(&mut m, 0.25);
        m.gates(3200, |_| false);
        check(&mut m, 0.);
        m.gates(4096, |_| true);
        check(&mut m, 0.25);
        m.reset();
        check(&mut m, 0.);
    }
    #[test]
    fn invalid_routing_is_rejected_and_delay_is_bounded() {
        for mask in [0, 2, 64, 255] {
            assert!(Mixer::new(
                vec![Strip {
                    routes: Some(mask),
                    ..Strip::default()
                }],
                true
            )
            .is_err());
        }
        assert!(Mixer::new(
            vec![Strip {
                delay_ms: 2001,
                ..Strip::default()
            }],
            true
        )
        .is_err());
        assert!(Mixer::new(
            vec![Strip {
                ptt: Some(Chord(65, 0)),
                ..Strip::default()
            }],
            true
        )
        .is_err());
        let a = Strip {
            delay_ms: 2000,
            ..Strip::default()
        };
        let mut m = Mixer::new(vec![a; MAX_INPUTS], true).unwrap();
        assert_eq!(m.tracks().len(), 6);
        let on = [0.5; BLOCK];
        for _ in 0..95 {
            m.mix(&[Some(&on); MAX_INPUTS]).unwrap();
        }
        assert_eq!(m.mix(&[None; MAX_INPUTS]).unwrap()[0][0], 0.);
        assert_eq!(m.mix(&[Some(&on); MAX_INPUTS]).unwrap()[0][0], 0.);
    }
    #[test]
    fn auto_split_and_mute_remain_isolated_on_unplug() {
        let mut m = Mixer::new(
            vec![Strip::new("Game"), Strip::new("Mic"), Strip::new("Chat")],
            true,
        )
        .unwrap();
        assert_eq!(m.tracks(), ["Mix", "Game", "Mic", "Chat"]);
        let a = [0.1; BLOCK];
        let b = [0.2; BLOCK];
        let c = [0.3; BLOCK];
        let result = m.mix(&[Some(&a), Some(&b), Some(&c)]).unwrap();
        assert_eq!(result[0][1], 0.6);
        for (idx, value) in [0.1, 0.2, 0.3].into_iter().enumerate() {
            assert_eq!(result[1 + idx][0], value);
        }
        m.update(
            2,
            Strip {
                mute: true,
                ..Strip::new("Chat")
            },
        )
        .unwrap();
        let result = m.mix(&[Some(&a), None, Some(&c)]).unwrap();
        for (track, expected) in result.iter().zip([0.1, 0.1, 0., 0.]) {
            assert_eq!(**track, [expected; BLOCK]);
        }
    }
    #[test]
    fn silence_and_single_input_are_not_duplicated() {
        assert_eq!(Mixer::new(vec![], true).unwrap().tracks().len(), 0);
        assert_eq!(
            Mixer::new(vec![Strip::new("Mic")], true)
                .unwrap()
                .tracks()
                .len(),
            1
        );
        assert!(Mixer::new(vec![Strip::new("Mic"); 6], true).is_err());
    }
}
