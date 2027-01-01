//! WASAPI shared-mode capture. Physical endpoints are pinned when started.
//! Per-process audio can never silently fall back to the whole desktop.
//! Each packet is placed against the same QPC epoch as video, including
//! intervals in which Windows delivers no loopback packets.
pub mod catalog;
pub mod monitor;
mod recovery;
mod restart;
use crate::{
    audio::{AudioBlock, Strip, MAX_INPUTS},
    video::{RATE, SECOND},
};
use anyhow::{bail, ensure, Context, Result};
pub use recovery::{InputStats, Issue};
use recovery::{Retry, Target};
use serde::{Deserialize, Serialize};
use std::{
    mem::{size_of, ManuallyDrop},
    sync::mpsc,
    time::Duration,
};
use windows::{
    core::{implement, Interface, Ref, HRESULT, HSTRING},
    Win32::{
        Foundation::*,
        Media::{Audio::*, Multimedia::WAVE_FORMAT_IEEE_FLOAT},
        System::{
            Com::{StructuredStorage::*, *},
            Diagnostics::ToolHelp::*,
            Performance::*,
            Variant::VT_BLOB,
        },
    },
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Endpoint {
    Output { id: Option<String> },
    Input { id: Option<String> },
    Application { pid: u32 },
    OtherApplications { exclude_pid: u32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub endpoint: Endpoint,
    pub strip: Strip,
    #[serde(default)]
    pub created: Option<u64>,
}

impl Source {
    pub fn new(name: impl Into<String>, endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            strip: Strip::new(name),
            created: None,
        }
    }
}

/// Process loopback includes descendants. Reject overlapping trees even
/// when two visible windows have different PIDs.
type ProcessTree = std::collections::BTreeMap<u32, u32>;
fn process_tree(mut inspect: impl FnMut(&PROCESSENTRY32W)) -> Result<ProcessTree> {
    let mut list = std::collections::BTreeMap::new();
    // SAFETY: the snapshot is used only while valid and closed exactly once.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut result = Process32FirstW(snap, &mut entry);
        while result.is_ok() {
            list.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            inspect(&entry);
            result = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap)?;
        if let Err(e) = result {
            ensure!(
                e.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0),
                "Incomplete process snapshot"
            );
        }
    }
    Ok(list)
}

pub fn validate(sources: &[Source]) -> Result<()> {
    validate_config(sources, true)
}

/// Removing or muting a source must still work when another selected process
/// has exited. The worker always checks the live identity again on open.
pub(crate) fn validate_config(sources: &[Source], check_live: bool) -> Result<()> {
    ensure!(sources.len() <= MAX_INPUTS, "Too many audio sources");
    let mut apps = Vec::new();
    let mut output = false;
    let mut except = None;
    for (index, source) in sources.iter().enumerate() {
        ensure!(
            !sources[..index]
                .iter()
                .any(|s| s.endpoint == source.endpoint),
            "Audio source already selected"
        );
        source.strip.validate()?;
        ensure!(
            source.strip.ptt.is_none() || matches!(source.endpoint, Endpoint::Input { .. }),
            "Push-to-talk requires a microphone"
        );
        if let Some(expected) = source.created {
            let pid = match source.endpoint {
                Endpoint::Application { pid }
                | Endpoint::OtherApplications { exclude_pid: pid } => pid,
                _ => bail!("Application identifier on a device"),
            };
            ensure!(
                !check_live || catalog::process(pid)?.1 == expected,
                "Audio application changed. Select it again."
            );
        }
        match &source.endpoint {
            Endpoint::Output { id } | Endpoint::Input { id } => {
                if let Some(id) = id {
                    ensure!(
                        !id.is_empty() && id.len() < 1024 && !id.contains('\0'),
                        "Invalid endpoint identifier"
                    );
                }
                output |= matches!(source.endpoint, Endpoint::Output { .. });
            }
            Endpoint::Application { pid } => apps.push(*pid),
            Endpoint::OtherApplications { exclude_pid } => {
                ensure!(
                    except.replace(*exclude_pid).is_none(),
                    "Select only one background mix"
                );
            }
        }
    }
    ensure!(
        !output || (apps.is_empty() && except.is_none()),
        "System output already contains application audio"
    );
    if let Some(pid) = except {
        ensure!(
            apps.as_slice() == [pid],
            "Select the excluded application and its background mix together"
        );
    }
    if apps.is_empty() || !check_live {
        return Ok(());
    }
    let tree = process_tree(|_| {})?;
    distinct_apps(&apps, &tree)
}

