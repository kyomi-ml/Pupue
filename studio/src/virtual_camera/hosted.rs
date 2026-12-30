//! Disposable GitHub runner only. Neither an ordinary test run nor an
//! include-ignored invocation on a local desktop can create a camera.
use super::*;
use std::time::Duration;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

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
    let mut pipe = wire::Publisher::bind(key.to_u128())?;
    let before = crate::camera::enumerate()?;
    let registration = api.open(key)?;
    let mut selected = None;
    for _ in 0..50 {
        selected = crate::camera::enumerate()?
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
        let source: IMFMediaSource = active.ActivateObject()?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, None)?;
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
                reader.ReadSample(sid, 0, None, None, None, Some(&mut sample))?;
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
