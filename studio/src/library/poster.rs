//! Decode one silent frame on demand. Only the visible grid can request work.
//! Keep at most one waiting handle and no cache of full-resolution surfaces.
use super::stream::MediaGate;
use crate::mf;
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::fs::File;
use std::sync::mpsc::{self, SyncSender};
use windows::Win32::{
    Media::MediaFoundation::*,
    System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt64},
};

pub fn start(
    mut reply: impl FnMut(u64, Result<Value, String>) + Send + 'static,
) -> Option<SyncSender<(u64, File)>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("silune-poster".into())
        .spawn(move || {
            while let Ok((seq, file)) = rx.recv() {
                reply(
                    seq,
                    frame(file).map_err(|e| format!("Preview unavailable. {e}")),
                );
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
    let gate = MediaGate::default();
    let url = gate.enable(file)?;
    let stream = gate
        .respond(&url, "GET", None)
        .and_then(|r| r.stream)
        .context("No local media stream")?;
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
                let stride = t
                    .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                    .map(|v| v as i32)
                    .unwrap_or(-((w * 4) as i32));
                let data = mf::read_bytes(&sample)?;
                let rgb = packed(w, h, stride, &data)?;
                let image = crate::preview::jpeg(w, h, &rgb)?;
                return Ok(json!({"image":image,"duration":duration}));
            }
            if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                break;
            }
        }
        anyhow::bail!("No video frame")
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
