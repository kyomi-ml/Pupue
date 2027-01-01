//! File-backed, pull-based source readers. A decoder retains its current
//! picture and a single look-ahead sample. Each audio stream has its own cursor.
use super::super::{store::Catalog, stream::MediaGate};
use super::project::{Source, MS};
use crate::{mf, video::RATE};
use anyhow::{bail, ensure, Context, Result};
use windows::{
    core::GUID,
    Win32::{
        Media::MediaFoundation::*,
        System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt64, PROPVARIANT},
    },
};

pub struct Input {
    tracks: Vec<super::tracks::Track>,
    gate: MediaGate,
    token: String,
}
impl Input {
    pub fn file(mut file: std::fs::File) -> Result<Self> {
        let tracks = super::tracks::list(&mut file)?;
        let gate = MediaGate::default();
        let token = gate.enable(file)?;
        Ok(Self {
            gate,
            token,
            tracks,
        })
    }
    fn reader(&self, audio: Option<usize>) -> Result<IMFSourceReader> {
        let video = audio.is_none();
        let skip = if let Some(index) = audio {
            ensure!(index < self.tracks.len(), "Audio track unavailable");
            self.tracks
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, track)| track.offset)
                .collect()
        } else {
            Vec::new()
        };
        let stream = self
            .gate
            .without_tracks(&self.token, skip)
            .context("Video was closed")?;
        // SAFETY: MF owns a reference to the checked, read-only stream. The
        // caller keeps the owning MTA and media runtime alive during decoding.
        unsafe {
            let input = MFCreateMFByteStreamOnStream(&stream)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.context("Source attributes")?;
            if video {
                attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
                attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)?;
            }
            let reader = MFCreateSourceReaderFromByteStream(&input, &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            Ok(reader)
        }
    }
}

pub(super) fn signature(db: &Catalog, id: i64) -> Result<[u8; 32]> {
    let bytes: Vec<u8> = db
        .db
        .query_row(
            "SELECT signature FROM clips WHERE id=?1 AND available AND NOT trash",
            [id],
            |r| r.get(0),
        )
        .context("Restore or locate the original clip first")?;
    bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid clip identity"))
}
pub(super) fn describe(db: &Catalog, id: i64) -> Result<Source> {
    let _runtime = mf::MediaRuntime::start()?;
    let signature = signature(db, id)?;
    let title = db
        .db
        .query_row("SELECT title FROM clips WHERE id=?1", [id], |r| r.get(0))?;
    let input = Input::file(db.read(id)?)?;
    let tracks = input.tracks.len() as u8;
    let duration = duration(&input)?;
    Ok(Source {
        id,
        title,
        duration,
        tracks,
        labels: input.tracks.iter().map(|t| t.title.clone()).collect(),
        signature,
    })
}

pub(crate) fn duration(input: &Input) -> Result<u64> {
    Ok(properties(input)?.duration)
}

pub(super) struct Properties {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration: u64,
    pub audio: bool,
}

pub(super) fn properties(input: &Input) -> Result<Properties> {
    let reader = input.reader(None)?;
    // SAFETY: the attributes and presentation timestamp are valid for this
    // reader. Always free the variant, including on invalid time attributes.
    let (width, height, fps, duration) = unsafe {
        let video = reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)?;
        let (w, h) = geometry(&video)?;
        let fps = video
            .GetUINT64(&MF_MT_FRAME_RATE)
            .ok()
            .and_then(|rate| {
                let divisor = u64::from(rate as u32);
                ((rate >> 32) + divisor / 2).checked_div(divisor)
            })
            .filter(|v| (1..=240).contains(v))
            .unwrap_or(30);
        let mut d = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
        let t = PropVariantToUInt64(&d);
        PropVariantClear(&mut d)?;
        (w, h, fps as u32, t?.div_ceil(MS))
    };
    ensure!(
        duration > 0 && duration <= 86400000,
        "Choose a video up to 24 hours long"
    );
    Ok(Properties {
        width,
        height,
        fps,
        duration,
        audio: !input.tracks.is_empty(),
    })
}

