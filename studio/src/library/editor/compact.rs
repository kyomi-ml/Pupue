//! Offline H.264 sharing. Request scaled pictures from the software decoder
//! directly and keep just one stereo AAC block in flight. Silune's first
//! audio track is the mix, so isolated tracks never leak into a shared clip.
use super::{
    canvas,
    decode::{self, Input, Pictures, Properties, Sound},
};
use crate::{
    audio::{Mixer, Strip, BLOCK},
    library::copy::fragments::{Fragments, Layout},
    mf::MediaRuntime,
    mp4::{Format, Fragment, Timing},
    mux::Sink,
    session::{Pipeline, Session},
    video::{ticks, Acceleration, Video, RATE},
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Seek, Write},
    path::Path,
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub(in crate::library) enum Mode {
    Fast,
    #[default]
    Balanced,
    Quality,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub(in crate::library) struct Settings {
    pub mb: u32,
    pub mode: Mode,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mb: 10,
            mode: Mode::Balanced,
        }
    }
}

pub(in crate::library) const TOO_SMALL: &str = "rec.compactSmall";

impl Settings {
    pub fn bytes(self) -> Result<u64> {
        ensure!(
            (1..=2000).contains(&self.mb),
            "Choose a size from 1 to 2000 MB"
        );
        Ok(u64::from(self.mb) * 1_000_000)
    }
    fn bitrate(self, p: &Properties) -> Result<u32> {
        // Decimal MB, kb/s and milliseconds. Reserve space for the index,
        // frame tables, the AAC tail and variable H.264 packet sizes.
        let bits = (self.bytes()? - 16_384) * 8 * 94 / 100;
        let rate = (bits / p.duration).saturating_sub(if p.audio { 176 } else { 8 });
        ensure!(rate >= 128, TOO_SMALL);
        Ok(rate.min(18_000) as u32)
    }
    fn video(self, p: &Properties, kbps: u32) -> Result<Video> {
        let (limit, fps_cap) = match self.mode {
            Mode::Fast => (960, 24),
            Mode::Balanced => (1280, 30),
            Mode::Quality => (1920, 60),
        };
        let fps = p.fps.min(fps_cap).min(match kbps {
            ..=299 => 15,
            300..=749 => 24,
            750..=5999 => 30,
            _ => 60,
        });
        let long = p.width.max(p.height);
        let short = p.width.min(p.height);
        ensure!(short >= 128, "Video is too small to share");
        // Target roughly 0.1 bits per pixel per frame, preserving the input
        // aspect ratio and never upscaling small or portrait recordings.
        let target = (f64::from(kbps) * 10_000. * f64::from(long)
            / f64::from(fps)
            / f64::from(short))
        .sqrt() as u32;
        let min = (128 * long).div_ceil(short);
        // Prefer decoder-friendly dimensions near common 16:9 sizes.
        let side = target
            .next_multiple_of(64)
            .max(min + 1)
            .min(limit)
            .min(long)
            & !1;
        let (width, height) = decode::scaled_size(p.width, p.height, side);
        let useful = (u64::from(width) * u64::from(height) * u64::from(fps) / 4000) as u32;
        Video {
            width,
            height,
            fps,
            kbps: kbps.min(useful.max(256)),
            encoder: Acceleration::Software,
        }
        .validate()
    }
}

