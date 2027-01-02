//! Decode a silent poster on demand. Only the visible grid can request work.
//! Keep at most one waiting handle and no cache of full-resolution surfaces.
use super::stream::MediaGate;
use crate::mf;
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::fs::File;
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};
use windows::core::GUID;
use windows::Win32::{
    Media::MediaFoundation::*,
    System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt64, PROPVARIANT},
};

pub(super) enum Work {
    Thumbnail(File),
    Edit(Box<super::editor::Preview>),
}
pub(super) fn start(
    mut reply: impl FnMut(u64, Result<Value, String>) + Send + 'static,
) -> Option<SyncSender<(u64, Work)>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("silune-poster".into())
        .spawn(move || {
            while let Ok((seq, work)) = rx.recv() {
                let result = match work {
                    Work::Thumbnail(file) => frame(file),
                    Work::Edit(preview) => preview.render(),
                };
                reply(seq, result.map_err(|e| format!("Preview unavailable. {e}")));
            }
        })
        .ok()?;
    Some(tx)
}

fn fit(w: u32, h: u32) -> Result<(u32, u32)> {
    ensure!(
        (2..=8192).contains(&w) && (2..=8192).contains(&h) && w * h <= 4096 * 2304,
        "Unsupported video size"
    );
    let scale = (256.0 / w as f64).min(160.0 / h as f64).min(1.0);
    let even = |d| ((d as f64 * scale).round() as u32 & !1).max(2);
    Ok((even(w), even(h)))
}
fn frame(file: File) -> Result<Value> {
    let _runtime = mf::MediaRuntime::start()?;
    let poster = decode(file)?;
    let image = crate::preview::jpeg(poster.w, poster.h, &poster.bgr)?;
    Ok(json!({"image":image,"duration":poster.duration}))
}

struct Poster {
    w: u32,
    h: u32,
    duration: u64,
    bgr: Vec<u8>,
}

fn decode(file: File) -> Result<Poster> {
    let gate = MediaGate::default();
    let token = gate.enable(file)?;
    let stream = gate.stream(&token).context("No local media stream")?;
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: the MTA and media runtime outlive all COM objects. The source
    // owns a read-only stream, never an input URL. All out pointers refer to
    // local variables, and no buffer is retained past its lock.
    unsafe {
        let input = MFCreateMFByteStreamOnStream(&stream)?;
        let mut options = None;
        MFCreateAttributes(&mut options, 2)?;
        let options = options.context("Media reader options")?;
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        options.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)?;
        let reader =
            MFCreateSourceReaderFromByteStream(&input, &options).context("Open the video")?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video, true)?;
        let native = reader.GetNativeMediaType(video, 0)?;
        let dims = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = fit((dims >> 32) as u32, dims as u32)?;
        let duration = if let Ok(mut d) =
            reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        {
            let t = PropVariantToUInt64(&d).unwrap_or_default();
            PropVariantClear(&mut d)?;
            t / 10000
        } else {
            0
        };
        let target = MFCreateMediaType()?;
        target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        target.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        let shape = (u64::from(w) << 32) | u64::from(h);
        target.SetUINT64(&MF_MT_FRAME_SIZE, shape)?;
        reader
            .SetCurrentMediaType(video, None, &target)
            .context("Scale the preview")?;
        let mut bgr = next(&reader, w, h)?.context("No video frame")?;
        // Seeking is optional. A damaged tail or an unseekable source must
        // never turn a valid first frame into a missing thumbnail.
        if !has_picture(&bgr) {
            if let Ok(Some(later)) = after_black(&reader, w, h, duration) {
                bgr = later;
            }
        }
        Ok(Poster {
            w,
            h,
            duration,
            bgr,
        })
    }
}

// Ignore isolated compression noise, but keep dark scenes with visible detail.
fn has_picture(bgr: &[u8]) -> bool {
    let threshold = (bgr.len() / 3).div_ceil(1000).max(1);
    bgr.chunks_exact(3)
        .filter(|pixel| pixel.iter().any(|&v| v > 9))
        .nth(threshold - 1)
        .is_some()
}

