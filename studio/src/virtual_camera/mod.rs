//! Optional Windows 11 session camera. The MTA holding its system object never
//! owns the recording clock, and no camera API is imported at app startup.
mod setup;
use crate::{
    convert::{Converter, Crop},
    gpu::{Device, Surfaces},
    mf::MediaRuntime,
    video::{Acceleration, Video},
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
#[cfg(test)]
mod hosted;
use silune_camera_wire as wire;
use std::ffi::c_void;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    mpsc, Arc,
};
use windows::core::{s, w, Interface, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    Graphics::Direct3D11::ID3D11Texture2D,
    Media::MediaFoundation::*,
    System::{Com::CoCreateGuid, LibraryLoader::*},
};

type Create = unsafe extern "system" fn(
    MFVirtualCameraType,
    MFVirtualCameraLifetime,
    MFVirtualCameraAccess,
    PCWSTR,
    PCWSTR,
    *const GUID,
    u32,
    *mut *mut c_void,
) -> HRESULT;
#[derive(Debug)]
struct CameraCreation;
impl std::fmt::Display for CameraCreation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("MFCreateVirtualCamera")
    }
}

#[derive(Debug)]
struct CameraStart;
impl std::fmt::Display for CameraStart {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("IMFVirtualCamera::Start")
    }
}

struct Api {
    dll: HMODULE,
    create: Create,
}
impl Api {
    fn load() -> Result<Self> {
        // SAFETY: resolve only this fixed Windows API from System32, and keep
        // its owning module alive until every IMFVirtualCamera has shut down.
        unsafe {
            let dll = LoadLibraryExW(w!("mfsensorgroup.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
            let Some(entry) = GetProcAddress(dll, s!("MFCreateVirtualCamera")) else {
                let _ = FreeLibrary(dll);
                anyhow::bail!("Windows 11 virtual camera API unavailable");
            };
            let create: Create = std::mem::transmute(entry);
            Ok(Self { dll, create })
        }
    }
    fn open(&self, key: GUID) -> Result<Registration> {
        // SAFETY: the ABI matches mfvirtualcamera.h. No device associations
        // or categories are supplied, and the session is current-user only.
        unsafe {
            let class = HSTRING::from(wire::CLASS_NAME);
            let mut raw = std::ptr::null_mut();
            (self.create)(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                w!("Silune"),
                PCWSTR(class.as_ptr()),
                std::ptr::null(),
                0,
                &mut raw,
            )
            .ok()
            .context(CameraCreation)?;
            ensure!(!raw.is_null(), "Missing virtual camera");
            let object = Registration(IMFVirtualCamera::from_raw(raw));
            object
                .0
                .SetGUID(&GUID::from_u128(wire::ROUTE), &key)
                .context("Set camera route")?;
            object.0.Start(None).context(CameraStart)?;
            Ok(object)
        }
    }
}
impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: release exactly the reference obtained by LoadLibraryExW.
        unsafe {
            let _ = FreeLibrary(self.dll);
        }
    }
}
struct Registration(IMFVirtualCamera);
impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: the MTA that created the session is still initialized.
        unsafe {
            let _ = self.0.Stop();
            let _ = self.0.Shutdown();
        }
    }
}
fn supported() -> bool {
    Api::load().is_ok()
}
pub(crate) fn component() -> serde_json::Value {
    serde_json::json!({"supported":supported(),"installed":setup::installed(),"bundled":setup::available()})
}
pub(crate) fn setup_component(add: bool) -> Result<serde_json::Value> {
    let restart = setup::change(add)?;
    Ok(serde_json::json!({"component":component(),"restart":restart}))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Starting,
    Ready,
    Sending,
    Lost,
}
pub(crate) fn format() -> Video {
    Video {
        width: wire::WIDTH,
        height: wire::HEIGHT,
        fps: wire::FPS,
        kbps: 4000,
        encoder: Acceleration::Software,
    }
}