// Unlike Movie, this sink does not publish on finish. The complete file,
// including its final seek table, must fit before any destination appears.
struct Candidate {
    file: NamedTempFile,
    timing: Timing,
    sequence: u32,
    frames: u64,
}
impl Sink for Candidate {
    fn init(&mut self, f: &Format) -> Result<()> {
        self.write_header(f.header()?)
    }
    fn init_reordered(&mut self, f: &Format) -> Result<()> {
        self.write_header(f.export_header()?)
    }
    fn fragment(&mut self, f: Fragment) -> Result<()> {
        let pos = self.file.stream_position()?;
        self.sequence += 1;
        self.frames += f.video.sizes.len() as u64;
        f.write(&mut self.file, self.sequence, 0, 0)?;
        self.timing
            .keyframe(self.sequence, pos, f.video.base, f.video.end());
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        self.timing.finish(&mut self.file)
    }
}
impl Candidate {
    fn write_header(&mut self, (head, timing): (Vec<u8>, Timing)) -> Result<()> {
        self.timing = timing;
        self.file.write_all(&head)?;
        Ok(())
    }
    fn validate(
        &mut self,
        v: Video,
        audio: bool,
        bytes: u64,
        check: &mut impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let info = Layout::read(&mut self.file)?;
        ensure!(
            info.video.width == v.width
                && info.video.height == v.height
                && info.video.encoder.h264()
                && info.audio.len() == usize::from(audio),
            "Compact video format mismatch"
        );
        let mut reader = Fragments::new(&info, bytes);
        let mut samples = Vec::new();
        let mut frames = 0;
        while reader.read(&mut self.file, &mut samples)? {
            check()?;
            frames += samples.iter().filter(|s| s.track == 1).count() as u64;
        }
        ensure!(
            self.frames == frames
                && info.ms.abs_diff((frames * 1000).div_ceil(u64::from(v.fps))) <= 1,
            "Incomplete compact video"
        );
        Ok(())
    }
}

fn encode(
    input: &Input,
    p: &Properties,
    dir: &Path,
    v: Video,
    mode: Mode,
    mut progress: impl FnMut(u64, u64) -> Result<()>,
) -> Result<Candidate> {
    let count = (p.duration * u64::from(v.fps)).div_ceil(1000);
    progress(0, count)?;
    let mut pictures = Pictures::open(input, 0, v.width.max(v.height))?;
    let mut audio = p.audio.then(|| Sound::open(input, 0, 0, 100)).transpose()?;
    let mixer = Mixer::new(
        if p.audio {
            vec![Strip::new("Mix")]
        } else {
            vec![]
        },
        false,
    )?;
    let sink = Candidate {
        file: NamedTempFile::new_in(dir)?,
        timing: Timing::default(),
        sequence: 0,
        frames: 0,
    };
    let pipeline = match mode {
        Mode::Quality => Pipeline::export(v)?,
        Mode::Balanced | Mode::Fast => Pipeline::create(v, None)?,
    };
    let mut session = Session::new(pipeline, mixer, sink)?;
    let mut nv12 = vec![0; v.nv12_size()];
    for frame in 0..count {
        let pic = pictures.at(ticks(frame, v.fps) as u64)?;
        ensure!(
            (pic.w, pic.h) == (v.width as usize, v.height as usize),
            "Invalid decoded frame size"
        );
        canvas::nv12(&pic.bgra, &mut nv12, pic.w, pic.h)?;
        if let Some(track) = &mut audio {
            while ticks(session.position(), RATE) < ticks(frame + 1, v.fps) {
                let mut pcm = [0.; BLOCK];
                for (i, dst) in pcm.chunks_exact_mut(2).enumerate() {
                    let mut pair = [0.; 2];
                    track.add((session.position() + i as u64) as i64, 0., 1., &mut pair)?;
                    dst.copy_from_slice(&pair);
                }
                session.audio(&[Some(&pcm)])?;
            }
        }
        session.frame(frame, &session.pipeline.upload(&nv12)?)?;
        progress(frame + 1, count)?;
    }
    let out = session.finish()?;
    ensure!(out.frames == count, "Incomplete compact video");
    Ok(out)
}

fn retry(v: Video, limit: u64, actual: u64, audio: bool) -> Result<u32> {
    ensure!(v.kbps > 128, TOO_SMALL);
    let sound = if audio { 160 } else { 0 };
    let adjusted =
        ((u64::from(v.kbps + sound) * limit * 85 / 100 / actual) as u32).saturating_sub(sound);
    Ok(adjusted.clamp(128, v.kbps - 1))
}

pub(in crate::library) struct Export {
    pub file: NamedTempFile,
    pub video: Video,
    pub bytes: u64,
    pub attempt: u32,
}

