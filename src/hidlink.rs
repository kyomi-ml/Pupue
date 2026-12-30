//! RawHID link to the board — port of `core/hidlink.py`.
//!
//! [RawHidLink] talks to the vendor-defined (0xFFC0) RawHID collection of the
//! configured VID/PID over the [win_hid] backend. It reproduces the Python
//! state machine: non-raising connect/try_connect, a throttled auto-reconnect
//! after wire failures, the PING/PONG handshake with key/protocol checks, the
//! non-blocking `poll_stats` state machine (with late-reply and timeout
//! accounting), synchronous `read_stats`, selftest/diag sampling and all
//! board-side trigger commands.
//!
//! Every public method takes `&self`; the device handle, protocol codec and
//! pending-request state live behind one mutex, so a click and a stats poll
//! can never interleave their frames (the same guarantee the Python RLock
//! gave). `RawHidLink` is `Send + Sync` and can be shared by reference.
//!
//! Unit tests use a fake [HidBackend] and a fake clock; real controller
//! hardware is not required (and was not available on the build machine).

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::codec::{self, Codec, DiagFrame, SelfTestInfo, StatsFrame};
use crate::config::Config;
use crate::win_hid::{self, HidBackend, HidDeviceInfo, HidIo};

/// Alias used by callers that talk about HID interfaces (diagnostics).
pub type HidInterface = HidDeviceInfo;

/// A failing automatic reconnect attempt is not retried more often than this,
/// so a missing board cannot turn clicks into an enumerate storm.
pub const RECONNECT_BACKOFF_S: f64 = 0.5;

/// hidapi `write()` should report the report-ID byte plus the 64-byte payload.
/// Some backends return only the payload length; both are accepted. Anything
/// lower means the report was truncated and is treated as a failure.
pub const EXPECTED_WRITE_LEN: usize = 65;
pub const MIN_WRITE_LEN: usize = 64;

/// How long a non-blocking stats request may stay outstanding.
const POLL_WINDOW_S: f64 = 0.1;
/// Frame size exchanged with the board.
const REPORT_SIZE: usize = 64;

type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

fn default_clock() -> Clock {
    let start = Instant::now();
    Arc::new(move || start.elapsed().as_secs_f64())
}

fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Errors from direct wire calls (the best-effort command wrappers return
/// `bool` and record the failure in [`RawHidLink::last_error`] instead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// No device handle is open.
    NotConnected,
    /// The backend accepted fewer bytes than a full 64-byte report.
    ShortWrite(usize),
    /// Backend I/O error message.
    Hid(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotConnected => write!(f, "device not connected"),
            LinkError::ShortWrite(n) => write!(f, "short RawHID write ({n} bytes)"),
            LinkError::Hid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for LinkError {}

/// Stable description of the opened HID interface (mirrors the Python
/// `identity` dict: path, serial, product, manufacturer, interface).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Identity {
    pub path: Option<String>,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub manufacturer: Option<String>,
    pub interface: Option<i32>,
}

/// Result of the PING/PONG handshake.
///
/// `error` is empty on success. `build` is the 16-bit firmware build
/// fingerprint widened to `u32`; compare it with `cfg.expected_build() as u32`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Handshake {
    pub ok: bool,
    pub proto: Option<u8>,
    pub firmware: Option<u8>,
    pub key_match: Option<bool>,
    pub build: Option<u32>,
    pub capabilities: u32,
    pub board_id: Option<String>,
    pub identity: Identity,
    pub error: String,
}

impl Handshake {
    /// Python-compatible dictionary (`error` is an empty string when ok).
    pub fn to_json(&self) -> Value {
        json!({
            "ok": self.ok,
            "proto": self.proto,
            "firmware": self.firmware,
            "key_match": self.key_match,
            "build": self.build,
            "capabilities": self.capabilities,
            "board_id": self.board_id,
            "identity": self.identity,
            "error": self.error,
        })
    }
}

/// A parsed status reply plus the timing metadata `poll_stats` attaches.
///
/// `Deref<Target = codec::StatsFrame>` exposes every parsed field directly
/// (`stats.trigger_on`, `stats.state`, `stats.usb_host_ready`, ...).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub frame: StatsFrame,
    /// True when the reply arrived at or after the 100 ms poll window closed.
    pub late: bool,
    /// Host-observed round trip in milliseconds.
    pub roundtrip_ms: f64,
    /// Time since the previous status-check timestamp in milliseconds.
    pub poll_delay_ms: f64,
}

impl Deref for Stats {
    type Target = StatsFrame;
    fn deref(&self) -> &StatsFrame {
        &self.frame
    }
}

impl Stats {
    /// Borrow the underlying parsed frame.
    pub fn as_frame(&self) -> &StatsFrame {
        &self.frame
    }
    /// Consume the wrapper and return the parsed frame.
    pub fn into_frame(self) -> StatsFrame {
        self.frame
    }
    /// Python-compatible dictionary (all `parse_stats_frame` keys plus
    /// `late`, `roundtrip_ms`, `poll_delay_ms`).
    pub fn to_json(&self) -> Value {
        stats_to_json(self)
    }
}

/// Complete board-side trigger policy pushed with CMD_SET_GATE.
///
/// The field names and defaults match `Codec::set_gate` / Python's `set_gate`.
/// `pause_pct` is the share of hold-mode repeats the board skips on its own
/// draw; pass 0 in edge mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatePolicy {
    pub gate_button: String,
    pub hold_mode: bool,
    pub dry_run: bool,
    pub gate_required: bool,
    pub arm: bool,
    pub interval_ms: i64,
    pub jitter_ms: i64,
    pub max_per_sec: i64,
    pub ttl_ms: i64,
    pub pin_len: i64,
    pub pause_pct: i64,
}

impl Default for GatePolicy {
    fn default() -> Self {
        Self {
            gate_button: "xbutton2".to_string(),
            hold_mode: false,
            dry_run: false,
            gate_required: true,
            arm: false,
            interval_ms: 150,
            jitter_ms: 20,
            max_per_sec: 12,
            ttl_ms: 400,
            pin_len: 0,
            pause_pct: 0,
        }
    }
}

/// HID interface of the configured vendor with a different PID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OtherCandidate {
    pub vid: u16,
    pub pid: u16,
    pub product: Option<String>,
    pub usage_pages: Vec<u16>,
}

/// Result of [`RawHidLink::diagnose`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct Diagnosis {
    pub vid: u16,
    pub pid: u16,
    pub interfaces: Vec<HidDeviceInfo>,
    pub vendor_present: bool,
    pub device_present: bool,
    pub other_pids: Vec<OtherCandidate>,
    pub driver_info: Vec<crate::winusb::DeviceInstance>,
    pub hint: String,
}

impl Diagnosis {
    /// Python-compatible dictionary for `--check-hid` style output.
    pub fn to_json(&self) -> Value {
        json!({
            "vid": self.vid,
            "pid": self.pid,
            "interfaces": self.interfaces.iter().map(HidDeviceInfo::to_json).collect::<Vec<_>>(),
            "vendor_present": self.vendor_present,
            "device_present": self.device_present,
            "other_pids": self.other_pids,
            "driver_info": self.driver_info,
            "hint": self.hint,
        })
    }
}

// ---------------------------------------------------------------------------
// JSON view helpers (Python dict parity for report/health consumers)
// ---------------------------------------------------------------------------

fn stats_to_json(stats: &Stats) -> Value {
    let f = &stats.frame;
    let mut value = json!({
        "proto": f.proto,
        "firmware": f.firmware,
        "clicks": f.clicks,
        "dropped": f.dropped,
        "mouse_len": f.mouse_len,
        "pinned_len": f.pinned_len,
        "last_delay_ms": f.last_delay_ms,
        "last_hold_ms": f.last_hold_ms,
        "trusted_mask": f.trusted_mask,
        "reports": f.reports,
        "state": f.state,
        "trigger_on": f.trigger_on,
        "color_present": f.color_present,
        "gate_held": f.gate_held,
        "hold_mode": f.hold_mode,
        "dry_run": f.dry_run,
        "gate_bit": f.gate_bit,
        "trigger_clicks": f.trigger_clicks,
        "trigger_blocked": f.trigger_blocked,
        "trigger_interval_ms": f.trigger_interval_ms,
        "trigger_cap": f.trigger_cap,
        "cmd_locked": f.cmd_locked,
        "nonce_xor": f.nonce_xor,
        "pause_pct": f.pause_pct,
        "late": stats.late,
        "roundtrip_ms": stats.roundtrip_ms,
        "poll_delay_ms": stats.poll_delay_ms,
    });
    let object = value.as_object_mut().expect("json object");
    if f.reset_flags.is_some() {
        for (key, v) in [
            ("reset_flags", json!(f.reset_flags)),
            ("usb_host_ready", json!(f.usb_host_ready)),
            ("usb_host_running", json!(f.usb_host_running)),
            ("mouse_ready", json!(f.mouse_ready)),
            ("usb_disconnects", json!(f.usb_disconnects)),
            ("mouse_disconnects", json!(f.mouse_disconnects)),
            ("physical_buttons", json!(f.physical_buttons)),
            ("physical_recent", json!(f.physical_recent)),
            ("last_wheel", json!(f.last_wheel)),
            ("wheel_events", json!(f.wheel_events)),
            ("buttons_seen", json!(f.buttons_seen)),
            ("eeprom_source", json!(f.eeprom_source)),
            ("eeprom_generation", json!(f.eeprom_generation)),
        ] {
            object.insert(key.to_string(), v);
        }
    }
    if f.host_timeouts.is_some() {
        for (key, v) in [
            ("flash_bytes", json!(f.flash_bytes)),
            ("static_ram_bytes", json!(f.static_ram_bytes)),
            ("min_free_ram_bytes", json!(f.min_free_ram_bytes)),
            ("malformed_reports", json!(f.malformed_reports)),
            ("host_timeouts", json!(f.host_timeouts)),
        ] {
            object.insert(key.to_string(), v);
        }
    }
    value
}

/// Python-compatible dictionary for a self-test reply (used by diagnostics).
pub fn selftest_to_json(info: &SelfTestInfo) -> Value {
    let mut value = json!({
        "proto": info.proto,
        "firmware": info.firmware,
        "flags": info.flags,
        "usb_ready": info.usb_ready,
        "eeprom_ok": info.eeprom_ok,
        "watchdog": info.watchdog,
        "rawhid": info.rawhid,
        "ee_magic": info.ee_magic,
        "ee_version": info.ee_version,
        "build": info.build,
    });
    let object = value.as_object_mut().expect("json object");
    if info.mouse_ready.is_some() {
        for (key, v) in [
            ("mouse_ready", json!(info.mouse_ready)),
            ("mouse_vid", json!(info.mouse_vid)),
            ("mouse_pid", json!(info.mouse_pid)),
            ("mouse_poll_ms", json!(info.mouse_poll_ms)),
            ("mouse_report_len", json!(info.mouse_report_len)),
            ("mouse_last_len", json!(info.mouse_last_len)),
            ("mouse_format", json!(info.mouse_format)),
        ] {
            object.insert(key.to_string(), v);
        }
    }
    if info.peak_stack_bytes.is_some() {
        object.insert("peak_stack_bytes".to_string(), json!(info.peak_stack_bytes));
    }
    if info.safe_boot.is_some() {
        for (key, v) in [
            ("safe_boot", json!(info.safe_boot)),
            ("eeprom_fault", json!(info.eeprom_fault)),
            ("host_recovery_pending", json!(info.host_recovery_pending)),
            ("crash_streak", json!(info.crash_streak)),
            ("recovery_attempts", json!(info.recovery_attempts)),
            ("journal_seq", json!(info.journal_seq)),
            ("policy_commits", json!(info.policy_commits)),
            ("fault_history", json!(info.fault_history)),
            ("quick_edges", json!(info.quick_edges)),
            ("long_holds", json!(info.long_holds)),
        ] {
            object.insert(key.to_string(), v);
        }
    }
    if info.manual_mouse_only.is_some() {
        for (key, v) in [
            ("manual_mouse_only", json!(info.manual_mouse_only)),
            ("descriptor_known", json!(info.descriptor_known)),
            ("descriptor_fallback", json!(info.descriptor_fallback)),
            ("last_poll_code", json!(info.last_poll_code)),
            ("poll_errors", json!(info.poll_errors)),
            ("learning_reports", json!(info.learning_reports)),
            ("other_reports", json!(info.other_reports)),
            ("policy_reports", json!(info.policy_reports)),
            ("usb_wakeups", json!(info.usb_wakeups)),
            ("movement_overflows", json!(info.movement_overflows)),
        ] {
            object.insert(key.to_string(), v);
        }
    }
    value
}

/// Python-compatible dictionary for one CMD_DIAG_DATA frame.
pub fn diag_to_json(frame: &DiagFrame) -> Value {
    json!({
        "proto": frame.proto,
        "firmware": frame.firmware,
        "index": frame.index,
        "total": frame.total,
        "length": frame.length,
        "count": frame.count,
        "forwarded": frame.forwarded,
        "filtered": frame.filtered,
        "first": frame.first,
        "last": frame.last,
        "reported": frame.reported,
    })
}

fn ok_len(n: usize) -> bool {
    n >= MIN_WRITE_LEN
}

fn raw_tag_ok(packet: &[u8]) -> bool {
    codec::raw_tag(packet) == Some(codec::PUBLIC_TAG)
}

// ---------------------------------------------------------------------------
// Link state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct MouseEpoch {
    usb_disconnects: u16,
    mouse_disconnects: u16,
    mouse_ready: Option<bool>,
    mouse_len: Option<u8>,
}

struct LinkState {
    device: Option<Box<dyn HidIo>>,
    codec: Codec,
    identity: Identity,
    firmware: Option<Handshake>,
    stats_pending_until: Option<f64>,
    stats_last_check: f64,
    stats_needs_drain: bool,
    mouse_pending_until: Option<f64>,
    mouse_epoch: Option<MouseEpoch>,
    mouse_info: Option<SelfTestInfo>,
    controller_health: Option<SelfTestInfo>,
    peak_stack_bytes: Option<u16>,
    last_attempt: f64,
    last_error: Option<String>,
    last_diag_error: Option<String>,
    reconnects: usize,
    packets_sent: usize,
    stats_timeout_count: usize,
    stats_sync_timeout_count: usize,
    stats_io_error_count: usize,
    stats_reply_count: usize,
    stats_late_reply_count: usize,
    stats_consecutive_misses: usize,
}