fn geometry(ty: &IMFMediaType) -> Result<(u32, u32)> {
    // SAFETY: access only the fixed-width frame size value.
    let dim = unsafe { ty.GetUINT64(&MF_MT_FRAME_SIZE) }?;
    let (w, h) = ((dim >> 32) as u32, dim as u32);
    ensure!(
        (2..=8192).contains(&w)
            && (2..=8192).contains(&h)
            && u64::from(w) * u64::from(h) <= 4096 * 2304,
        "Unsupported video size"
    );
    Ok((w, h))
}

struct Channel {
    reader: IMFSourceReader,
    stream: u32,
    eof: bool,
}
impl Channel {
    fn new(
        reader: IMFSourceReader,
        stream: u32,
        start: u64,
        desired: &IMFMediaType,
    ) -> Result<Self> {
        // SAFETY: the selected type is locally owned. A seek uses a signed
        // 100 ns timestamp. Decode the preceding keyframe forward to the cut.
        unsafe {
            reader.SetStreamSelection(stream, true)?;
            reader.SetCurrentMediaType(stream, None, desired)?;
            if start > 5_000_000 {
                let t = PROPVARIANT::from((start - 2_000_000) as i64);
                reader.SetCurrentPosition(&GUID::zeroed(), &t)?;
            }
        }
        Ok(Self {
            reader,
            stream,
            eof: false,
        })
    }
    fn ty(&self) -> Result<IMFMediaType> {
        // SAFETY: this reader owns the selected stream until drop.
        Ok(unsafe { self.reader.GetCurrentMediaType(self.stream) }?)
    }
    fn next(&mut self) -> Result<Option<(i64, IMFSample)>> {
        for _ in 0..64 {
            if self.eof {
                return Ok(None);
            }
            let (mut flags, mut ts, mut sample) = (0, 0, None);
            // SAFETY: these are synchronous, correctly typed out parameters.
            unsafe {
                self.reader.ReadSample(
                    self.stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )?;
            }
            ensure!(
                flags & MF_SOURCE_READERF_ERROR.0 as u32 == 0,
                "Clip decode failed"
            );
            self.eof = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            if let Some(s) = sample {
                return Ok(Some((ts, s)));
            }
        }
        bail!("Decoder returned no samples")
    }
}

pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}
pub struct Pictures {
    channel: Channel,
    frame: Option<Picture>,
    next: Option<(i64, IMFSample)>,
    size: (u32, u32),
}
pub(super) fn scaled_size(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    let scale = f64::from(max_side) / f64::from(w.max(h));
    let scaled = |n: u32| ((f64::from(n) * scale.min(1.)).round() as u32 & !1).max(2);
    (scaled(w), scaled(h))
}
impl Pictures {
    pub fn open(input: &Input, start: u64, max_side: u32) -> Result<Self> {
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let reader = input.reader(None)?;
        // SAFETY: the reader and output media type live until setup completes.
        let (target, size) = unsafe {
            let (w, h) = geometry(&reader.GetNativeMediaType(video, 0)?)?;
            let size = scaled_size(w, h, max_side);
            let ty = MFCreateMediaType()?;
            ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            ty.SetUINT64(
                &MF_MT_FRAME_SIZE,
                (u64::from(size.0) << 32) | u64::from(size.1),
            )?;
            (ty, size)
        };
        let channel = Channel::new(reader, video, start, &target)?;
        Ok(Self {
            channel,
            frame: None,
            next: None,
            size,
        })
    }
    pub fn at(&mut self, time: u64) -> Result<&Picture> {
        let mut selected = None;
        let mut count = 0;
        loop {
            let next = if let Some(s) = self.next.take() {
                Some(s)
            } else {
                self.channel.next()?
            };
            let Some((pts, sample)) = next else { break };
            // MF rounds recurring frame intervals to the nearest 100 ns.
            // Our rational clock floors them. Their only possible mismatch
            // at a frame boundary is one tick (e.g. 24_666_666 vs 24_666_667).
            if pts > time as i64 + 1 && (selected.is_some() || self.frame.is_some()) {
                self.next = Some((pts, sample));
                break;
            }
            selected = Some(sample);
            count += 1;
            ensure!(count <= 4096, "Video seek exceeded the decoding limit");
        }
        if let Some(sample) = selected {
            let ty = self.channel.ty()?;
            let (w, h) = self.size;
            // SAFETY: only read the current pixel format, never the source URL.
            ensure!(
                unsafe { ty.GetGUID(&MF_MT_SUBTYPE) }? == MFVideoFormat_RGB32
                    && geometry(&ty)? == self.size,
                "Video format changed during editing"
            );
            let (mut bgra, stride) = mf::read_rgb32(&sample, &ty, w, h)?;
            let step = stride.unsigned_abs() as usize;
            let bytes = w as usize * 4;
            ensure!(
                step >= bytes && step <= 65536 && bgra.len() >= step * (h as usize - 1) + bytes,
                "Bad row stride"
            );
            if stride < 0 || step != bytes {
                let mut out = Vec::with_capacity(bytes * h as usize);
                for y in 0..h as usize {
                    let row = if stride < 0 { h as usize - 1 - y } else { y };
                    out.extend_from_slice(&bgra[row * step..row * step + bytes]);
                }
                bgra = out;
            }
            self.frame = Some(Picture {
                w: w as usize,
                h: h as usize,
                bgra,
            });
        }
        self.frame.as_ref().context("No decodable video frame")
    }
}

