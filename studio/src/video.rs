use anyhow::{ensure, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// All presentation deadlines derive from media units, never from accumulated
/// floating point frame durations. Media Foundation uses 100 ns.
pub const SECOND: i64 = 10_000_000;
pub const RATE: u32 = 48_000;
pub const AAC_FRAMES: u32 = 1024;

pub fn ticks(index: u64, rate: u32) -> i64 {
    ((u128::from(index) * SECOND as u128) / u128::from(rate)) as i64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Acceleration {
    /// Require a hardware encoder. Never silently turn a failed GPU job into a CPU load.
    #[default]
    Hardware,
    Software,
    Hevc,
    HevcHdr,
    Av1,
}

impl Acceleration {
    pub fn hdr(self) -> bool {
        self == Self::HevcHdr
    }
    pub fn h264(self) -> bool {
        matches!(self, Self::Hardware | Self::Software)
    }
    pub fn stream(self) -> Self {
        if self.h264() {
            self
        } else {
            Self::Hardware
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
    pub encoder: Acceleration,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 60,
            kbps: 20_000,
            encoder: Acceleration::Hardware,
        }
    }
}

impl Video {
    pub fn validate(self) -> Result<Self> {
        ensure!(
            (128..=4096).contains(&self.width)
                && (128..=4096).contains(&self.height)
                && self.width % 2 == 0
                && self.height % 2 == 0
                && self.width * self.height <= 4096 * 2160,
            "Select even dimensions between 128×128 and 4096×2160"
        );
        ensure!((1..=240).contains(&self.fps), "Select 1–240 FPS");
        ensure!(
            (128..=200_000).contains(&self.kbps),
            "Select 128–200000 kbit/s"
        );
        Ok(self)
    }

    pub fn stride(self) -> u32 {
        if self.encoder.hdr() {
            self.width * 2
        } else {
            self.width
        }
    }
    pub fn surface_size(self) -> usize {
        self.stride() as usize * self.height as usize * 3 / 2
    }
    pub fn nv12_size(self) -> usize {
        self.width as usize * self.height as usize * 3 / 2
    }
}

#[derive(Debug)]
pub struct Packet {
    pub time: i64,
    pub duration: i64,
    pub clean: bool,
    pub data: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_boundaries_at_one_hour() {
        for rate in [24, 30, 60, 120, 144, 240, 48000] {
            assert_eq!(ticks(rate as u64 * 3600, rate), SECOND * 3600);
        }
    }
    #[test]
    fn reject_malformed_frame_geometry() {
        for width in [0, 3, 1919, 6000, u32::MAX] {
            assert!(Video {
                width,
                ..Video::default()
            }
            .validate()
            .is_err());
        }
        assert!(Video {
            fps: 0,
            ..Video::default()
        }
        .validate()
        .is_err());
    }
}