impl LinkState {
    fn new(key: u32, seq: u16) -> Self {
        Self {
            device: None,
            codec: Codec::with_state(key, seq, [0; 4]),
            identity: Identity::default(),
            firmware: None,
            stats_pending_until: None,
            stats_last_check: 0.0,
            stats_needs_drain: false,
            mouse_pending_until: None,
            mouse_epoch: None,
            mouse_info: None,
            controller_health: None,
            peak_stack_bytes: None,
            last_attempt: f64::NEG_INFINITY,
            last_error: None,
            last_diag_error: None,
            reconnects: 0,
            packets_sent: 0,
            stats_timeout_count: 0,
            stats_sync_timeout_count: 0,
            stats_io_error_count: 0,
            stats_reply_count: 0,
            stats_late_reply_count: 0,
            stats_consecutive_misses: 0,
        }
    }
}

fn matching_stats(firmware: &Option<Handshake>, info: &StatsFrame) -> bool {
    match firmware {
        None => true,
        Some(fw) => {
            fw.proto.is_none_or(|p| p == info.proto)
                && fw.firmware.is_none_or(|v| v == info.firmware)
        }
    }
}

fn matching_selftest(firmware: &Option<Handshake>, info: &SelfTestInfo) -> bool {
    match firmware {
        None => true,
        Some(fw) => {
            fw.proto.is_none_or(|p| p == info.proto)
                && fw.firmware.is_none_or(|v| v == info.firmware)
        }
    }
}

fn caps_from(firmware: &Option<Handshake>) -> u32 {
    let Some(fw) = firmware else {
        return 0;
    };
    if fw.capabilities == 0 && fw.ok && fw.firmware.unwrap_or(0) >= 4 {
        codec::LEGACY_V4_CAPS
    } else {
        fw.capabilities
    }
}

// ---------------------------------------------------------------------------
// RawHidLink
// ---------------------------------------------------------------------------

/// RawHID command channel to the board.
///
/// Construction never touches the device. Call [`connect`](RawHidLink::connect)
/// or [`try_connect`](RawHidLink::try_connect); both always return `bool` and
/// put the reason for a failure into [`last_error`](RawHidLink::last_error).
pub struct RawHidLink {
    vid: u16,
    pid: u16,
    key: u32,
    serial: String,
    backend: Box<dyn HidBackend>,
    clock: Clock,
    state: Mutex<LinkState>,
}

impl std::fmt::Debug for RawHidLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawHidLink")
            .field("vid", &format_args!("{:#06x}", self.vid))
            .field("pid", &format_args!("{:#06x}", self.pid))
            .field("serial", &self.serial)
            .field("connected", &self.connected())
            .finish()
    }
}

impl RawHidLink {
    /// Build a link for the configured VID/PID/auth key/serial. No I/O yet.
    pub fn new(cfg: &Config) -> Self {
        Self::with_backend(cfg, win_hid::default_backend())
    }

    /// Build a link for `cfg` using the given HID backend (tests/diagnostics).
    pub fn with_backend(cfg: &Config, backend: Box<dyn HidBackend>) -> Self {
        let serial = cfg.get_str("hid_serial").unwrap_or("").trim().to_string();
        Self::build(
            cfg.vid(),
            cfg.pid(),
            cfg.auth_key(),
            &serial,
            backend,
            default_clock(),
        )
    }

    /// Build a link from raw parameters with the production Windows backend.
    ///
    /// The sequence counter starts at a random value, like Python's
    /// `codec.Codec(key, seq=random.randrange(0x10000))`: the board drops a
    /// frame whose sequence repeats the previous one, so a fresh process must
    /// not always start at 0.
    pub fn from_parts(vid: u16, pid: u16, key: u32, serial: &str) -> Self {
        Self::build(
            vid,
            pid,
            key,
            serial.trim(),
            win_hid::default_backend(),
            default_clock(),
        )
    }

