//! Decode local assets in a bounded slot. Live capture never waits for a new
//! slideshow image or a video seek after the first frame is prepared.
use super::Media;
use crate::{
    library::{
        scene_file, scene_title,
        scene_video::{self as decode, Input, Picture, Pictures},
    },
    mf::MediaRuntime,
};
use anyhow::{bail, ensure, Context, Result};
use std::io::Read;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{sync_channel, Receiver, SyncSender, TryRecvError},
    Arc, Mutex,
};
use std::thread;
use windows::Win32::{
    Graphics::Imaging::*,
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    UI::Shell::SHCreateMemStream,
};

const MAX_IMAGE: u64 = 24 * 1024 * 1024;
pub(super) fn picture(path: &Path) -> Result<Picture> {
    let f = scene_file(path)?;
    ensure!(f.metadata()?.len() <= MAX_IMAGE, "Image larger than 24 MiB");
    let mut bytes = Vec::new();
    f.take(MAX_IMAGE + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= MAX_IMAGE,
        "Invalid image data"
    );
    // SAFETY: WIC decodes a bounded in-memory copy of the validated file.
    // The converter receives the exact stride and a checked BGRA output slice.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(Some(&bytes)).context("Image could not be read")?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        ensure!(
            width > 0
                && height > 0
                && width <= 16384
                && height <= 16384
                && width * height <= 50_000_000,
            "Unsupported scene image size"
        );
        let scale = (2048. / f64::from(width.max(height))).min(1.);
        let w = (width as f64 * scale).round().max(1.) as u32;
        let h = (height as f64 * scale).round().max(1.) as u32;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Picture {
            w: w as usize,
            h: h as usize,
            bgra,
        })
    }
}
pub(super) fn still(media: &Media) -> Result<Picture> {
    match media {
        Media::Color { rgb } => Ok(Picture {
            w: 1,
            h: 1,
            bgra: (rgb | 0xff000000).to_le_bytes().to_vec(),
        }),
        Media::Text { text, rgb, size } => {
            let w = 1920;
            let (h, m) = scene_title(text, w, 1080, *size as usize)?;
            ensure!(m.len() == w * h, "Invalid title mask");
            let mut bgra = Vec::with_capacity(w * h * 4);
            for alpha in m {
                bgra.extend((rgb | (u32::from(alpha) << 24)).to_le_bytes());
            }
            Ok(Picture { w, h, bgra })
        }
        Media::Image { path } => picture(path),
        _ => bail!("Expected a static image"),
    }
}

enum Stream {
    Slides {
        paths: Vec<std::path::PathBuf>,
        period: u64,
        last: Option<usize>,
    },
    Movie {
        reader: Pictures,
        input: Input,
        length: u64,
        repeat: bool,
        last: Option<u64>,
    },
}
impl Stream {
    fn open(m: Media) -> Result<Self> {
        match m {
            Media::Video { path, repeat } => {
                let input = Input::file(scene_file(&path)?)?;
                let length = decode::duration(&input)?;
                let reader = Pictures::open(&input, 0, 1920)?;
                Ok(Self::Movie {
                    reader,
                    input,
                    length,
                    repeat,
                    last: None,
                })
            }
            Media::Slideshow { paths, seconds } if !paths.is_empty() && seconds > 0 => {
                Ok(Self::Slides {
                    paths,
                    period: u64::from(seconds) * 1000,
                    last: None,
                })
            }
            _ => bail!("Unsupported animated source"),
        }
    }
    fn at(&mut self, ms: u64) -> Result<Option<Picture>> {
        Ok(match self {
            Self::Slides {
                paths,
                period,
                last,
            } => {
                let index = ((ms / *period) % paths.len() as u64) as usize;
                if last.replace(index) == Some(index) {
                    None
                } else {
                    Some(picture(&paths[index])?)
                }
            }
            Self::Movie {
                reader,
                input,
                length,
                repeat,
                last,
            } => {
                let t = if *repeat {
                    ms % *length
                } else {
                    ms.min(*length - 1)
                };
                if *last == Some(t) {
                    return Ok(None);
                }
                if last.is_some_and(|prev| t < prev || t - prev > 1000) {
                    *reader = Pictures::open(input, t * 10_000, 1920)?;
                }
                *last = Some(t);
                let p = reader.at(t * 10_000)?;
                Some(Picture {
                    w: p.w,
                    h: p.h,
                    bgra: p.bgra.clone(),
                })
            }
        })
    }
}

// Two graphs of 24 slideshows, two videos and one loader, plus stinger.
fn reserve_reader(active: &AtomicUsize) -> Result<()> {
    let mut count = active.load(Ordering::Relaxed);
    loop {
        ensure!(count < 56, "Too many scene readers");
        match active.compare_exchange_weak(count, count + 1, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(()),
            Err(actual) => count = actual,
        }
    }
}

