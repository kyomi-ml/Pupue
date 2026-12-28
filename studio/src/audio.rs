//! The default player hears a full mix. Each chosen endpoint has its own
//! edit track when there is more than one, with a stable channel assignment.
use crate::{
    encode::Encoder,
    mf,
    mux::{Mux, Sink},
    video::{ticks, AAC_FRAMES, RATE},
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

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
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            name: "Audio".into(),
            volume: 1.0,
            mute: false,
            mono: false,
        }
    }
}
impl Strip {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && self.name.len() <= 160 && !self.name.contains('\0'),
            "Invalid track title"
        );
        ensure!(
            self.volume.is_finite() && (0.0..=4.0).contains(&self.volume),
            "Invalid audio level"
        );
        Ok(())
    }
}

pub struct Mixer {
    inputs: Vec<Strip>,
    tracks: Vec<String>,
    blocks: Vec<Box<AudioBlock>>,
    levels: Vec<f32>,
}

impl Mixer {
    pub fn new(inputs: Vec<Strip>, separate: bool) -> Result<Self> {
        ensure!(
            inputs.len() <= MAX_INPUTS,
            "Select at most {MAX_INPUTS} independent sources"
        );
        for input in &inputs {
            input.validate()?;
        }
        let mut tracks = if inputs.is_empty() {
            vec![]
        } else {
            vec!["Mix".to_string()]
        };
        if separate && inputs.len() > 1 {
            tracks.extend(inputs.iter().map(|s| s.name.clone()));
        }
        let blocks = (0..tracks.len()).map(|_| Box::new([0.0; BLOCK])).collect();
        let levels = vec![0.0; inputs.len()];
        Ok(Self {
            inputs,
            tracks,
            blocks,
            levels,
        })
    }

    pub fn tracks(&self) -> &[String] {
        &self.tracks
    }
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }
    pub fn update(&mut self, idx: usize, settings: Strip) -> Result<()> {
        settings.validate()?;
        ensure!(
            idx < self.inputs.len() && self.inputs[idx].name == settings.name,
            "Cannot change track identity while recording"
        );
        self.inputs[idx] = settings;
        Ok(())
    }

    /// Missing devices contribute silence, not a copy of the default device.
    /// Muting removes the source from both the mix and its individual track.
    pub fn mix(&mut self, signals: &[Option<&AudioBlock>]) -> Result<&[Box<AudioBlock>]> {
        ensure!(
            signals.len() == self.inputs.len(),
            "Source count does not match the live mixer"
        );
        for out in &mut self.blocks {
            out.fill(0.0);
        }
        self.levels.fill(0.0);
        for (i, (signal, strip)) in signals.iter().zip(&self.inputs).enumerate() {
            let Some(input) = signal else { continue };
            if strip.mute {
                continue;
            }
            let clean = |v: f32| {
                if v.is_finite() {
                    v.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            };
            let mut peak = 0f32;
            for k in (0..BLOCK).step_by(2) {
                let mut l = clean(input[k]);
                let mut r = clean(input[k + 1]);
                if strip.mono {
                    l = (l + r) * 0.5;
                    r = l;
                }
                for (idx, x) in [(k, l), (k + 1, r)] {
                    let val = (x * strip.volume).clamp(-1.0, 1.0);
                    self.blocks[0][idx] += val;
                    if self.blocks.len() > 1 {
                        self.blocks[1 + i][idx] = val;
                    }
                    peak = peak.max(val.abs());
                }
            }
            self.levels[i] = peak;
        }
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