    fn build(
        vid: u16,
        pid: u16,
        key: u32,
        serial: &str,
        backend: Box<dyn HidBackend>,
        clock: Clock,
    ) -> Self {
        let seq: u16 = rand::random();
        Self {
            vid,
            pid,
            key,
            serial: serial.to_string(),
            backend,
            clock,
            state: Mutex::new(LinkState::new(key, seq)),
        }
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    fn lock(&self) -> MutexGuard<'_, LinkState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Configured USB vendor id.
    pub fn vid(&self) -> u16 {
        self.vid
    }

    /// Configured USB product id.
    pub fn pid(&self) -> u16 {
        self.pid
    }

    /// Configured serial filter (empty = first matching vendor interface).
    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// Configured auth key (protocol MAC key).
    pub fn key(&self) -> u32 {
        self.key
    }

    // --- connection -----------------------------------------------------

    /// Open the device. Never panics; returns `false` when the board is absent
    /// or cannot be opened. The reason is recorded in [`last_error`].
    pub fn connect(&self) -> bool {
        self.try_connect()
    }

    /// Best-effort (re)open. Always closes the previous handle first.
    pub fn try_connect(&self) -> bool {
        let mut st = self.lock();
        self.close_locked(&mut st);
        match self.open_locked(&mut st) {
            Ok(()) => {
                st.reconnects += 1;
                st.last_error = None;
                st.stats_consecutive_misses = 0;
                // No backoff while the board is alive: a cable glitch must be
                // recoverable on the very next click. NEG_INFINITY is the
                // sentinel: process-relative monotonic clocks start near zero.
                st.last_attempt = f64::NEG_INFINITY;
                true
            }
            Err(message) => {
                st.last_error = Some(message);
                st.last_attempt = self.now();
                false
            }
        }
    }

    fn open_locked(&self, st: &mut LinkState) -> Result<(), String> {
        let path = self.find_path_locked(st)?;
        let device = self.backend.open(&path)?;
        st.device = Some(device);
        Ok(())
    }

    /// Locate the single vendor RawHID interface (usage_page 0xFFC0, usage 0
    /// or 0x0C00), honouring the optional `hid_serial` filter. Fills `identity`.
    fn find_path_locked(&self, st: &mut LinkState) -> Result<String, String> {
        let devices = self
            .backend
            .enumerate()
            .map_err(|e| format!("enumerate: {e}"))?;
        let mut matches: Vec<HidDeviceInfo> = Vec::new();
        for dev in devices {
            if dev.path.is_empty() || dev.usage_page != 0xFFC0 {
                continue;
            }
            if dev.usage != 0 && dev.usage != 0x0C00 {
                continue;
            }
            let serial = dev.serial.clone().unwrap_or_default();
            if !self.serial.is_empty() && serial != self.serial {
                continue;
            }
            if let Some(existing) = matches.iter_mut().find(|d| d.path == dev.path) {
                *existing = dev;
            } else {
                matches.push(dev);
            }
        }
        st.identity = Identity::default();
        if matches.len() > 1 {
            return Err(
                "multiple matching RawHID controllers; specify a unique serial or connect one board"
                    .to_string(),
            );
        }
        let Some(dev) = matches.into_iter().next() else {
            return Err(format!(
                "RawHID device {:#06x}:{:#06x} not found (is the board plugged in and flashed?)",
                self.vid, self.pid
            ));
        };
        st.identity = Identity {
            path: Some(dev.path.clone()),
            serial: dev.serial,
            product: dev.product,
            manufacturer: dev.manufacturer,
            interface: dev.interface_number,
        };
        Ok(dev.path)
    }

    /// Close the handle and clear every per-connection cache (firmware,
    /// pending requests, mouse metadata, stack telemetry). Idempotent.
    pub fn close(&self) {
        let mut st = self.lock();
        self.close_locked(&mut st);
    }

    fn close_locked(&self, st: &mut LinkState) {
        st.stats_pending_until = None;
        st.stats_needs_drain = false;
        st.mouse_pending_until = None;
        st.mouse_epoch = None;
        st.mouse_info = None;
        st.controller_health = None;
        st.peak_stack_bytes = None;
        st.firmware = None;
        if let Some(mut device) = st.device.take() {
            device.close();
        }
    }

    /// True while a device handle is open.
    pub fn connected(&self) -> bool {
        self.lock().device.is_some()
    }

    /// Identity recorded by the most recent successful enumeration.
    pub fn identity(&self) -> Identity {
        self.lock().identity.clone()
    }

    /// Successful opens so far (increments on every connect).
    pub fn reconnects(&self) -> usize {
        self.lock().reconnects
    }

    /// Reports written since construction.
    pub fn packets_sent(&self) -> usize {
        self.lock().packets_sent
    }

    /// Last wire/connect error message, if any.
    pub fn last_error(&self) -> Option<String> {
        self.lock().last_error.clone()
    }

    /// Error recorded by the last `collect_diag` call.
    pub fn last_diag_error(&self) -> Option<String> {
        self.lock().last_diag_error.clone()
    }

    /// Non-blocking stats-poll timeouts (recoverable; handle stays open).
    pub fn stats_timeout_count(&self) -> usize {
        self.lock().stats_timeout_count
    }

    /// Synchronous `read_stats` timeouts.
    pub fn stats_sync_timeout_count(&self) -> usize {
        self.lock().stats_sync_timeout_count
    }

    /// Wire I/O failures that retired the handle.
    pub fn stats_io_error_count(&self) -> usize {
        self.lock().stats_io_error_count
    }

    /// Accepted non-blocking stats replies since construction.
    pub fn stats_reply_count(&self) -> usize {
        self.lock().stats_reply_count
    }

    /// Accepted stats replies that arrived after their poll window (late).
    pub fn stats_late_reply_count(&self) -> usize {
        self.lock().stats_late_reply_count
    }

    /// Consecutive non-blocking stats timeouts; reset by any accepted reply or
    /// a successful connect.
    pub fn stats_consecutive_misses(&self) -> usize {
        self.lock().stats_consecutive_misses
    }

    /// Handshake result saved by the last successful `handshake` (cleared by
    /// `close`).
    pub fn firmware(&self) -> Option<Handshake> {
        self.lock().firmware.clone()
    }

    /// Optional downstream mouse information from the last self-test reply.
    pub fn mouse_info(&self) -> Option<SelfTestInfo> {
        self.lock().mouse_info.clone()
    }

    /// Full controller-health self-test information, when one was received.
    pub fn controller_health(&self) -> Option<SelfTestInfo> {
        self.lock().controller_health.clone()
    }

    /// Peak stack usage reported by the self-test extension.
    pub fn peak_stack_bytes(&self) -> Option<u16> {
        self.lock().peak_stack_bytes
    }

    fn try_reconnect_throttled(&self) -> bool {
        let now = self.now();
        {
            let st = self.lock();
            if now - st.last_attempt < RECONNECT_BACKOFF_S {
                return false;
            }
        }
        self.try_connect()
    }

    // --- commands --------------------------------------------------------

    fn write_locked(st: &mut LinkState, payload: &[u8; REPORT_SIZE]) -> Result<usize, LinkError> {
        let Some(device) = st.device.as_mut() else {
            return Err(LinkError::NotConnected);
        };
        let n = device.write_report(payload).map_err(LinkError::Hid)?;
        if n < MIN_WRITE_LEN {
            return Err(LinkError::ShortWrite(n));
        }
        st.packets_sent += 1;
        Ok(n)
    }

    fn read_raw_locked(st: &mut LinkState) -> Result<Vec<u8>, LinkError> {
        let Some(device) = st.device.as_mut() else {
            return Err(LinkError::NotConnected);
        };
        let mut buffer = [0u8; REPORT_SIZE];
        let n = device.read_report(&mut buffer).map_err(LinkError::Hid)?;
        Ok(buffer[..n.min(REPORT_SIZE)].to_vec())
    }

    /// Send CMD_CLICK. Returns the wire byte count (>= 64) on success.
    pub fn click(&self) -> Result<usize, LinkError> {
        let mut st = self.lock();
        let payload = st.codec.click();
        Self::write_locked(&mut st, &payload)
    }

    /// Push the four click timing values (delay min/max, hold min/max).
    /// Returns false and records `last_error` on a wire failure.
    pub fn set_timing(&self, dmin: i64, dmax: i64, hmin: i64, hmax: i64) -> bool {
        let mut st = self.lock();
        let payload = st.codec.timing(dmin, dmax, hmin, hmax);
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("set_timing: {e}"));
                false
            }
        }
    }

    /// Send a CMD_NOISE packet. Never fails the caller: a wire error drops the
    /// handle so the reconnect ticker can reopen it, and returns false.
    pub fn send_noise(&self, param: u8, tail: &[u8]) -> bool {
        let mut st = self.lock();
        if st.device.is_none() {
            return false;
        }
        let payload = st.codec.noise(param, tail);
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("noise: {e}"));
                self.close_locked(&mut st);
                false
            }
        }
    }

    // --- handshake -------------------------------------------------------

    /// Ask the board who it is: PING -> PONG (400 ms, two tries). Never panics.
    ///
    /// Error strings distinguish the three common failures: no PONG at all
    /// (pre-v2 firmware / wrong interface), a protocol mismatch, and an
    /// `auth_key` mismatch (board built with a different key).
    pub fn handshake(&self) -> Handshake {
        self.handshake_timeout(400, 2)
    }

    /// [`handshake`](Self::handshake) with explicit timeout and retry count.
    pub fn handshake_timeout(&self, timeout_ms: u32, tries: u32) -> Handshake {
        let mut st = self.lock();
        let mut out = Handshake {
            identity: st.identity.clone(),
            ..Handshake::default()
        };
        if st.device.is_none() {
            out.error = "not connected".to_string();
            return out;
        }
        for _ in 0..tries.max(1) {
            let nonce = Codec::fresh_nonce();
            let packet = Codec::ping_packet(nonce);
            if let Err(e) = Self::write_locked(&mut st, &packet) {
                out.error = e.to_string();
                return out;
            }
            let deadline = self.now() + (timeout_ms as f64 / 1000.0).max(0.05);
            while self.now() < deadline {
                let reply = match Self::read_raw_locked(&mut st) {
                    Ok(reply) => reply,
                    Err(e) => {
                        out.error = e.to_string();
                        return out;
                    }
                };
                if reply.is_empty() {
                    sleep_ms(1);
                    continue;
                }
                let Some(info) = codec::parse_pong(&reply, self.key, Some(&nonce)) else {
                    sleep_ms(1);
                    continue;
                };
                out.proto = info.proto;
                out.firmware = info.firmware;
                out.key_match = info.key_match;
                out.build = info.build.map(u32::from);
                out.capabilities = info.capabilities;
                if let Some(error) = info.error {
                    out.error = error;
                    continue; // stale/foreign reply: keep listening
                }
                if out.proto != Some(codec::PROTO_VERSION) {
                    out.error = format!(
                        "board speaks protocol v{}, this build speaks v{}",
                        out.proto.unwrap_or(0),
                        codec::PROTO_VERSION
                    );
                    return out;
                }
                if out.key_match == Some(false) {
                    out.error = "auth_key mismatch: the board was built with a different AUTH_KEY"
                        .to_string();
                    return out;
                }
                out.board_id = info.board_id;
                out.ok = true;
                // Commit the nonce only after the PONG bound to it passed all
                // checks. A failed/foreign reply must not move the session MAC
                // state (A-01).
                st.codec.nonce = nonce;
                st.firmware = Some(out.clone());
                return out;
            }
            out.error = "no PONG from the board - it is running pre-v2 firmware, a different protocol, or the wrong interface was opened"
                .to_string();
        }
        out
    }

    /// Capability bits from the last handshake. A zero mask on a v4+ board is
    /// expanded to [`codec::LEGACY_V4_CAPS`] (legacy v4 firmware did not write
    /// bytes 17..20 of PONG).
    pub fn capabilities(&self) -> u32 {
        caps_from(&self.lock().firmware)
    }

    /// True when the last handshake advertised `bit` (after legacy expansion).
    pub fn has_cap(&self, bit: u32) -> bool {
        self.capabilities() & bit != 0
    }

    /// Store one diagnostics identifier on the bundled application's board.
    ///
    /// Only the stock VID/PID, a non-trivial 16-byte board id and the
    /// CAP_BOARD_ID capability are accepted.
    pub fn register_board(&self, board_id: &[u8]) -> bool {
        let mut st = self.lock();
        if (self.vid, self.pid) != (crate::config::DEFAULT_VID, crate::config::DEFAULT_PID) {
            return false;
        }
        if !codec::valid_board_id(board_id) || caps_from(&st.firmware) & codec::CAP_BOARD_ID == 0 {
            return false;
        }
        let payload = st.codec.build(codec::CMD_BOARD_REGISTER, 0, board_id);
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("board registration: {e}"));
                false
            }
        }
    }

    // --- board statistics ------------------------------------------------

    fn io_failure_locked(&self, st: &mut LinkState, operation: &str, error: &LinkError) {
        st.stats_io_error_count += 1;
        st.last_error = Some(format!("{operation}: {error}"));
        self.close_locked(st);
    }

    /// Request optional downstream mouse information after a regular status
    /// reply. Returns false when not applicable or another request is pending.
    pub fn request_mouse_info(&self) -> bool {
        let mut st = match self.state.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        if st.device.is_none()
            || st.stats_pending_until.is_some()
            || st.mouse_pending_until.is_some()
            || caps_from(&st.firmware) & codec::CAP_SELFTEST == 0
            || st.mouse_epoch.is_none()
        {
            return false;
        }
        let payload = st.codec.selftest();
        match Self::write_locked(&mut st, &payload) {
            Ok(_) => {
                st.mouse_pending_until = Some(self.now() + POLL_WINDOW_S);
                true
            }
            Err(e) => {
                self.io_failure_locked(&mut st, "host mouse", &e);
                false
            }
        }
    }

    /// Consume the optional self-test reply separately from time-sensitive status.
    fn poll_mouse_info_locked(&self, st: &mut LinkState) -> Result<(), LinkError> {
        let reply = Self::read_raw_locked(st)?;
        let info = codec::parse_selftest_frame(&reply);
        let trusted = info
            .as_ref()
            .is_some_and(|i| matching_selftest(&st.firmware, i))
            && raw_tag_ok(&reply);
        if trusted {
            let info = info.expect("trusted self-test reply");
            st.mouse_info = if info.mouse_ready == Some(true) {
                Some(info.clone())
            } else {
                None
            };
            st.controller_health = Some(info.clone());
            st.peak_stack_bytes = info.peak_stack_bytes;
            st.mouse_pending_until = None;
        } else if st
            .mouse_pending_until
            .is_some_and(|until| self.now() >= until)
        {
            st.mouse_pending_until = None;
            st.mouse_info = None;
            st.controller_health = None;
        }
        Ok(())
    }

    /// Drive a single outstanding status request without blocking the caller.
    ///
    /// Returns a reply only when one is ready. A valid frame queued after a
    /// scheduler stall is accepted (`late` is true) but never used to satisfy a
    /// later request without draining. `request` starts a new CMD_STATS when
    /// nothing is pending.
    pub fn poll_stats(&self, request: bool) -> Option<Stats> {
        let mut st = match self.state.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        st.device.as_ref()?;
        match self.poll_stats_locked(&mut st, request) {
            Ok(stats) => stats,
            Err(e) => {
                self.io_failure_locked(&mut st, "stats poll", &e);
                None
            }
        }
    }

    fn poll_stats_locked(
        &self,
        st: &mut LinkState,
        request: bool,
    ) -> Result<Option<Stats>, LinkError> {
        if st.device.is_none() {
            return Ok(None);
        }
        if st.mouse_pending_until.is_some() {
            self.poll_mouse_info_locked(st)?;
            if st.mouse_pending_until.is_some() {
                return Ok(None);
            }
        }
        if st.stats_pending_until.is_some() {
            let reply = Self::read_raw_locked(st)?;
            let now = self.now();
            let info = if reply.len() >= 24 {
                codec::parse_stats_frame(&reply)
            } else {
                None
            };
            if info
                .as_ref()
                .is_some_and(|i| matching_stats(&st.firmware, i))
            {
                let info = info.expect("matched stats reply");
                let mut epoch: Option<MouseEpoch> = None;
                if info.host_timeouts.is_some() {
                    epoch = Some(MouseEpoch {
                        usb_disconnects: info.usb_disconnects.unwrap_or(0),
                        mouse_disconnects: info.mouse_disconnects.unwrap_or(0),
                        mouse_ready: info.mouse_ready,
                        mouse_len: info.mouse_len,
                    });
                }
                if epoch != st.mouse_epoch {
                    st.mouse_epoch = epoch;
                    st.mouse_info = None;
                }
                let pending_until = st.stats_pending_until.unwrap_or(now);
                let last_check = st.stats_last_check;
                let late = now >= pending_until;
                st.stats_pending_until = None;
                st.stats_reply_count += 1;
                if late {
                    st.stats_late_reply_count += 1;
                }
                st.stats_consecutive_misses = 0;
                return Ok(Some(Stats {
                    frame: info,
                    late,
                    roundtrip_ms: (now - pending_until + POLL_WINDOW_S).max(0.0) * 1000.0,
                    poll_delay_ms: (now - last_check).max(0.0) * 1000.0,
                }));
            }
            st.stats_last_check = now;
            if now >= st.stats_pending_until.unwrap_or(f64::INFINITY) {
                st.stats_pending_until = None;
                st.stats_needs_drain = true;
                st.stats_timeout_count += 1;
                st.stats_consecutive_misses += 1;
            }
        }
        if request && st.stats_pending_until.is_none() {
            // Status packets have no request ID. Discard delayed replies queued
            // after a previous timeout before sending a new request.
            if st.stats_needs_drain {
                let mut saw_empty = false;
                for _ in 0..8 {
                    let reply = Self::read_raw_locked(st)?;
                    if reply.is_empty() {
                        st.stats_needs_drain = false;
                        saw_empty = true;
                        break;
                    }
                }
                if !saw_empty {
                    return Ok(None);
                }
            }
            let now = self.now();
            st.stats_last_check = now;
            let payload = st.codec.stats();
            Self::write_locked(st, &payload)?;
            st.stats_pending_until = Some(now + POLL_WINDOW_S);
        }
        Ok(None)
    }

    /// Ask the board for its counters synchronously. The whole drain/write/read
    /// exchange holds the link lock, so it cannot interleave with a click.
    /// Never panics; `None` means "no stats this tick".
    pub fn read_stats(&self, timeout_ms: u32) -> Option<Stats> {
        let mut st = self.lock();
        st.device.as_ref()?;
        match self.read_stats_locked(&mut st, timeout_ms) {
            Ok(stats) => stats,
            Err(e) => {
                self.io_failure_locked(&mut st, "stats", &e);
                None
            }
        }
    }

    fn read_stats_locked(
        &self,
        st: &mut LinkState,
        timeout_ms: u32,
    ) -> Result<Option<Stats>, LinkError> {
        // Synchronous STOP/policy checks take precedence over a mouse query;
        // its distinct reply type would be ignored by the stats parser anyway.
        st.mouse_pending_until = None;
        while st.stats_pending_until.is_some() {
            let _ = self.poll_stats_locked(st, false)?;
            if st.device.is_none() {
                return Ok(None);
            }
            if st.stats_pending_until.is_some() {
                sleep_ms(1);
            }
        }
        // Discard replies queued by earlier requests: without a request id a
        // stale frame would otherwise be read as the answer to CMD_STATS.
        let drain_until = self.now() + 0.02;
        let mut drained = false;
        while self.now() < drain_until {
            let reply = Self::read_raw_locked(st)?;
            if reply.is_empty() {
                st.stats_needs_drain = false;
                drained = true;
                break;
            }
        }
        if !drained {
            st.stats_needs_drain = true;
            st.stats_sync_timeout_count += 1;
            return Ok(None);
        }
        let payload = st.codec.stats();
        Self::write_locked(st, &payload)?;
        let deadline = self.now() + (timeout_ms as f64 / 1000.0).max(0.05);
        while self.now() < deadline {
            let reply = Self::read_raw_locked(st)?;
            if reply.is_empty() {
                sleep_ms(1);
                continue;
            }
            // Bytes 22 and 23 carry press/trigger state. A truncated frame
            // cannot confirm that either is idle.
            if reply.len() >= 24 {
                if let Some(info) = codec::parse_stats_frame(&reply) {
                    if matching_stats(&st.firmware, &info) {
                        return Ok(Some(Stats {
                            frame: info,
                            late: false,
                            roundtrip_ms: 0.0,
                            poll_delay_ms: 0.0,
                        }));
                    }
                }
            }
            sleep_ms(1);
        }
        st.stats_needs_drain = true;
        st.stats_sync_timeout_count += 1;
        Ok(None)
    }

    /// Run CMD_SELFTEST and return the board's POST result, or `None` when an
    /// older board ignores the command or the timeout expires.
    pub fn read_selftest(&self, timeout_ms: u32) -> Option<SelfTestInfo> {
        let mut st = self.lock();
        st.device.as_ref()?;
        match self.read_selftest_locked(&mut st, timeout_ms) {
            Ok(info) => info,
            Err(e) => {
                self.io_failure_locked(&mut st, "selftest", &e);
                None
            }
        }
    }

    fn read_selftest_locked(
        &self,
        st: &mut LinkState,
        timeout_ms: u32,
    ) -> Result<Option<SelfTestInfo>, LinkError> {
        let payload = st.codec.selftest();
        Self::write_locked(st, &payload)?;
        let deadline = self.now() + (timeout_ms as f64 / 1000.0).max(0.05);
        while self.now() < deadline {
            let reply = Self::read_raw_locked(st)?;
            if reply.is_empty() {
                sleep_ms(1);
                continue;
            }
            if let Some(info) = codec::parse_selftest_frame(&reply) {
                if matching_selftest(&st.firmware, &info) && raw_tag_ok(&reply) {
                    st.controller_health = Some(info.clone());
                    return Ok(Some(info));
                }
            }
            sleep_ms(1);
        }
        Ok(None)
    }

    // --- board-side trigger ----------------------------------------------

    /// Pin the report length the board forwards as the mouse (0 = auto).
    pub fn set_frame_policy(&self, length: i64) -> bool {
        let mut st = self.lock();
        let payload = match st.codec.frame_policy(length) {
            Ok(packet) => packet,
            Err(e) => {
                st.last_error = Some(format!("frame policy: {e}"));
                return false;
            }
        };
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("frame policy: {e}"));
                false
            }
        }
    }

    /// Push the whole board-side trigger policy (CMD_SET_GATE). Returns true
    /// when the board accepted the write; false means "fall back / retry".
    pub fn set_gate(&self, policy: &GatePolicy) -> bool {
        let mut st = self.lock();
        let payload = match st.codec.set_gate(
            &policy.gate_button,
            policy.hold_mode,
            policy.dry_run,
            policy.gate_required,
            policy.arm,
            policy.interval_ms,
            policy.jitter_ms,
            policy.max_per_sec,
            policy.ttl_ms,
            policy.pin_len,
            policy.pause_pct,
        ) {
            Ok(packet) => packet,
            Err(e) => {
                st.last_error = Some(format!("set_gate: {e}"));
                return false;
            }
        };
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("set_gate: {e}"));
                false
            }
        }
    }

    /// Tell the board whether the colour is present (CMD_TRIGGER_STATE).
    pub fn trigger_state(&self, present: bool, ttl_ms: i64, stop: bool) -> bool {
        let mut st = self.lock();
        let payload = st.codec.trigger_state(present, ttl_ms, stop);
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("trigger_state: {e}"));
                false
            }
        }
    }

    /// Disarm the board-side trigger and release immediately.
    pub fn trigger_stop(&self) -> bool {
        let mut st = self.lock();
        let payload = st.codec.trigger_stop();
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("trigger_stop: {e}"));
                false
            }
        }
    }

    /// Ask the board to persist its policy/timing in EEPROM.
    pub fn save_policy(&self) -> bool {
        let mut st = self.lock();
        let payload = st.codec.save_policy();
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("save_policy: {e}"));
                false
            }
        }
    }

    /// Ask the board to restore its EEPROM policy/timing.
    pub fn load_policy(&self) -> bool {
        let mut st = self.lock();
        let payload = st.codec.load_policy();
        match Self::write_locked(&mut st, &payload) {
            Ok(n) => ok_len(n),
            Err(e) => {
                st.last_error = Some(format!("load_policy: {e}"));
                false
            }
        }
    }

    // --- report sampler --------------------------------------------------

    /// Run the board's report sampler and return the frames it reports.
    ///
    /// The lock is only held per read, so clicks keep flowing during a long
    /// capture. Partial data is returned and described in [`last_diag_error`].
    pub fn collect_diag(
        &self,
        duration_ms: u32,
        reset: bool,
        extra_timeout_s: f64,
    ) -> Vec<DiagFrame> {
        {
            let mut st = self.lock();
            st.last_diag_error = None;
            if st.device.is_none() {
                st.last_diag_error = Some("board disconnected".to_string());
                return Vec::new();
            }
        }
        // Drain anything stale, then send CMD_DIAG under the lock.
        let command = {
            let mut st = self.lock();
            let drain_until = self.now() + 0.02;
            while self.now() < drain_until {
                match Self::read_raw_locked(&mut st) {
                    Ok(reply) if reply.is_empty() => break,
                    Ok(_) => {}
                    Err(e) => {
                        let message = format!("diag: {e}");
                        st.last_error = Some(message.clone());
                        st.last_diag_error = Some(message);
                        return Vec::new();
                    }
                }
            }
            let payload = st.codec.diag(duration_ms as i64, reset);
            match Self::write_locked(&mut st, &payload) {
                Ok(_) => Ok(()),
                Err(e) => {
                    let message = format!("diag: {e}");
                    st.last_error = Some(message.clone());
                    st.last_diag_error = Some(message);
                    Err(())
                }
            }
        };
        if command.is_err() {
            return Vec::new();
        }
        let mut frames: BTreeMap<u8, DiagFrame> = BTreeMap::new();
        let mut summary: Option<DiagFrame> = None;
        let mut total: Option<usize> = None;
        let mut deadline = self.now() + duration_ms as f64 / 1000.0 + extra_timeout_s;
        loop {
            if self.now() >= deadline {
                break;
            }
            let reply = {
                let mut st = self.lock();
                Self::read_raw_locked(&mut st)
            };
            let reply = match reply {
                Ok(reply) => reply,
                Err(e) => {
                    let message = format!("diag read: {e}");
                    let mut st = self.lock();
                    st.last_error = Some(message.clone());
                    st.last_diag_error = Some(message);
                    break;
                }
            };
            if reply.is_empty() {
                sleep_ms(5);
                continue;
            }
            let Some(info) = codec::parse_diag_frame(&reply) else {
                sleep_ms(1);
                continue;
            };
            if info.length == codec::DIAG_SUMMARY_LEN {
                total = Some(info.index as usize);
                summary = Some(info);
                break;
            }
            frames.insert(info.index, info);
            total = Some(info.total as usize);
            if frames.len() >= total.unwrap_or(0) {
                // The firmware summary follows the rows and is excluded from
                // their count. Bound the wait for older boards without one.
                deadline = deadline.min(self.now() + 0.05);
            }
        }
        let mut st = self.lock();
        if st.last_diag_error.is_none() {
            match total {
                None => st.last_diag_error = Some("board did not return samples".to_string()),
                Some(t) if frames.len() < t => {
                    st.last_diag_error = Some(format!(
                        "board returned {} of {} sample rows",
                        frames.len(),
                        t
                    ));
                }
                _ => {}
            }
        }
        let mut result: Vec<DiagFrame> = frames.into_values().collect();
        if let Some(summary) = summary {
            result.push(summary);
        }
        result
    }

    /// Click with auto-reconnect on failure. Returns true if a click packet
    /// reached the wire. After a reconnect the board is back on power-on
    /// timing defaults, so the caller must re-push CMD_SET_TIMING (compare
    /// [`reconnects`](Self::reconnects) before and after).
    pub fn send_click_guarded(&self) -> bool {
        match self.click() {
            Ok(n) => return ok_len(n),
            Err(e) => {
                self.lock().last_error = Some(format!("click: {e}"));
            }
        }
        if self.try_reconnect_throttled() {
            match self.click() {
                Ok(n) => return ok_len(n),
                Err(e) => {
                    self.lock().last_error = Some(format!("click retry: {e}"));
                }
            }
        }
        false
    }

    /// One-line state for logs and the terminal UI.
    pub fn describe(&self) -> String {
        let st = self.lock();
        if st.device.is_some() {
            format!(
                "connected {:#06x}:{:#06x} (opens={}, sent={})",
                self.vid, self.pid, st.reconnects, st.packets_sent
            )
        } else {
            let last = st.last_error.clone().unwrap_or_else(|| "None".to_string());
            format!(
                "disconnected {:#06x}:{:#06x} (opens={}, last={})",
                self.vid, self.pid, st.reconnects, last
            )
        }
    }

    // --- diagnostics -----------------------------------------------------

    /// All HID interfaces of the configured VID/PID (both the mouse-ish and the
    /// vendor collection). Never panics.
    pub fn list_interfaces(&self) -> Vec<HidDeviceInfo> {
        match self.backend.enumerate() {
            Ok(devices) => devices
                .into_iter()
                .filter(|d| d.vendor_id == self.vid && d.product_id == self.pid)
                .collect(),
            Err(e) => {
                self.lock().last_error = Some(e);
                Vec::new()
            }
        }
    }

    /// HID interfaces of this VID with a different PID (never panics). Used to
    /// explain the very common "board flashed with a different identity" case.
    pub fn other_candidates(&self) -> Vec<OtherCandidate> {
        let Ok(devices) = self.backend.enumerate() else {
            return Vec::new();
        };
        let mut out: Vec<OtherCandidate> = Vec::new();
        for dev in devices {
            if dev.vendor_id != self.vid || dev.product_id == self.pid {
                continue;
            }
            if let Some(entry) = out.iter_mut().find(|c| c.pid == dev.product_id) {
                if !entry.usage_pages.contains(&dev.usage_page) {
                    entry.usage_pages.push(dev.usage_page);
                }
            } else {
                out.push(OtherCandidate {
                    vid: dev.vendor_id,
                    pid: dev.product_id,
                    product: dev.product,
                    usage_pages: vec![dev.usage_page],
                });
            }
        }
        for entry in out.iter_mut() {
            entry.usage_pages.sort_unstable();
            entry.usage_pages.dedup();
        }
        out
    }

    /// Explain why the command channel is (not) usable: enumerated interfaces,
    /// whether the vendor collection is present, a human hint, and the Windows
    /// driver/filter information bound to each interface.
    pub fn diagnose(&self) -> Diagnosis {
        let interfaces = self.list_interfaces();
        let mut info = Diagnosis {
            vid: self.vid,
            pid: self.pid,
            interfaces: interfaces.clone(),
            vendor_present: interfaces.iter().any(|d| d.usage_page >= 0xFF00),
            device_present: !interfaces.is_empty(),
            other_pids: Vec::new(),
            driver_info: Vec::new(),
            hint: String::new(),
        };
        if !interfaces.is_empty() {
            info.driver_info = crate::winusb::device_instances(self.vid, Some(self.pid));
        }
        if interfaces.is_empty() {
            info.hint = format!(
                "no HID interface for {:#06x}:{:#06x}. The board is not plugged in / not flashed, or Windows could not start it (Device Manager -> look for an error device).",
                self.vid, self.pid
            );
            info.other_pids = self.other_candidates();
            for cand in &info.other_pids {
                info.hint.push_str(&format!(
                    "\n  but a HID device with the same vendor is present: {:#06x}:{:#06x} ({}, usage_pages={:?}) - the board is probably flashed with a different identity; reflash the current firmware or set hid_pid to {:#06x} in config.json",
                    cand.vid,
                    cand.pid,
                    python_repr_opt_str(cand.product.as_deref()),
                    cand.usage_pages,
                    cand.pid
                ));
            }
        } else if !info.vendor_present {
            let pages = if interfaces.is_empty() {
                "?".to_string()
            } else {
                interfaces
                    .iter()
                    .map(|d| format!("usage_page={}", d.usage_page))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            info.hint = format!(
                "the board enumerates ({pages}) but has NO RawHID command interface (usage_page >= 0xFF00). A vendor driver is very likely claiming that interface: Windows then reports Code 10 for it and hidapi cannot open it. Run 'Silune.exe --usb-info' to review the expected USB identity and check the device status in Windows Device Manager."
            );
            for d in &info.driver_info {
                if !d.lower_filters.is_empty() || !d.upper_filters.is_empty() {
                    let mut filters = d.lower_filters.clone();
                    filters.extend(d.upper_filters.iter().cloned());
                    info.hint.push_str(&format!(
                        "  [{}: filters={}]",
                        d.model,
                        python_repr_list(&filters)
                    ));
                }
            }
        }
        info
    }

    /// [`diagnose`](Self::diagnose) rendered as console/log lines.
    pub fn diagnosis_text(&self) -> String {
        let info = self.diagnose();
        let mut lines = vec![format!(
            "HID {:#06x}:{:#06x} - {} interface(s)",
            self.vid,
            self.pid,
            info.interfaces.len()
        )];
        for d in &info.interfaces {
            let kind = if d.usage_page >= 0xFF00 {
                "RawHID/vendor"
            } else {
                "other"
            };
            lines.push(format!(
                "  if={} usage_page={} usage={} {kind} product={}",
                d.interface_number
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "None".to_string()),
                d.usage_page,
                d.usage,
                python_repr_opt_str(d.product.as_deref())
            ));
        }
        for d in &info.driver_info {
            let mi = match d.mi {
                Some(mi) => format!("MI_{mi:02}"),
                None => "device".to_string(),
            };
            let mut stuff: Vec<String> = Vec::new();
            if let Some(service) = d.service.as_deref() {
                if !service.is_empty() {
                    stuff.push(format!("service={service}"));
                }
            }
            if !d.lower_filters.is_empty() {
                stuff.push(format!("lower={}", d.lower_filters.join(",")));
            }
            if !d.upper_filters.is_empty() {
                stuff.push(format!("upper={}", d.upper_filters.join(",")));
            }
            let body = if stuff.is_empty() {
                "(no driver info)".to_string()
            } else {
                stuff.join(" ")
            };
            lines.push(format!("  {mi}: {body}"));
        }
        if !info.hint.is_empty() {
            for line in info.hint.split('\n') {
                if line.starts_with("  ") {
                    lines.push(line.to_string());
                } else {
                    lines.push(format!("  ! {line}"));
                }
            }
        }
        lines.join("\n")
    }
}

