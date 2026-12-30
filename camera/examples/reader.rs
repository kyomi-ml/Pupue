//! Test a built COM DLL without registering it, using the Windows Source Reader.
//! Only the specified Silune library and a private synthetic colour card are used.
use anyhow::{ensure, Context, Result};
use silune_camera_wire as wire;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{s, Interface, GUID, HRESULT, HSTRING};
use windows::Win32::{
    Foundation::*,
    Media::MediaFoundation::*,
    System::{Com::*, LibraryLoader::*},
};
const SID: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn read(reader: &IMFSourceReader) -> Result<(i64, Vec<u8>)> {
    // SAFETY: MF allocates each sample. Copy only its advertised current
    // length into an owned vector before releasing its temporary lock.
    unsafe {
        let mut sample = None;
        let mut flags = 0;
        let mut time = 0;
        reader.ReadSample(
            SID,
            0,
            None,
            Some(&mut flags),
            Some(&mut time),
            Some(&mut sample),
        )?;
        let sample = sample.with_context(|| format!("No video sample, flags {flags:#x}"))?;
        let data = sample.ConvertToContiguousBuffer()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        data.Lock(&mut ptr, None, Some(&mut len))?;
        let pixels = if !ptr.is_null() && len as usize == wire::BYTES {
            std::slice::from_raw_parts(ptr, len as usize).to_vec()
        } else {
            vec![]
        };
        data.Unlock()?;
        ensure!(pixels.len() == wire::BYTES, "Unexpected frame size {len}");
        Ok((time, pixels))
    }
}
fn consume(source: &IMFMediaSource, mut pipe: wire::Publisher) -> Result<()> {
    // SAFETY: only the supplied in-process media source is opened here.
    let reader = unsafe { MFCreateSourceReaderFromMediaSource(source, None)? };
    // SAFETY: each descriptor is valid for this query.
    unsafe {
        let format = reader.GetCurrentMediaType(SID)?;
        ensure!(format.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12);
        ensure!(
            format.GetUINT64(&MF_MT_FRAME_SIZE)?
                == (u64::from(wire::WIDTH) << 32) + u64::from(wire::HEIGHT)
        );
    }
    let black = |frame: &[u8]| {
        frame[..(wire::WIDTH * wire::HEIGHT) as usize]
            .iter()
            .all(|v| *v == 16)
            && frame[(wire::WIDTH * wire::HEIGHT) as usize..]
                .iter()
                .all(|v| *v == 128)
    };
    let mut previous = read(&reader)?;
    ensure!(black(&previous.1), "Expected initial black frame");
    let mut frame = vec![128; wire::BYTES];
    let begin = Instant::now();
    for index in 0..30u8 {
        frame[..(wire::WIDTH * wire::HEIGHT) as usize].fill(40 + index);
        let mut found = false;
        for _ in 0..6 {
            pipe.send(&frame)?;
            let (time, pixels) = read(&reader)?;
            ensure!(time > previous.0, "Timestamp did not advance");
            previous = (time, pixels);
            if previous.1 == frame {
                found = true;
                break;
            }
        }
        ensure!(found, "Reference frame {index} did not arrive");
    }
    ensure!(
        begin.elapsed() >= Duration::from_millis(850),
        "Samples were not paced"
    );
    drop(pipe);
    for _ in 0..8 {
        let (_, v) = read(&reader)?;
        if black(&v) {
            eprintln!(
                "30 complete NV12 frames, increasing timestamps, {:.2} s, black before and after",
                begin.elapsed().as_secs_f64()
            );
            return Ok(());
        }
    }
    anyhow::bail!("An old frame remained visible")
}
type Factory = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
fn direct(module: HMODULE, allocator: bool) -> Result<()> {
    // SAFETY: the DLL stays loaded through the process lifetime. Its only
    // invoked export is the standard COM DllGetClassObject entry point.
    unsafe {
        let get: Factory = std::mem::transmute(
            GetProcAddress(module, s!("DllGetClassObject")).context("Missing class factory")?,
        );
        let mut ptr = std::ptr::null_mut();
        get(&GUID::from_u128(wire::CLASS), &IClassFactory::IID, &mut ptr).ok()?;
        ensure!(!ptr.is_null());
        let factory = IClassFactory::from_raw(ptr);
        let activation: IMFActivate = factory.CreateInstance(None)?;
        let channel = CoCreateGuid()?;
        let publisher = wire::Publisher::bind(channel.to_u128())?;
        activation.SetGUID(&GUID::from_u128(wire::ROUTE), &channel)?;
        let source: IMFMediaSource = activation.ActivateObject()?;
        if allocator {
            let control: IMFSampleAllocatorControl = source.cast()?;
            let mut raw = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocator::IID, &mut raw)?;
            ensure!(!raw.is_null());
            let allocator = IMFVideoSampleAllocator::from_raw(raw);
            control.SetDefaultAllocator(0, &allocator)?;
        }
        eprintln!("Activated in process, provided allocator={allocator}");
        let result = consume(&source, publisher);
        activation.ShutdownObject()?;
        result
    }
}
fn test() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .context("Supply an absolute path to the freshly built silune_camera.dll")?;
    let path = std::path::Path::new(&path);
    ensure!(
        path.is_absolute()
            && path.file_name().and_then(|n| n.to_str()) == Some("silune_camera.dll")
    );
    // SAFETY: only an explicit local build path is accepted. System32
    // dependencies are resolved without searching the working directory.
    let module = unsafe {
        LoadLibraryExW(
            &HSTRING::from(path.as_os_str()),
            None,
            LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        )?
    };
    direct(module, false)?;
    direct(module, true)?;
    Ok(())
}
fn main() -> Result<()> {
    // SAFETY: the MTA and MF lifetime bracket all sources and readers.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let result = test();
        MFShutdown()?;
        CoUninitialize();
        result
    }
}