pub(in crate::library) fn export(
    source: File,
    dir: &Path,
    settings: Settings,
    mut progress: impl FnMut(u32, u64, u64) -> Result<()>,
) -> Result<Export> {
    let _runtime = MediaRuntime::start()?;
    let input = Input::file(source)?;
    let p = decode::properties(&input)?;
    let (mut result, video, bytes, attempt) = fit(settings, &p, |attempt, video| {
        encode(&input, &p, dir, video, settings.mode, |i, n| {
            progress(attempt, i, n)
        })
    })?;
    let frames = result.frames;
    result.validate(video, p.audio, bytes, &mut || {
        progress(attempt, frames, frames)
    })?;
    result
        .file
        .as_file()
        .sync_all()
        .context("Cannot save compact video")?;
    Ok(Export {
        file: result.file,
        video,
        bytes,
        attempt,
    })
}

fn fit(
    settings: Settings,
    p: &Properties,
    mut render: impl FnMut(u32, Video) -> Result<Candidate>,
) -> Result<(Candidate, Video, u64, u32)> {
    let limit = settings.bytes()?;
    let mut rate = settings.bitrate(p)?;
    for attempt in 1..=3 {
        let video = settings.video(p, rate)?;
        let result = render(attempt, video)?;
        let bytes = result.file.as_file().metadata()?.len();
        if bytes <= limit {
            return Ok((result, video, bytes, attempt));
        }
        rate = retry(video, limit, bytes, p.audio)?;
    }
    bail!(TOO_SMALL)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_candidates_are_discarded_before_retry_and_never_promoted() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = Properties {
            width: 1920,
            height: 1080,
            fps: 60,
            duration: 3000,
            audio: true,
        };
        let settings = Settings {
            mb: 1,
            mode: Mode::Quality,
        };
        for success in [true, false] {
            let mut rates = Vec::new();
            let result = fit(settings, &p, |attempt, v| {
                assert_eq!(tmp.path().read_dir()?.count(), 0);
                rates.push(v.kbps);
                let file = NamedTempFile::new_in(tmp.path())?;
                let len = if success && attempt == 2 {
                    1_000_000
                } else {
                    1_000_001
                };
                file.as_file().set_len(len)?;
                Ok(Candidate {
                    file,
                    timing: Timing::default(),
                    sequence: 1,
                    frames: 1,
                })
            });
            assert!(rates.windows(2).all(|pair| pair[0] > pair[1]));
            if success {
                let (_, _, bytes, attempt) = result?;
                assert_eq!((bytes, attempt), (1_000_000, 2));
            } else {
                assert!(result.is_err());
                assert_eq!(rates.len(), 3);
            }
            assert_eq!(tmp.path().read_dir()?.count(), 0);
        }
        Ok(())
    }

    #[test]
    fn decimal_budget_reserves_audio_and_reduces_resolution_and_fps() -> Result<()> {
        let mut p = Properties {
            width: 2160,
            height: 3840,
            fps: 60,
            duration: 60_000,
            audio: true,
        };
        let settings = Settings::default();
        assert_eq!(settings.bytes()?, 10_000_000);
        let rate = settings.bitrate(&p)?;
        assert!((1050..1100).contains(&rate));
        p.audio = false;
        assert_eq!(settings.bitrate(&p)?, rate + 168);
        let low = settings.video(&p, 200)?;
        assert_eq!(low.fps, 15);
        assert!(low.width < low.height && low.width >= 128);
        let fast = Settings {
            mode: Mode::Fast,
            ..settings
        }
        .video(&p, 12000)?;
        let best = Settings {
            mode: Mode::Quality,
            ..settings
        }
        .video(&p, 12000)?;
        assert_eq!((best.width, best.height, best.fps), (1080, 1920, 60));
        assert_eq!((fast.height, fast.fps), (960, 24));
        assert!(retry(best, 10_000_000, 12_000_000, true)? < best.kbps);
        p.duration = 86_400_000;
        assert!(settings.bitrate(&p).is_err());
        for mb in [0, 2001, u32::MAX] {
            assert!(Settings { mb, ..settings }.bytes().is_err());
        }
        Ok(())
    }
}