struct Frames {
    pool: Surfaces,
    converter: Converter,
}
const REGISTERING: u8 = 0;
const REGISTERED: u8 = 1;
const REGISTRATION_FAILED: u8 = 2;
pub(crate) struct Output {
    pipe: Option<wire::Publisher>,
    phase: Arc<AtomicU8>,
    end: Option<mpsc::Sender<()>>,
    frames: Option<Frames>,
    next: u64,
    connected: bool,
    started: std::time::Instant,
}
impl Output {
    fn bind(route: GUID) -> Result<Self> {
        Ok(Self {
            pipe: Some(wire::Publisher::bind(route.to_u128())?),
            phase: Arc::new(AtomicU8::new(REGISTERING)),
            end: None,
            frames: None,
            next: 0,
            connected: false,
            started: std::time::Instant::now(),
        })
    }
    pub fn start() -> Result<Self> {
        ensure!(setup::installed(), "Install Silune Camera first");
        // SAFETY: the recording worker already initialized its COM apartment.
        let key = unsafe { CoCreateGuid()? };
        let mut output = Self::bind(key)?;
        let phase = output.phase.clone();
        let (end, receiver) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("silune-camera-session".into())
            .spawn(move || {
                let work = (|| -> Result<()> {
                    let _runtime = MediaRuntime::start()?;
                    let api = Api::load()?;
                    let _active = api.open(key)?;
                    phase.store(REGISTERED, Ordering::Release);
                    let _ = receiver.recv();
                    Ok(())
                })();
                if work.is_err() {
                    phase.store(REGISTRATION_FAILED, Ordering::Release);
                }
            })?;
        output.end = Some(end);
        Ok(output)
    }
    pub fn status(&self) -> Status {
        if self.pipe.is_none() {
            return Status::Lost;
        }
        match self.phase.load(Ordering::Acquire) {
            REGISTERING if self.started.elapsed().as_secs() < 15 => Status::Starting,
            REGISTERED if self.connected => Status::Sending,
            REGISTERED => Status::Ready,
            _ => Status::Lost,
        }
    }
    fn disconnect(&mut self) {
        self.pipe = None;
        self.end = None;
        self.frames = None;
        self.connected = false;
    }
    pub fn frame(
        &mut self,
        gpu: &Device,
        size: (u32, u32),
        crop: Option<Crop>,
        texture: &ID3D11Texture2D,
        ms: u64,
    ) {
        if self.status() == Status::Lost {
            self.disconnect();
            return;
        }
        if !self.due(ms) {
            return;
        }
        if self.send(gpu, size, crop, texture).is_err() {
            self.disconnect();
        }
    }
    fn due(&mut self, ms: u64) -> bool {
        // The input clock truncates fractional milliseconds. Count the
        // boundary at 33.333 ms in the 33 ms bucket (and similarly at 66).
        let index = ms
            .saturating_mul(wire::FPS as u64)
            .saturating_add(u64::from(wire::FPS - 1))
            / 1000;
        if index < self.next {
            return false;
        }
        self.next = index + 1;
        true
    }
    fn send(
        &mut self,
        gpu: &Device,
        size: (u32, u32),
        crop: Option<Crop>,
        texture: &ID3D11Texture2D,
    ) -> Result<()> {
        let pipe = self.pipe.as_mut().context("Camera closed")?;
        if !pipe.connected() {
            self.connected = false;
            self.frames = None;
            return Ok(());
        }
        let cfg = format();
        if self
            .frames
            .as_ref()
            .is_none_or(|f| f.converter.size() != size)
        {
            self.frames = Some(Frames {
                pool: gpu.surfaces(cfg)?,
                converter: Converter::new(gpu, size, crop, cfg)?,
            });
        }
        let f = self
            .frames
            .as_mut()
            .context("Camera converter unavailable")?;
        let data = f.converter.readback(gpu, &f.pool, texture)?;
        self.connected = pipe.send(data)? || pipe.connected();
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        input::VideoInput,
        recorder::Settings,
        scenes::{Book, Edit, Media, Switch, Transition},
    };
    #[test]
    fn millisecond_clock_reaches_every_requested_camera_frame() -> Result<()> {
        for rate in [30u64, 60, 120, 240] {
            let mut out = Output::bind(GUID::from_u128(345345 + u128::from(std::process::id())))?;
            let count = (0..rate * 10).filter(|n| out.due(n * 1000 / rate)).count();
            assert_eq!(count, 300, "Source rate {rate}");
        }
        Ok(())
    }
    #[test]
    #[ignore = "D3D, synthetic frames, local transport only. No system camera registration"]
    fn manual_camera_outputs_program_pixels_then_clears_the_feed() -> Result<()> {
        let _mf = MediaRuntime::start()?;
        // SAFETY: this test is running in an initialized MTA.
        let id = unsafe { CoCreateGuid()? };
        let output = Output::bind(id)?;
        output.phase.store(REGISTERED, Ordering::Release);
        let mut client = wire::Subscriber::new(id.to_u128());
        let mut book = Book::default();
        book.change(Edit::Add {
            name: "Card".into(),
            media: Media::Color { rgb: 0xff0000 },
        })?;
        let settings: Settings =
            serde_json::from_value(serde_json::json!({"video":format(),"scene":book.program()?}))?;
        let mut video = VideoInput::simulated_output(&settings, output)?;
        assert_eq!(video.output_status(), Some(Status::Ready));
        assert!(client.latest().is_none());
        let frame = |data: &[u8]| {
            [
                data[0],
                data[(wire::WIDTH * wire::HEIGHT) as usize],
                data[(wire::WIDTH * wire::HEIGHT) as usize + 1],
            ]
        };
        let mut verified = 0;
        for i in 0..60u64 {
            if i == 30 {
                book.change(Edit::Scene {
                    name: "Second".into(),
                })?;
                book.change(Edit::Add {
                    name: "New".into(),
                    media: Media::Color { rgb: 0x0000ff },
                })?;
                video.take_scene(
                    None,
                    &book.program()?,
                    None,
                    None,
                    Transition {
                        kind: Switch::Cut,
                        ..Default::default()
                    },
                )?;
            }
            video.send_camera(i * 1000 / 30)?;
            let pixels = client.latest().context("Frame missing")?;
            let [y, u, v] = frame(pixels);
            if i < 30 {
                ensure!(v > 205 && u < 120, "Red YUV {y} {u} {v}")
            } else {
                ensure!(u > 205 && v < 130, "Blue YUV {y} {u} {v}")
            }
            verified += 1;
        }
        assert_eq!(video.output_status(), Some(Status::Sending));
        video.share(false)?;
        assert_eq!(video.output_status(), None);
        assert!(client.latest().is_none());
        eprintln!("Verified {verified} synthetic 1280x720 program samples and disconnect");
        Ok(())
    }
}