fn python_repr_opt_str(value: Option<&str>) -> String {
    match value {
        Some(value) => format!("'{value}'"),
        None => "None".to_string(),
    }
}

fn python_repr_list(values: &[String]) -> String {
    let inner = values
        .iter()
        .map(|v| format!("'{v}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{inner}]")
}

/// Request STOP and confirm that the board reports no active trigger or press.
///
/// Sends exactly one CMD_TRIGGER_STOP and checks up to two fresh status replies
/// (100 ms timeout each) for `trigger_on == false`, `color_present == false`
/// and `state == 0`. A failed STOP write is never confirmed and does not poll.
pub fn confirm_stop<L: HidLink + ?Sized>(link: &L) -> bool {
    if !link.connected() || !link.trigger_stop() {
        return false;
    }
    for _ in 0..2 {
        if let Some(info) = link.read_stats(100) {
            if !info.trigger_on && !info.color_present && info.state == 0 {
                return true;
            }
        }
    }
    false
}

/// The abstract link surface used by orchestration and tests.
///
/// Every method mirrors [`RawHidLink`] one-for-one; defaults describe an
/// absent, idle link so a test fake only overrides what the scenario needs.
/// The trait is `Send + Sync` (use `Mutex`/atomics in fakes) so `Box<dyn
/// HidLink>` can live in a session struct shared across threads.
pub trait HidLink: Send + Sync {
    fn connect(&self) -> bool {
        false
    }
    fn try_connect(&self) -> bool {
        false
    }
    fn connected(&self) -> bool {
        false
    }
    fn close(&self) {}
    fn handshake(&self) -> Handshake {
        Handshake::default()
    }
    fn handshake_timeout(&self, _timeout_ms: u32, _tries: u32) -> Handshake {
        self.handshake()
    }
    fn click(&self) -> Result<usize, LinkError> {
        Err(LinkError::NotConnected)
    }
    fn set_timing(&self, _dmin: i64, _dmax: i64, _hmin: i64, _hmax: i64) -> bool {
        false
    }
    fn send_noise(&self, _param: u8, _tail: &[u8]) -> bool {
        false
    }
    fn poll_stats(&self, _request: bool) -> Option<Stats> {
        None
    }
    fn read_stats(&self, _timeout_ms: u32) -> Option<Stats> {
        None
    }
    fn capabilities(&self) -> u32 {
        0
    }
    fn has_cap(&self, bit: u32) -> bool {
        self.capabilities() & bit != 0
    }
    fn read_selftest(&self, _timeout_ms: u32) -> Option<SelfTestInfo> {
        None
    }
    fn set_frame_policy(&self, _length: i64) -> bool {
        false
    }
    fn set_gate(&self, _policy: &GatePolicy) -> bool {
        false
    }
    fn trigger_state(&self, _present: bool, _ttl_ms: i64, _stop: bool) -> bool {
        false
    }
    fn trigger_stop(&self) -> bool {
        false
    }
    fn save_policy(&self) -> bool {
        false
    }
    fn load_policy(&self) -> bool {
        false
    }
    fn collect_diag(
        &self,
        _duration_ms: u32,
        _reset: bool,
        _extra_timeout_s: f64,
    ) -> Vec<DiagFrame> {
        Vec::new()
    }
    fn send_click_guarded(&self) -> bool {
        false
    }
    fn request_mouse_info(&self) -> bool {
        false
    }
    fn register_board(&self, _board_id: &[u8]) -> bool {
        false
    }
    fn describe(&self) -> String {
        String::new()
    }
    fn list_interfaces(&self) -> Vec<HidDeviceInfo> {
        Vec::new()
    }
    fn other_candidates(&self) -> Vec<OtherCandidate> {
        Vec::new()
    }
    fn diagnose(&self) -> Diagnosis {
        Diagnosis::default()
    }
    fn diagnosis_text(&self) -> String {
        String::new()
    }
    fn reconnects(&self) -> usize {
        0
    }
    fn packets_sent(&self) -> usize {
        0
    }
    fn last_error(&self) -> Option<String> {
        None
    }
    fn last_diag_error(&self) -> Option<String> {
        None
    }
    fn stats_timeout_count(&self) -> usize {
        0
    }
    fn stats_sync_timeout_count(&self) -> usize {
        0
    }
    fn stats_io_error_count(&self) -> usize {
        0
    }
    fn firmware(&self) -> Option<Handshake> {
        None
    }
    fn mouse_info(&self) -> Option<SelfTestInfo> {
        None
    }
    fn controller_health(&self) -> Option<SelfTestInfo> {
        None
    }
    fn peak_stack_bytes(&self) -> Option<u16> {
        None
    }
}

impl HidLink for RawHidLink {
    fn connect(&self) -> bool {
        RawHidLink::connect(self)
    }
    fn try_connect(&self) -> bool {
        RawHidLink::try_connect(self)
    }
    fn connected(&self) -> bool {
        RawHidLink::connected(self)
    }
    fn close(&self) {
        RawHidLink::close(self)
    }
    fn handshake(&self) -> Handshake {
        RawHidLink::handshake(self)
    }
    fn handshake_timeout(&self, timeout_ms: u32, tries: u32) -> Handshake {
        RawHidLink::handshake_timeout(self, timeout_ms, tries)
    }
    fn click(&self) -> Result<usize, LinkError> {
        RawHidLink::click(self)
    }
    fn set_timing(&self, dmin: i64, dmax: i64, hmin: i64, hmax: i64) -> bool {
        RawHidLink::set_timing(self, dmin, dmax, hmin, hmax)
    }
    fn send_noise(&self, param: u8, tail: &[u8]) -> bool {
        RawHidLink::send_noise(self, param, tail)
    }
    fn poll_stats(&self, request: bool) -> Option<Stats> {
        RawHidLink::poll_stats(self, request)
    }
    fn read_stats(&self, timeout_ms: u32) -> Option<Stats> {
        RawHidLink::read_stats(self, timeout_ms)
    }
    fn capabilities(&self) -> u32 {
        RawHidLink::capabilities(self)
    }
    fn has_cap(&self, bit: u32) -> bool {
        RawHidLink::has_cap(self, bit)
    }
    fn read_selftest(&self, timeout_ms: u32) -> Option<SelfTestInfo> {
        RawHidLink::read_selftest(self, timeout_ms)
    }
    fn set_frame_policy(&self, length: i64) -> bool {
        RawHidLink::set_frame_policy(self, length)
    }
    fn set_gate(&self, policy: &GatePolicy) -> bool {
        RawHidLink::set_gate(self, policy)
    }
    fn trigger_state(&self, present: bool, ttl_ms: i64, stop: bool) -> bool {
        RawHidLink::trigger_state(self, present, ttl_ms, stop)
    }
    fn trigger_stop(&self) -> bool {
        RawHidLink::trigger_stop(self)
    }
    fn save_policy(&self) -> bool {
        RawHidLink::save_policy(self)
    }
    fn load_policy(&self) -> bool {
        RawHidLink::load_policy(self)
    }
    fn collect_diag(&self, duration_ms: u32, reset: bool, extra_timeout_s: f64) -> Vec<DiagFrame> {
        RawHidLink::collect_diag(self, duration_ms, reset, extra_timeout_s)
    }
    fn send_click_guarded(&self) -> bool {
        RawHidLink::send_click_guarded(self)
    }
    fn request_mouse_info(&self) -> bool {
        RawHidLink::request_mouse_info(self)
    }
    fn register_board(&self, board_id: &[u8]) -> bool {
        RawHidLink::register_board(self, board_id)
    }
    fn describe(&self) -> String {
        RawHidLink::describe(self)
    }
    fn list_interfaces(&self) -> Vec<HidDeviceInfo> {
        RawHidLink::list_interfaces(self)
    }
    fn other_candidates(&self) -> Vec<OtherCandidate> {
        RawHidLink::other_candidates(self)
    }
    fn diagnose(&self) -> Diagnosis {
        RawHidLink::diagnose(self)
    }
    fn diagnosis_text(&self) -> String {
        RawHidLink::diagnosis_text(self)
    }
    fn reconnects(&self) -> usize {
        RawHidLink::reconnects(self)
    }
    fn packets_sent(&self) -> usize {
        RawHidLink::packets_sent(self)
    }
    fn last_error(&self) -> Option<String> {
        RawHidLink::last_error(self)
    }
    fn last_diag_error(&self) -> Option<String> {
        RawHidLink::last_diag_error(self)
    }
    fn stats_timeout_count(&self) -> usize {
        RawHidLink::stats_timeout_count(self)
    }
    fn stats_sync_timeout_count(&self) -> usize {
        RawHidLink::stats_sync_timeout_count(self)
    }
    fn stats_io_error_count(&self) -> usize {
        RawHidLink::stats_io_error_count(self)
    }
    fn firmware(&self) -> Option<Handshake> {
        RawHidLink::firmware(self)
    }
    fn mouse_info(&self) -> Option<SelfTestInfo> {
        RawHidLink::mouse_info(self)
    }
    fn controller_health(&self) -> Option<SelfTestInfo> {
        RawHidLink::controller_health(self)
    }
    fn peak_stack_bytes(&self) -> Option<u16> {
        RawHidLink::peak_stack_bytes(self)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const KEY: u32 = 0x5EED_1234;

    // --- fake clock -------------------------------------------------------

    #[derive(Clone)]
    struct FakeClock(Arc<Mutex<(f64, f64)>>);

    impl FakeClock {
        fn new(now: f64) -> Self {
            Self(Arc::new(Mutex::new((now, 0.0))))
        }
        fn auto(now: f64, step: f64) -> Self {
            Self(Arc::new(Mutex::new((now, step))))
        }
        fn set(&self, now: f64) {
            self.0.lock().unwrap().0 = now;
        }
        fn advance(&self, delta: f64) {
            self.0.lock().unwrap().0 += delta;
        }
        fn set_step(&self, step: f64) {
            self.0.lock().unwrap().1 = step;
        }
        fn reader(&self) -> Clock {
            let state = self.0.clone();
            Arc::new(move || {
                let mut guard = state.lock().unwrap();
                let now = guard.0;
                guard.0 += guard.1;
                now
            })
        }
    }

    // --- fake HID backend / board ----------------------------------------

    fn vendor_interface(path: &str, serial: Option<&str>) -> HidDeviceInfo {
        HidDeviceInfo {
            path: path.to_string(),
            vendor_id: 0x1038,
            product_id: 0x1820,
            usage_page: 0xFFC0,
            usage: 0x0C00,
            interface_number: Some(0),
            product: Some("Rival 3".to_string()),
            manufacturer: Some("SteelSeries".to_string()),
            serial: serial.map(str::to_string),
        }
    }

    fn mouse_interface() -> HidDeviceInfo {
        HidDeviceInfo {
            path: "mouse-path".to_string(),
            vendor_id: 0x1038,
            product_id: 0x1820,
            usage_page: 0x0001,
            usage: 0x0002,
            interface_number: Some(1),
            product: Some("Rival 3".to_string()),
            manufacturer: Some("SteelSeries".to_string()),
            serial: None,
        }
    }

    fn default_diag_frames() -> Vec<(u8, u16, bool, [u8; 4])> {
        vec![
            (6, 4242, true, [0x00, 0x00, 0x02, 0x00]),
            (7, 6, false, [0x04, 0x00, 0x64, 0x00]),
        ]
    }

    struct FakeBoard {
        session_armed: Option<bool>,
        session_silent: bool,
        session_held: bool,
        session_mouse_offline: bool,
        key: u32,
        nonce: [u8; 4],
        proto: u8,
        firmware: u8,
        build_id: u16,
        capabilities: u32,
        board_id: Option<[u8; 16]>,
        key_fp: Option<u32>,
        answer_ping: bool,
        diag_frames: Vec<(u8, u16, bool, [u8; 4])>,
        diag_total: Option<u8>,
        replies: VecDeque<Vec<u8>>,
        writes: Vec<Vec<u8>>,
        fail_next: usize,
        fail_all: bool,
        short_write: bool,
        fail_read: bool,
        fail_write: bool,
    }

    impl FakeBoard {
        fn new() -> Self {
            Self {
                session_armed: None,
                session_silent: false,
                session_held: false,
                session_mouse_offline: false,
                key: KEY,
                nonce: [0; 4],
                proto: codec::PROTO_VERSION,
                firmware: codec::FIRMWARE_VERSION,
                build_id: 0xBEEF,
                capabilities: 0,
                board_id: None,
                key_fp: None,
                answer_ping: true,
                diag_frames: default_diag_frames(),
                diag_total: None,
                replies: VecDeque::new(),
                writes: Vec::new(),
                fail_next: 0,
                fail_all: false,
                short_write: false,
                fail_read: false,
                fail_write: false,
            }
        }
    }

    fn handle_write(board: &mut FakeBoard, payload: &[u8]) {
        if payload.len() != 64 {
            return;
        }
        if board.answer_ping
            && payload[0] == codec::CMD_PING
            && codec::raw_tag(payload) == Some(codec::PUBLIC_TAG)
        {
            board.nonce.copy_from_slice(&payload[8..12]);
            let fp = board
                .key_fp
                .unwrap_or_else(|| codec::key_fingerprint(board.key));
            let mut reply = vec![0u8; 64];
            reply[0] = codec::CMD_PONG;
            reply[1] = board.proto;
            reply[2] = board.firmware;
            reply[4] = codec::PUBLIC_TAG as u8;
            reply[5] = (codec::PUBLIC_TAG >> 8) as u8;
            reply[6] = (codec::PUBLIC_TAG >> 16) as u8;
            reply[7] = 8;
            reply[8..12].copy_from_slice(&payload[8..12]);
            reply[12] = (fp & 0xFF) as u8;
            reply[13] = ((fp >> 8) & 0xFF) as u8;
            reply[14] = ((fp >> 16) & 0xFF) as u8;
            reply[15] = (board.build_id & 0xFF) as u8;
            reply[16] = (board.build_id >> 8) as u8;
            reply[17..21].copy_from_slice(&board.capabilities.to_le_bytes());
            if let Some(id) = board.board_id {
                reply[21..37].copy_from_slice(&id);
            }
            board.replies.push_back(reply);
            return;
        }
        let verified = codec::verify(payload, board.key, None, &board.nonce);
        if verified.ok && board.session_armed.is_some() {
            match verified.cmd {
                Some(codec::CMD_TRIGGER_STOP) => board.session_armed = Some(false),
                Some(codec::CMD_SET_GATE) => {
                    let flags = codec::payload(payload, board.key)[1];
                    board.session_armed = Some(flags & 1 != 0);
                }
                Some(codec::CMD_STATS) if !board.session_silent => {
                    let mut frame = extended_stats_frame(0);
                    frame[24] = 4;
                    frame[23] = u8::from(board.session_armed == Some(true))
                        | (u8::from(board.session_held) << 2);
                    frame[44] = if board.session_held { 16 } else { 0 };
                    if board.session_mouse_offline {
                        frame[39] = 0;
                    }
                    board.replies.push_back(frame);
                }
                _ => {}
            }
        }
        if !(verified.ok && verified.cmd == Some(codec::CMD_DIAG)) {
            return;
        }
        let rows = board.diag_frames.clone();
        let total = board.diag_total.unwrap_or(rows.len() as u8);
        for (index, (length, count, forwarded, sample)) in rows.iter().enumerate() {
            let mut frame = vec![0u8; 64];
            frame[0] = codec::CMD_DIAG_DATA;
            frame[1] = board.proto;
            frame[2] = board.firmware;
            frame[4] = codec::PUBLIC_TAG as u8;
            frame[5] = (codec::PUBLIC_TAG >> 8) as u8;
            frame[6] = (codec::PUBLIC_TAG >> 16) as u8;
            frame[8] = *length;
            frame[9] = (count & 0xFF) as u8;
            frame[10] = (count >> 8) as u8;
            frame[11] = if *forwarded { 0x01 } else { 0x02 };
            frame[12] = index as u8;
            frame[13] = total;
            frame[14..18].copy_from_slice(sample);
            frame[20..24].copy_from_slice(sample);
            frame[26] = 200;
            board.replies.push_back(frame);
        }
    }

    #[derive(Clone)]
    struct FakeBackend {
        devices: Vec<HidDeviceInfo>,
        present: bool,
        open_fail: bool,
        state: Arc<Mutex<FakeBoard>>,
        opened: Arc<Mutex<Vec<String>>>,
        enumerations: Arc<AtomicUsize>,
        closed: Arc<AtomicUsize>,
    }

    impl FakeBackend {
        fn new() -> Self {
            Self {
                devices: vec![vendor_interface("vendor-path", None), mouse_interface()],
                present: true,
                open_fail: false,
                state: Arc::new(Mutex::new(FakeBoard::new())),
                opened: Arc::new(Mutex::new(Vec::new())),
                enumerations: Arc::new(AtomicUsize::new(0)),
                closed: Arc::new(AtomicUsize::new(0)),
            }
        }
        fn opened_paths(&self) -> Vec<String> {
            self.opened.lock().unwrap().clone()
        }
        fn writes(&self) -> Vec<Vec<u8>> {
            self.state.lock().unwrap().writes.clone()
        }
        fn last_write(&self) -> Vec<u8> {
            self.state
                .lock()
                .unwrap()
                .writes
                .last()
                .cloned()
                .expect("a written frame")
        }
        fn push_reply(&self, frame: Vec<u8>) {
            self.state.lock().unwrap().replies.push_back(frame);
        }
        fn closed_count(&self) -> usize {
            self.closed.load(Ordering::SeqCst)
        }
    }

    struct FakeIo {
        state: Arc<Mutex<FakeBoard>>,
        closed: Arc<AtomicUsize>,
    }

    impl HidIo for FakeIo {
        fn write_report(&mut self, payload: &[u8]) -> Result<usize, String> {
            let mut board = self.state.lock().unwrap();
            if board.fail_all || board.fail_write {
                return Err("device is not open".to_string());
            }
            if board.fail_next > 0 {
                board.fail_next -= 1;
                return Err("device is not open".to_string());
            }
            if board.short_write {
                return Ok(4);
            }
            let owned = payload.to_vec();
            board.writes.push(owned.clone());
            handle_write(&mut board, &owned);
            Ok(65)
        }

        fn read_report(&mut self, buf: &mut [u8]) -> Result<usize, String> {
            let mut board = self.state.lock().unwrap();
            if board.fail_read {
                return Err("controller unavailable".to_string());
            }
            let Some(reply) = board.replies.pop_front() else {
                return Ok(0);
            };
            let n = reply.len().min(buf.len());
            buf[..n].copy_from_slice(&reply[..n]);
            Ok(n)
        }

        fn close(&mut self) {
            self.closed.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl HidBackend for FakeBackend {
        fn enumerate(&self) -> Result<Vec<HidDeviceInfo>, String> {
            self.enumerations.fetch_add(1, Ordering::SeqCst);
            if !self.present {
                return Ok(Vec::new());
            }
            Ok(self.devices.clone())
        }

        fn open(&self, path: &str) -> Result<Box<dyn HidIo>, String> {
            self.opened.lock().unwrap().push(path.to_string());
            if self.open_fail {
                return Err("open failed: simulated".to_string());
            }
            Ok(Box::new(FakeIo {
                state: self.state.clone(),
                closed: self.closed.clone(),
            }))
        }
    }

    fn cfg_with(vid: u16, pid: u16, key: u32, serial: &str) -> Config {
        let mut cfg = Config::from_defaults("builder-platform-test.json");
        cfg.set("hid_vid", json!(vid));
        cfg.set("hid_pid", json!(pid));
        cfg.set("auth_key", json!(key));
        cfg.set("hid_serial", json!(serial));
        cfg
    }

    pub(crate) struct SessionBoard(FakeBackend);
    impl SessionBoard {
        pub(crate) fn new_host(&self) -> RawHidLink {
            built(self.0.clone())
        }
        pub(crate) fn clear_fixture_log(&self) {
            self.0.state.lock().unwrap().writes.clear();
        }

        pub(crate) fn fail_next_write(&self) {
            self.0.state.lock().unwrap().fail_next = 1;
        }

        pub(crate) fn colours(&self) -> Vec<bool> {
            let board = self.0.state.lock().unwrap();
            board
                .writes
                .iter()
                .filter_map(|packet| {
                    let message = codec::verify(packet, board.key, None, &board.nonce);
                    (message.ok && message.cmd == Some(codec::CMD_TRIGGER_STATE))
                        .then(|| codec::payload(packet, board.key)[0] & 1 != 0)
                })
                .collect()
        }

        pub(crate) fn silent(&self, silent: bool) {
            self.0.state.lock().unwrap().session_silent = silent;
        }
        pub(crate) fn held(&self, held: bool) {
            self.0.state.lock().unwrap().session_held = held;
        }
        pub(crate) fn offline(&self, offline: bool) {
            self.0.state.lock().unwrap().session_mouse_offline = offline;
        }
        pub(crate) fn armed(&self) -> bool {
            self.0.state.lock().unwrap().session_armed.unwrap()
        }
    }

    pub(crate) fn session_link() -> (RawHidLink, SessionBoard) {
        let backend = FakeBackend::new();
        backend.state.lock().unwrap().session_armed = Some(true);
        let link = built(backend.clone());
        assert!(link.connect());
        assert!(link.handshake().ok);
        (link, SessionBoard(backend))
    }

    fn built(backend: FakeBackend) -> RawHidLink {
        RawHidLink::with_backend(&cfg_with(0x1038, 0x1820, KEY, ""), Box::new(backend))
    }

    fn built_serial(backend: FakeBackend, serial: &str) -> RawHidLink {
        RawHidLink::with_backend(&cfg_with(0x1038, 0x1820, KEY, serial), Box::new(backend))
    }

    fn with_clock(mut link: RawHidLink, clock: &FakeClock) -> RawHidLink {
        link.clock = clock.reader();
        link
    }

    fn handshake_firmware() -> Handshake {
        Handshake {
            ok: true,
            proto: Some(codec::PROTO_VERSION),
            firmware: Some(codec::FIRMWARE_VERSION),
            ..Handshake::default()
        }
    }

    fn set_firmware(link: &RawHidLink, caps: u32) {
        let mut firmware = handshake_firmware();
        firmware.capabilities = caps;
        link.state.lock().unwrap().firmware = Some(firmware);
    }

    fn tag_frame(kind: u8) -> Vec<u8> {
        let mut frame = vec![0u8; 64];
        frame[0] = kind;
        frame[1] = codec::PROTO_VERSION;
        frame[2] = codec::FIRMWARE_VERSION;
        frame[4] = codec::PUBLIC_TAG as u8;
        frame[5] = (codec::PUBLIC_TAG >> 8) as u8;
        frame[6] = (codec::PUBLIC_TAG >> 16) as u8;
        frame
    }

    /// CMD_STATS_DATA reply; `trigger_on` / `state` set the press bytes.
    fn stats_frame(trigger_on: bool, state: u8) -> Vec<u8> {
        let mut frame = tag_frame(codec::CMD_STATS_DATA);
        frame[22] = state;
        frame[23] = if trigger_on { 0x01 } else { 0x00 };
        frame
    }

    /// Extended (64-byte) status reply carrying the health block + host_timeouts.
    fn extended_stats_frame(host_timeouts: u8) -> Vec<u8> {
        let mut frame = stats_frame(false, 0);
        frame[36] = 0;
        frame[37] = 1;
        frame[38] = 0;
        frame[39] = 0b0000_0111; // usb ready + running + mouse ready
        frame[40..42].copy_from_slice(&2u16.to_le_bytes()); // usb_disconnects
        frame[42..44].copy_from_slice(&1u16.to_le_bytes()); // mouse_disconnects
        frame[44..46].copy_from_slice(&5u16.to_le_bytes());
        frame[54] = 1;
        frame[63] = host_timeouts;
        frame
    }

    fn selftest_reply(mouse_ready: bool, include_mouse: bool) -> Vec<u8> {
        let mut frame = tag_frame(codec::CMD_SELFTEST_DATA);
        frame[8] = 0x0F; // usb, eeprom, watchdog, rawhid
        frame[9] = 0xA5;
        frame[10] = 3;
        frame[11..13].copy_from_slice(&0x1234u16.to_le_bytes());
        if include_mouse {
            frame[16] = 1;
            frame[17] = if mouse_ready { 1 } else { 0 };
            frame[18..20].copy_from_slice(&0x1234u16.to_le_bytes());
            frame[20..22].copy_from_slice(&0x5678u16.to_le_bytes());
            frame[22] = 8;
            frame[23] = 8;
            frame[24] = 8;
            frame[25] = 3;
        }
        frame[26] = 1;
        frame[27..29].copy_from_slice(&0x0234u16.to_le_bytes());
        frame
    }

    // --- wire format ------------------------------------------------------

    #[test]
    fn trigger_sequence_is_independent_of_optional_board_extensions() {
        for (firmware, extra_caps) in [(7, 0), (8, 1 << 7)] {
            let backend = FakeBackend::new();
            {
                let mut board = backend.state.lock().unwrap();
                board.firmware = firmware;
                board.capabilities = codec::CAP_BOARD_TRIGGER | codec::CAP_STATS | extra_caps;
            }
            let link = built(backend.clone());
            assert!(link.connect());
            let info = link.handshake();
            assert!(info.ok, "{info:?}");
            assert_eq!(info.firmware, Some(firmware));
            let nonce = link.state.lock().unwrap().codec.nonce;
            assert!(link.set_gate(&GatePolicy {
                arm: true,
                ..GatePolicy::default()
            }));
            assert!(link.trigger_state(true, 400, false));
            assert!(link.trigger_state(false, 400, false));
            assert!(link.trigger_stop());

            let writes = backend.writes();
            assert_eq!(writes[0][0], codec::CMD_PING);
            let commands: Vec<_> = writes[1..]
                .iter()
                .map(|w| {
                    let frame = codec::verify(w, KEY, None, &nonce);
                    assert!(frame.ok);
                    frame.cmd.unwrap()
                })
                .collect();
            assert_eq!(
                commands,
                [
                    codec::CMD_SET_GATE,
                    codec::CMD_TRIGGER_STATE,
                    codec::CMD_TRIGGER_STATE,
                    codec::CMD_TRIGGER_STOP
                ]
            );
        }
    }

    #[test]
    fn wire_frames_are_authenticated_and_all_commands_decode() {
        let backend = FakeBackend::new();
        let link = built(backend.clone());
        assert!(link.connect());
        assert!(link.connected());
        assert_eq!(backend.opened_paths(), vec!["vendor-path".to_string()]);
        assert_eq!(link.reconnects(), 1);
        assert_eq!(link.list_interfaces().len(), 2);
        let nonce = link.state.lock().unwrap().codec.nonce;

        // click
        let n = link.click().expect("click write");
        assert!(n >= MIN_WRITE_LEN);
        let click = backend.last_write();
        assert_eq!(click.len(), 64);
        let info = codec::verify(&click, KEY, None, &nonce);
        assert!(info.ok, "click frame must be authenticated");
        assert_eq!(info.cmd, Some(codec::CMD_CLICK));

        // timing round-trips
        assert!(link.set_timing(5, 16, 10, 31));
        let timing = backend.last_write();
        assert_eq!(codec::decode_timing(&timing, KEY), Some((5, 16, 10, 31)));
        assert_eq!(
            codec::verify(&timing, KEY, None, &nonce).cmd,
            Some(codec::CMD_SET_TIMING)
        );

        // noise is authenticated, never a click
        assert!(link.send_noise(7, &[0x01, 0x02]));
        let noise = backend.last_write();
        let info = codec::verify(&noise, KEY, None, &nonce);
        assert!(info.ok);
        assert_eq!(info.cmd, Some(codec::CMD_NOISE));
        assert_eq!(info.param, Some(7));
        assert_eq!(codec::payload(&noise, KEY), vec![0x01, 0x02]);
        assert!(!codec::firmware_accepts(&noise, KEY, &nonce));
        assert_eq!(link.packets_sent(), 3);

        // sequence numbers increase and never repeat
        let seqs: Vec<u16> = backend
            .writes()
            .iter()
            .map(|w| codec::verify(w, KEY, None, &nonce).seq.unwrap())
            .collect();
        assert_eq!(seqs.len(), 3);
        assert!(seqs[0] < seqs[1] && seqs[1] < seqs[2], "seqs {seqs:?}");

        // set_gate encodes the complete policy
        let policy = GatePolicy {
            gate_button: "xbutton2".to_string(),
            hold_mode: true,
            dry_run: true,
            gate_required: false,
            arm: true,
            interval_ms: 150,
            jitter_ms: 20,
            max_per_sec: 12,
            ttl_ms: 400,
            pin_len: 0,
            pause_pct: 25,
        };
        assert!(link.set_gate(&policy));
        let gate = backend.last_write();
        assert_eq!(
            codec::verify(&gate, KEY, None, &nonce).cmd,
            Some(codec::CMD_SET_GATE)
        );
        let body = codec::payload(&gate, KEY);
        assert_eq!(body.len(), 10);
        assert_eq!(body[0], 4, "xbutton2 is gate bit 4");
        assert_eq!(
            body[1],
            0x02 | 0x04 | 0x08 | 0x01,
            "hold+dry+no-gate-required+arm flags"
        );
        assert_eq!(u16::from_be_bytes([body[2], body[3]]), 150);
        assert_eq!(u16::from_be_bytes([body[4], body[5]]), 20);
        assert_eq!(body[6], 12);
        assert_eq!(u16::from_be_bytes([body[7], body[8]]), 400);
        assert_eq!(body[9], 25);

        // trigger_state(true, 400, false)
        assert!(link.trigger_state(true, 400, false));
        let state = backend.last_write();
        assert_eq!(
            codec::verify(&state, KEY, None, &nonce).cmd,
            Some(codec::CMD_TRIGGER_STATE)
        );
        assert_eq!(codec::payload(&state, KEY), vec![0x01, 0x01, 0x90]);
        assert!(link.trigger_stop());
        assert_eq!(
            codec::verify(&backend.last_write(), KEY, None, &nonce).cmd,
            Some(codec::CMD_TRIGGER_STOP)
        );

        // persistence and frame policy
        assert!(link.save_policy());
        assert_eq!(
            codec::verify(&backend.last_write(), KEY, None, &nonce).cmd,
            Some(codec::CMD_SAVE)
        );
        assert!(link.load_policy());
        assert_eq!(
            codec::verify(&backend.last_write(), KEY, None, &nonce).cmd,
            Some(codec::CMD_LOAD)
        );
        assert!(link.set_frame_policy(7));
        let policy_frame = backend.last_write();
        assert_eq!(
            codec::verify(&policy_frame, KEY, None, &nonce).cmd,
            Some(codec::CMD_FRAME_POLICY)
        );
        assert_eq!(codec::payload(&policy_frame, KEY), vec![7]);
        assert!(
            !link.set_frame_policy(20),
            "out-of-range pin length must fail"
        );
        assert!(link.last_error().unwrap().contains("frame policy"));
        assert_eq!(link.packets_sent(), 9, "only successful writes count");
    }

    #[test]
    fn alternate_auth_key_is_used_for_frames() {
        let backend = FakeBackend::new();
        let link =
            RawHidLink::with_backend(&cfg_with(0x1038, 0x1820, 42, ""), Box::new(backend.clone()));
        assert!(link.connect());
        link.click().expect("click");
        let payload = backend.last_write();
        assert!(codec::firmware_accepts(&payload, 42, &[0; 4]));
        assert!(!codec::firmware_accepts(&payload, KEY, &[0; 4]));
    }

    // --- interface selection / connect failures --------------------------

    #[test]
    fn interface_selection_prefers_vendor_page_and_honours_serial() {
        let mut backend = FakeBackend::new();
        backend.devices = vec![
            vendor_interface("first", Some("first")),
            vendor_interface("second", Some("second")),
            mouse_interface(),
        ];
        let link = built(backend.clone());
        assert!(!link.connect(), "ambiguous controllers must fail closed");
        assert!(
            link.last_error().unwrap().contains("multiple"),
            "{:?}",
            link.last_error()
        );
        assert!(!link.connected());

        let link = built_serial(backend.clone(), "second");
        assert!(link.connect(), "an explicit serial selects one controller");
        assert_eq!(backend.opened_paths(), vec!["second".to_string()]);
        assert_eq!(link.identity().serial.as_deref(), Some("second"));
        assert_eq!(link.identity().path.as_deref(), Some("second"));

        // Only the mouse collection is present: no vendor RawHID interface.
        backend.devices = vec![mouse_interface()];
        let link = built(backend.clone());
        assert!(!link.connect());
        assert!(
            link.last_error().unwrap().contains("not found"),
            "{:?}",
            link.last_error()
        );

        // Present but no vendor page at all.
        backend.devices = vec![vendor_interface("wrong-usage", None)];
        backend.devices[0].usage = 0x0001;
        let link = built(backend.clone());
        assert!(!link.connect());

        // Board absent.
        backend.devices = vec![vendor_interface("vendor-path", None)];
        backend.present = false;
        let link = built(backend.clone());
        assert!(!link.connect());
        assert!(link.last_error().unwrap().contains("not found"));
    }

    #[test]
    fn a_failing_open_is_reported_not_raised_and_commit_is_clean() {
        let mut backend = FakeBackend::new();
        backend.open_fail = true;
        let link = built(backend.clone());
        assert!(!link.connect());
        assert!(
            link.last_error().unwrap().contains("open failed"),
            "{:?}",
            link.last_error()
        );
        assert!(!link.connected());
        assert_eq!(link.reconnects(), 0);
        assert_eq!(
            link.describe(),
            "disconnected 0x1038:0x1820 (opens=0, last=open failed: simulated)"
        );
    }

    // --- handshake --------------------------------------------------------

    #[test]
    fn handshake_succeeds_and_reports_build_caps_and_board_id() {
        let backend = FakeBackend::new();
        {
            let mut board = backend.state.lock().unwrap();
            board.capabilities = codec::CAP_SELFTEST | codec::CAP_BOARD_ID;
            board.board_id = Some([0xAB; 16]);
            board.build_id = 0x1234;
        }
        let link = built(backend.clone());
        assert!(link.connect());
        let info = link.handshake();
        assert!(info.ok, "{info:?}");
        assert_eq!(info.proto, Some(codec::PROTO_VERSION));
        assert_eq!(info.firmware, Some(codec::FIRMWARE_VERSION));
        assert_eq!(info.key_match, Some(true));
        assert_eq!(info.build, Some(0x1234));
        assert_eq!(info.error, "");
        assert_eq!(info.capabilities, codec::CAP_SELFTEST | codec::CAP_BOARD_ID);
        assert_eq!(
            info.board_id.as_deref(),
            Some("abababababababababababababababab")
        );
        assert_eq!(info.identity.path.as_deref(), Some("vendor-path"));
        assert_eq!(info.to_json()["build"], 0x1234);
        let writes = backend.writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0][0], codec::CMD_PING, "a PING frame was written");
        assert_eq!(writes[0][1], codec::PROTO_VERSION);
        assert_eq!(codec::raw_tag(&writes[0]), Some(codec::PUBLIC_TAG));
        assert!(link.firmware().unwrap().ok);
        // advertised caps are returned as-is when non-zero
        assert_eq!(
            link.capabilities(),
            codec::CAP_SELFTEST | codec::CAP_BOARD_ID
        );
        assert!(link.has_cap(codec::CAP_SELFTEST));
        assert!(!link.has_cap(codec::CAP_EEPROM));
    }

    #[test]
    fn zero_capability_mask_on_a_v4_board_expands_to_legacy_caps() {
        let backend = FakeBackend::new();
        let link = built(backend.clone());
        assert!(link.connect());
        let info = link.handshake();
        assert!(info.ok);
        assert_eq!(info.capabilities, 0);
        assert_eq!(link.capabilities(), codec::LEGACY_V4_CAPS);
        assert!(link.has_cap(codec::CAP_STATS));
        assert!(link.has_cap(codec::CAP_DIAG));
        assert!(!link.has_cap(codec::CAP_SELFTEST));
        // Invalid board id bytes are ignored even when the capability is set.
        let backend = FakeBackend::new();
        {
            let mut board = backend.state.lock().unwrap();
            board.capabilities = codec::CAP_BOARD_ID;
            board.board_id = Some([0u8; 16]);
        }
        let link = built(backend.clone());
        assert!(link.connect());
        assert_eq!(link.handshake().board_id, None);
    }

    #[test]
    fn failed_handshake_does_not_commit_nonce() {
        let backend = FakeBackend::new();
        backend.state.lock().unwrap().answer_ping = false;
        let link = built(backend.clone());
        assert!(link.connect());
        let before = link.state.lock().unwrap().codec.nonce;
        let info = link.handshake_timeout(20, 1);
        assert!(!info.ok);
        assert_eq!(link.state.lock().unwrap().codec.nonce, before);
    }

    #[test]
    fn handshake_failures_are_explained() {
        // Old firmware: no PONG at all.
        let backend = FakeBackend::new();
        backend.state.lock().unwrap().answer_ping = false;
        let link = built(backend.clone());
        assert!(link.connect());
        let info = link.handshake_timeout(50, 1);
        assert!(!info.ok);
        assert!(
            info.error.contains("no PONG") || info.error.contains("pre-v2"),
            "{}",
            info.error
        );

        // A v2+ board built with another AUTH_KEY.
        let backend = FakeBackend::new();
        let link = RawHidLink::with_backend(
            &cfg_with(0x1038, 0x1820, KEY ^ 0xFF, ""),
            Box::new(backend.clone()),
        );
        assert!(link.connect());
        let info = link.handshake_timeout(50, 1);
        assert!(!info.ok);
        assert_eq!(info.key_match, Some(false));
        assert!(info.error.contains("auth_key"), "{}", info.error);

        // Newer/older protocol.
        let backend = FakeBackend::new();
        backend.state.lock().unwrap().proto = 9;
        let link = built(backend.clone());
        assert!(link.connect());
        let info = link.handshake_timeout(50, 1);
        assert!(!info.ok);
        assert!(info.error.contains("protocol"), "{}", info.error);

        // Garbage / untagged replies must not be accepted as a PONG.
        let backend = FakeBackend::new();
        {
            let mut board = backend.state.lock().unwrap();
            board.answer_ping = false;
            board.replies.push_back(vec![0u8; 64]);
            let mut untagged = vec![0u8; 64];
            untagged[0] = codec::CMD_PONG;
            board.replies.push_back(untagged);
        }
        let link = built(backend.clone());
        assert!(link.connect());
        let info = link.handshake_timeout(50, 1);
        assert!(!info.ok, "garbage replies are not a PONG: {info:?}");

        // Not connected at all.
        let link = built(FakeBackend::new());
        let info = link.handshake();
        assert!(!info.ok);
        assert_eq!(info.error, "not connected");
    }

    // --- failure handling / reconnect ------------------------------------

    #[test]
    fn short_writes_fail_and_guarded_click_reconnects_once() {
        let backend = FakeBackend::new();
        backend.state.lock().unwrap().short_write = true;
        let link = built(backend.clone());
        assert!(link.connect());
        assert!(!link.send_click_guarded());
        assert!(
            link.last_error().unwrap().to_lowercase().contains("short"),
            "{:?}",
            link.last_error()
        );
        assert!(link.connected());

        let backend = FakeBackend::new();
        backend.state.lock().unwrap().fail_next = 1;
        let link = built(backend.clone());
        assert!(link.connect());
        assert_eq!(link.reconnects(), 1);
        assert_eq!(backend.opened_paths().len(), 1);
        assert!(
            link.send_click_guarded(),
            "click should succeed after reconnecting"
        );
        assert_eq!(link.reconnects(), 2, "a second open happened");
        assert_eq!(backend.opened_paths().len(), 2);
        let writes = backend.writes();
        assert_eq!(
            writes.len(),
            1,
            "the failed write was not recorded; the retry is on the wire"
        );
        assert_eq!(
            codec::verify(&writes[0], KEY, None, &[0; 4]).cmd,
            Some(codec::CMD_CLICK)
        );
    }

    #[test]
    fn failed_reconnect_attempts_are_throttled() {
        let mut backend = FakeBackend::new();
        backend.present = false;
        let clock = FakeClock::new(100.0);
        let link = with_clock(built(backend.clone()), &clock);
        assert!(!link.connect());
        let before = backend.enumerations.load(Ordering::SeqCst);
        for _ in 0..5 {
            assert!(!link.send_click_guarded());
        }
        let after = backend.enumerations.load(Ordering::SeqCst);
        assert!(
            after - before <= 1,
            "failed reconnects must be throttled, got {}",
            after - before
        );
        clock.advance(0.6);
        assert!(!link.send_click_guarded());
        assert!(
            backend.enumerations.load(Ordering::SeqCst) - before >= 1,
            "a later attempt is allowed after backoff"
        );
    }

    #[test]
    fn closing_is_idempotent_and_writes_after_close_are_handled() {
        let backend = FakeBackend::new();
        let link = built(backend.clone());
        assert!(link.connect());
        let closed_before = backend.closed_count();
        link.close();
        assert!(!link.connected());
        assert_eq!(backend.closed_count(), closed_before + 1);
        assert!(!link.send_noise(0, &[]));
        assert!(matches!(link.click(), Err(LinkError::NotConnected)));
        link.close();
        assert_eq!(
            backend.closed_count(),
            closed_before + 1,
            "close is idempotent"
        );
        assert_eq!(link.firmware(), None);
        assert_eq!(link.peak_stack_bytes(), None);
    }

    #[test]
    fn describe_matches_the_python_shape() {
        let backend = FakeBackend::new();
        let link = built(backend.clone());
        let text = link.describe();
        assert!(text.starts_with("disconnected 0x1038:0x1820"), "{text}");
        assert!(link.connect());
        let text = link.describe();
        assert!(text.starts_with("connected 0x1038:0x1820"), "{text}");
        assert!(text.contains("opens=1"), "{text}");
        link.state.lock().unwrap().last_error = Some("x".to_string());
        link.close();
        assert!(link.describe().contains("last=x"), "{}", link.describe());
    }

    // --- stats polling ----------------------------------------------------

    #[test]
    fn late_reply_is_accepted_once_and_a_timeout_is_counted_once() {
        let backend = FakeBackend::new();
        let clock = FakeClock::new(100.0);
        let link = with_clock(built(backend.clone()), &clock);
        assert!(link.connect());
        set_firmware(&link, 0);

        assert!(link.poll_stats(true).is_none());
        assert_eq!(backend.writes().len(), 1, "a status request was sent");
        clock.set(100.16);
        backend.push_reply(stats_frame(false, 0));
        let reply = link
            .poll_stats(false)
            .expect("queued valid frame must not be lost");
        assert!(reply.late, "100.16 is past the 100.1 window");
        assert_eq!(reply.roundtrip_ms.round() as i64, 160);
        assert_eq!(reply.poll_delay_ms.round() as i64, 160);
        assert_eq!(link.stats_timeout_count(), 0);
        assert_eq!(link.stats_reply_count(), 1, "the late reply was accepted");
        assert_eq!(link.stats_late_reply_count(), 1);
        assert_eq!(link.stats_consecutive_misses(), 0);
        assert!(link.connected());

        // A new request times out when nothing arrives; the handle stays alive.
        assert!(link.poll_stats(true).is_none());
        clock.set(100.40);
        assert!(link.poll_stats(false).is_none());
        assert_eq!(link.stats_timeout_count(), 1);
        assert_eq!(link.stats_consecutive_misses(), 1, "a timeout is a miss");
        assert!(link.connected());

        // A stale late packet after a timeout is drained before the next request.
        backend.push_reply(stats_frame(true, 0));
        assert!(link.poll_stats(true).is_none());
        assert_eq!(link.stats_timeout_count(), 1);
        backend.push_reply(stats_frame(false, 0));
        let reply = link
            .poll_stats(false)
            .expect("fresh reply after the stale one");
        assert!(
            !reply.trigger_on,
            "the stale packet cannot satisfy the new request"
        );
        assert!(!reply.late, "the fresh reply arrived inside the window");
        assert_eq!(link.stats_reply_count(), 2);
        assert_eq!(link.stats_late_reply_count(), 1);
        assert_eq!(link.stats_consecutive_misses(), 0, "a reply resets misses");
    }

    #[test]
    fn stats_io_loss_retires_the_handle_in_every_mode() {
        for mode in ["poll", "read"] {
            for operation in ["read", "write"] {
                let backend = FakeBackend::new();
                let link = built(backend.clone());
                assert!(link.connect());
                {
                    let mut board = backend.state.lock().unwrap();
                    if operation == "read" {
                        board.fail_read = true;
                    } else {
                        board.fail_write = true;
                    }
                }
                if mode == "poll" {
                    link.poll_stats(true);
                    link.poll_stats(false);
                } else {
                    link.read_stats(100);
                }
                assert!(
                    !link.connected(),
                    "{mode}/{operation}: handle must be retired"
                );
                assert_eq!(backend.closed_count(), 1, "{mode}/{operation}: close once");
                assert_eq!(link.stats_io_error_count(), 1, "{mode}/{operation}");
                assert_eq!(link.stats_timeout_count(), 0, "{mode}/{operation}");
                assert!(
                    link.state.lock().unwrap().stats_pending_until.is_none(),
                    "{mode}/{operation}: pending cleared"
                );
                assert!(
                    link.last_error().is_some(),
                    "{mode}/{operation}: last_error populated"
                );
            }
        }
    }

    #[test]
    fn sync_timeout_keeps_a_live_handle_and_truncated_frames_are_ignored() {
        let backend = FakeBackend::new();
        let clock = FakeClock::new(100.0);
        let link = with_clock(built(backend.clone()), &clock);
        assert!(link.connect());
        set_firmware(&link, 0);

        // An empty drain, a sent request and then no replies: sync timeout.
        clock.set_step(0.01);
        assert!(link.read_stats(100).is_none());
        assert_eq!(link.stats_sync_timeout_count(), 1);
        assert_eq!(link.stats_timeout_count(), 0);
        assert!(
            link.connected(),
            "a responsive handle is not closed on a sync timeout"
        );

        // A queued unsolicited frame is stale before a synchronous request:
        // read_stats drains it and never treats it as the reply to CMD_STATS.
        backend.push_reply(stats_frame(false, 0)[..21].to_vec());
        backend.push_reply(stats_frame(false, 1));
        assert!(
            link.read_stats(100).is_none(),
            "unsolicited queued frames are drained"
        );

        // For the outstanding non-blocking request, a truncated frame (< 24
        // bytes) cannot confirm idle; the next full frame can.
        assert!(link.poll_stats(true).is_none());
        backend.push_reply(stats_frame(false, 0)[..21].to_vec());
        backend.push_reply(stats_frame(false, 1));
        assert!(
            link.poll_stats(false).is_none(),
            "truncated frame is ignored"
        );
        let info = link
            .poll_stats(false)
            .expect("full frame after truncated one");
        assert_eq!(info.state, 1);
        assert!(!info.trigger_on);
    }

    #[test]
    fn stats_json_contains_python_keys_and_excludes_absent_blocks() {
        let mut frame = stats_frame(false, 0);
        frame[8] = 0x10;
        frame[20] = 0x07;
        let stats = Stats {
            frame: codec::parse_stats_frame(&frame).unwrap(),
            late: true,
            roundtrip_ms: 12.5,
            poll_delay_ms: 3.5,
        };
        let json = stats.to_json();
        assert_eq!(json["reports"], 7);
        assert_eq!(json["late"], true);
        assert_eq!(json["roundtrip_ms"], 12.5);
        assert!(
            json.get("usb_host_ready").is_none(),
            "absent health block must be omitted"
        );
        assert!(json.get("clicks").is_some());
        assert!(!stats.trigger_on); // Deref<Target = StatsFrame>
        assert_eq!(stats.as_frame().reports, 7);
    }

    // --- mouse metadata ---------------------------------------------------

    #[test]
    fn mouse_metadata_is_requested_only_for_capable_boards_and_never_blocks() {
        let backend = FakeBackend::new();
        {
            let mut board = backend.state.lock().unwrap();
            board.capabilities = codec::CAP_SELFTEST;
        }
        let clock = FakeClock::new(100.0);
        let link = with_clock(built(backend.clone()), &clock);
        assert!(link.connect());
        let hs = link.handshake();
        assert!(hs.ok);
        assert!(link.has_cap(codec::CAP_SELFTEST));

        // Before any extended status there is no mouse epoch: do not ask.
        assert!(!link.request_mouse_info());

        // The extended status supplies the health block (epoch) needed first.
        backend.push_reply(stats_frame(false, 0));
        assert!(link.poll_stats(true).is_none());
        let stats = link.poll_stats(false).expect("initial status");
        assert_eq!(stats.reports, 0);
        backend.push_reply(extended_stats_frame(7));
        assert!(link.poll_stats(true).is_none());
        let stats = link.poll_stats(false).expect("extended status");
        assert_eq!(stats.usb_host_ready, Some(true));
        assert_eq!(stats.mouse_ready, Some(true));
        assert_eq!(stats.usb_disconnects, Some(2));
        assert_eq!(stats.mouse_disconnects, Some(1));
        assert_eq!(stats.host_timeouts, Some(7));
        let json = stats.to_json();
        assert_eq!(json["usb_host_ready"], true);
        assert_eq!(json["host_timeouts"], 7);
        assert!(link.state.lock().unwrap().mouse_epoch.is_some());

        let writes_before = backend.writes().len();
        assert!(
            link.request_mouse_info(),
            "capable board can be asked for mouse info"
        );
        assert_eq!(
            backend.writes().len(),
            writes_before + 1,
            "request writes CMD_SELFTEST"
        );
        // A pending mouse request is serviced by poll_stats without returning stats.
        backend.push_reply(selftest_reply(true, true));
        assert!(link.poll_stats(false).is_none());
        let mouse = link.mouse_info().expect("mouse metadata extracted");
        assert_eq!(mouse.mouse_vid, Some(0x1234));
        assert_eq!(mouse.mouse_pid, Some(0x5678));
        assert_eq!(mouse.mouse_report_len, Some(8));
        assert_eq!(link.peak_stack_bytes(), Some(0x0234));
        let health = link.controller_health().expect("health stored");
        assert!(health.usb_ready && health.eeprom_ok && health.watchdog && health.rawhid);
        assert_eq!(health.build, Some(0x1234));
        let json = selftest_to_json(&health);
        assert_eq!(json["mouse_vid"], 0x1234);
        assert_eq!(json["peak_stack_bytes"], 0x0234);

        // A fresh disconnected self-test replaces stale mouse data.
        assert!(link.request_mouse_info());
        backend.push_reply(selftest_reply(false, true));
        assert!(link.poll_stats(false).is_none());
        assert!(link.mouse_info().is_none());
        assert_eq!(link.controller_health().unwrap().mouse_ready, Some(false));

        // Close invalidates stack telemetry and mouse info.
        link.close();
        assert_eq!(link.peak_stack_bytes(), None);
        assert!(link.mouse_info().is_none());
    }

    // --- selftest ---------------------------------------------------------

    #[test]
    fn read_selftest_parses_flags_mouse_block_and_stack() {
        let backend = FakeBackend::new();
        let clock = FakeClock::auto(100.0, 0.01);
        let mut link = with_clock(built(backend.clone()), &clock);
        assert!(link.connect());
        set_firmware(&link, 0);
        backend.push_reply(selftest_reply(true, true));
        let info = link.read_selftest(100).expect("selftest reply");
        assert_eq!(info.proto, codec::PROTO_VERSION);
        assert_eq!(info.firmware, codec::FIRMWARE_VERSION);
        assert!(info.usb_ready && info.eeprom_ok && info.watchdog && info.rawhid);
        assert_eq!(info.ee_magic, Some(0xA5));
        assert_eq!(info.ee_version, Some(3));
        assert_eq!(info.build, Some(0x1234));
        assert_eq!(info.mouse_ready, Some(true));
        assert_eq!(info.mouse_vid, Some(0x1234));
        assert_eq!(info.mouse_pid, Some(0x5678));
        assert_eq!(info.mouse_report_len, Some(8));
        assert_eq!(info.peak_stack_bytes, Some(0x0234));
        assert!(link.controller_health().is_some());

        // No reply: returns None after the timeout, handle stays open.
        let clock = FakeClock::auto(200.0, 0.01);
        link.clock = clock.reader();
        assert!(link.read_selftest(100).is_none());
        assert!(link.connected());
    }

    // --- report sampler ---------------------------------------------------

    #[test]
    fn diag_sampler_collects_rows_and_detects_summary_and_missing_rows() {
        let backend = FakeBackend::new();
        let clock = FakeClock::auto(100.0, 0.01);
        let link = with_clock(built(backend.clone()), &clock);
        assert!(link.connect());

        let frames = link.collect_diag(200, true, 0.1);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames.iter().map(|f| f.count).max(), Some(4242));
        assert!(frames.iter().any(|f| f.forwarded));
        assert!(frames.iter().any(|f| f.filtered));
        assert_eq!(link.last_diag_error(), None);
        let writes = backend.writes();
        assert_eq!(
            codec::verify(writes.last().unwrap(), KEY, None, &[0; 4]).cmd,
            Some(codec::CMD_DIAG)
        );
        let json = diag_to_json(frames.last().unwrap());
        assert!(json.get("length").is_some() && json.get("count").is_some());

        // Modern firmware: summary follows the advertised rows and is not counted.
        let backend = FakeBackend::new();
        {
            let mut board = backend.state.lock().unwrap();
            board.diag_frames = vec![
                (6, 42, true, [0, 0, 0, 0]),
                (codec::DIAG_SUMMARY_LEN, 50, false, [0, 0, 0, 0]),
            ];
            board.diag_total = Some(1);
        }
        let link = with_clock(built(backend.clone()), &FakeClock::auto(100.0, 0.01));
        assert!(link.connect());
        let frames = link.collect_diag(100, false, 0.1);
        assert_eq!(
            frames.iter().map(|f| f.length).collect::<Vec<_>>(),
            vec![6, codec::DIAG_SUMMARY_LEN]
        );
        assert_eq!(link.last_diag_error(), None);

        // Missing row: partial data is returned with an explicit error.
        let backend = FakeBackend::new();
        {
            let mut board = backend.state.lock().unwrap();
            board.diag_frames = vec![(6, 42, true, [0, 0, 0, 0])];
            board.diag_total = Some(2);
        }
        let link = with_clock(built(backend.clone()), &FakeClock::auto(100.0, 0.01));
        assert!(link.connect());
        let frames = link.collect_diag(100, false, 0.05);
        assert_eq!(frames.len(), 1);
        assert_eq!(
            link.last_diag_error().as_deref(),
            Some("board returned 1 of 2 sample rows")
        );

        // No reply at all.
        let backend = FakeBackend::new();
        backend.state.lock().unwrap().diag_frames = Vec::new();
        let link = with_clock(built(backend.clone()), &FakeClock::auto(100.0, 0.01));
        assert!(link.connect());
        assert!(link.collect_diag(100, false, 0.05).is_empty());
        assert_eq!(
            link.last_diag_error().as_deref(),
            Some("board did not return samples")
        );

        // Disconnected.
        let link = built(FakeBackend::new());
        assert!(link.collect_diag(100, true, 0.05).is_empty());
        assert_eq!(
            link.last_diag_error().as_deref(),
            Some("board disconnected")
        );
    }

    // --- board registration / diagnostics ---------------------------------

    #[test]
    fn board_registration_requires_stock_identity_and_capability() {
        let backend = FakeBackend::new();
        let link = built(backend.clone());
        assert!(link.connect());
        set_firmware(&link, codec::CAP_BOARD_ID);
        let board_id = [0x11u8; 16];
        assert!(link.register_board(&board_id));
        let frame = backend.last_write();
        assert_eq!(
            codec::verify(&frame, KEY, None, &[0; 4]).cmd,
            Some(codec::CMD_BOARD_REGISTER)
        );
        assert_eq!(codec::payload(&frame, KEY), board_id.to_vec());
        assert!(!link.register_board(&[0u8; 16]), "all-zero id is invalid");
        assert!(
            !link.register_board(&[0xFFu8; 16]),
            "all-0xFF id is invalid"
        );
        assert!(!link.register_board(&[1u8; 15]), "short id is invalid");
        // Without CAP_BOARD_ID registration is refused.
        set_firmware(&link, 0);
        assert!(!link.register_board(&board_id));
        // A non-stock VID/PID is refused even with the capability.
        let backend = FakeBackend::new();
        let link = RawHidLink::with_backend(&cfg_with(0x1234, 0x5678, KEY, ""), Box::new(backend));
        assert!(link.connect());
        set_firmware(&link, codec::CAP_BOARD_ID);
        assert!(!link.register_board(&board_id));
    }

    #[test]
    fn diagnose_explains_missing_vendor_interface_and_wrong_pid() {
        // Only the mouse collection is present -> vendor driver failure mode.
        let mut backend = FakeBackend::new();
        backend.devices = vec![mouse_interface()];
        let link = built(backend);
        let info = link.diagnose();
        assert!(info.device_present);
        assert!(!info.vendor_present);
        assert!(
            info.hint.contains("RawHID") && info.hint.contains("Silune.exe --usb-info"),
            "{}",
            info.hint
        );
        let text = link.diagnosis_text();
        assert!(
            text.contains("HID 0x1038:0x1820 - 1 interface(s)"),
            "{text}"
        );
        assert!(text.contains("product='Rival 3'"), "{text}");
        assert!(text.contains("  ! "), "hint lines are indented: {text}");

        // Everything present -> no hint.
        let backend = FakeBackend::new();
        let link = built(backend);
        let info = link.diagnose();
        assert!(info.vendor_present);
        assert_eq!(info.hint, "");
        assert!(link.diagnosis_text().contains("RawHID/vendor"));
        assert!(info.to_json()["interfaces"].is_array());

        // Absent -> not plugged in; wrong PID candidates are reported.
        let mut backend = FakeBackend::new();
        backend.devices = vec![
            HidDeviceInfo {
                path: "candidate-mouse".into(),
                vendor_id: 0x1038,
                product_id: 0x1824,
                usage_page: 1,
                usage: 2,
                interface_number: Some(0),
                product: Some("Rival 3".into()),
                manufacturer: None,
                serial: None,
            },
            HidDeviceInfo {
                path: "candidate-vendor".into(),
                vendor_id: 0x1038,
                product_id: 0x1824,
                usage_page: 0xFFC0,
                usage: 0x0C00,
                interface_number: Some(0),
                product: Some("Rival 3".into()),
                manufacturer: None,
                serial: None,
            },
            HidDeviceInfo {
                path: "other".into(),
                vendor_id: 0x046D,
                product_id: 0x1234,
                usage_page: 1,
                usage: 2,
                interface_number: None,
                product: Some("Mouse".into()),
                manufacturer: None,
                serial: None,
            },
        ];
        // No 0x1038:0x1820 collection is present; the other PID is visible.
        let link = built(backend);
        let info = link.diagnose();
        assert!(!info.device_present);
        assert!(info.hint.contains("not plugged in"), "{}", info.hint);
        assert_eq!(info.other_pids.len(), 1);
        assert_eq!(
            (info.other_pids[0].vid, info.other_pids[0].pid),
            (0x1038, 0x1824)
        );
        assert_eq!(info.other_pids[0].usage_pages, vec![1, 0xFFC0]);
        assert!(info.hint.contains("flashed"), "{}", info.hint);
        assert!(info.hint.contains("0x1824"), "{}", info.hint);
        assert!(info.hint.contains("config.json"), "{}", info.hint);
    }

    // --- confirm_stop -----------------------------------------------------

    struct StopFake {
        connected: AtomicBool,
        stop_ok: AtomicBool,
        stop_calls: AtomicUsize,
        stats_calls: AtomicUsize,
        replies: Mutex<VecDeque<Option<Stats>>>,
    }

    impl StopFake {
        fn new(stop_ok: bool, replies: Vec<Option<Stats>>) -> Self {
            Self {
                connected: AtomicBool::new(true),
                stop_ok: AtomicBool::new(stop_ok),
                stop_calls: AtomicUsize::new(0),
                stats_calls: AtomicUsize::new(0),
                replies: Mutex::new(replies.into()),
            }
        }
    }

    impl HidLink for StopFake {
        fn connected(&self) -> bool {
            self.connected.load(Ordering::SeqCst)
        }
        fn trigger_stop(&self) -> bool {
            self.stop_calls.fetch_add(1, Ordering::SeqCst);
            self.stop_ok.load(Ordering::SeqCst)
        }
        fn read_stats(&self, _timeout_ms: u32) -> Option<Stats> {
            self.stats_calls.fetch_add(1, Ordering::SeqCst);
            self.replies.lock().unwrap().pop_front().flatten()
        }
    }

    fn status(trigger_on: bool, color_present: bool, state: u8) -> Stats {
        let mut frame = stats_frame(trigger_on, state);
        if color_present {
            frame[23] |= 0x02;
        }
        Stats {
            frame: codec::parse_stats_frame(&frame).unwrap(),
            ..Stats::default()
        }
    }

    #[test]
    fn confirm_stop_waits_for_a_fresh_idle_status() {
        let idle = status(false, false, 0);
        let pending = status(false, false, 1);

        let link = StopFake::new(true, vec![Some(pending.clone()), Some(idle.clone())]);
        assert!(
            confirm_stop(&link),
            "STOP waits for the pending press to clear"
        );
        assert_eq!(link.stop_calls.load(Ordering::SeqCst), 1);
        assert_eq!(link.stats_calls.load(Ordering::SeqCst), 2);

        let link = StopFake::new(true, vec![Some(pending.clone()), Some(pending.clone())]);
        assert!(
            !confirm_stop(&link),
            "a written STOP with a pending click is unconfirmed"
        );
        assert_eq!(link.stats_calls.load(Ordering::SeqCst), 2);

        let link = StopFake::new(true, vec![None, None]);
        assert!(
            !confirm_stop(&link),
            "a written STOP with no telemetry is unconfirmed"
        );

        let link = StopFake::new(false, vec![Some(idle), Some(status(false, false, 0))]);
        assert!(
            !confirm_stop(&link),
            "failed STOP write remains unconfirmed"
        );
        assert_eq!(
            link.stats_calls.load(Ordering::SeqCst),
            0,
            "failed STOP write must not poll stale stats"
        );

        // A non-idle color state is also unconfirmed.
        let link = StopFake::new(
            true,
            vec![Some(status(false, true, 0)), Some(status(false, true, 0))],
        );
        assert!(!confirm_stop(&link));
    }

    // --- public constructors ----------------------------------------------

    #[test]
    fn new_from_config_does_not_touch_hardware_until_connect() {
        let cfg = Config::from_defaults("builder-platform-test.json");
        let link = RawHidLink::new(&cfg);
        assert!(!link.connected());
        assert_eq!(link.vid(), 0x1038);
        assert_eq!(link.pid(), 0x1820);
        assert_eq!(link.serial(), "");
        let link = RawHidLink::from_parts(0x1111, 0x2222, 7, "  serial-x  ");
        assert_eq!(link.serial(), "serial-x");
        assert_eq!(link.key(), 7);
        assert!(!link.connected());
    }

    #[test]
    fn raw_hid_link_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<RawHidLink>();
    }
}