fn distinct_apps(apps: &[u32], tree: &ProcessTree) -> Result<()> {
    for (index, &pid) in apps.iter().enumerate() {
        ensure!(
            !apps[..index].contains(&pid),
            "Audio source already selected"
        );
        ensure!(
            pid > 4 && tree.contains_key(&pid),
            "Audio application unavailable"
        );
        let mut current = pid;
        for _ in 0..tree.len() {
            let Some(&next) = tree.get(&current) else {
                break;
            };
            if next == 0 || next == current {
                break;
            }
            ensure!(
                !apps.contains(&next),
                "Two audio sources share a process tree"
            );
            current = next;
        }
    }
    Ok(())
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Complete(mpsc::SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Complete_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

fn process_client(pid: u32, exclude: bool) -> Result<IAudioClient> {
    let mode = if exclude {
        PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
    } else {
        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
    };
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: mode,
            },
        },
    };
    // The outer PROPVARIANT normally frees a VT_BLOB with CoTaskMemFree.
    // This blob borrows params on our stack, so suppress the outer Drop too.
    let prop = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: std::ptr::addr_of_mut!(params).cast(),
                    },
                },
                ..Default::default()
            }),
        },
    });
    let (tx, rx) = mpsc::sync_channel(1);
    let callback: IActivateAudioInterfaceCompletionHandler = Complete(tx).into();
    // SAFETY: activation copies the parameter BLOB during the call. It borrows
    // stack memory and must not be PropVariantClear'd. The callback has no
    // dependency on the caller's lifetime and never blocks the COM worker.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*prop),
            &callback,
        )
        .context("Application audio requires Windows build 20348 or later")?;
        rx.recv_timeout(Duration::from_secs(5))
            .context("Audio activation timed out")?;
        let mut status = HRESULT::default();
        let mut client = None;
        operation.GetActivateResult(&mut status, &mut client)?;
        status
            .ok()
            .context("Windows refused application audio capture")?;
        Ok(client.context("Audio client unavailable")?.cast()?)
    }
}

fn devices() -> Result<IMMDeviceEnumerator> {
    // SAFETY: called from the initialized media apartment.
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)? })
}

fn physical(id: Option<&str>, flow: EDataFlow) -> Result<IMMDevice> {
    let enumerator = devices()?;
    // SAFETY: the HSTRING is retained until GetDevice returns. Checking
    // direction prevents a forged output ID from opening a microphone.
    unsafe {
        let device = match id {
            Some(id) => enumerator.GetDevice(&HSTRING::from(id))?,
            None => enumerator.GetDefaultAudioEndpoint(flow, eConsole)?,
        };
        ensure!(
            device.cast::<IMMEndpoint>()?.GetDataFlow()? == flow,
            "Wrong audio endpoint type"
        );
        Ok(device)
    }
}

fn endpoint_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: GetId returns a CoTaskMem-allocated UTF-16 string.
    unsafe {
        let ptr = device.GetId()?;
        let result = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(result?)
    }
}

pub fn timestamp() -> Result<i64> {
    let mut freq = 0;
    let mut counter = 0;
    // SAFETY: out parameters point to live local integers.
    unsafe {
        QueryPerformanceFrequency(&mut freq)?;
        QueryPerformanceCounter(&mut counter)?;
    }
    ensure!(freq > 0, "Invalid system clock");
    Ok((i128::from(counter) * i128::from(SECOND) / i128::from(freq)) as i64)
}

fn frames(time: i64) -> i64 {
    (i128::from(time) * i128::from(RATE) / i128::from(SECOND)) as i64
}

const CAPACITY: usize = RATE as usize / 2;
struct Buffer {
    stereo: Vec<[f32; 2]>,
    cursor: i64,
    tail: i64,
    received: bool,
    packets: u64,
    gaps: u32,
    missing: u64,
    gap_end: Option<i64>,
}

