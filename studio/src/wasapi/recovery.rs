//! One pinned target and at most one pending activation per mixer slot.
//! Only the recording thread can start a client or obtain its capture service.
use super::*;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
    thread,
};
use windows::{core::AgileReference, Win32::System::Threading::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    Busy,
    Unavailable,
    Denied,
    Ended,
    Stalled,
}

impl Issue {
    pub(super) fn transient(error: &anyhow::Error) -> Option<Self> {
        let code = error.downcast_ref::<windows::core::Error>()?.code();
        match code {
            AUDCLNT_E_DEVICE_IN_USE
            | AUDCLNT_E_ENGINE_FORMAT_LOCKED
            | AUDCLNT_E_ENGINE_PERIODICITY_LOCKED => Some(Self::Busy),
            AUDCLNT_E_DEVICE_INVALIDATED
            | AUDCLNT_E_RESOURCES_INVALIDATED
            | AUDCLNT_E_SERVICE_NOT_RUNNING
            | AUDCLNT_E_ENDPOINT_CREATE_FAILED
            | AUDCLNT_E_BUFFER_ERROR => Some(Self::Unavailable),
            _ => None,
        }
    }

    pub(super) fn during_capture(error: &anyhow::Error) -> Self {
        if error
            .downcast_ref::<windows::core::Error>()
            .is_some_and(|e| e.code() == E_ACCESSDENIED)
        {
            Self::Denied
        } else {
            Self::transient(error).unwrap_or(Self::Unavailable)
        }
    }

    pub(super) fn retryable(self) -> bool {
        !matches!(self, Self::Denied | Self::Ended)
    }
}

/// Never put endpoint IDs, PIDs, file names or HRESULT text into telemetry.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InputStats {
    pub microphone: bool,
    pub packets: u64,
    pub gaps: u32,
    pub gap_ms: u64,
    pub reconnects: u32,
    pub issue: Option<Issue>,
    pub retrying: bool,
    pub clipping: bool,
    pub silent: bool,
}

#[derive(Clone)]
pub(super) enum Target {
    Device {
        id: String,
        loopback: bool,
    },
    Process {
        pid: u32,
        exclude: bool,
        handle: Arc<OwnedHandle>,
    },
}

impl Target {
    pub(super) fn pid(&self) -> Option<u32> {
        match self {
            Self::Process { pid, .. } => Some(*pid),
            Self::Device { .. } => None,
        }
    }
    pub(super) fn pin(source: &Source, opened: &mut Vec<String>) -> Result<Self> {
        match &source.endpoint {
            Endpoint::Output { id } | Endpoint::Input { id } => {
                let loopback = matches!(source.endpoint, Endpoint::Output { .. });
                let device = physical(id.as_deref(), if loopback { eRender } else { eCapture })?;
                let id = endpoint_id(&device)?;
                ensure!(
                    !opened.contains(&id),
                    "Audio device already in use by another track"
                );
                opened.push(id.clone());
                Ok(Self::Device { id, loopback })
            }
            Endpoint::Application { pid } | Endpoint::OtherApplications { exclude_pid: pid } => {
                // SAFETY: OpenProcess returns a new, non-inheritable handle.
                // Keep it for zero-time liveness checks even if the PID is reused.
                let handle = unsafe {
                    let handle = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                        false,
                        *pid,
                    )?;
                    OwnedHandle::from_raw_handle(handle.0)
                };
                if let Some(expected) = source.created {
                    let mut created = FILETIME::default();
                    // SAFETY: the owned process handle and four distinct output
                    // values remain live for the duration of this call.
                    unsafe {
                        GetProcessTimes(
                            HANDLE(handle.as_raw_handle()),
                            &mut created,
                            &mut FILETIME::default(),
                            &mut FILETIME::default(),
                            &mut FILETIME::default(),
                        )?;
                    }
                    let stamp =
                        u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
                    ensure!(
                        stamp == expected,
                        "Audio application changed. Select it again."
                    );
                }
                Ok(Self::Process {
                    pid: *pid,
                    exclude: matches!(source.endpoint, Endpoint::OtherApplications { .. }),
                    handle: Arc::new(handle),
                })
            }
        }
    }

    pub(super) fn alive(&self) -> bool {
        match self {
            Self::Device { .. } => true,
            Self::Process { handle, .. } => {
                // SAFETY: this handle is owned for the duration of the wait.
                // A failed check also stops both include and exclude captures.
                unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0) == WAIT_TIMEOUT }
            }
        }
    }

    pub(super) fn microphone(&self) -> bool {
        matches!(
            self,
            Self::Device {
                loopback: false,
                ..
            }
        )
    }

    pub(super) fn prepare(&self) -> Result<IAudioClient> {
        ensure!(self.alive(), "Audio application exited");
        let client = match self {
            Self::Process { pid, exclude, .. } => process_client(*pid, *exclude)?,
            Self::Device { id, loopback } => {
                let device = physical(Some(id), if *loopback { eRender } else { eCapture })?;
                // SAFETY: only the pinned device and original direction can be opened.
                unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None)? }
            }
        };
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if !self.microphone() {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // SAFETY: configure a shared 48 kHz float stream. This never starts
        // capture, including when a late result outlives its recording.
        unsafe {
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    SECOND / 5,
                    0,
                    &stereo(),
                    None,
                )
                .context("Cannot start 48 kHz shared audio on this source")?;
        }
        ensure!(self.alive(), "Audio application exited");
        Ok(client)
    }
}

