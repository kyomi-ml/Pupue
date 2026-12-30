//! Stereo-linked sample dynamics. The detector observes only audio which has
//! passed mute, PTT and timing gates. A side chain affects the mix, not stems.
use super::{AudioBlock, Strip, BLOCK, CHANNELS, MAX_INPUTS, RATE};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Dynamics {
    pub denoise: bool,
    pub cutoff_db: i16,
    pub high_pass: bool,
    pub compress: bool,
    pub threshold_db: i16,
    pub ratio: u8,
    pub attack_ms: u16,
    pub release_ms: u16,
    pub limit: bool,
    pub ceiling_db: i16,
    pub sidechain: Option<String>,
    pub duck_db: u8,
}
impl Default for Dynamics {
    fn default() -> Self {
        Self {
            denoise: false,
            cutoff_db: -45,
            high_pass: false,
            compress: false,
            threshold_db: -18,
            ratio: 4,
            attack_ms: 8,
            release_ms: 150,
            limit: false,
            ceiling_db: -1,
            sidechain: None,
            duck_db: 12,
        }
    }
}
impl Dynamics {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn check(&self, name: &str) -> Result<()> {
        ensure!(
            (-80..=-15).contains(&self.cutoff_db)
                && (-60..=0).contains(&self.threshold_db)
                && (1..=20).contains(&self.ratio)
                && (1..=200).contains(&self.attack_ms)
                && (10..=3000).contains(&self.release_ms)
                && (-24..=0).contains(&self.ceiling_db)
                && self.duck_db <= 48,
            "Invalid dynamics settings"
        );
        if let Some(key) = self.sidechain.as_ref() {
            ensure!(
                name != key
                    && !key.trim().is_empty()
                    && key.len() <= 160
                    && !key.chars().any(char::is_control),
                "Invalid side chain source"
            );
        }
        Ok(())
    }
}
fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}
fn coefficient(ms: f32) -> f32 {
    1. - (-1000. / (ms * RATE as f32)).exp()
}
fn glide(value: &mut f32, target: f32, attack: f32, release: f32) {
    let k = if target < *value { attack } else { release };
    *value += k * (target - *value);
    if value.abs() < 1e-20 {
        *value = 0.;
    }
}
#[derive(Clone, Copy)]
pub(super) struct Processor {
    // One-pole low band for rumble rejection and multiband expansion.
    low: [f32; 2],
    mid: [f32; 2],
    powers: [f32; 2],
    gate: [f32; 2],
    level: f32,
    compression: f32,
    limiter: f32,
    duck: f32,
}
impl Default for Processor {
    fn default() -> Self {
        Self {
            low: [0.; 2],
            mid: [0.; 2],
            powers: [0.; 2],
            gate: [0.; 2],
            level: 0.,
            compression: 1.,
            limiter: 1.,
            duck: 1.,
        }
    }
}
impl Processor {
    pub fn reset(&mut self) {
        *self = Default::default();
    }
    /// No algorithmic lookahead. Both bands share a gain per stereo pair
    /// so transient suppression cannot move the perceived stereo position.
    pub fn process(&mut self, data: &mut AudioBlock, fx: &Dynamics) {
        if !(fx.high_pass || fx.denoise || fx.compress || fx.limit) {
            return;
        }
        let threshold = gain(fx.threshold_db as f32);
        let ceiling = gain(fx.ceiling_db as f32);
        let ratio = 1. - 1. / f32::from(fx.ratio);
        let attack = coefficient(fx.attack_ms as f32);
        let release = coefficient(fx.release_ms as f32);
        let floor = gain(fx.cutoff_db as f32);
        let low_k = 1. - (-std::f32::consts::TAU * 85. / RATE as f32).exp();
        let mid_k = 1. - (-std::f32::consts::TAU * 1250. / RATE as f32).exp();
        let (open, close) = (coefficient(1.0), coefficient(55.));
        for pair in data.chunks_exact_mut(CHANNELS) {
            if fx.high_pass || fx.denoise {
                for (i, s) in pair.iter_mut().enumerate() {
                    self.low[i] += low_k * (*s - self.low[i]);
                    if self.low[i].abs() < 1e-20 {
                        self.low[i] = 0.;
                    }
                    if fx.high_pass {
                        *s -= self.low[i];
                    }
                }
            }
            if fx.denoise {
                let mut bands = [[0.; 2]; 2];
                for (i, &sample) in pair.iter().enumerate() {
                    self.mid[i] += mid_k * (sample - self.mid[i]);
                    if self.mid[i].abs() < 1e-20 {
                        self.mid[i] = 0.;
                    }
                    bands[0][i] = self.mid[i];
                    bands[1][i] = sample - self.mid[i];
                }
                for (ch, band) in bands.iter().enumerate() {
                    let power = band[0].abs().max(band[1].abs());
                    glide(&mut self.powers[ch], power, close, open);
                    let t = (self.powers[ch] / floor).clamp(0., 1.);
                    glide(&mut self.gate[ch], t * t, close, open);
                }
                for (i, s) in pair.iter_mut().enumerate() {
                    *s = bands[0][i] * self.gate[0] + bands[1][i] * self.gate[1];
                }
            }
            let mut peak = pair[0].abs().max(pair[1].abs());
            if fx.compress {
                glide(&mut self.level, peak, release, open);
                let target = if self.level > threshold {
                    (threshold / self.level).powf(ratio)
                } else {
                    1.
                };
                glide(&mut self.compression, target, attack, release);
                peak *= self.compression;
                pair[0] *= self.compression;
                pair[1] *= self.compression;
            }
            if fx.limit {
                let target = if peak > ceiling { ceiling / peak } else { 1. };
                glide(&mut self.limiter, target, 1., release);
                pair[0] *= self.limiter;
                pair[1] *= self.limiter;
            }
        }
    }
}
/// Allocated when filters are enabled. All source samples at a given block
/// have been gated before any side-chain detector sees them.
pub(super) struct Bus {
    scratch: Vec<Box<AudioBlock>>,
    processors: [Processor; MAX_INPUTS],
}
impl Bus {
    pub fn for_strips(strips: &[Strip]) -> Option<Self> {
        strips
            .iter()
            .any(|s| {
                let f = &s.filters;
                f.high_pass || f.denoise || f.limit || f.compress || f.sidechain.is_some()
            })
            .then(|| Self {
                scratch: (0..strips.len()).map(|_| Box::new([0.; BLOCK])).collect(),
                processors: [Processor::default(); MAX_INPUTS],
            })
    }
    pub fn reset(&mut self, index: usize) {
        self.processors[index].reset();
        self.scratch[index].fill(0.);
    }
    pub fn channel(&mut self, index: usize) -> &mut AudioBlock {
        &mut self.scratch[index]
    }
    pub fn sum(
        &mut self,
        strips: &[Strip],
        routes: &[u8],
        blocks: &mut [Box<AudioBlock>],
        mut monitor: Option<&mut AudioBlock>,
        levels: &mut [f32],
    ) {
        for (i, strip) in strips.iter().enumerate() {
            self.processors[i].process(&mut self.scratch[i], &strip.filters);
        }
        for (i, s) in strips.iter().enumerate() {
            let fx = &s.filters;
            let source = fx
                .sidechain
                .as_deref()
                .and_then(|name| strips.iter().position(|u| u.name == name))
                .map(|k| &self.scratch[k]);
            let (attack, release) = (
                coefficient(fx.attack_ms as f32),
                coefficient(fx.release_ms as f32),
            );
            let (duck, threshold) = (gain(-(fx.duck_db as f32)), gain(fx.threshold_db as f32));
            let state = &mut self.processors[i];
            for k in (0..BLOCK).step_by(CHANNELS) {
                let target = if source
                    .is_some_and(|samples| samples[k].abs().max(samples[k + 1].abs()) >= threshold)
                {
                    duck
                } else {
                    1.
                };
                glide(&mut state.duck, target, attack, release);
                for idx in k..k + 2 {
                    let val = self.scratch[i][idx].clamp(-1., 1.);
                    let mut mask = routes[i];
                    while mask != 0 {
                        let track = mask.trailing_zeros() as usize;
                        blocks[track][idx] += if track == 0 { val * state.duck } else { val };
                        mask &= mask - 1;
                    }
                    if s.monitor {
                        if let Some(out) = monitor.as_deref_mut() {
                            out[idx] += val * state.duck;
                        }
                    }
                    levels[i] = levels[i].max(val.abs());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Mixer;
    fn configured(fx: Dynamics) -> Strip {
        Strip {
            filters: fx,
            ..Strip::new("Game")
        }
    }
    #[test]
    fn sidechain_ducks_only_the_mix_and_never_uses_muted_audio() {
        let mut game = configured(Dynamics {
            sidechain: Some("Mic".into()),
            attack_ms: 1,
            release_ms: 10,
            duck_db: 20,
            ..Default::default()
        });
        game.monitor = true;
        let mut mic = Strip::new("Mic");
        mic.routes = Some(4);
        let mut m = Mixer::new(vec![game, mic.clone()], true).unwrap();
        let music = [0.6; BLOCK];
        let voice = [0.5; BLOCK];
        let a = m.mix(&[Some(&music), Some(&voice)]).unwrap();
        assert!((a[0][BLOCK - 1] - 0.06).abs() < 0.001);
        assert!(a[1].iter().all(|x| *x == 0.6));
        assert!(a[2].iter().all(|x| *x == 0.5));
        assert!(m.headphones().unwrap()[BLOCK - 1] < 0.061);
        mic.mute = true;
        m.update(1, mic).unwrap();
        for _ in 0..7 {
            m.mix(&[Some(&music), Some(&voice)]).unwrap();
        }
        let a = m.mix(&[Some(&music), Some(&voice)]).unwrap();
        assert!(a[0][BLOCK - 1] > 0.599);
        assert!(a[2].iter().all(|x| *x == 0.));
        m.reset();
        assert!(m
            .mix(&[None, None])
            .unwrap()
            .iter()
            .all(|b| b.iter().all(|v| *v == 0.)));
    }
    #[test]
    fn compressor_limiter_and_denoiser_keep_stereo_peak_finite_and_clear_on_disconnect() {
        let data = std::array::from_fn(|i| if i % 2 == 0 { 0.95 } else { -0.475 });
        let mut m = Mixer::new(
            vec![configured(Dynamics {
                limit: true,
                ceiling_db: -6,
                compress: true,
                threshold_db: -24,
                ratio: 6,
                attack_ms: 2,
                ..Default::default()
            })],
            true,
        )
        .unwrap();
        let s = &m.mix(&[Some(&data)]).unwrap()[0];
        assert!((0.49..0.502).contains(&s[0]));
        assert!(s.iter().all(|x| x.abs() < 0.502));
        assert!(s[BLOCK - 2] < 0.14);
        assert!((s[BLOCK - 2] + s[BLOCK - 1] * 2.).abs() < 1e-6);
        m.update(
            0,
            configured(Dynamics {
                denoise: true,
                cutoff_db: -34,
                ..Default::default()
            }),
        )
        .unwrap();
        let noise = [0.001; BLOCK];
        let s = &m.mix(&[Some(&noise)]).unwrap()[0];
        assert!(s.iter().all(|x| x.abs() < 1e-5));
        let s = &m.mix(&[Some(&data)]).unwrap()[0];
        assert!(s[BLOCK - 2] > 0.8);
        assert!(m.mix(&[None]).unwrap()[0].iter().all(|x| *x == 0.));
        let invalid = [f32::NAN; BLOCK];
        assert!(m.mix(&[Some(&invalid)]).unwrap()[0]
            .iter()
            .all(|x| *x == 0.));
        m.update(
            0,
            configured(Dynamics {
                high_pass: true,
                ..Default::default()
            }),
        )
        .unwrap();
        let s = &m.mix(&[Some(&data)]).unwrap()[0];
        assert!(s[BLOCK - 2].abs() < 0.001);
    }
    #[test]
    fn no_memory_or_signal_changes_with_filters_off_and_invalid_settings_rejected() {
        let old: Strip = serde_json::from_str(r#"{"name":"Application","volume":0.75}"#).unwrap();
        assert!(serde_json::to_value(&old).unwrap().get("filters").is_none());
        let mut m = Mixer::new(vec![old.clone()], true).unwrap();
        assert!(m.dynamics.is_none());
        let mut bad = old.clone();
        bad.filters.sidechain = Some(bad.name.clone());
        assert!(m.update(0, bad).is_err());
        let mut bad = old.clone();
        bad.filters.ratio = 0;
        assert!(m.update(0, bad).is_err());
        let x = [0.5; BLOCK];
        assert!(m.mix(&[Some(&x)]).unwrap()[0].iter().all(|s| *s == 0.375));
    }
}
