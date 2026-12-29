//! Native Media Foundation playback. The media worker owns all its COM
//! objects. It receives a validated library token and a child rendering HWND.
//! No path, URL, external player, shell association or listening socket.
use super::stream::MediaGate;
use crate::mf::MediaRuntime;
use anyhow::{Context, Result};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    mpsc::{self, RecvTimeoutError, SyncSender},
    Arc,
};
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{implement, Interface, BSTR},
    Win32::{
        Foundation::RECT,
        Media::MediaFoundation::*,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    pub current: f64,
    pub duration: f64,
    pub playing: bool,
    pub muted: bool,
    pub ready: bool,
    pub failed: bool,
}
pub enum Input {
    Play,
    Pause,
    Seek(f64),
    Mute(bool),
    Size(i32, i32),
}
#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<AtomicU32>);
impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, detail: u32) -> windows::core::Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.0.store(detail.max(1), Ordering::Release);
        }
        Ok(())
    }
}
struct Engine(IMFMediaEngineEx);
impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: always shut down on the MTA that created the engine.
        unsafe {
            let _ = self.0.Shutdown();
        }
    }
}
impl Engine {
    fn open(gate: &MediaGate, token: &str, hwnd: isize, failed: Arc<AtomicU32>) -> Result<Self> {
        let file = gate.stream(token).context("Playback permission expired")?;
        // SAFETY: the source stream owns its data and the engine holds a COM
        // reference to the callback. The HWND belongs to the single Silune frame.
        unsafe {
            let input = MFCreateMFByteStreamOnStream(&file)?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.context("No media engine attributes")?;
            let cb: IMFMediaEngineNotify = Notify(failed).into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &cb)?;
            attrs.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, hwnd as u64)?;
            let engine = Self(factory.CreateInstance(0, &attrs)?.cast()?);
            engine.0.SetMuted(true)?;
            engine.0.SetAutoPlay(false)?;
            engine.0.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
            // The name is only a format hint for the byte stream resolver.
            engine
                .0
                .SetSourceFromByteStream(&input, &BSTR::from("clip.mp4"))?;
            // SetSourceFromByteStream starts loading. A second Load() can discard
            // the supplied byte stream and try to open the hint as a file.
            Ok(engine)
        }
    }
    fn update(&self, input: Input, area: &mut (i32, i32)) -> Result<()> {
        // SAFETY: all commands are serialized and the engine is still live.
        unsafe {
            match input {
                Input::Play => {
                    if self.0.IsEnded().as_bool() {
                        self.0.SetCurrentTime(0.)?;
                    }
                    self.0.Play()?;
                }
                Input::Pause => self.0.Pause()?,
                Input::Mute(on) => self.0.SetMuted(on)?,
                Input::Seek(t) if t.is_finite() => self
                    .0
                    .SetCurrentTime(t.clamp(0., self.0.GetDuration().max(0.)))?,
                Input::Size(w, h) => *area = (w.max(1), h.max(1)),
                _ => {}
            }
        }
        Ok(())
    }
    fn position(&self, (w, h): (i32, i32)) -> Result<()> {
        // SAFETY: normalized source, centered destination within child client.
        unsafe {
            let (mut width, mut height) = (0, 0);
            self.0
                .GetNativeVideoSize(Some(&mut width), Some(&mut height))?;
            let factor = (w as f64 / width.max(1) as f64).min(h as f64 / height.max(1) as f64);
            let left = (w - (factor * width as f64) as i32) / 2;
            let top = (h - (factor * height as f64) as i32) / 2;
            let dst = RECT {
                left,
                top,
                right: w - left,
                bottom: h - top,
            };
            self.0.UpdateVideoStream(None, Some(&dst), None)?;
        }
        Ok(())
    }
    fn status(&self) -> Status {
        // SAFETY: no callbacks synchronously touch application state or this object.
        unsafe {
            let seconds = |n: f64| if n.is_finite() { n.max(0.) } else { 0. };
            Status {
                playing: !self.0.IsPaused().as_bool() && !self.0.IsEnded().as_bool(),
                ready: self.0.GetReadyState() >= 2 && self.0.HasVideo().as_bool(),
                muted: self.0.GetMuted().as_bool(),
                current: seconds(self.0.GetCurrentTime()),
                duration: seconds(self.0.GetDuration()),
                failed: false,
            }
        }
    }
}
pub struct Player {
    tx: SyncSender<Input>,
    job: thread::JoinHandle<()>,
}
impl Player {
    pub fn start(
        gate: MediaGate,
        token: String,
        hwnd: isize,
        mut area: (i32, i32),
        mut report: impl FnMut(Status) + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(24);
        let job = thread::Builder::new()
            .name("silune-playback".into())
            .spawn(move || {
                let mut run = || -> Result<()> {
                    let _runtime = MediaRuntime::start()?;
                    let failed = Arc::new(AtomicU32::new(0));
                    let player = Engine::open(&gate, &token, hwnd, failed.clone())?;
                    let start = Instant::now();
                    let mut last = None;
                    let mut size = None;
                    loop {
                        let code = failed.load(Ordering::Acquire);
                        anyhow::ensure!(code == 0, "Video decoder error {code:08x}");
                        let info = player.status();
                        anyhow::ensure!(
                            info.ready || start.elapsed() < Duration::from_secs(12),
                            "Decoder did not open the clip"
                        );
                        if info.ready && size != Some(area) {
                            player.position(area)?;
                            size = Some(area);
                        }
                        if last != Some(info) {
                            report(info);
                            last = Some(info);
                        }
                        let delay = if !info.ready {
                            30
                        } else if info.playing {
                            100
                        } else {
                            450
                        };
                        match rx.recv_timeout(Duration::from_millis(delay)) {
                            Err(RecvTimeoutError::Disconnected) => break,
                            Err(RecvTimeoutError::Timeout) => {}
                            Ok(input) => player.update(input, &mut area)?,
                        }
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    #[cfg(debug_assertions)]
                    eprintln!("Silune playback: {e:#}");
                    let _ = e;
                    report(Status {
                        failed: true,
                        muted: true,
                        ..Default::default()
                    });
                }
            })?;
        Ok(Self { tx, job })
    }
    pub fn send(&self, cmd: Input) -> bool {
        self.tx.try_send(cmd).is_ok()
    }
    pub fn stop(self) -> thread::JoinHandle<()> {
        drop(self.tx);
        self.job
    }
}
