//! Single-frame PNG capture and preview. No video encoder, microphone or system mix is opened.
//! The CPU touches only the selected rectangle and never writes an uncropped file.
use crate::{
    capture::Target,
    convert::Crop,
    gpu::{adapters, Device},
    input::{surface, Frames},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::GENERIC_WRITE,
        Graphics::{Direct3D11::*, Imaging::*},
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

/// A selection made before handing the single-frame request to a worker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    pub(crate) display_key: Option<[u8; 32]>,
    pub(crate) crop_size: Option<(u32, u32)>,
}

impl Guard {
    pub(crate) fn empty(&self) -> bool {
        *self == Self::default()
    }

    fn region(self, crop: Option<Crop>, (w, h): (u32, u32)) -> Result<Crop> {
        ensure!(
            crop.is_some() || self.crop_size.is_none(),
            "Missing capture area"
        );
        crate::input::check_region(self.crop_size, (w, h))?;
        crop.unwrap_or(Crop {
            x: 0,
            y: 0,
            width: w,
            height: h,
        })
        .checked(w, h)
    }
}

pub fn save(path: &Path, target: Target, crop: Option<Crop>, cursor: bool) -> Result<(u32, u32)> {
    save_checked(path, target, crop, cursor, Guard::default())
}

pub(crate) fn save_checked(
    path: &Path,
    target: Target,
    crop: Option<Crop>,
    cursor: bool,
    guard: Guard,
) -> Result<(u32, u32)> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
        "Expected a PNG path"
    );
    ensure!(!path.try_exists()?, "Screenshot already exists");
    let (gpu, output, r, _frames) = acquire(target, crop, cursor, guard)?;
    let tmp = tempfile::Builder::new()
        .prefix("Silune-")
        .suffix(".png.partial")
        .tempfile_in(path.parent().context("Missing screenshot directory")?)?
        .into_temp_path();
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: successful Map gives us read access to rows of the staging texture.
    // All reads complete before Unmap, including on an encoder error.
    unsafe {
        gpu.context
            .Map(&output, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let result = encode(&tmp, r.width, r.height, mapped);
        gpu.context.Unmap(&output, 0);
        result?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&tmp)?
        .sync_all()?;
    tmp.persist_noclobber(path)
        .context("Cannot save screenshot")?;
    Ok((r.width, r.height))
}

fn acquire(
    target: Target,
    crop: Option<Crop>,
    cursor: bool,
    guard: Guard,
) -> Result<(Device, ID3D11Texture2D, Crop, Frames)> {
    target.check()?;
    let adapter = adapters()?
        .into_iter()
        .next()
        .context("No graphics adapter")?;
    let gpu = Device::new(adapter)?;
    let (size, texture, frames) =
        crate::capture::display::checked_open(Some(target), guard.display_key, || {
            let mut frames = Frames::start(&gpu, target, cursor, 30)?;
            let (size, texture) = frames.next(&gpu)?;
            Ok((size, texture, frames))
        })?;
    let r = guard.region(crop, size)?;
    let output = surface(&gpu, (r.width, r.height), true)?;
    copy_crop(&gpu, &texture, &output, r);
    Ok((gpu, output, r, frames))
}

fn copy_crop(gpu: &Device, texture: &ID3D11Texture2D, output: &ID3D11Texture2D, r: Crop) {
    let region = D3D11_BOX {
        left: r.x,
        top: r.y,
        front: 0,
        right: r.x + r.width,
        bottom: r.y + r.height,
        back: 1,
    };
    // SAFETY: checked validates the source rectangle, and output is a staging
    // texture of exactly the same dimensions and format on this GPU.
    unsafe {
        gpu.context
            .CopySubresourceRegion(output, 0, 0, 0, 0, texture, 0, Some(&region));
    }
}

/// A single, explicitly requested frame. Do not retain capture resources
/// across actions or communicate native window handles to the interface.
pub fn preview(target: Target, crop: Option<Crop>, cursor: bool) -> Result<String> {
    preview_checked(target, crop, cursor, Guard::default()).map(|(image, _)| image)
}

pub(crate) fn preview_checked(
    target: Target,
    crop: Option<Crop>,
    cursor: bool,
    guard: Guard,
) -> Result<(String, bool)> {
    let _runtime = crate::mf::MediaRuntime::start()?;
    // SAFETY: this call runs on a private short-lived preview thread.
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let (gpu, output, r, mut frames) = acquire(target, crop, cursor, guard)?;
    let (w, h, mut bytes) = preview_pixels(&gpu, &output, r)?;
    // The first WGC sample can be a black initialization surface. Give the
    // same authorized source a few ticks. Never switch to the desktop.
    for _ in 0..4 {
        if !blank(&bytes) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(36));
        target.check()?;
        if let Some((size, texture)) =
            crate::capture::display::checked_open(Some(target), guard.display_key, || {
                frames.poll(&gpu)
            })?
        {
            let next = guard.region(crop, size)?;
            ensure!(
                (next.width, next.height) == (r.width, r.height),
                "Source resized. Refresh the preview."
            );
            copy_crop(&gpu, &texture, &output, next);
            bytes = preview_pixels(&gpu, &output, next)?.2;
        }
    }
    Ok((crate::preview::jpeg(w, h, &bytes)?, blank(&bytes)))
}
fn blank(bytes: &[u8]) -> bool {
    bytes.iter().all(|&channel| channel <= 5)
}
fn preview_pixels(gpu: &Device, output: &ID3D11Texture2D, r: Crop) -> Result<(u32, u32, Vec<u8>)> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the checked crop has exactly the dimensions of the mapped
    // staging texture. Copy each selected BGR triple before unmapping.
    unsafe {
        gpu.context
            .Map(output, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let data = shrink(mapped, r.width, r.height);
        gpu.context.Unmap(output, 0);
        data
    }
}