// Native readers may not return from an open or a seek. Never join them on
// the output clock. Count even cancelled readers until they really exit, so
// repeated timeouts cannot leave an unbounded number of native threads.
fn spawn(run: impl FnOnce() + Send + 'static) -> Result<()> {
    static ACTIVE: AtomicUsize = AtomicUsize::new(0);
    struct Permit;
    impl Drop for Permit {
        fn drop(&mut self) {
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
        }
    }
    reserve_reader(&ACTIVE)?;
    let permit = Permit;
    thread::Builder::new()
        .name("silune-scene-asset".into())
        .spawn(move || {
            let _permit = permit;
            run();
        })?;
    Ok(())
}

/// One sequential reader per incoming shot handles stills, masks and LUTs.
/// Only decoded pixels cross the thread boundary. The D3D context stays on
/// the output thread, which uploads the results as they become available.
type Job = Box<dyn FnOnce() + Send>;
#[derive(Default)]
pub(super) struct Loader {
    jobs: Option<SyncSender<Job>>,
    cancelled: Arc<AtomicBool>,
}
impl Loader {
    pub fn submit<T: Send + 'static>(
        &mut self,
        decode: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<Receiver<Result<T>>> {
        if self.jobs.is_none() {
            let (send, jobs) = sync_channel::<Job>(25);
            let cancelled = self.cancelled.clone();
            spawn(move || {
                let Ok(_runtime) = MediaRuntime::start() else {
                    return;
                };
                for job in jobs {
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    job();
                }
            })?;
            self.jobs = Some(send);
        }
        let (deliver, result) = sync_channel(1);
        self.jobs
            .as_ref()
            .context("Scene loader closed")?
            .try_send(Box::new(move || {
                let _ = deliver.send(decode());
            }))
            .map_err(|_| anyhow::anyhow!("Scene loader unavailable"))?;
        Ok(result)
    }
}
impl Drop for Loader {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(super) fn poll<T>(result: &Receiver<Result<T>>) -> Result<Option<T>> {
    match result.try_recv() {
        Ok(item) => item.map(Some),
        Err(TryRecvError::Disconnected) => bail!("Scene input stopped"),
        Err(TryRecvError::Empty) => Ok(None),
    }
}

/// At most one waiting timestamp and one unconsumed picture. Rendering the
/// last available frame keeps the recording clock independent of slower I/O.
pub(super) struct Animation {
    request: SyncSender<()>,
    time: Arc<Mutex<u64>>,
    result: Receiver<Result<Picture>>,
}
impl Animation {
    pub fn spawn(media: Media) -> Result<Self> {
        let (send, request) = sync_channel(1);
        let (deliver, result) = sync_channel(1);
        let time = Arc::new(Mutex::new(0));
        let next = Arc::clone(&time);
        spawn(move || {
            let run = || -> Result<()> {
                let _runtime = MediaRuntime::start()?;
                let mut stream = Stream::open(media)?;
                loop {
                    let at = *next
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Scene worker interrupted"))?;
                    if let Some(frame) = stream.at(at)? {
                        if deliver.send(Ok(frame)).is_err() {
                            break;
                        }
                    }
                    if request.recv().is_err() {
                        break;
                    }
                }
                Ok(())
            };
            if let Err(e) = run() {
                let _ = deliver.send(Err(e));
            }
        })?;
        Ok(Self {
            time,
            request: send,
            result,
        })
    }
    pub fn first(&self) -> Result<Option<Picture>> {
        poll(&self.result)
    }
    pub fn poll(&self, ms: u64) -> Result<Option<Picture>> {
        *self
            .time
            .lock()
            .map_err(|_| anyhow::anyhow!("Scene worker interrupted"))? = ms;
        let _ = self.request.try_send(());
        poll(&self.result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_last_reader_slot_cannot_be_claimed_twice() -> Result<()> {
        let active = AtomicUsize::new(55);
        reserve_reader(&active)?;
        assert!(reserve_reader(&active).is_err());
        assert_eq!(active.load(Ordering::Relaxed), 56);
        Ok(())
    }

    #[test]
    fn cancelling_a_stalled_scene_reader_does_not_join_or_run_queued_jobs() -> Result<()> {
        let (entered, waiting) = sync_channel(1);
        let (resume, paused) = sync_channel(1);
        let mut loader = Loader::default();
        let first = loader.submit(move || {
            entered.send(())?;
            paused.recv_timeout(Duration::from_secs(6))?;
            Ok(())
        })?;
        let second = loader.submit(|| Ok(()))?;
        waiting.recv_timeout(Duration::from_secs(3))?;
        let start = Instant::now();
        assert_eq!(poll(&first)?, None);
        drop(loader);
        assert!(start.elapsed() < Duration::from_secs(1));
        resume.send(())?;
        first.recv_timeout(Duration::from_secs(3))??;
        assert!(matches!(
            second.recv_timeout(Duration::from_secs(3)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
        Ok(())
    }
}
