//! Single-frame PNG capture. No encoder, microphone or system mix is opened.
//! The CPU touches only the selected rectangle and never writes an uncropped file.
use crate::{
    capture::Target,
    convert::Crop,
    gpu::{adapters, Device},
    input::{surface, Frames},
};
use anyhow::{ensure, Context, Result};
use std::path::Path;
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::GENERIC_WRITE,
        Graphics::{Direct3D11::*, Imaging::*},
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

pub fn save(path: &Path, target: Target, crop: Option<Crop>, cursor: bool) -> Result<(u32, u32)> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
        "Expected a PNG path"
    );
    ensure!(!path.try_exists()?, "Screenshot already exists");
    let adapter = adapters()?
        .into_iter()
        .next()
        .context("No graphics adapter")?;
    let gpu = Device::new(adapter)?;
    let mut frames = Frames::start(&gpu, target, cursor, 30)?;
    let ((w, h), texture) = frames.next(&gpu)?;
    drop(frames);
    let r = crop
        .unwrap_or(Crop {
            x: 0,
            y: 0,
            width: w,
            height: h,
        })
        .checked(w, h)?;
    let output = surface(&gpu, (r.width, r.height), true)?;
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
            .CopySubresourceRegion(&output, 0, 0, 0, 0, &texture, 0, Some(&region));
    }
    drop(texture);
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