/// The caller must keep a BGRA staging resource of width by height mapped.
unsafe fn shrink(
    mapped: D3D11_MAPPED_SUBRESOURCE,
    width: u32,
    height: u32,
) -> Result<(u32, u32, Vec<u8>)> {
    ensure!(
        (1..=16384).contains(&width)
            && (1..=16384).contains(&height)
            && !mapped.pData.is_null()
            && mapped.RowPitch >= width * 4,
        "Invalid preview source"
    );
    let scale = (768.0 / width as f64).min(432.0 / height as f64).min(1.0);
    let w = ((width as f64 * scale).round() as u32).max(1);
    let h = ((height as f64 * scale).round() as u32).max(1);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let sample = |i: u32, dim: u32, n: u32| ((2 * i + 1) * dim / (2 * n)) as usize;
    for y in 0..h {
        let at = sample(y, height, h) * mapped.RowPitch as usize;
        // SAFETY: sample maps pixel centers strictly inside the texture. A
        // row reference includes the image only, never the trailing padding.
        let row = unsafe {
            std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(at), width as usize * 4)
        };
        for x in 0..w {
            let col = sample(x, width, w) * 4;
            rgb.extend_from_slice(&row[col..col + 3]);
        }
    }
    Ok((w, h, rgb))
}

/// The caller must keep a BGRA staging resource mapped for the entire call.
unsafe fn encode(
    path: &Path,
    width: u32,
    height: u32,
    mapped: D3D11_MAPPED_SUBRESOURCE,
) -> Result<()> {
    ensure!(
        !mapped.pData.is_null() && mapped.RowPitch >= width * 4,
        "Invalid BGRA rows"
    );
    // SAFETY: WIC takes references to the stream and copies each batch before
    // WritePixels returns. Only initialized bytes from real pixels are read.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut options = None;
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.context("Cannot create PNG")?;
        frame.Initialize(options.as_ref())?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        ensure!(format == GUID_WICPixelFormat24bppBGR, "PNG requires BGR");
        let pitch = width as usize * 3;
        let mut bytes = vec![0; pitch * 32];
        for top in (0..height).step_by(32) {
            let count = (height - top).min(32);
            for y in 0..count {
                let p = mapped
                    .pData
                    .cast::<u8>()
                    .add((top + y) as usize * mapped.RowPitch as usize);
                let row = std::slice::from_raw_parts(p, width as usize * 4);
                let dst = &mut bytes[y as usize * pitch..(y as usize + 1) * pitch];
                for (bgr, bgra) in dst.chunks_exact_mut(3).zip(row.chunks_exact(4)) {
                    bgr.copy_from_slice(&bgra[..3]);
                }
            }
            frame.WritePixels(count, pitch as u32, &bytes[..count as usize * pitch])?;
        }
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_resolution_or_missing_crop_never_expands_a_snapshot() -> Result<()> {
        let guard = Guard {
            display_key: Some([1; 32]),
            crop_size: Some((1920, 1080)),
        };
        let r = Crop {
            x: 12,
            y: 14,
            width: 120,
            height: 60,
        };
        assert_eq!(guard.region(Some(r), (1920, 1080))?, r);
        assert!(guard.region(Some(r), (2560, 1440)).is_err());
        assert!(guard.region(None, (1920, 1080)).is_err());
        assert_eq!(Guard::default().region(None, (1920, 1080))?.width, 1920);
        Ok(())
    }
    #[test]
    fn inline_preview_bounds_and_padding() -> Result<()> {
        assert!(blank(&[0, 0, 0, 4, 3, 2]));
        assert!(!blank(&[0, 0, 0, 0, 0, 255]));
        let mut pixels = vec![99u8; 4 * 1922 * 1080];
        let data = D3D11_MAPPED_SUBRESOURCE {
            pData: pixels.as_mut_ptr().cast(),
            RowPitch: 4 * 1922,
            DepthPitch: 0,
        };
        // SAFETY: the backing vector covers 1080 padded BGRA rows until return.
        let (w, h, rgb) = unsafe { shrink(data, 1920, 1080)? };
        assert_eq!((w, h), (768, 432));
        assert_eq!(rgb.len(), w as usize * h as usize * 3);
        assert!(rgb.iter().all(|n| *n == 99));
        Ok(())
    }
    #[test]
    fn png_encoding_ignores_padding_and_preserves_no_clobber() -> Result<()> {
        let _runtime = crate::mf::MediaRuntime::start()?;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("кадр.png");
        let mut pixels = [7u8; 32 * 33];
        let data = D3D11_MAPPED_SUBRESOURCE {
            pData: pixels.as_mut_ptr().cast(),
            RowPitch: 32,
            DepthPitch: 32 * 33,
        };
        // SAFETY: this test buffer contains the full image and row padding.
        unsafe {
            encode(&file, 5, 33, data)?;
        }
        let bytes = std::fs::read(&file)?;
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&bytes[16..24], &[0, 0, 0, 5, 0, 0, 0, 33]);
        assert!(save(&file, Target::Monitor { handle: 0 }, None, false)
            .unwrap_err()
            .to_string()
            .contains("already exists"));
        assert_eq!(std::fs::read(&file)?, bytes);
        Ok(())
    }
}
