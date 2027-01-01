//! Interleave elementary streams without retaining raw frames. The first
//! packet of every fragment is an IDR. A sink can store, replay or stream it.
use crate::{
    codec,
    mp4::{Format, Fragment},
    video::{ticks, Packet, Video, AAC_FRAMES, RATE, SECOND},
};
use anyhow::{ensure, Context, Result};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Seek, Write};
use std::path::{Path, PathBuf};

pub trait Sink {
    fn init(&mut self, format: &Format) -> Result<()>;
    fn init_reordered(&mut self, _format: &Format) -> Result<()> {
        anyhow::bail!("This destination requires low-latency video")
    }
    fn fragment(&mut self, part: Fragment) -> Result<()>;
    fn key_seconds(&self) -> u32 {
        2
    }
    fn finish(&mut self) -> Result<()>;
}

pub struct Mux<S> {
    pub(crate) live: Option<Box<crate::live::Live>>,
    sink: S,
    config: Video,
    names: Vec<String>,
    pub(crate) header: Option<codec::Config>,
    current: Fragment,
    pending: VecDeque<Fragment>,
    streams: Vec<VecDeque<Packet>>,
    initialized: bool,
    next_audio: Vec<u64>,
    last_time: Option<i64>,
    export_clock: Option<(u64, i64)>,
}

impl<S: Sink> Mux<S> {
    pub fn new(sink: S, config: Video, names: Vec<String>, header: Option<&[u8]>) -> Result<Self> {
        ensure!(names.len() <= 6, "Up to six audio tracks");
        let streams = vec![(); names.len()]
            .into_iter()
            .map(|_| VecDeque::new())
            .collect();
        let current = Fragment::empty(names.len());
        let next_audio = vec![0; names.len()];
        Ok(Self {
            live: None,
            sink,
            config: config.validate()?,
            names,
            header: header.and_then(|h| codec::Config::from_packet(config.encoder, h).ok()),
            current,
            pending: VecDeque::new(),
            streams,
            initialized: false,
            next_audio,
            last_time: None,
            export_clock: None,
        })
    }

    pub fn audio(&mut self, i: usize, p: Packet) -> Result<()> {
        let q = self.streams.get_mut(i).context("Invalid audio track")?;
        ensure!(
            q.len() < 512 && p.data.len() <= 8192,
            "Encoder audio backlog exceeded"
        );
        if i == 0 {
            if let Some(live) = self.live.as_mut() {
                live.audio(
                    self.next_audio[0] + q.len() as u64 * u64::from(AAC_FRAMES),
                    &p.data,
                );
            }
        }
        q.push_back(p);
        self.emit(false)
    }

    // AAC and video encoders have different delays. Never publish a GOP
    // until its matching sound is available, even if the next IDR arrived.
    fn emit(&mut self, finalizing: bool) -> Result<()> {
        let frame = u64::from(AAC_FRAMES);
        while let Some(part) = self.pending.front() {
            let until = audio_position(part.video.end());
            if !finalizing
                && self
                    .streams
                    .iter()
                    .zip(&self.next_audio)
                    .any(|(q, next)| *next + q.len() as u64 * frame < until)
            {
                break;
            }
            let tail = finalizing && self.pending.len() == 1;
            let mut part = self.pending.pop_front().context("Missing video segment")?;
            for (i, q) in self.streams.iter_mut().enumerate() {
                while tail || self.next_audio[i] < until {
                    let Some(p) = q.pop_front() else {
                        break;
                    };
                    part.audio[i].add_aac(self.next_audio[i], &p.data)?;
                    self.next_audio[i] += frame;
                }
            }
            self.sink.fragment(part)?;
        }
        Ok(())
    }
    fn flush(&mut self, finalizing: bool) -> Result<()> {
        ensure!(self.pending.len() < 8, "Video is waiting for missing audio");
        self.pending.push_back(std::mem::replace(
            &mut self.current,
            Fragment::empty(self.names.len()),
        ));
        self.emit(finalizing)
    }

    pub(crate) fn enable_composition(&mut self) {
        self.export_clock = Some((0, 0));
    }