type Activation = Result<(Target, AgileReference<IAudioClient>)>;

#[derive(Default)]
pub(super) struct Retry {
    pub(super) restart: Option<restart::Image>,
    pub(super) issue: Option<Issue>,
    pub(super) reconnects: u32,
    delay: i64,
    due: i64,
    pending: Option<mpsc::Receiver<Activation>>,
}

impl Retry {
    pub(super) fn cancel_restart(&mut self) {
        if self.restart.is_some() {
            self.pending = None;
        }
    }

    pub(super) fn restarting(&self) -> bool {
        self.restart.is_some() && self.pending.is_some()
    }

    pub(super) fn failed(&mut self, issue: Issue, now: i64) {
        let issue = if issue == Issue::Ended && self.restart.is_some() {
            self.pending = None;
            Issue::Unavailable
        } else {
            issue
        };
        self.issue = Some(issue);
        self.delay = (self.delay * 2).clamp(SECOND / 4, 8 * SECOND);
        self.due = now.saturating_add(self.delay);
        if !issue.retryable() {
            self.pending = None;
        }
    }

    pub(super) fn restored(&mut self) {
        if self.issue.take().is_some() {
            self.reconnects = self.reconnects.saturating_add(1);
        }
        self.delay = 0;
    }

    pub(super) fn ready(&self, now: i64) -> bool {
        now >= self.due && self.issue.is_some_and(Issue::retryable)
    }

    pub(super) fn poll(
        &mut self,
        target: &mut Target,
        peers: &[u32],
    ) -> Result<Option<IAudioClient>> {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                other => other,
            };
            self.pending = None;
            let (next, client) = result.context("Audio activation interrupted")??;
            ensure!(next.alive(), "Audio application exited");
            let client = client.resolve()?;
            *target = next;
            return Ok(Some(client));
        }
        // Windows process-loopback activation can take seconds. Never wait for
        // it in Recorder::step or move an IAudioCaptureClient across threads.
        let target = target.clone();
        let image = self.restart.clone();
        let peers = peers.to_vec();
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("silune-audio-reconnect".into())
            .spawn(move || {
                // SAFETY: this dedicated thread owns exactly one COM initialization.
                if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() } {
                    let _ = tx.try_send(Err(e.into()));
                    return;
                }
                let result: Activation = (|| {
                    if let Some(image) = image.filter(|_| !target.alive()) {
                        let next = image.replacement(&target, &peers)?;
                        let client = next.prepare()?;
                        // Process activation is asynchronous. A second matching
                        // instance may have appeared while Windows was busy.
                        let checked = image.replacement(&target, &peers)?;
                        ensure!(
                            checked.pid() == next.pid() && next.alive(),
                            "Application changed"
                        );
                        Ok((next, AgileReference::new(&client)?))
                    } else {
                        let client = target.prepare()?;
                        Ok((target, AgileReference::new(&client)?))
                    }
                })();
                let _ = tx.try_send(result);
                // SAFETY: all thread-local COM objects have been released. Only an
                // agile reference may remain in the one-shot channel.
                unsafe { CoUninitialize() };
            })?;
        self.pending = Some(rx);
        Ok(None)
    }
}
