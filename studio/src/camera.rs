//! Optional camera isolation. Only a selected device is activated, in a
//! separate process. The recorder consumes the latest frame only. Small overlays and 720p
//! scene inputs use separate worker arguments and fixed frame sizes.
use crate::{companion::Companion, mf};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    process::ChildStdin,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::GUID,
    Win32::{Media::MediaFoundation::*, System::Com::CoTaskMemFree},
};

pub const ARG: &str = "--studio-camera-v1";
pub const SCENE_ARG: &str = "--studio-camera-scene-v1";
pub(crate) const SCENE_SIZE: (usize, usize) = (1280, 720);
pub type Id = [u8; 32];
pub(crate) const W: usize = 320;
pub(crate) const H: usize = 180;
const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn property(device: &IMFActivate, key: &GUID) -> Result<String> {
    // SAFETY: count is bounded and GetString knows the slice capacity.
    unsafe {
        let n = device.GetStringLength(key)?;
        ensure!((1..=4096).contains(&n), "Invalid camera property");
        let mut buf = vec![0; n as usize + 1];
        device.GetString(key, &mut buf, None)?;
        Ok(String::from_utf16(&buf[..n as usize])?)
    }
}
fn devices() -> Result<Vec<(IMFActivate, Id, String)>> {
    let mut list = enumerate()?;
    // Avoid feeding the program output back into a capture source.
    list.retain(|(_, _, name)| name != "Silune" && !name.starts_with("Silune ("));
    Ok(list)
}
pub(crate) fn enumerate() -> Result<Vec<(IMFActivate, Id, String)>> {
    // SAFETY: take each Activate COM reference before freeing the array
    // allocated by MFEnumDeviceSources. Enumeration does not open cameras.
    let mut list = vec![];
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.context("No camera enumeration")?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut ptr = std::ptr::null_mut();
        let mut count = 0;
        MFEnumDeviceSources(&attrs, &mut ptr, &mut count)?;
        if !ptr.is_null() {
            for device in std::slice::from_raw_parts_mut(ptr, count as usize)
                .iter_mut()
                .filter_map(Option::take)
            {
                if list.len() >= 64 {
                    continue;
                }
                if let (Ok(key), Ok(name)) = (
                    property(
                        &device,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    ),
                    property(&device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME),
                ) {
                    list.push((
                        device,
                        Sha256::digest(key.as_bytes()).into(),
                        name.chars().filter(|c| !c.is_control()).take(128).collect(),
                    ));
                }
            }
            CoTaskMemFree(Some(ptr.cast()));
        }
    }
    Ok(list)
}
pub(crate) fn list() -> Result<Vec<(Id, String)>> {
    let _runtime = mf::MediaRuntime::start()?;
    Ok(devices()?
        .into_iter()
        .map(|(_, key, name)| (key, name))
        .collect())
}
struct OpenCamera(IMFActivate);
impl Drop for OpenCamera {
    fn drop(&mut self) {
        // SAFETY: this is the activation object used by the local reader.
        unsafe {
            let _ = self.0.ShutdownObject();
        }
    }
}
fn frame_shape(w: u32, h: u32, size: (usize, usize)) -> Result<(u32, u32)> {
    ensure!(
        (2..=8192).contains(&w) && (2..=8192).contains(&h),
        "Camera resolution unsupported"
    );
    let scale = (size.0 as f64 / w as f64).min(size.1 as f64 / h as f64);
    let even = |v: u32| ((v as f64 * scale).round() as u32 & !1).max(2);
    Ok((even(w), even(h)))
}
fn pack(
    size: (usize, usize),
    out: &mut [u8],
    w: usize,
    h: usize,
    stride: i32,
    data: &[u8],
) -> Result<()> {
    let pitch = stride.unsigned_abs() as usize;
    ensure!(
        (2..=size.0).contains(&w)
            && (2..=size.1).contains(&h)
            && pitch >= w * 4
            && pitch <= size.0 * 8
            && data.len() >= (h - 1) * pitch + w * 4
            && out.len() == size.0 * size.1 * 4,
        "Invalid camera buffer"
    );
    let offset = (size.0 - w) / 2 + (size.1 - h) / 2 * size.0;
    for y in 0..h {
        let source = (if stride < 0 { h - y - 1 } else { y }) * pitch;
        let dest = (offset + y * size.0) * 4;
        out[dest..dest + w * 4].copy_from_slice(&data[source..source + w * 4]);
    }
    Ok(())
}
fn pump(
    bounds: (usize, usize),
    reader: &IMFSourceReader,
    mut output: impl Write,
    run: impl Fn() -> bool,
) -> Result<()> {
    // SAFETY: Media Foundation is active on this thread. Limit the converted
    // output dimensions, validate media changes, and never request audio.
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(STREAM, true)?;
        let native = reader.GetNativeMediaType(STREAM, 0)?;
        let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = frame_shape((size >> 32) as u32, size as u32, bounds)?;
        let shape = (u64::from(w) << 32) | u64::from(h);
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        ty.SetUINT64(&MF_MT_FRAME_SIZE, shape)?;
        reader.SetCurrentMediaType(STREAM, None, &ty)?;
        let mut buffer = vec![0; bounds.0 * bounds.1 * 4];
        let mut next = Instant::now();
        while run() {
            let mut flags = 0;
            let mut frame = None;
            reader.ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut frame))?;
            ensure!(
                flags & MF_SOURCE_READERF_ERROR.0 as u32 == 0,
                "Camera disconnected"
            );
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(frame) = frame else { continue };
            if Instant::now() < next {
                continue;
            }
            let current = reader.GetCurrentMediaType(STREAM)?;
            ensure!(
                current.GetUINT64(&MF_MT_FRAME_SIZE)? == shape
                    && current.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_RGB32,
                "Camera changed resolution"
            );
            let (data, stride) = mf::read_rgb32(&frame, &current, w, h)?;
            pack(bounds, &mut buffer, w as usize, h as usize, stride, &data)?;
            output.write_all(&buffer)?;
            output.flush()?;
            next = Instant::now() + Duration::from_millis(28);
        }
    }
    Ok(())
}
pub fn serve() -> Result<()> {
    serve_size((W, H))
}
pub fn serve_scene() -> Result<()> {
    serve_size(SCENE_SIZE)
}
fn serve_size(bounds: (usize, usize)) -> Result<()> {
    let mut key = Id::default();
    std::io::stdin().read_exact(&mut key)?;
    let _runtime = mf::MediaRuntime::start()?;
    let (device, _, _) = devices()?
        .into_iter()
        .find(|(_, id, _)| *id == key)
        .context("Selected camera missing")?;
    let active = OpenCamera(device);
    let (stop, rx) = std::sync::mpsc::sync_channel(1);
    thread::Builder::new()
        .name("silune-camera-stop".into())
        .spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0]);
            let _ = stop.send(());
        })?;
    // SAFETY: the selected activation is kept alive through source shutdown.
    unsafe {
        let source: IMFMediaSource = active.0.ActivateObject()?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.context("Camera reader unavailable")?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs)?;
        pump(bounds, &reader, std::io::stdout().lock(), || {
            matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
        })
    }
}