impl Buffer {
    fn empty() -> Self {
        Self {
            stereo: vec![[0.0; 2]; CAPACITY],
            cursor: 0,
            tail: 0,
            received: false,
            packets: 0,
            gaps: 0,
            missing: 0,
            gap_end: None,
        }
    }

    // Merge consecutive blocks in a single outage. The final packet timestamp
    // can refine a partially counted outage without counting the overlap twice.
    fn gap(&mut self, from: i64, to: i64) {
        let start = from.max(self.gap_end.unwrap_or(0));
        if to <= start {
            return;
        }
        if self.gap_end.is_none_or(|end| end < start) {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.missing += (to - start) as u64;
        self.gap_end = Some(to);
    }

    fn put(&mut self, mut pos: i64, len: usize, pcm: Option<&[u8]>, continuous: bool) {
        // Device timestamps can jitter by a few samples between adjacent
        // packets. Retain packet continuity up to 2 ms, then resynchronise.
        if (pos - self.tail).abs() <= i64::from(RATE / 500) {
            pos = self.tail;
        }
        // Loopback can legitimately stop sending packets while an app is
        // silent. Count timestamp holes there only on a reported discontinuity.
        if continuous && self.received {
            self.gap(self.tail, pos);
        }
        self.received = true;
        self.packets += 1;
        let end = pos + len as i64;
        for i in pos.max(self.cursor)..end.min(self.cursor + CAPACITY as i64) {
            let offset = (i - pos) as usize * 8;
            self.stereo[i as usize % CAPACITY] = if let Some(b) = pcm {
                let to_float =
                    |ix: usize| f32::from_le_bytes([b[ix], b[ix + 1], b[ix + 2], b[ix + 3]]);
                [to_float(offset), to_float(offset + 4)]
            } else {
                [0.0; 2]
            };
        }
        self.tail = end;
    }

    fn take(&mut self, out: &mut AudioBlock) {
        for pair in out.chunks_exact_mut(2) {
            let cell = &mut self.stereo[self.cursor as usize % CAPACITY];
            pair.copy_from_slice(cell);
            *cell = [0.; 2];
            self.cursor += 1;
        }
    }

    fn reset(&mut self, cursor: i64) {
        self.stereo.fill([0.; 2]);
        self.cursor = cursor;
        self.tail = cursor;
        self.received = false;
        self.gap_end = None;
    }
}

fn stereo() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

struct Stream {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    active: bool,
}

impl Stream {
    fn new(client: IAudioClient) -> Result<Self> {
        // SAFETY: the capture interface is created and released on the same
        // recording thread, including after a background reactivation.
        let capture = unsafe { client.GetService::<IAudioCaptureClient>()? };
        Ok(Self {
            capture,
            client,
            active: false,
        })
    }

    fn start(&mut self) -> Result<()> {
        // SAFETY: accessed exclusively on the media thread.
        unsafe {
            self.client.Start()?;
        }
        self.active = true;
        Ok(())
    }

    fn pause(&mut self) -> Result<()> {
        if self.active {
            // SAFETY: no WASAPI buffers are held when pausing.
            unsafe {
                self.client.Stop()?;
                self.client.Reset()?;
            }
            self.active = false;
        }
        Ok(())
    }