pub struct Sound {
    channel: Channel,
    start: i64,
    bytes: Vec<u8>,
    gain: f32,
}
impl Sound {
    pub fn open(input: &Input, time: u64, index: usize, gain: u16) -> Result<Self> {
        let reader = input.reader(Some(index))?;
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        // SAFETY: all requested values are fixed stereo PCM attributes.
        let ty = unsafe {
            let ty = MFCreateMediaType()?;
            ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            ty.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            ty.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            ty.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
            ty.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            ty
        };
        let channel = Channel::new(reader, stream, time, &ty)?;
        Ok(Self {
            channel,
            start: 0,
            bytes: Vec::new(),
            gain: f32::from(gain) / (32768. * 100.),
        })
    }
    fn advance(&mut self) -> Result<bool> {
        let Some((pts, sample)) = self.channel.next()? else {
            return Ok(false);
        };
        let ty = self.channel.ty()?;
        // SAFETY: reject format renegotiation before interpreting sample bytes.
        unsafe {
            ensure!(
                ty.GetGUID(&MF_MT_SUBTYPE)? == MFAudioFormat_PCM
                    && ty.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)? == 16
                    && ty.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? == 2
                    && ty.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? == RATE,
                "Cannot convert this audio track to 48 kHz stereo"
            );
        }
        let bytes = mf::read_bytes(&sample)?;
        ensure!(
            bytes.len() % 4 == 0 && bytes.len() <= RATE as usize * 4,
            "Invalid decoded audio packet"
        );
        self.start = sample_index(pts);
        self.bytes = bytes;
        Ok(true)
    }
    pub fn add(
        &mut self,
        index: i64,
        fraction: f32,
        weight: f32,
        out: &mut [f32; 2],
    ) -> Result<()> {
        for _ in 0..4096 {
            if index < self.start {
                return Ok(());
            }
            let i = (index - self.start) as usize;
            if i < self.bytes.len() / 4 {
                let j = (i + 1).min(self.bytes.len() / 4 - 1);
                for (ch, target) in out.iter_mut().enumerate() {
                    let read = |n: usize| {
                        let offset = n * 4 + ch * 2;
                        f32::from(i16::from_le_bytes([
                            self.bytes[offset],
                            self.bytes[offset + 1],
                        ]))
                    };
                    let a = read(i);
                    *target += (a + (read(j) - a) * fraction) * weight * self.gain;
                }
                return Ok(());
            }
            if !self.advance()? {
                return Ok(());
            }
        }
        bail!("Audio seek exceeded the decoding limit")
    }
}
fn sample_index(time: i64) -> i64 {
    let rate = i128::from(RATE);
    ((i128::from(time) * rate + 5_000_000).div_euclid(10_000_000)) as i64
}
#[cfg(test)]
mod tests {
    #[test]
    fn sample_clock_tolerates_rounded_aac_timestamps() {
        use crate::video::{ticks, RATE};
        for n in [0, 1, 1024, 30 * 48000, 86_400 * 48_000u64] {
            assert_eq!(super::sample_index(ticks(n, RATE)), n as i64);
        }
        assert_eq!(super::sample_index(-10_000_000), -48000);
    }
}