pub(crate) struct Camera {
    _control: ChildStdin,
    child: Companion,
    shared: Arc<Mutex<(Vec<u8>, bool)>>,
    start: Instant,
    last: Option<Instant>,
    pub pixels: Vec<u8>,
}
impl Camera {
    pub fn spawn(id: Id) -> Result<Self> {
        Self::open(id, ARG, (W, H))
    }
    pub fn scene(id: Id) -> Result<Self> {
        Self::open(id, SCENE_ARG, SCENE_SIZE)
    }
    fn open(id: Id, argument: &str, size: (usize, usize)) -> Result<Self> {
        let (child, mut input, mut output) = Companion::spawn(argument)?;
        let shared = Arc::new(Mutex::new((vec![0; size.0 * size.1 * 4], false)));
        let next = shared.clone();
        thread::Builder::new()
            .name("silune-camera-reader".into())
            .spawn(move || {
                let mut buffer = vec![0; size.0 * size.1 * 4];
                while output.read_exact(&mut buffer).is_ok() {
                    let Ok(mut lock) = next.lock() else { break };
                    std::mem::swap(&mut lock.0, &mut buffer);
                    lock.1 = true;
                }
            })?;
        input.write_all(&id)?;
        Ok(Self {
            _control: input,
            child,
            shared,
            start: Instant::now(),
            last: None,
            pixels: vec![0; size.0 * size.1 * 4],
        })
    }
    pub fn update(&mut self) -> Result<bool> {
        ensure!(!self.child.finished(), "Selected camera unavailable");
        if let Ok(mut data) = self.shared.try_lock() {
            if data.1 {
                std::mem::swap(&mut data.0, &mut self.pixels);
                data.1 = false;
                self.last = Some(Instant::now());
                return Ok(true);
            }
        }
        ensure!(
            self.last
                .is_none_or(|t| t.elapsed() < Duration::from_secs(2))
                && (self.last.is_some() || self.start.elapsed() < Duration::from_secs(8)),
            "Camera stopped delivering frames"
        );
        Ok(false)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silent_reference_exercises_the_full_camera_converter_without_a_device() -> Result<()> {
        use crate::{
            mux::Movie,
            session::{reference, Pipeline},
            video::{Acceleration, Video},
        };
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("Camera.mp4");
        let _runtime = mf::MediaRuntime::start()?;
        let video = Video {
            width: 640,
            height: 360,
            kbps: 2000,
            fps: 30,
            encoder: Acceleration::Software,
        };
        reference(Pipeline::create(video, None)?, 2, 1, Movie::create(&path)?)?;
        // SAFETY: this test-owned filename and MF guard outlive the reader.
        let reader = unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.unwrap();
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)?;
            MFCreateSourceReaderFromURL(&windows::core::HSTRING::from(path.as_os_str()), &attrs)?
        };
        let mut frames = vec![];
        pump((W, H), &reader, &mut frames, || true)?;
        assert!(frames.len() >= W * H * 4);
        assert_eq!(frames.len() % (W * H * 4), 0);
        // Reference frame zero has a black counter, white pulse, and
        // a white left-edge bar over a neutral luma gradient.
        let at = |x: usize, y: usize| frames[4 * (y * W + x)];
        println!(
            "Frame values {:?}",
            [
                at(100, 8),
                at(110, 32),
                at(3, 80),
                at(150, 80),
                at(150, 162)
            ]
        );
        assert!(at(100, 8) < 24 && at(110, 32) > 230 && at(3, 80) > 210);
        assert!(at(150, 80).abs_diff(87) < 16 && at(150, 162).abs_diff(172) < 16);
        assert!(frames[..W * H * 4]
            .chunks_exact(4)
            .all(|p| p[0].abs_diff(p[1]) < 8 && p[1].abs_diff(p[2]) < 8));
        Ok(())
    }
    #[test]
    fn listing_sources_does_not_activate_a_camera() {
        let items = list().unwrap();
        println!("Available camera count: {}", items.len());
        assert!(items.len() <= 64);
    }
    #[test]
    fn stride_crop_and_aspect_ratio_are_bounded() {
        assert_eq!(frame_shape(1920, 1080, SCENE_SIZE).unwrap(), (1280, 720));
        assert_eq!(frame_shape(1280, 720, (W, H)).unwrap(), (320, 180));
        assert_eq!(frame_shape(640, 480, (W, H)).unwrap(), (240, 180));
        assert!(frame_shape(0, 480, (W, H)).is_err());
        let mut frame = vec![0; W * H * 4];
        let mut data = [1; 20];
        data[12..20].fill(7);
        pack((W, H), &mut frame, 2, 2, -12, &data).unwrap();
        let start = 4 * ((H / 2 - 1) * W + W / 2 - 1);
        assert_eq!(&frame[start..start + 8], &[7; 8]);
        assert_eq!(&frame[start + W * 4..start + W * 4 + 8], &[1; 8]);
        assert!(pack((W, H), &mut frame, 2, 2, 12, &data[..19]).is_err());
        assert!(pack((W, H), &mut frame, 300, 120, i32::MIN, &data).is_err());
    }
}