    fn poll(&mut self, buffer: &mut Buffer, microphone: bool, epoch: i64, now: i64) -> Result<()> {
        // SAFETY: the shared PCM format has eight bytes per frame. Data is
        // read only until ReleaseBuffer, on the same thread that acquired it.
        unsafe {
            for _ in 0..64 {
                if self.capture.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut ptr = std::ptr::null_mut();
                let (mut count, mut flags, mut qpc) = (0, 0, 0);
                self.capture
                    .GetBuffer(&mut ptr, &mut count, &mut flags, None, Some(&mut qpc))?;
                if count == 0 {
                    return Ok(());
                }
                if count > RATE {
                    self.capture.ReleaseBuffer(count)?;
                    bail!("Unexpected audio buffer length");
                }
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let invalid = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
                let pos = if invalid || qpc == 0 || (qpc as i64).abs_diff(now) > SECOND as u64 {
                    frames(now - epoch) - i64::from(count)
                } else {
                    frames(qpc as i64 - epoch)
                };
                let bytes = if silent || ptr.is_null() {
                    None
                } else {
                    Some(std::slice::from_raw_parts(ptr, count as usize * 8))
                };
                let discontinuity = flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0;
                buffer.put(pos, count as usize, bytes, microphone || discontinuity);
                self.capture.ReleaseBuffer(count)?;
            }
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: no buffers are outstanding and this owns the last capture session.
            unsafe {
                let _ = self.client.Stop();
            }
        }
    }
}

// The ring and its cursor outlive every WASAPI client in the slot. Disconnecting
// a channel must never compact the mixer or move the other inputs in time.
struct Track<T> {
    target: Target,
    stream: Option<T>,
    buffer: Buffer,
    retry: Retry,
    last_packet: Option<i64>,
}

impl<T> Track<T> {
    fn new(target: Target, stream: Option<T>) -> Self {
        Self {
            target,
            stream,
            buffer: Buffer::empty(),
            retry: Retry::default(),
            last_packet: None,
        }
    }

    fn fail(&mut self, issue: Issue, now: i64) {
        self.stream = None;
        self.last_packet = None;
        if matches!(issue, Issue::Denied | Issue::Ended) {
            // Permission may have been revoked or an exclusion mix changed
            // during this poll. Discard every still-buffered frame.
            self.buffer.reset(self.buffer.cursor);
        }
        self.retry.failed(issue, now);
    }

    fn take<'a>(&mut self, block: &'a mut AudioBlock) -> Option<&'a AudioBlock> {
        let start = self.buffer.cursor;
        self.buffer.take(block);
        if self.retry.issue.is_some() {
            let from = if self.target.microphone() {
                self.buffer.tail
            } else {
                // Idle loopback intervals before a fault are normal.
                start.max(self.buffer.tail)
            };
            self.buffer.gap(from, self.buffer.cursor);
            if start >= self.buffer.tail {
                return None;
            }
        }
        Some(block)
    }

    fn stats(&self, running: bool, meter: (bool, bool)) -> InputStats {
        let microphone = self.target.microphone();
        let healthy_mic = microphone && running && self.retry.issue.is_none();
        InputStats {
            microphone,
            packets: self.buffer.packets,
            gaps: self.buffer.gaps,
            gap_ms: self.buffer.missing / u64::from(RATE / 1000),
            reconnects: self.retry.reconnects,
            issue: self.retry.issue,
            retrying: running && self.retry.issue.is_some_and(Issue::retryable),
            clipping: healthy_mic && meter.0,
            silent: healthy_mic && meter.1,
        }
    }
}

impl Track<Stream> {
    fn open(target: Target) -> Result<Self> {
        match target.prepare().and_then(Stream::new) {
            Ok(stream) => Ok(Self::new(target, Some(stream))),
            Err(error) => {
                // A missing default with no known ID, an invalid selection or a
                // denied initial permission is still a startup error.
                let Some(issue) = Issue::transient(&error) else {
                    return Err(error);
                };
                let mut track = Self::new(target, None);
                track.fail(issue, timestamp()?);
                Ok(track)
            }
        }
    }

    fn reconnect(retry: &mut Retry, target: &mut Target, peers: &[u32]) -> Result<Option<Stream>> {
        let Some(client) = retry.poll(target, peers)? else {
            return Ok(None);
        };
        let mut stream = Stream::new(client)?;
        ensure!(target.alive(), "Audio application exited");
        stream.start()?;
        Ok(Some(stream))
    }
}

