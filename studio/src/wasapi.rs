//! WASAPI shared-mode capture. Physical endpoints are pinned when started.
//! Per-process audio can never silently fall back to the whole desktop.
//! Each packet is placed against the same QPC epoch as video, including
//! intervals in which Windows delivers no loopback packets.
pub mod catalog;
pub mod monitor;
use crate::{
    audio::{AudioBlock, Strip, MAX_INPUTS},
    video::{RATE, SECOND},
};
use anyhow::{bail, ensure, Context, Result};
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
fn process_tree() -> Result<std::collections::BTreeMap<u32, u32>> {
    let mut list = std::collections::BTreeMap::new();
    // SAFETY: the snapshot is used only while valid and closed exactly once.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                list.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        CloseHandle(snap)?;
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
    let tree = process_tree()?;
    for &pid in &apps {
        ensure!(
            pid > 4 && tree.contains_key(&pid),
            "Audio application unavailable"
        );
        let mut current = pid;
        for _ in 0..tree.len().min(128) {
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
}

impl Buffer {
    fn empty() -> Self {
        Self {
            stereo: vec![[0.0; 2]; CAPACITY],
            cursor: 0,
            tail: 0,
        }
    }

    fn put(&mut self, mut pos: i64, len: usize, pcm: Option<&[u8]>) {
        // Device timestamps can jitter by a few samples between adjacent
        // packets. Retain packet continuity up to 2 ms, then resynchronise.
        if (pos - self.tail).abs() <= i64::from(RATE / 500) {
            pos = self.tail;
        }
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
    buffer: Buffer,
    active: bool,
    packets: u64,
}

impl Stream {
    fn open(source: &Source, opened: &mut Vec<String>) -> Result<Self> {
        let (client, loopback) = match &source.endpoint {
            Endpoint::Application { pid } => (process_client(*pid, false)?, true),
            Endpoint::OtherApplications { exclude_pid } => {
                (process_client(*exclude_pid, true)?, true)
            }
            Endpoint::Output { id } | Endpoint::Input { id } => {
                let loopback = matches!(source.endpoint, Endpoint::Output { .. });
                let device = physical(id.as_deref(), if loopback { eRender } else { eCapture })?;
                let id = endpoint_id(&device)?;
                ensure!(
                    !opened.contains(&id),
                    "Audio device already in use by another track"
                );
                opened.push(id);
                // SAFETY: request the system audio client for this exact device.
                (
                    unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None)? },
                    loopback,
                )
            }
        };
        let format = stereo();
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if loopback {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // SAFETY: only shared-mode 48 kHz stereo PCM is requested. Windows
        // performs any endpoint conversion. No data is read before Start.
        let capture = unsafe {
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    SECOND / 5,
                    0,
                    &format,
                    None,
                )
                .context("Cannot start 48 kHz shared audio on this source")?;
            client.GetService::<IAudioCaptureClient>()?
        };
        Ok(Self {
            capture,
            client,
            buffer: Buffer::empty(),
            active: false,
            packets: 0,
        })
    }

    fn start(&mut self, cursor: i64) -> Result<()> {
        self.buffer.reset(cursor);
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

    fn poll(&mut self, epoch: i64, now: i64) -> Result<()> {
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
                self.buffer.put(pos, count as usize, bytes);
                self.capture.ReleaseBuffer(count)?;
                self.packets += 1;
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

// Keep stable mixer indices. Dropping a failed stream also stops a client
// whose pause failed. Other channels still need to complete the operation.
fn visit_inputs<T>(
    streams: &mut [Option<T>],
    lost: &mut Vec<usize>,
    mut visit: impl FnMut(&mut T) -> Result<()>,
) {
    for (index, input) in streams.iter_mut().enumerate() {
        if input.as_mut().is_some_and(|s| visit(s).is_err()) {
            *input = None;
            lost.push(index);
        }
    }
}

#[test]
fn disconnected_channel_does_not_skip_later_inputs_or_return() {
    let mut streams = [Some(1), Some(2), Some(3)];
    let mut lost = vec![];
    for _ in 0..2 {
        visit_inputs(&mut streams, &mut lost, |s| {
            ensure!(*s != 2, "Unplugged");
            *s += 10;
            Ok(())
        });
    }
    assert_eq!(streams, [Some(21), None, Some(23)]);
    assert_eq!(lost, [1]);
}

fn resume_inputs<T>(
    streams: &mut [Option<T>],
    lost: &mut Vec<usize>,
    mut start: impl FnMut(&mut T) -> Result<()>,
    stop: impl FnMut(&mut T) -> Result<()>,
) -> Result<()> {
    for (index, slot) in streams.iter_mut().enumerate() {
        let Some(stream) = slot else { continue };
        if let Err(error) = start(stream) {
            if error
                .downcast_ref::<windows::core::Error>()
                .is_some_and(|e| {
                    matches!(
                        e.code(),
                        AUDCLNT_E_DEVICE_INVALIDATED | AUDCLNT_E_RESOURCES_INVALIDATED
                    )
                })
            {
                *slot = None;
                lost.push(index);
            } else {
                visit_inputs(streams, lost, stop);
                return Err(error);
            }
        }
    }
    Ok(())
}

#[test]
fn failed_resume_rolls_back_except_for_invalidated_devices() {
    let mut lost = vec![];
    for disconnected in [false, true] {
        let mut streams = [Some(0), Some(1), Some(2)];
        let result = resume_inputs(
            &mut streams,
            &mut lost,
            |i| {
                if *i == 1 {
                    if disconnected {
                        return Err(windows::core::Error::from_hresult(
                            AUDCLNT_E_DEVICE_INVALIDATED,
                        )
                        .into());
                    }
                    bail!("Other start failure");
                }
                *i += 10;
                Ok(())
            },
            |i| {
                *i %= 10;
                Ok(())
            },
        );
        if disconnected {
            assert!(result.is_ok());
            assert_eq!(streams, [Some(10), None, Some(12)]);
            assert_eq!(lost, [1]);
        } else {
            assert!(result.is_err());
            assert_eq!(streams, [Some(0), Some(1), Some(2)]);
            assert!(lost.is_empty());
        }
    }
}

pub struct Inputs {
    streams: Vec<Option<Stream>>,
    blocks: Vec<Box<AudioBlock>>,
    epoch: i64,
    lost: Vec<usize>,
}
impl Inputs {
    pub fn open(sources: &[Source]) -> Result<Self> {
        validate(sources)?;
        let mut opened = vec![];
        let mut streams = Vec::new();
        for (i, s) in sources.iter().enumerate() {
            let stream =
                Stream::open(s, &mut opened).with_context(|| format!("Audio input {}", i + 1))?;
            streams.push(Some(stream));
        }
        let blocks = (0..sources.len())
            .map(|_| Box::new([0.; crate::audio::BLOCK]))
            .collect();
        Ok(Self {
            streams,
            blocks,
            epoch: 0,
            lost: vec![],
        })
    }
    pub fn start(&mut self, epoch: i64, cursor: u64) -> Result<()> {
        self.epoch = epoch;
        for stream in self.streams.iter_mut().flatten() {
            if let Err(error) = stream.start(cursor as i64) {
                self.suspend();
                return Err(error);
            }
        }
        Ok(())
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
        visit_inputs(&mut self.streams, &mut self.lost, Stream::pause);
    }
    pub(crate) fn resume(&mut self, epoch: i64, cursor: u64) -> Result<()> {
        self.epoch = epoch;
        resume_inputs(
            &mut self.streams,
            &mut self.lost,
            |s| s.start(cursor as i64),
            Stream::pause,
        )
    }
    pub fn poll(&mut self, now: i64) {
        visit_inputs(&mut self.streams, &mut self.lost, |s| {
            s.poll(self.epoch, now)
        });
    }
    pub fn lost(&self) -> &[usize] {
        &self.lost
    }
    pub fn packets(&self, index: usize) -> u64 {
        self.streams
            .get(index)
            .and_then(Option::as_ref)
            .map_or(0, |s| s.packets)
    }
    pub fn take(&mut self) -> Vec<Option<&AudioBlock>> {
        self.streams
            .iter_mut()
            .zip(&mut self.blocks)
            .map(|(stream, block)| {
                stream.as_mut().map(|s| {
                    s.buffer.take(block);
                    &**block
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipped_packets_and_gaps_are_silent() {
        let mut b = Buffer::empty();
        let mut out = [0.0; crate::audio::BLOCK];
        let stereo = [0.5f32.to_le_bytes(), (-1f32).to_le_bytes()]
            .concat()
            .repeat(500);
        b.put(-250, 500, Some(&stereo));
        b.put(400, 100, Some(&stereo));
        b.take(&mut out);
        assert_eq!(&out[498..502], &[0.5, -1., 0., 0.]);
        assert_eq!(&out[798..802], &[0., 0., 0.5, -1.]);
        assert_eq!(&out[1000..], &[0.0; 1048]);
        for _ in 0..28 {
            b.take(&mut out);
            assert_eq!(out, [0.0; crate::audio::BLOCK]);
        }
    }
    #[test]
    fn never_duplicate_application_audio() {
        let pid = std::process::id();
        let game = Source::new("Game", Endpoint::Application { pid });
        let system = Source::new("Speakers", Endpoint::Output { id: None });
        let other = Source::new("Other", Endpoint::OtherApplications { exclude_pid: pid });
        assert!(validate(&[game.clone(), game.clone()]).is_err());
        assert!(validate(&[game.clone(), system]).is_err());
        assert!(validate(&[game, other]).is_ok());
    }
}
