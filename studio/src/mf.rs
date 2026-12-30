//! Windows Media Foundation ownership. Each media thread owns its MTA
//! apartment, transform activations, samples and Media Foundation lifetime.
use anyhow::{ensure, Result};
use std::marker::PhantomData;
use std::rc::Rc;
use windows::core::GUID;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};

pub struct MediaRuntime(PhantomData<Rc<()>>);

impl MediaRuntime {
    pub fn start() -> Result<Self> {
        // SAFETY: this guard is thread-affine. Startup and shutdown are balanced even on failure.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e.into());
            }
        }
        Ok(Self(PhantomData))
    }
}
impl Drop for MediaRuntime {
    fn drop(&mut self) {
        // SAFETY: last guard on its owning thread, after all media objects on it are dropped.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

pub fn encoders(video: bool, hardware: bool) -> Result<Vec<IMFActivate>> {
    encoders_for(video, hardware, None)
}

pub fn encoders_for(video: bool, hardware: bool, adapter: Option<u64>) -> Result<Vec<IMFActivate>> {
    encoders_by_type(video, hardware, adapter, MFVideoFormat_H264)
}
pub(crate) fn encoders_by_type(
    video: bool,
    hardware: bool,
    adapter: Option<u64>,
    codec: GUID,
) -> Result<Vec<IMFActivate>> {
    let (category, major, subtype) = if video {
        (MFT_CATEGORY_VIDEO_ENCODER, MFMediaType_Video, codec)
    } else {
        (
            MFT_CATEGORY_AUDIO_ENCODER,
            MFMediaType_Audio,
            MFAudioFormat_AAC,
        )
    };
    let flags = if hardware {
        MFT_ENUM_FLAG_HARDWARE
    } else {
        MFT_ENUM_FLAG_SYNCMFT
    };
    let out = MFT_REGISTER_TYPE_INFO {
        guidMajorType: major,
        guidSubtype: subtype,
    };
    let mut buffer = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: MFTEnumEx returns an array with count slots owned by this call.
    // Take one COM reference out of each slot before releasing the task allocator block.
    unsafe {
        if let Some(luid) = adapter {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or_else(|| anyhow::anyhow!("No MFT selection attributes"))?;
            attrs.SetBlob(&MFT_ENUM_ADAPTER_LUID, &luid.to_le_bytes())?;
            MFTEnum2(
                category,
                flags | MFT_ENUM_FLAG_SORTANDFILTER,
                None,
                Some(&out),
                &attrs,
                &mut buffer,
                &mut count,
            )?;
        } else {
            MFTEnumEx(
                category,
                flags | MFT_ENUM_FLAG_SORTANDFILTER,
                None,
                Some(&out),
                &mut buffer,
                &mut count,
            )?;
        }
        if buffer.is_null() || count == 0 {
            CoTaskMemFree(Some(buffer.cast()));
            return Ok(vec![]);
        }
        let activations = std::slice::from_raw_parts_mut(buffer, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(buffer.cast()));
        Ok(activations)
    }
}

pub fn name(attributes: &IMFAttributes) -> String {
    let mut text = [0u16; 512];
    let mut written = 0;
    // SAFETY: the generated wrapper passes the actual output slice length to GetString.
    unsafe {
        if attributes
            .GetString(&MFT_FRIENDLY_NAME_Attribute, &mut text, Some(&mut written))
            .is_ok()
        {
            return String::from_utf16_lossy(&text[..(written as usize).min(text.len())]);
        }
    }
    "Media Foundation".into()
}

pub fn blob(attrs: &IMFAttributes, key: &GUID) -> Result<Vec<u8>> {
    // SAFETY: bounds are checked before allocating and passing the slice.
    unsafe {
        let n = attrs.GetBlobSize(key)?;
        ensure!(n <= 1024 * 1024, "Unexpected codec header length");
        let mut bytes = vec![0; n as usize];
        attrs.GetBlob(key, &mut bytes, None)?;
        Ok(bytes)
    }
}

pub fn memory_sample(capacity: u32, alignment: u32) -> Result<IMFSample> {
    ensure!(
        capacity > 0 && capacity <= 128 * 1024 * 1024,
        "Invalid media buffer size {capacity}"
    );
    // SAFETY: a new media buffer is bound to an empty sample on its owning thread.
    unsafe {
        let buffer = MFCreateAlignedMemoryBuffer(capacity, alignment)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}

pub fn sample_bytes(bytes: &[u8]) -> Result<IMFSample> {
    let n = bytes.len().try_into()?;
    let sample = memory_sample(n, 0)?;
    // SAFETY: this newly allocated buffer has exactly n writable bytes.
    // The lock spans only the infallible non-overlapping copy.
    unsafe {
        let storage = sample.GetBufferByIndex(0)?;
        let mut ptr = std::ptr::null_mut();
        storage.Lock(&mut ptr, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        storage.Unlock()?;
        storage.SetCurrentLength(n)?;
    }
    Ok(sample)
}

pub fn read_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    // SAFETY: the pointer and valid length are supplied together by Lock. Never
    // retain pointers into a transform, and release the lock on every return path.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut ptr = std::ptr::null_mut();
        let mut size = 0;
        buffer.Lock(&mut ptr, None, Some(&mut size))?;
        let data = if ptr.is_null() || size == 0 || size > 128 * 1024 * 1024 {
            None
        } else {
            Some(std::slice::from_raw_parts(ptr, size as usize).to_vec())
        };
        buffer.Unlock()?;
        data.ok_or_else(|| anyhow::anyhow!("Empty or oversized media sample"))
    }
}

/// An RGB media type can describe a bottom-up DIB even when its actual
/// texture is top-down. Prefer the sample's own scan line and signed pitch.
pub(crate) fn read_rgb32(
    sample: &IMFSample,
    ty: &IMFMediaType,
    w: u32,
    h: u32,
) -> Result<(Vec<u8>, i32)> {
    use windows::core::Interface;
    let width = w as usize * 4;
    ensure!(
        (2..=8192).contains(&w)
            && (2..=8192).contains(&h)
            && u64::from(w) * u64::from(h) <= 4096 * 2304,
        "Invalid RGB32 geometry"
    );
    // SAFETY: this is a synchronous read lock. Validate each signed row
    // against the backing allocation before forming a slice. Ignore padding.
    // Keep the COM reference alive until the unlock on both result paths.
    unsafe {
        let buffer = sample.GetBufferByIndex(0)?;
        if let Ok(plane) = buffer.cast::<IMF2DBuffer2>() {
            let (mut scan, mut base) = (std::ptr::null_mut(), std::ptr::null_mut());
            let (mut pitch, mut len) = (0, 0);
            plane.Lock2DSize(
                MF2DBuffer_LockFlags_Read,
                &mut scan,
                &mut pitch,
                &mut base,
                &mut len,
            )?;
            let result = (|| -> Result<_> {
                ensure!(
                    !scan.is_null() && !base.is_null() && pitch.unsigned_abs() as usize >= width,
                    "Invalid surface pitch"
                );
                let mut out = Vec::with_capacity(width * h as usize);
                for y in 0..h {
                    let offset = scan as i128 - base as i128 + i128::from(y) * i128::from(pitch);
                    ensure!(
                        offset >= 0 && offset + width as i128 <= i128::from(len),
                        "Invalid RGB32 span"
                    );
                    out.extend_from_slice(std::slice::from_raw_parts(
                        base.add(offset as usize),
                        width,
                    ));
                }
                Ok((out, width as i32))
            })();
            plane.Unlock2D()?;
            return result;
        }
        let stride = ty
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|p| p as i32)
            .unwrap_or(-(width as i32));
        Ok((read_bytes(sample)?, stride))
    }
}