impl<T> Track<T> {
    fn poll(
        &mut self,
        now: i64,
        reopen: impl FnOnce(&mut Retry, &mut Target) -> Result<Option<T>>,
        read: impl FnOnce(&mut T, &mut Buffer, bool) -> Result<()>,
    ) -> Result<()> {
        if self.retry.issue.is_some_and(|issue| !issue.retryable()) {
            return Ok(());
        }
        if !self.target.alive() && (self.stream.is_some() || self.retry.restart.is_none()) {
            self.fail(Issue::Ended, now);
            return Ok(());
        }
        let microphone = self.target.microphone();
        if self.stream.is_none() {
            if !self.retry.ready(now) {
                return Ok(());
            }
            let Some(stream) = reopen(&mut self.retry, &mut self.target)? else {
                return Ok(());
            };
            self.stream = Some(stream);
            if microphone {
                // The very first packet after a busy startup also closes the
                // gap between the last silent block and its own timestamp.
                self.buffer.received = true;
            } else {
                // Idle applications can deliver zero packets indefinitely.
                self.retry.restored();
                self.buffer.received = false;
            }
        }
        let packets = self.buffer.packets;
        if let Some(stream) = &mut self.stream {
            let result = read(stream, &mut self.buffer, microphone);
            if !self.target.alive() {
                self.fail(Issue::Ended, now);
                return Ok(());
            }
            result?;
        }
        if microphone {
            if self.buffer.packets != packets {
                self.last_packet = Some(now);
                self.retry.restored();
            } else if now.saturating_sub(*self.last_packet.get_or_insert(now)) >= 2 * SECOND {
                self.fail(Issue::Stalled, now);
            }
        }
        Ok(())
    }
}

fn suspend_inputs<T>(
    tracks: &mut [Track<T>],
    now: i64,
    mut stop: impl FnMut(&mut T) -> Result<()>,
) {
    for track in tracks {
        track.retry.cancel_restart();
        if let Some(stream) = &mut track.stream {
            if let Err(error) = stop(stream) {
                track.fail(Issue::during_capture(&error), now);
            }
        }
    }
}

fn resume_inputs<T>(
    tracks: &mut [Track<T>],
    cursor: i64,
    now: i64,
    mut start: impl FnMut(&mut T) -> Result<()>,
    stop: impl FnMut(&mut T) -> Result<()>,
) -> Result<()> {
    for track in tracks.iter_mut() {
        track.buffer.reset(cursor);
        track.last_packet = None;
        if !track.target.alive() && track.retry.issue != Some(Issue::Denied) {
            track.fail(Issue::Ended, now);
            continue;
        }
        let Some(stream) = &mut track.stream else {
            continue;
        };
        if let Err(error) = start(stream) {
            if let Some(issue) = Issue::transient(&error) {
                track.fail(issue, now);
            } else {
                suspend_inputs(tracks, now, stop);
                return Err(error);
            }
        }
    }
    Ok(())
}

pub struct Inputs {
    tracks: Vec<Track<Stream>>,
    blocks: Vec<Box<AudioBlock>>,
    epoch: i64,
    running: bool,
    lost: Vec<usize>,
    window_pid: Option<u32>,
}
impl Inputs {
    pub(crate) fn for_recording(
        sources: &[Source],
        window: Option<crate::capture::Target>,
    ) -> Result<Self> {
        let mut inputs = Self::open(sources)?;
        let split = sources
            .iter()
            .any(|s| matches!(s.endpoint, Endpoint::OtherApplications { .. }));
        for (track, source) in inputs.tracks.iter_mut().zip(sources) {
            if restart::allowed(source, window, split) {
                track.retry.restart = restart::Image::capture(&track.target).ok();
            }
        }
        // Two selected instances of one program must never exchange tracks.
        for index in 0..inputs.tracks.len() {
            if let Some(image) = inputs.tracks[index].retry.restart.clone() {
                if inputs
                    .tracks
                    .iter()
                    .filter(|t| t.retry.restart.as_ref() == Some(&image))
                    .count()
                    > 1
                {
                    for t in &mut inputs.tracks {
                        if t.retry.restart.as_ref() == Some(&image) {
                            t.retry.restart = None;
                        }
                    }
                }
            }
        }
        inputs.bind_window(window);
        Ok(inputs)
    }