fn after_black(reader: &IMFSourceReader, w: u32, h: u32, duration: u64) -> Result<Option<Vec<u8>>> {
    let start = Instant::now();
    // A seek can land on the preceding keyframe. Bound both the work and
    // the time spent looking beyond it on the shared preview worker.
    let target_ms = duration.min(4000) * 3 / 4;
    for i in 0..180 {
        if start.elapsed() >= Duration::from_millis(450) {
            break;
        }
        if i == 2 && target_ms > 300 {
            let target = PROPVARIANT::from((target_ms * 10_000) as i64);
            // SAFETY: this synchronous reader uses signed 100 ns positions.
            // If seeking is unavailable, continue from the current frame.
            unsafe {
                let _ = reader.SetCurrentPosition(&GUID::zeroed(), &target);
            }
        }
        let Some(bgr) = next(reader, w, h)? else {
            break;
        };
        if has_picture(&bgr) {
            return Ok(Some(bgr));
        }
    }
    Ok(None)
}

fn next(reader: &IMFSourceReader, w: u32, h: u32) -> Result<Option<Vec<u8>>> {
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let shape = (u64::from(w) << 32) | u64::from(h);
    // SAFETY: the source reader is synchronous. Validate the current format
    // for every sample before copying any rows into a small packed buffer.
    unsafe {
        for _ in 0..8 {
            let mut sample = None;
            let mut flags = 0;
            reader.ReadSample(video, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                let t = reader.GetCurrentMediaType(video)?;
                ensure!(
                    t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_RGB32
                        && t.GetUINT64(&MF_MT_FRAME_SIZE)? == shape,
                    "Unexpected video format"
                );
                let (data, stride) = mf::read_rgb32(&sample, &t, w, h)?;
                return packed(w, h, stride, &data).map(Some);
            }
            if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                break;
            }
        }
        Ok(None)
    }
}

fn packed(w: u32, h: u32, stride: i32, data: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        (2..=256).contains(&w) && (2..=160).contains(&h),
        "Invalid preview"
    );
    let step = stride.unsigned_abs() as usize;
    let width = w as usize * 4;
    ensure!(
        step >= width && step <= 4096 && data.len() >= step * (h as usize - 1) + width,
        "Invalid preview stride"
    );
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h as usize {
        let start = if stride < 0 { h as usize - 1 - y } else { y } * step;
        for pixel in data[start..start + width].chunks_exact(4) {
            out.extend_from_slice(&pixel[..3]);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn near_black_noise_does_not_hide_a_dark_scene() {
        let mut pixels = vec![3; 256 * 144 * 3];
        pixels[0] = 255;
        assert!(!has_picture(&pixels));
        pixels[100..280].fill(15);
        assert!(has_picture(&pixels));
        assert!(has_picture(&[0, 0, 255]));
    }

    #[test]
    fn thumbnail_finds_the_picture_after_a_black_lead_in() -> Result<()> {
        use crate::{
            audio::Mixer,
            mux::Movie,
            session::{Pipeline, Session},
            video::{Acceleration, Video},
        };
        let _runtime = mf::MediaRuntime::start()?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("intro.mp4");
        let format = Video {
            width: 320,
            height: 180,
            fps: 24,
            kbps: 1000,
            encoder: Acceleration::Software,
        };
        let mut recording = Session::new(
            Pipeline::create(format, None)?,
            Mixer::new(vec![], false)?,
            Movie::create(&path)?,
        )?;
        let mut bytes = vec![128; format.nv12_size()];
        for i in 0..48 {
            bytes[..320 * 180].fill(if i < 12 { 16 } else { 200 });
            let sample = recording.pipeline.upload(&bytes)?;
            recording.frame(i, &sample)?;
        }
        recording.finish()?;
        let poster = decode(File::open(path)?)?;
        assert_eq!((poster.w, poster.h), (256, 144));
        assert!(poster.bgr.iter().all(|&value| value > 150));
        Ok(())
    }

    #[test]
    fn previews_bound_geometry_and_strip_padding() {
        assert_eq!(fit(3840, 2160).unwrap(), (256, 144));
        assert_eq!(fit(1080, 1920).unwrap(), (90, 160));
        assert!(fit(8192, 8192).is_err());
        assert!(fit(0, 444).is_err());
        assert!(packed(2, 2, i32::MIN, &[0; 16]).is_err());
        assert!(packed(2, 2, 12, &[0; 19]).is_err());
        let mut test = [4u8; 20];
        test[12..15].copy_from_slice(&[1, 2, 3]);
        let img = packed(2, 2, -12, &test).unwrap();
        assert_eq!(img.len(), 12);
        assert_eq!(&img[..3], &[1, 2, 3]);
        assert_eq!(&img[3..], &[4; 9]);
    }
}
