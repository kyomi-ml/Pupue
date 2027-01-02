//! Disposable GitHub runner only. Neither an ordinary test run nor an
//! include-ignored invocation on a local desktop can create a camera.
use super::*;
use std::time::Duration;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use windows::Win32::Foundation::E_ACCESSDENIED;

fn access_denied(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<windows::core::Error>()
        .is_some_and(|e| e.code() == E_ACCESSDENIED)
}

fn session_supported(api: &Api) -> Result<bool> {
    type Query =
        unsafe extern "system" fn(MFVirtualCameraType, *mut windows::core::BOOL) -> HRESULT;
    // SAFETY: this is the mfvirtualcamera.h signature. Api keeps the system module loaded.
    unsafe {
        let entry = GetProcAddress(api.dll, s!("MFIsVirtualCameraTypeSupported"))
            .context("Missing camera capability API")?;
        let query: Query = std::mem::transmute(entry);
        let mut available = windows::core::BOOL::default();
        query(MFVirtualCameraType_SoftwareCameraSource, &mut available).ok()?;
        Ok(available.as_bool())
    }
}

// Distinguish initial creation from activation, configuration and delivery failures.
fn denied_creation(error: &anyhow::Error) -> bool {
    error.is::<CameraCreation>() && access_denied(error)
}

// The experimental component shipped in these builds has one hosted Server limitation.
// A client OS, another API, another HRESULT or a later release remains a hard failure.
fn server_start_denied(error: &anyhow::Error, product_type: &str, version: &str) -> bool {
    product_type == "3"
        && matches!(
            version,
            "1.0.0" | "1.0.1" | "1.0.2" | "1.0.3" | "1.0.4" | "1.0.5"
        )
        && error.is::<CameraStart>()
        && access_denied(error)
}

#[test]
fn server_exception_requires_the_exact_version_stage_platform_and_hresult() {
    use windows::Win32::Foundation::E_INVALIDARG;
    let denied = || anyhow::Error::from(windows::core::Error::from(E_ACCESSDENIED));
    let failure = denied().context(CameraStart);
    let read = denied().context("ReadSample");
    let create = denied().context(CameraCreation);
    let invalid =
        anyhow::Error::from(windows::core::Error::from(E_INVALIDARG)).context(CameraStart);
    for version in ["1.0.0", "1.0.1", "1.0.2", "1.0.3", "1.0.4", "1.0.5"] {
        assert!(server_start_denied(&failure, "3", version));
        assert!(!server_start_denied(&failure, "1", version));
        assert!(!server_start_denied(&failure, "2", version));
        assert!(!server_start_denied(&read, "3", version));
        assert!(!server_start_denied(&create, "3", version));
        assert!(!server_start_denied(&invalid, "3", version));
    }
    assert!(!server_start_denied(&failure, "3", "1.0.6"));
}

#[test]
fn denied_creation_is_distinct_from_a_broken_source() {
    let denied = || anyhow::Error::from(windows::core::Error::from(E_ACCESSDENIED));
    assert!(denied_creation(&denied().context(CameraCreation)));
    for stage in ["Set camera route", "IMFVirtualCamera::Start", "ReadSample"] {
        assert!(!denied_creation(&denied().context(stage)));
    }
    assert!(!denied_creation(&anyhow::anyhow!("MFCreateVirtualCamera")));
}