    pub(crate) fn bind_window(&mut self, window: Option<crate::capture::Target>) {
        self.window_pid = match window {
            Some(crate::capture::Target::Window { pid, .. }) => Some(pid),
            _ => None,
        };
        for track in &mut self.tracks {
            track.retry.cancel_restart();
            if self.window_pid.is_some() && self.window_pid == track.target.pid() {
                track.retry.restart = None;
            }
        }
    }
    pub fn open(sources: &[Source]) -> Result<Self> {
        validate(sources)?;
        let mut opened = vec![];
        let mut tracks = Vec::with_capacity(sources.len());
        // Pin every target before the first potentially slow activation.
        let targets = sources
            .iter()
            .map(|source| Target::pin(source, &mut opened))
            .collect::<Result<Vec<_>>>()?;
        for (i, target) in targets.into_iter().enumerate() {
            let track = Track::open(target).with_context(|| format!("Audio input {}", i + 1))?;
            tracks.push(track);
        }
        let blocks = (0..sources.len())
            .map(|_| Box::new([0.; crate::audio::BLOCK]))
            .collect();
        let mut inputs = Self {
            tracks,
            blocks,
            epoch: 0,
            running: false,
            lost: Vec::with_capacity(sources.len()),
            window_pid: None,
        };
        inputs.refresh_lost();
        Ok(inputs)
    }
    pub fn start(&mut self, epoch: i64, cursor: u64) -> Result<()> {
        self.resume(epoch, cursor)
    }
    pub fn pause(&mut self) -> Result<()> {
        let count = self.lost.len();
        self.suspend();
        ensure!(
            count == self.lost.len(),
            "Audio input disconnected while pausing"
        );
        Ok(())
    }
    pub(crate) fn suspend(&mut self) {
        self.running = false;
        suspend_inputs(
            &mut self.tracks,
            timestamp().unwrap_or(self.epoch),
            Stream::pause,
        );
        self.refresh_lost();
    }
    pub(crate) fn resume(&mut self, epoch: i64, cursor: u64) -> Result<()> {
        self.epoch = epoch;
        let result = resume_inputs(
            &mut self.tracks,
            cursor as i64,
            timestamp()?,
            Stream::start,
            Stream::pause,
        );
        self.running = result.is_ok();
        self.refresh_lost();
        result
    }
    pub fn poll(&mut self, now: i64) {
        if !self.running {
            return;
        }
        // Serialize process rebindings so the worker checks every new tree
        // against the committed choices. Ordinary device retries are independent.
        let mut owner = self.tracks.iter().position(|t| t.retry.restarting());
        let mut pids = [None; MAX_INPUTS];
        for (pid, track) in pids.iter_mut().zip(&self.tracks) {
            *pid = track.target.pid();
        }
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let reopen = |retry: &mut Retry, target: &mut Target| {
                if retry.restart.is_none() {
                    return Track::reconnect(retry, target, &[]);
                }
                if *owner.get_or_insert(index) != index {
                    return Ok(None);
                }
                let mut peers = Vec::new();
                for (i, pid) in pids.iter().copied().enumerate() {
                    if i != index {
                        peers.extend(pid);
                    }
                }
                if let Some(pid) = self.window_pid.filter(|pid| !peers.contains(pid)) {
                    peers.push(pid);
                }
                Track::reconnect(retry, target, &peers)
            };
            if let Err(error) = track.poll(now, reopen, |stream, buffer, mic| {
                stream.poll(buffer, mic, self.epoch, now)
            }) {
                track.fail(Issue::during_capture(&error), now);
            }
        }
        self.refresh_lost();
    }
    fn refresh_lost(&mut self) {
        self.lost.clear();
        self.lost.extend(
            self.tracks
                .iter()
                .enumerate()
                .filter_map(|(index, track)| track.retry.issue.map(|_| index)),
        );
    }
    pub fn lost(&self) -> &[usize] {
        &self.lost
    }
    pub fn stats(&self, mixer: &crate::audio::Mixer) -> Vec<InputStats> {
        self.tracks
            .iter()
            .enumerate()
            .map(|(i, track)| track.stats(self.running, mixer.mic_status(i)))
            .collect()
    }
    pub fn packets(&self, index: usize) -> u64 {
        self.tracks
            .get(index)
            .map_or(0, |track| track.buffer.packets)
    }
    pub fn take(&mut self) -> Vec<Option<&AudioBlock>> {
        self.tracks
            .iter_mut()
            .zip(&mut self.blocks)
            .map(|(track, block)| track.take(block))
            .collect()
    }
}

#[cfg(test)]
mod tests;