    pub fn video(&mut self, mut p: Packet) -> Result<()> {
        let (key, sample) = codec::sample(self.config.encoder, &p)?;
        let mut composition = None;
        if let Some((i, origin)) = &mut self.export_clock {
            // Offline export submits every frame at a fixed frame rate.
            // The MFT returns access units in decode order with their original
            // presentation times. Derive DTS from the same rational clock.
            ensure!(
                self.live.is_none() && p.time >= 0,
                "Invalid offline export sample"
            );
            let fps = self.config.fps;
            if *i == 0 {
                // The Windows software AVC encoder adds one frame of
                // presentation lead. Anchor the first IDR to audio tick zero.
                ensure!(
                    key && p.time <= ticks(crate::mp4::MAX_REORDER, fps),
                    "Invalid export time origin"
                );
                *origin = p.time;
            }
            p.time -= *origin;
            ensure!(p.time >= 0, "Presentation before the first IDR");
            let dts = ticks(*i, fps);
            let shown = (p.time as u128 * u128::from(fps) + SECOND as u128 / 2) / SECOND as u128;
            let shown = u64::try_from(shown)?;
            ensure!(
                i.abs_diff(shown) <= crate::mp4::MAX_REORDER,
                "Unexpected video reorder depth"
            );
            ensure!(!key || shown == *i, "Offline video requires closed GOPs");
            let pts = ticks(shown, fps);
            ensure!(
                p.time.abs_diff(pts) <= 1,
                "Invalid video presentation clock"
            );
            composition = Some(u32::try_from(
                pts - dts + i64::from(crate::mp4::composition_lead(fps)),
            )?);
            *i += 1;
            p.time = dts;
            p.duration = ticks(*i, fps) - dts;
        }
        ensure!(
            p.time >= 0 && self.last_time.is_none_or(|t| t < p.time),
            "Unsupported reordered or negative video timestamps"
        );
        self.last_time = Some(p.time);
        if !self.initialized {
            ensure!(key, "The first video sample must be an IDR");
            let decoder = codec::Config::from_packet(self.config.encoder, &p.data)
                .ok()
                .or(self.header.take())
                .context("Missing video configuration")?;
            self.header = Some(decoder.clone());
            let format = Format {
                video: self.config,
                audio: self.names.clone(),
                decoder,
            };
            if composition.is_some() {
                self.sink.init_reordered(&format)?;
            } else {
                self.sink.init(&format)?;
            }
            self.initialized = true;
        }
        if let Some(live) = self.live.as_mut() {
            live.shared(
                &p,
                &sample,
                key,
                self.header.as_ref().and_then(codec::Config::avc),
            );
        }
        let run = &mut self.current.video;
        if !run.sizes.is_empty() {
            let idx = run.sizes.len() - 1;
            let tick_before = run.end() - u64::from(run.durations[idx]);
            run.durations[idx] = u32::try_from(
                (p.time as u64)
                    .checked_sub(tick_before)
                    .context("Reversed video timestamp")?,
            )?;
            ensure!(
                p.time as u64 - run.base <= 10 * SECOND as u64,
                "No key frame for 10 seconds"
            );
            if key {
                self.flush(false)?;
            }
        }
        let duration = if p.duration > 0 {
            p.duration
        } else {
            SECOND / i64::from(self.config.fps)
        };
        self.current
            .video
            .add(p.time as u64, duration.try_into()?, &sample)?;
        if let Some(offset) = composition {
            self.current.video.composition.push(offset);
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<S> {
        ensure!(self.initialized, "No frames were recorded");
        self.flush(true)?;
        self.sink.finish()?;
        if let Some(live) = self.live.take() {
            live.finish();
        }
        Ok(self.sink)
    }

    pub fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }
}

pub fn audio_position(ticks: u64) -> u64 {
    ((u128::from(ticks) * u128::from(RATE) + (SECOND as u128 / 2)) / SECOND as u128) as u64
}

/// Keep an interrupted recording visible as a recoverable partial. Final
/// filenames are never overwritten, even if another publisher wins a race.
pub struct Movie {
    pub path: PathBuf,
    pub partial: PathBuf,
    file: Option<BufWriter<File>>,
    frames: u64,
    fragments: u32,
    origin: Option<(u64, u64)>,
    timing: crate::mp4::Timing,
}

impl Movie {
    pub fn create(path: &Path) -> Result<Self> {
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
            "Select an .mp4 filename"
        );
        ensure!(!path.try_exists()?, "Recording already exists");
        let mut partial = path.as_os_str().to_os_string();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let file=OpenOptions::new().write(true).create_new(true).open(&partial)
            .context("Cannot start recording. Check folder access, available space and existing partial recordings")?;
        Ok(Self {
            path: path.to_owned(),
            partial,
            file: Some(BufWriter::with_capacity(64 * 1024, file)),
            frames: 0,
            fragments: 0,
            origin: None,
            timing: Default::default(),
        })
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    pub fn fragments(&self) -> u32 {
        self.fragments
    }
    pub(crate) fn file(&self) -> Result<&File> {
        Ok(self
            .file
            .as_ref()
            .context("Movie already closed")?
            .get_ref())
    }
    /// MP4 fragments end with a contiguous mdat payload. The replay reader
    /// can borrow that byte range without a second write to the same drive.
    pub(crate) fn payload_offset(&mut self, len: usize) -> Result<u64> {
        self.writer()?
            .stream_position()?
            .checked_sub(len as u64)
            .context("Missing segment data")
    }
    fn writer(&mut self) -> Result<&mut BufWriter<File>> {
        self.file.as_mut().context("Recording is closed")
    }
}

impl Sink for Movie {
    fn init(&mut self, format: &Format) -> Result<()> {
        self.write_header(format.header()?)
    }
    fn init_reordered(&mut self, format: &Format) -> Result<()> {
        self.write_header(format.export_header()?)
    }
    fn fragment(&mut self, part: Fragment) -> Result<()> {
        self.append(&part)
    }
    fn finish(&mut self) -> Result<()> {
        self.finalize()
    }
}

impl Movie {
    fn write_header(&mut self, (header, timing): (Vec<u8>, crate::mp4::Timing)) -> Result<()> {
        self.writer()?.write_all(&header)?;
        self.timing = timing;
        Ok(())
    }
    pub fn append(&mut self, part: &Fragment) -> Result<()> {
        let (video, audio) = *self
            .origin
            .get_or_insert_with(|| (part.video.base, audio_position(part.video.base)));
        let seq = self
            .fragments
            .checked_add(1)
            .context("Fragment count limit")?;
        let dst = self.writer()?;
        let offset = dst.stream_position()?;
        part.write(&mut *dst, seq, video, audio)?;
        dst.flush()?;
        self.timing.keyframe(
            seq,
            offset,
            part.video.base.saturating_sub(video),
            part.video.end().saturating_sub(video),
        );
        self.fragments = seq;
        self.frames += part.video.sizes.len() as u64;
        Ok(())
    }
    fn finalize(&mut self) -> Result<()> {
        ensure!(self.fragments > 0, "No complete video fragments");
        let mut file = self.file.take().context("Movie already closed")?;
        self.timing.finish(&mut file)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        publish(&self.partial, &self.path)?;
        Ok(())
    }
}
impl Drop for Movie {
    fn drop(&mut self) {
        if self.fragments == 0 && self.file.take().is_some() {
            // The path was uniquely created by this instance. Never remove
            // earlier recordings or anything with a playable fragment.
            let _ = std::fs::remove_file(&self.partial);
        }
    }
}

pub(crate) fn publish(source: &Path, dest: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::MoveFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let a = wide(source);
    let b = wide(dest);
    ensure!(
        !a[..a.len() - 1].contains(&0) && !b[..b.len() - 1].contains(&0),
        "Invalid filename"
    );
    // SAFETY: both owned NUL-terminated paths live through MoveFileW. Unlike
    // std::fs::rename this operation fails if a destination already exists.
    unsafe { MoveFileW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr())) }
        .context("Cannot finalize recording. Your partial file was retained")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_keyframe_cannot_cross_the_next_decode_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("offline.mp4");
        let v = Video {
            encoder: crate::video::Acceleration::Software,
            ..Video::default()
        };
        let mut mux = Mux::new(Movie::create(&path)?, v, vec![], None)?;
        mux.enable_composition();
        // Only the packet type and clock are consumed by the muxer.
        let idr = |index| Packet {
            time: ticks(index, v.fps),
            duration: ticks(index + 1, v.fps) - ticks(index, v.fps),
            clean: true,
            data: b"\0\0\x01\x67\x4d\0\x1f\0\0\x01\x68\x34\0\0\x01\x65\x42".to_vec(),
        };
        mux.video(idr(0))?;
        assert!(mux.video(idr(2)).is_err());
        drop(mux);
        assert_eq!(dir.path().read_dir()?.count(), 0);
        Ok(())
    }

    #[test]
    fn refuses_existing_files_and_keeps_recoverable_segments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        let mut movie = Movie::create(&path).unwrap();
        assert!(Movie::create(&path).is_err());
        let mut f = Fragment::empty(0);
        f.video.add(0, 100, &[1, 2]).unwrap();
        movie.fragment(f).unwrap();
        std::fs::write(&path, b"user data").unwrap();
        assert!(movie.finish().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"user data");
        assert!(movie.partial.exists());
    }
    #[test]
    fn aborted_empty_recording_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        let partial = Movie::create(&path).unwrap().partial.clone();
        assert!(!path.exists() && !partial.exists());
    }
}