#[test]
#[ignore = "Hosted Windows only, requires the test system component"]
fn registered_component() -> Result<()> {
    let get = |name| std::env::var(name).unwrap_or_default();
    let mode = get("SILUNE_HOSTED_CAMERA");
    ensure!(
        get("GITHUB_ACTIONS") == "true"
            && get("RUNNER_ENVIRONMENT") == "github-hosted"
            && get("RUNNER_OS") == "Windows"
            && matches!(mode.as_str(), "com" | "session"),
        "Hosted runner required"
    );
    ensure!(setup::installed() && setup::available());
    let _runtime = MediaRuntime::start()?;
    // SAFETY: the exact class has just been installed and its DLL hash verified.
    let key = unsafe {
        let key = CoCreateGuid()?;
        let activation: IMFActivate =
            CoCreateInstance(&GUID::from_u128(wire::CLASS), None, CLSCTX_INPROC_SERVER)?;
        activation.SetGUID(&GUID::from_u128(wire::ROUTE), &key)?;
        let source: IMFMediaSource = activation.ActivateObject()?;
        let desc = source.CreatePresentationDescriptor()?;
        ensure!(desc.GetStreamDescriptorCount()? == 1);
        activation.ShutdownObject()?;
        key
    };
    eprintln!("PASS registered COM activation");
    if mode == "com" || !supported() {
        eprintln!(
            "SKIP virtual session. Windows Frame Server or MFCreateVirtualCamera unavailable"
        );
        return Ok(());
    }
    let api = Api::load()?;
    match session_supported(&api) {
        Ok(true) => eprintln!("Windows reports software camera support"),
        Ok(false) => {
            eprintln!(
                "::warning::SKIP virtual session. Windows reports software cameras unsupported"
            );
            return Ok(());
        }
        Err(e) if access_denied(&e) => {
            eprintln!("::warning::SKIP virtual session. MFIsVirtualCameraTypeSupported denied access (0x80070005)");
            return Ok(());
        }
        Err(e) => return Err(e.context("MFIsVirtualCameraTypeSupported")),
    }
    let mut pipe = wire::Publisher::bind(key.to_u128()).context("Camera transport")?;
    let before = crate::camera::enumerate().context("Enumerating cameras before registration")?;
    let registration = match api.open(key) {
        Err(e) if denied_creation(&e) => {
            eprintln!("::warning::SKIP virtual session. Windows denied current-user MFCreateVirtualCamera (0x80070005)");
            return Ok(());
        }
        Err(e)
            if server_start_denied(
                &e,
                &get("SILUNE_CAMERA_PRODUCT_TYPE"),
                env!("CARGO_PKG_VERSION"),
            ) =>
        {
            ensure!(
                !crate::camera::enumerate()?
                    .iter()
                    .any(
                        |(_, id, name)| (name == "Silune" || name.starts_with("Silune ("))
                            && !before.iter().any(|(_, old, _)| old == id)
                    ),
                "A denied camera session left a new device behind"
            );
            println!("EXPERIMENTAL: Windows Server denied IMFVirtualCamera::Start (0x80070005). System delivery unverified.");
            return Ok(());
        }
        result => result?,
    };
    let mut selected = None;
    for _ in 0..50 {
        selected = crate::camera::enumerate()
            .context("Enumerating the new camera")?
            .into_iter()
            .find(|(_, id, name)| {
                (name == "Silune" || name.starts_with("Silune ("))
                    && !before.iter().any(|(_, old, _)| old == id)
            });
        if selected.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let (active, _, _) = selected.context("New virtual camera not found")?;
    // SAFETY: only the newly enumerated Silune device is activated. Samples
    // are read on this MTA while the session and reader are alive.
    unsafe {
        let source: IMFMediaSource = active
            .ActivateObject()
            .context("Activating Frame Server camera")?;
        let reader =
            MFCreateSourceReaderFromMediaSource(&source, None).context("Creating camera reader")?;
        let sid = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let format = reader.GetCurrentMediaType(sid)?;
        ensure!(format.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12);
        let mut frame = vec![128; wire::BYTES];
        let luma = (wire::WIDTH * wire::HEIGHT) as usize;
        for level in [73u8, 192, 47] {
            frame[..luma].fill(level);
            let mut found = false;
            for _ in 0..45 {
                if pipe.connected() {
                    pipe.send(&frame)?;
                }
                let mut sample = None;
                let mut flags = 0;
                reader
                    .ReadSample(sid, 0, None, Some(&mut flags), None, Some(&mut sample))
                    .context("ReadSample")?;
                ensure!(
                    flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32
                        == 0,
                    "Unexpected camera reader flags {flags:#x}"
                );
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut bytes = std::ptr::null_mut();
                let mut len = 0;
                buffer.Lock(&mut bytes, None, Some(&mut len))?;
                found = !bytes.is_null() && len as usize >= wire::BYTES && *bytes == level;
                buffer.Unlock()?;
                if found {
                    break;
                }
            }
            ensure!(found, "Frame Server did not deliver the expected luma");
        }
        drop(reader);
        active.ShutdownObject()?;
    }
    drop(registration);
    eprintln!("PASS session camera, independent Frame Server reader and three luma changes");
    Ok(())
}
