//! RawHID packet codec — protocol v5 (mirrors firmware/src/main.cpp and the
//! original Python implementation in core/codec.py).
//!
//! The frame layout, mixer, MAC and parser offsets are byte-for-byte compatible
//! with firmware v7. Do not "improve" the arithmetic here without a firmware
//! contract change: the board shares the exact same mixer.

use rand::RngCore;
use thiserror::Error;

pub const PROTO_VERSION: u8 = 5;
/// v8 adds CMD_AIM_MOVE (CAP_AIM_MOVE). v7 boards still work for the
/// colour trigger; the runner gates aim on the new capability bit.
pub const FIRMWARE_VERSION: u8 = 8;

pub const CMD_CLICK: u8 = 0x01;
pub const CMD_SET_TIMING: u8 = 0x02;
pub const CMD_PING: u8 = 0x03;
pub const CMD_DIAG: u8 = 0x04;
pub const CMD_FRAME_POLICY: u8 = 0x05;
pub const CMD_STATS: u8 = 0x06;
pub const CMD_TRIGGER_STATE: u8 = 0x07;
pub const CMD_SET_GATE: u8 = 0x08;
pub const CMD_TRIGGER_STOP: u8 = 0x09;
pub const CMD_SAVE: u8 = 0x0A;
pub const CMD_LOAD: u8 = 0x0B;
pub const CMD_SELFTEST: u8 = 0x0C;
pub const CMD_BOARD_REGISTER: u8 = 0x0E;
pub const CMD_AIM_MOVE: u8 = 0x0F;
pub const CMD_NOISE: u8 = 0xFF;
pub const CMD_PONG: u8 = 0x83;
pub const CMD_DIAG_DATA: u8 = 0x84;
pub const CMD_STATS_DATA: u8 = 0x86;
pub const CMD_SELFTEST_DATA: u8 = 0x8C;

pub const CAP_BOARD_TRIGGER: u32 = 1 << 0;
pub const CAP_EEPROM: u32 = 1 << 1;
pub const CAP_STATS: u32 = 1 << 2;
pub const CAP_DIAG: u32 = 1 << 3;
pub const CAP_FRAME_POLICY: u32 = 1 << 4;
pub const CAP_SELFTEST: u32 = 1 << 5;
pub const CAP_WATCHDOG: u32 = 1 << 6;
pub const CAP_AIM_MOVE: u32 = 1 << 7;
pub const CAP_BOARD_ID: u32 = 1 << 8;
pub const BOARD_ID_SIZE: usize = 16;
pub const LEGACY_V4_CAPS: u32 =
    CAP_BOARD_TRIGGER | CAP_EEPROM | CAP_STATS | CAP_DIAG | CAP_FRAME_POLICY;

pub const PACKET_SIZE: usize = 64;
pub const MAX_PAYLOAD: usize = PACKET_SIZE - 10;
pub const PUBLIC_TAG: u32 = 0x005A_17C3;
pub const MAX_TRACKED_LEN: usize = 16;
pub const DIAG_SUMMARY_LEN: u8 = 0xFF;
pub const DIAG_SAMPLE_BYTES: usize = 4;
pub const DIAG_FRAME_LEN: usize = 24;
pub const STATS_FRAME_LEN: usize = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateKind {
    Mouse(u8),
    Key(&'static str),
    None,
}

fn known_gate_button(key: &str) -> Option<u8> {
    Some(match key {
        "left" | "lmb" | "0x01" => 0,
        "right" | "rmb" | "0x02" => 1,
        "middle" | "mmb" | "wheel" | "0x04" => 2,
        "xbutton1" | "m4" | "back" | "0x05" => 3,
        "xbutton2" | "m5" | "forward" | "0x06" => 4,
        "none" => 0xFF,
        _ => return None,
    })
}

fn known_key_gate(key: &str) -> Option<&'static str> {
    Some(match key {
        "lalt" | "leftalt" | "left_alt" | "0xa4" => "lalt",
        "ralt" | "rightalt" | "right_alt" | "0xa5" => "ralt",
        "alt" | "0x12" => "alt",
        "lctrl" | "0xa2" => "lctrl",
        "rctrl" | "0xa3" => "rctrl",
        "ctrl" | "control" | "0x11" => "ctrl",
        "lshift" | "0xa0" => "lshift",
        "rshift" | "0xa1" => "rshift",
        "shift" | "0x10" => "shift",
        _ => return None,
    })
}

/// How the gate must be evaluated: mouse bit, keyboard key, or no gate.
/// An unrecognised value falls back to XButton2, never to "no gate".
pub fn gate_kind(name: &str, default: GateKind) -> GateKind {
    let key = name.trim().to_lowercase();
    if matches!(key.as_str(), "none" | "off" | "disabled") {
        return GateKind::None;
    }
    if let Some(bit) = known_gate_button(&key) {
        return if bit == 0xFF {
            GateKind::None
        } else {
            GateKind::Mouse(bit)
        };
    }
    if let Some(key_name) = known_key_gate(&key) {
        return GateKind::Key(key_name);
    }
    let parsed = if let Some(hex) = key.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).ok()
    } else {
        key.parse::<u32>().ok()
    };
    if let Some(code) = parsed {
        let hex = format!("0x{code:02x}");
        if let Some(bit) = known_gate_button(&hex) {
            return if bit == 0xFF {
                GateKind::None
            } else {
                GateKind::Mouse(bit)
            };
        }
        if let Some(key_name) = known_key_gate(&hex) {
            return GateKind::Key(key_name);
        }
    }
    default
}

/// Resolve a gate name or code to the board's physical mouse-button bit, or
/// 0xFF for a keyboard gate / no gate.
pub fn gate_bit_for(name: &str, default: u8) -> u8 {
    match gate_kind(name, GateKind::Mouse(default)) {
        GateKind::Mouse(bit) => bit,
        GateKind::Key(_) | GateKind::None => 0xFF,
    }
}

/// The gate as a Windows key name for the PC-side check, if it is a mouse
/// button. None means no PC-side key check is needed.
pub fn gate_hotkey_name(name: &str) -> Option<&'static str> {
    match gate_kind(name, GateKind::Mouse(4)) {
        GateKind::None => None,
        GateKind::Key(key) => Some(key),
        GateKind::Mouse(bit) => match bit {
            0 => Some("left"),
            1 => Some("right"),
            2 => Some("middle"),
            3 => Some("xbutton1"),
            4 => Some("xbutton2"),
            _ => None,
        },
    }
}

/// The keyed mixer used for tags and fingerprints (mirrored in firmware).
pub fn mix32(cmd: u8, param: u8, seq: u16, key: u32) -> u32 {
    let mut h = key ^ 0x9E37_79B9;
    h = (h ^ (cmd as u32)).wrapping_mul(0x85EB_CA6B);
    h = (h ^ (param as u32)).wrapping_mul(0xC2B2_AE35);
    h = (h ^ ((seq & 0xFF) as u32)).wrapping_mul(0x27D4_EB2F);
    h = (h ^ (((seq >> 8) & 0xFF) as u32)).wrapping_mul(0x1656_67B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2545_F491);
    h ^= h >> 13;
    h
}

pub fn tag24(cmd: u8, param: u8, seq: u16, key: u32) -> u32 {
    mix32(cmd, param, seq, key) & 0x00FF_FFFF
}

fn rotl32(x: u32, n: u32) -> u32 {
    x.rotate_left(n)
}

/// 40-bit keyed MAC over the frame, bound to the session nonce.
///
/// This is engineering-grade integrity, not a cryptographic boundary: the key
/// is stored locally. It prevents frames from another session or a wrong key
/// from driving the board.
pub fn mac40(key: u32, nonce: &[u8], cmd: u8, param: u8, seq: u16, payload: &[u8]) -> u64 {
    let mut n = [0u8; 4];
    let take = nonce.len().min(4);
    n[..take].copy_from_slice(&nonce[..take]);
    let n32 = u32::from_le_bytes(n);
    let mut a = key ^ n32 ^ 0x9E37_79B9;
    let mut b = rotl32(key, 7) ^ (!n32) ^ 0x85EB_CA6B;
    // Hot path: hash the five-byte header and payload in place. No temporary
    // Vec is allocated for every trigger state refresh.
    let mut index = 0u32;
    let feed = |x: u8, index: &mut u32, a: &mut u32, b: &mut u32| {
        *a = mix32(
            a.wrapping_add(x as u32).wrapping_add(*index) as u8,
            *b as u8,
            0x5A,
            key,
        );
        *b = mix32((*b ^ x as u32) as u8, *a as u8, 0xC3, key);
        *index += 1;
    };
    let header = [cmd, param, (seq >> 8) as u8, seq as u8, payload.len() as u8];
    for x in header {
        feed(x, &mut index, &mut a, &mut b);
    }
    for &x in payload {
        feed(x, &mut index, &mut a, &mut b);
    }
    ((a & 0x00FF_FFFF) as u64) | (((b & 0xFFFF) as u64) << 24)
}

/// 24-bit fingerprint of the key, reported by PONG.
pub fn key_fingerprint(key: u32) -> u32 {
    mix32(0xA5, 0x5A, 0, key) & 0x00FF_FFFF
}

fn key_bytes(key: u32) -> [u8; 4] {
    key.to_le_bytes()
}

fn pad_into(seq: u16, key: u32, start: usize, out: &mut [u8]) {
    let mut state = mix32(0x44, start as u8, seq, key);
    for slot in out.iter_mut() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *slot = (state >> 16) as u8;
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CodecError {
    #[error("Mouse reports must be 3..15 bytes or 0 for automatic detection")]
    InvalidReportLength,
    #[error("Invalid mouse report length")]
    InvalidPinLength,
}

/// Stateful encoder; owns the 16-bit sequence counter and current nonce.
/// Share it behind a mutex when the console and trigger threads both send.
#[derive(Debug, Clone)]
pub struct Codec {
    pub key: u32,
    pub seq: u16,
    pub nonce: [u8; 4],
}

impl Codec {
    pub fn new(key: u32) -> Self {
        Self {
            key,
            seq: 0,
            nonce: [0; 4],
        }
    }

    pub fn with_state(key: u32, seq: u16, nonce: [u8; 4]) -> Self {
        Self { key, seq, nonce }
    }

    pub fn next_seq(&mut self) -> u16 {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        seq
    }

    /// Build a frame with an explicit sequence and optional MAC.
    pub fn build_with(
        &self,
        cmd: u8,
        param: u8,
        payload: &[u8],
        seq: u16,
        mac: Option<u64>,
    ) -> [u8; PACKET_SIZE] {
        let payload = &payload[..payload.len().min(MAX_PAYLOAD)];
        let mac = mac.unwrap_or_else(|| mac40(self.key, &self.nonce, cmd, param, seq, payload));
        let kb = key_bytes(self.key);
        let mut buf = [0u8; PACKET_SIZE];
        buf[0] = cmd ^ kb[0];
        buf[1] = param ^ kb[1];
        buf[2] = ((seq >> 8) as u8) ^ kb[2];
        buf[3] = (seq as u8) ^ kb[3];
        let mut ks = [0u8; 5];
        pad_into(seq, self.key, 4, &mut ks);
        for i in 0..5 {
            buf[4 + i] = ((mac >> (8 * i)) as u8) ^ ks[i];
        }
        buf[9] = (payload.len() as u8) ^ kb[0];
        for (i, b) in payload.iter().enumerate() {
            buf[10 + i] = b ^ kb[i % 4];
        }
        let pad_start = 10 + payload.len();
        let pad_count = PACKET_SIZE - pad_start;
        let mut pad_buf = [0u8; PACKET_SIZE];
        pad_into(seq, self.key, pad_start, &mut pad_buf[..pad_count]);
        for i in 0..pad_count {
            buf[pad_start + i] = pad_buf[i] ^ kb[i % 4];
        }
        buf
    }

    pub fn build(&mut self, cmd: u8, param: u8, payload: &[u8]) -> [u8; PACKET_SIZE] {
        let seq = self.next_seq();
        self.build_with(cmd, param, payload, seq, None)
    }

    pub fn click(&mut self) -> [u8; PACKET_SIZE] {
        self.build(CMD_CLICK, 0, &[])
    }

    pub fn timing(&mut self, dmin: i64, dmax: i64, hmin: i64, hmax: i64) -> [u8; PACKET_SIZE] {
        let clamp = |v: i64| v.clamp(1, 254) as u8;
        self.build(
            CMD_SET_TIMING,
            0,
            &[clamp(dmin), clamp(dmax), clamp(hmin), clamp(hmax)],
        )
    }

    pub fn noise(&mut self, param: u8, tail: &[u8]) -> [u8; PACKET_SIZE] {
        self.build(CMD_NOISE, param, tail)
    }

    pub fn diag(&mut self, duration_ms: i64, reset: bool) -> [u8; PACKET_SIZE] {
        let dur = duration_ms.clamp(100, 30_000) as u16;
        self.build(
            CMD_DIAG,
            0,
            &[(dur >> 8) as u8, dur as u8, if reset { 1 } else { 0 }],
        )
    }

    pub fn frame_policy(&mut self, length: i64) -> Result<[u8; PACKET_SIZE], CodecError> {
        let ln = length as u8;
        if length != 0 && !(3..MAX_TRACKED_LEN as i64).contains(&length) {
            return Err(CodecError::InvalidReportLength);
        }
        Ok(self.build(CMD_FRAME_POLICY, 0, &[ln]))
    }

    pub fn stats(&mut self) -> [u8; PACKET_SIZE] {
        self.build(CMD_STATS, 0, &[])
    }

    pub fn trigger_state(&mut self, present: bool, ttl_ms: i64, stop: bool) -> [u8; PACKET_SIZE] {
        let mut state = 0u8;
        if present {
            state |= 0x01;
        }
        if stop {
            state |= 0x02;
        }
        let ttl = ttl_ms.clamp(0, 5000) as u16;
        self.build(
            CMD_TRIGGER_STATE,
            if present { 1 } else { 0 },
            &[state, (ttl >> 8) as u8, ttl as u8],
        )
    }

    /// Relative aim step for the board firmware (CMD_AIM_MOVE): signed i16 LE
    /// dx, dy. The firmware adds it to the same pending-move path as the
    /// physical mouse and emits HID `Mouse.move`; no WinAPI mouse injection.
    pub fn aim_move(&mut self, dx: i16, dy: i16) -> [u8; PACKET_SIZE] {
        let x = dx.to_le_bytes();
        let y = dy.to_le_bytes();
        self.build(CMD_AIM_MOVE, 0, &[x[0], x[1], y[0], y[1]])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_gate(
        &mut self,
        gate_button: &str,
        hold_mode: bool,
        dry_run: bool,
        gate_required: bool,
        arm: bool,
        interval_ms: i64,
        jitter_ms: i64,
        max_per_sec: i64,
        ttl_ms: i64,
        pin_len: i64,
        pause_pct: i64,
    ) -> Result<[u8; PACKET_SIZE], CodecError> {
        let bit = gate_bit_for(gate_button, 4);
        let mut flags = 0u8;
        if hold_mode {
            flags |= 0x02;
        }
        if dry_run {
            flags |= 0x04;
        }
        if !gate_required {
            flags |= 0x08;
        }
        if arm {
            flags |= 0x01;
        }
        let interval = interval_ms.clamp(1, 60_000) as u16;
        let jitter = jitter_ms.clamp(0, 5000) as u16;
        let ttl = ttl_ms.clamp(50, 5000) as u16;
        let cap = max_per_sec.clamp(0, 255) as u8;
        let pause = pause_pct.clamp(0, 100) as u8;
        if pin_len != 0 && !(3..MAX_TRACKED_LEN as i64).contains(&pin_len) {
            return Err(CodecError::InvalidPinLength);
        }
        let payload = [
            bit,
            flags,
            (interval >> 8) as u8,
            interval as u8,
            (jitter >> 8) as u8,
            jitter as u8,
            cap,
            (ttl >> 8) as u8,
            ttl as u8,
            pause,
        ];
        Ok(self.build(CMD_SET_GATE, pin_len as u8, &payload))
    }

    pub fn trigger_stop(&mut self) -> [u8; PACKET_SIZE] {
        self.build(CMD_TRIGGER_STOP, 0, &[])
    }

    pub fn save_policy(&mut self) -> [u8; PACKET_SIZE] {
        self.build(CMD_SAVE, 0, &[])
    }

    pub fn load_policy(&mut self) -> [u8; PACKET_SIZE] {
        self.build(CMD_LOAD, 0, &[])
    }

    pub fn selftest(&mut self) -> [u8; PACKET_SIZE] {
        self.build(CMD_SELFTEST, 0, &[])
    }

    /// Plaintext PING with a fresh or supplied nonce. Updates the session
    /// nonce used by later MACs.
    /// Build a plaintext PING packet without committing the nonce to the
    /// codec. The caller must install it only after a matching PONG verifies.
    pub fn ping_packet(nonce: [u8; 4]) -> [u8; PACKET_SIZE] {
        let mut buf = [0u8; PACKET_SIZE];
        buf[0] = CMD_PING;
        buf[1] = PROTO_VERSION;
        buf[4] = PUBLIC_TAG as u8;
        buf[5] = (PUBLIC_TAG >> 8) as u8;
        buf[6] = (PUBLIC_TAG >> 16) as u8;
        buf[7] = 4;
        buf[8..12].copy_from_slice(&nonce);
        buf
    }

    /// Generate a fresh nonce for a handshake attempt.
    pub fn fresh_nonce() -> [u8; 4] {
        let mut out = [0u8; 4];
        rand::thread_rng().fill_bytes(&mut out);
        out
    }

    /// Plaintext PING with a fresh or supplied nonce. Updates the session
    /// nonce used by later MACs. Handshake callers that must not commit before
    /// a verified PONG use ping_packet + an explicit assignment instead.
    pub fn ping(&mut self, nonce: Option<[u8; 4]>) -> ([u8; PACKET_SIZE], [u8; 4]) {
        let nonce = nonce.unwrap_or_else(Self::fresh_nonce);
        self.nonce = nonce;
        (Self::ping_packet(nonce), nonce)
    }
}

/// The tag field as it appears on the wire (no key applied).
pub fn raw_tag(pkt: &[u8]) -> Option<u32> {
    if pkt.len() < 7 {
        return None;
    }
    Some(pkt[4] as u32 | (pkt[5] as u32) << 8 | (pkt[6] as u32) << 16)
}

/// The 40-bit MAC carried by a frame (keystream removed).
pub fn wire_mac(pkt: &[u8], key: u32) -> Option<u64> {
    if pkt.len() < 9 {
        return None;
    }
    let kb = key_bytes(key);
    let seq = (((pkt[2] ^ kb[2]) as u16) << 8) | (pkt[3] ^ kb[3]) as u16;
    let mut ks = [0u8; 5];
    pad_into(seq, key, 4, &mut ks);
    let mut mac = 0u64;
    for i in 0..5 {
        mac |= ((pkt[4 + i] ^ ks[i]) as u64) << (8 * i);
    }
    Some(mac)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifyResult {
    pub cmd: Option<u8>,
    pub param: Option<u8>,
    pub seq: Option<u16>,
    pub ok: bool,
}

/// Decode and authenticate a frame the way the firmware does.
///
/// CMD_PING is checked first and in plaintext; all other frames require the
/// nonce-bound 40-bit MAC and must not repeat last_seq.
pub fn verify(pkt: &[u8], key: u32, last_seq: Option<u16>, nonce: &[u8]) -> VerifyResult {
    if pkt.len() < 10 {
        return VerifyResult {
            cmd: None,
            param: None,
            seq: None,
            ok: false,
        };
    }
    if pkt[0] == CMD_PING {
        return VerifyResult {
            cmd: Some(CMD_PING),
            param: Some(pkt[1]),
            seq: Some(0),
            ok: raw_tag(pkt) == Some(PUBLIC_TAG),
        };
    }
    let kb = key_bytes(key);
    let cmd = pkt[0] ^ kb[0];
    let param = pkt[1] ^ kb[1];
    let seq = (((pkt[2] ^ kb[2]) as u16) << 8) | (pkt[3] ^ kb[3]) as u16;
    let body = payload(pkt, key);
    let expected = mac40(key, nonce, cmd, param, seq, &body);
    if wire_mac(pkt, key) != Some(expected) {
        return VerifyResult {
            cmd: Some(cmd),
            param: Some(param),
            seq: Some(seq),
            ok: false,
        };
    }
    if last_seq == Some(seq) {
        return VerifyResult {
            cmd: Some(cmd),
            param: Some(param),
            seq: Some(seq),
            ok: false,
        };
    }
    VerifyResult {
        cmd: Some(cmd),
        param: Some(param),
        seq: Some(seq),
        ok: true,
    }
}

/// The command payload, un-XOR'd (length at [9], data at [10]).
pub fn payload(pkt: &[u8], key: u32) -> Vec<u8> {
    if pkt.len() < 10 {
        return Vec::new();
    }
    let kb = key_bytes(key);
    let mut length = (pkt[9] ^ kb[0]) as usize;
    if length > MAX_PAYLOAD {
        length = MAX_PAYLOAD;
    }
    let end = (10 + length).min(pkt.len());
    (0..end.saturating_sub(10))
        .map(|i| pkt[10 + i] ^ kb[i % 4])
        .collect()
}

pub fn decode_timing(pkt: &[u8], key: u32) -> Option<(u8, u8, u8, u8)> {
    let body = payload(pkt, key);
    if body.len() < 4 {
        return None;
    }
    Some((body[0], body[1], body[2], body[3]))
}

pub fn firmware_accepts(pkt: &[u8], key: u32, nonce: &[u8]) -> bool {
    let v = verify(pkt, key, None, nonce);
    v.ok && v.cmd == Some(CMD_CLICK)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pong {
    pub cmd: Option<u8>,
    pub proto: Option<u8>,
    pub firmware: Option<u8>,
    pub key_fp: Option<u32>,
    pub nonce: Vec<u8>,
    pub key_match: Option<bool>,
    pub build: Option<u16>,
    pub capabilities: u32,
    pub board_id: Option<String>,
    pub error: Option<String>,
}

pub fn parse_pong(pkt: &[u8], key: u32, nonce: Option<&[u8]>) -> Option<Pong> {
    if pkt.len() < 8 || pkt[0] != CMD_PONG {
        return None;
    }
    let mut out = Pong {
        cmd: Some(CMD_PONG),
        ..Pong::default()
    };
    if raw_tag(pkt) != Some(PUBLIC_TAG) {
        out.error = Some("PONG without the public tag".to_string());
        return Some(out);
    }
    out.proto = Some(pkt[1]);
    out.firmware = Some(pkt[2]);
    out.nonce = pkt[8..pkt.len().min(12)].to_vec();
    if pkt.len() >= 15 {
        let fp = pkt[12] as u32 | (pkt[13] as u32) << 8 | (pkt[14] as u32) << 16;
        out.key_fp = Some(fp);
        out.key_match = Some(fp == key_fingerprint(key));
    }
    if pkt.len() >= 17 {
        out.build = Some(pkt[15] as u16 | (pkt[16] as u16) << 8);
    }
    if pkt.len() >= 21 {
        out.capabilities = pkt[17] as u32
            | (pkt[18] as u32) << 8
            | (pkt[19] as u32) << 16
            | (pkt[20] as u32) << 24;
    }
    if out.capabilities & CAP_BOARD_ID != 0 && pkt.len() >= 21 + BOARD_ID_SIZE {
        let value = &pkt[21..21 + BOARD_ID_SIZE];
        if valid_board_id(value) {
            out.board_id = Some(hex::encode(value));
        }
    }
    if let Some(expected) = nonce {
        let mut expected_nonce = [0u8; 4];
        let take = expected.len().min(4);
        expected_nonce[..take].copy_from_slice(&expected[..take]);
        if out.nonce != expected_nonce {
            out.error = Some("nonce mismatch".to_string());
        }
    }
    Some(out)
}

pub fn valid_board_id(value: &[u8]) -> bool {
    value.len() == BOARD_ID_SIZE
        && value.iter().any(|&b| b != 0)
        && value.iter().any(|&b| b != 0xFF)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelfTestInfo {
    pub proto: u8,
    pub firmware: u8,
    pub flags: u8,
    pub usb_ready: bool,
    pub eeprom_ok: bool,
    pub watchdog: bool,
    pub rawhid: bool,
    pub ee_magic: Option<u8>,
    pub ee_version: Option<u8>,
    pub build: Option<u16>,
    pub mouse_ready: Option<bool>,
    pub mouse_vid: Option<u16>,
    pub mouse_pid: Option<u16>,
    pub mouse_poll_ms: Option<u8>,
    pub mouse_report_len: Option<u8>,
    pub mouse_last_len: Option<u8>,
    pub mouse_format: Option<u8>,
    pub peak_stack_bytes: Option<u16>,
    pub safe_boot: Option<bool>,
    pub eeprom_fault: Option<bool>,
    pub host_recovery_pending: Option<bool>,
    pub crash_streak: Option<u8>,
    pub recovery_attempts: Option<u16>,
    pub journal_seq: Option<u16>,
    pub policy_commits: Option<u16>,
    pub fault_history: Option<Vec<u8>>,
    pub quick_edges: Option<u16>,
    pub long_holds: Option<u16>,
    pub manual_mouse_only: Option<bool>,
    pub descriptor_known: Option<bool>,
    pub descriptor_fallback: Option<bool>,
    pub last_poll_code: Option<u8>,
    pub poll_errors: Option<u16>,
    pub learning_reports: Option<u16>,
    pub other_reports: Option<u16>,
    pub policy_reports: Option<u16>,
    pub usb_wakeups: Option<u8>,
    pub movement_overflows: Option<u8>,
}

fn word(pkt: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([pkt[offset], pkt[offset + 1]])
}

pub fn parse_selftest_frame(pkt: &[u8]) -> Option<SelfTestInfo> {
    if pkt.len() < 16 || pkt[0] != CMD_SELFTEST_DATA {
        return None;
    }
    let flags = pkt[8];
    let mut info = SelfTestInfo {
        proto: pkt[1],
        firmware: pkt[2],
        flags,
        usb_ready: flags & 0x01 != 0,
        eeprom_ok: flags & 0x02 != 0,
        watchdog: flags & 0x04 != 0,
        rawhid: flags & 0x08 != 0,
        ee_magic: if pkt.len() > 9 { Some(pkt[9]) } else { None },
        ee_version: if pkt.len() > 10 { Some(pkt[10]) } else { None },
        build: if pkt.len() > 12 {
            Some(word(pkt, 11))
        } else {
            None
        },
        ..SelfTestInfo::default()
    };
    if pkt.len() >= 26 && pkt[16] == 1 {
        info.mouse_ready = Some(pkt[17] & 1 != 0);
        info.mouse_vid = Some(word(pkt, 18));
        info.mouse_pid = Some(word(pkt, 20));
        info.mouse_poll_ms = Some(pkt[22]);
        info.mouse_report_len = Some(pkt[23]);
        info.mouse_last_len = Some(pkt[24]);
        info.mouse_format = Some(pkt[25]);
    }
    if pkt.len() >= 29 && pkt[26] == 1 {
        info.peak_stack_bytes = Some(word(pkt, 27));
    }
    if pkt.len() >= 51 && pkt[29] == 1 && pkt[38] <= 8 {
        info.safe_boot = Some(pkt[30] & 1 != 0);
        info.eeprom_fault = Some(pkt[30] & 2 != 0);
        info.host_recovery_pending = Some(pkt[30] & 4 != 0);
        info.crash_streak = Some(pkt[31]);
        info.recovery_attempts = Some(word(pkt, 32));
        info.journal_seq = Some(word(pkt, 34));
        info.policy_commits = Some(word(pkt, 36));
        info.fault_history = Some(pkt[39..39 + pkt[38] as usize].to_vec());
        info.quick_edges = Some(word(pkt, 47));
        info.long_holds = Some(word(pkt, 49));
        if pkt.len() >= 64 && pkt[51] == 1 {
            info.manual_mouse_only = Some(pkt[52] & 1 != 0);
            info.descriptor_known = Some(pkt[52] & 2 != 0);
            info.descriptor_fallback = Some(pkt[52] & 4 != 0);
            info.last_poll_code = Some(pkt[53]);
            info.poll_errors = Some(word(pkt, 54));
            info.learning_reports = Some(word(pkt, 56));
            info.other_reports = Some(word(pkt, 58));
            info.policy_reports = Some(word(pkt, 60));
            info.usb_wakeups = Some(pkt[62]);
            info.movement_overflows = Some(pkt[63]);
        }
    }
    Some(info)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagFrame {
    pub proto: u8,
    pub firmware: u8,
    pub index: u8,
    pub total: u8,
    pub length: u8,
    pub count: u16,
    pub forwarded: bool,
    pub filtered: bool,
    pub first: [u8; DIAG_SAMPLE_BYTES],
    pub last: [u8; DIAG_SAMPLE_BYTES],
    pub reported: u8,
}

pub fn parse_diag_frame(pkt: &[u8]) -> Option<DiagFrame> {
    if pkt.len() < DIAG_FRAME_LEN || pkt[0] != CMD_DIAG_DATA || raw_tag(pkt) != Some(PUBLIC_TAG) {
        return None;
    }
    let mut first = [0u8; DIAG_SAMPLE_BYTES];
    let mut last = [0u8; DIAG_SAMPLE_BYTES];
    first.copy_from_slice(&pkt[14..18]);
    last.copy_from_slice(&pkt[20..24]);
    Some(DiagFrame {
        proto: pkt[1],
        firmware: pkt[2],
        index: pkt[12],
        total: pkt[13],
        length: pkt[8],
        count: word(pkt, 9),
        forwarded: pkt[11] & 0x01 != 0,
        filtered: pkt[11] & 0x02 != 0,
        first,
        last,
        reported: if pkt.len() > 26 { pkt[26] } else { 0 },
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatsFrame {
    pub proto: u8,
    pub firmware: u8,
    pub clicks: u16,
    pub dropped: u16,
    pub mouse_len: Option<u8>,
    pub pinned_len: Option<u8>,
    pub last_delay_ms: u16,
    pub last_hold_ms: u16,
    pub trusted_mask: u16,
    pub reports: u16,
    pub state: u8,
    pub trigger_on: bool,
    pub color_present: bool,
    pub gate_held: bool,
    pub hold_mode: bool,
    pub dry_run: bool,
    pub gate_bit: Option<u8>,
    pub trigger_clicks: u16,
    pub trigger_blocked: u16,
    pub trigger_interval_ms: u16,
    pub trigger_cap: u8,
    pub cmd_locked: u16,
    pub nonce_xor: Option<u8>,
    /// Board-side hold-repeat pause percentage (stats byte 35).
    pub pause_pct: Option<u8>,
    pub reset_flags: Option<u8>,
    pub usb_host_ready: Option<bool>,
    pub usb_host_running: Option<bool>,
    pub mouse_ready: Option<bool>,
    pub usb_disconnects: Option<u16>,
    pub mouse_disconnects: Option<u16>,
    pub physical_buttons: Option<u16>,
    pub physical_recent: Option<bool>,
    pub last_wheel: Option<i16>,
    pub wheel_events: Option<u16>,
    pub buttons_seen: Option<u16>,
    pub eeprom_source: Option<u8>,
    pub eeprom_generation: Option<u16>,
    pub flash_bytes: Option<u16>,
    pub static_ram_bytes: Option<u16>,
    pub min_free_ram_bytes: Option<u16>,
    pub malformed_reports: Option<u16>,
    pub host_timeouts: Option<u8>,
}

pub fn parse_stats_frame(pkt: &[u8]) -> Option<StatsFrame> {
    if pkt.len() < STATS_FRAME_LEN || pkt[0] != CMD_STATS_DATA || raw_tag(pkt) != Some(PUBLIC_TAG) {
        return None;
    }
    let mouse_len = pkt[12];
    let pinned_len = pkt[13];
    let trg_flags = if pkt.len() > 23 { pkt[23] } else { 0 };
    let mut info = StatsFrame {
        proto: pkt[1],
        firmware: pkt[2],
        clicks: word(pkt, 8),
        dropped: word(pkt, 10),
        mouse_len: if mouse_len == 0 || mouse_len == 0xFF {
            None
        } else {
            Some(mouse_len)
        },
        pinned_len: if pinned_len == 0 || pinned_len == 0xFF {
            None
        } else {
            Some(pinned_len)
        },
        last_delay_ms: word(pkt, 14),
        last_hold_ms: word(pkt, 16),
        trusted_mask: word(pkt, 18),
        reports: word(pkt, 20),
        state: if pkt.len() > 22 { pkt[22] } else { 0 },
        trigger_on: trg_flags & 0x01 != 0,
        color_present: trg_flags & 0x02 != 0,
        gate_held: trg_flags & 0x04 != 0,
        hold_mode: trg_flags & 0x08 != 0,
        dry_run: trg_flags & 0x10 != 0,
        gate_bit: if pkt.len() > 24 { Some(pkt[24]) } else { None },
        trigger_clicks: if pkt.len() > 26 { word(pkt, 25) } else { 0 },
        trigger_blocked: if pkt.len() > 28 { word(pkt, 27) } else { 0 },
        trigger_interval_ms: if pkt.len() > 30 { word(pkt, 29) } else { 0 },
        trigger_cap: if pkt.len() > 31 { pkt[31] } else { 0 },
        cmd_locked: if pkt.len() > 33 { word(pkt, 32) } else { 0 },
        nonce_xor: if pkt.len() > 34 { Some(pkt[34]) } else { None },
        pause_pct: if pkt.len() > 35 { Some(pkt[35]) } else { None },
        ..StatsFrame::default()
    };
    if pkt.len() >= 54 && pkt[37] == 1 {
        let health = pkt[39];
        info.reset_flags = Some(pkt[38]);
        info.usb_host_ready = Some(health & 1 != 0);
        info.usb_host_running = Some(health & 2 != 0);
        info.mouse_ready = Some(health & 4 != 0);
        info.usb_disconnects = Some(word(pkt, 40));
        info.mouse_disconnects = Some(word(pkt, 42));
        info.physical_buttons = Some(word(pkt, 44));
        info.physical_recent = Some(pkt[36] != 0);
        info.last_wheel = Some(if pkt[46] >= 128 {
            pkt[46] as i16 - 256
        } else {
            pkt[46] as i16
        });
        info.wheel_events = Some(word(pkt, 47));
        info.buttons_seen = Some(word(pkt, 49));
        info.eeprom_source = Some(pkt[51]);
        info.eeprom_generation = Some(word(pkt, 52));
        if pkt.len() >= 64 && pkt[54] == 1 {
            info.flash_bytes = Some(word(pkt, 55));
            info.static_ram_bytes = Some(word(pkt, 57));
            info.min_free_ram_bytes = Some(word(pkt, 59));
            info.malformed_reports = Some(word(pkt, 61));
            info.host_timeouts = Some(pkt[63]);
        }
    }
    Some(info)
}

/// Reverse lookup of GATE_BUTTONS for displays.
pub fn button_name_for_bit(bit: Option<u8>) -> String {
    match bit {
        Some(4) => "xbutton2".into(),
        Some(3) => "xbutton1".into(),
        Some(2) => "middle".into(),
        Some(1) => "right".into(),
        Some(0) => "left".into(),
        Some(b) => format!("bit{b}"),
        None => "?".into(),
    }
}

/// Human-readable table of collected CMD_DIAG_DATA frames.
pub fn format_report_samples(frames: &[DiagFrame], duration_s: Option<f64>) -> String {
    if frames.is_empty() {
        return "no report samples received (the board did not answer CMD_DIAG)".to_string();
    }
    let mut summary: Option<&DiagFrame> = None;
    let mut rows: Vec<&DiagFrame> = Vec::new();
    for f in frames {
        if f.length == DIAG_SUMMARY_LEN {
            summary = Some(f);
        } else {
            rows.push(f);
        }
    }
    rows.sort_by_key(|f| std::cmp::Reverse(f.count));
    let total: u32 = summary
        .map(|s| s.count as u32)
        .unwrap_or_else(|| rows.iter().map(|f| f.count as u32).sum());
    let nonzero_duration = duration_s.filter(|d| *d != 0.0);
    if rows.is_empty() {
        return match nonzero_duration {
            Some(d) => {
                format!("the board saw no reports at all in this window (0 frames over {d:.1} s)")
            }
            None => "the board saw no reports at all in this window".to_string(),
        };
    }
    let mut lines = Vec::new();
    match nonzero_duration {
        Some(duration) => {
            let rate = total as f64 / duration;
            lines.push(format!(
                "raw reports seen by the board over {duration:.1} s: {total}  (~{rate:.0}/s)"
            ));
        }
        None => lines.push(format!("raw reports seen by the board: {total}")),
    }
    lines.push(
        "  len   count   status      first frame                              last frame"
            .to_string(),
    );
    for f in &rows {
        let first = f
            .first
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        let last = f
            .last
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        let status = if f.forwarded {
            "FORWARDED"
        } else if f.filtered {
            "filtered"
        } else {
            "-"
        };
        lines.push(format!(
            "  {:>3}   {:>6}   {:<10} {:<36} {}",
            f.length, f.count, status, first, last
        ));
    }
    let ignored: Vec<&DiagFrame> = rows.iter().copied().filter(|f| !f.forwarded).collect();
    if !ignored.is_empty() {
        lines.push(String::new());
        lines.push("=> these frames are NOT treated as mouse reports:".to_string());
        for f in ignored {
            let first = f
                .first
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(" ");
            lines.push(format!("     len={} count={} {}", f.length, f.count, first));
        }
    } else if rows.len() == 1 {
        lines.push(String::new());
        lines.push("=> only one report length was seen: the mouse stream is healthy".to_string());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    const KEY: u32 = 0x5EED_1234;
    const OTHER_KEY: u32 = 0x1122_3344;

    #[test]
    fn mixer_contract_vectors() {
        assert_eq!(mix32(1, 2, 3, KEY), 0x8a4f_6fe6);
        assert_eq!(mix32(2, 2, 3, KEY), 0xcee7_da09);
        assert_eq!(key_fingerprint(KEY), 0x008a_3177);
        assert_eq!(tag24(1, 0, 0, KEY), 0x008f_efb6);
        assert_eq!(mac40(KEY, &[], 1, 0, 7, &[]), 0x84_0b5a_626f);
        assert_eq!(
            hex::encode(Codec::new(KEY).click()),
            "3512ed5e8e5ad968823476bfe10f7afa25c06b08621edd3f367a7e5b220eac8ac01a8e596bff8fcf5f536f8a6d09dc4442867999f3455d93ade397f13ec6886f"
        );
        assert_eq!(
            hex::encode(Codec::with_state(KEY, 7, [0; 4]).click()),
            "3512ed59de8007a79934ac56617ee4bc23eec8396338033ec0a933f6d5f11811bb8687d06f057a3496f8dd6c9490423ccea83da353af1fc8457a5c4ee8f11f98"
        );
    }

    fn frame(cmd: u8, seq: u16) -> [u8; 64] {
        Codec::with_state(KEY, seq, [0; 4]).build_with(cmd, 0, &[], seq, None)
    }

    #[test]
    fn frame_shape_sequence_and_verification() {
        let mut cdc = Codec::new(KEY);
        let pkt = cdc.click();
        let kb = KEY.to_le_bytes();
        assert_eq!(pkt[0], CMD_CLICK ^ kb[0]);
        assert_eq!(pkt[1], kb[1]);
        assert_ne!(cdc.click(), cdc.click());

        let mut cdc = Codec::new(KEY);
        let seqs: Vec<u16> = (0..5)
            .map(|_| verify(&cdc.click(), KEY, None, &[]).seq.unwrap())
            .collect();
        assert_eq!(seqs, vec![0, 1, 2, 3, 4]);

        let mut cdc = Codec::with_state(KEY, 0xFFFE, [0; 4]);
        for expected in [0xFFFE, 0xFFFF, 0, 1] {
            assert_eq!(verify(&cdc.click(), KEY, None, &[]).seq, Some(expected));
        }

        for cmd in [CMD_CLICK, CMD_SET_TIMING, CMD_NOISE] {
            let pkt = Codec::new(KEY).build(cmd, 0, &[]);
            assert!(verify(&pkt, KEY, None, &[]).ok);
            assert!(!verify(&pkt, OTHER_KEY, None, &[]).ok);
            let flipped: Vec<u8> = pkt.iter().map(|b| b ^ 1).collect();
            assert!(!verify(&flipped, KEY, None, &[]).ok);
            assert!(!verify(&pkt[..6], KEY, None, &[]).ok);
        }

        let pkt = frame(CMD_CLICK, 7);
        let seq = verify(&pkt, KEY, None, &[]).seq.unwrap();
        assert!(verify(&pkt, KEY, None, &[]).ok);
        assert!(!verify(&pkt, KEY, Some(seq), &[]).ok);
        assert!(verify(&frame(CMD_CLICK, 8), KEY, Some(seq), &[]).ok);
        assert!(firmware_accepts(&frame(CMD_CLICK, 9), KEY, &[]));
        assert!(!firmware_accepts(&Codec::new(OTHER_KEY).click(), KEY, &[]));
        assert!(!firmware_accepts(&Codec::new(KEY).noise(0, &[]), KEY, &[]));
        assert!(!firmware_accepts(
            &Codec::new(KEY).timing(5, 16, 10, 31),
            KEY,
            &[]
        ));
    }

    #[test]
    fn only_ping_is_unauthenticated() {
        let mut cdc = Codec::new(KEY);
        let (ping, nonce) = cdc.ping(Some([1, 2, 3, 4]));
        assert!(verify(&ping, KEY, None, &[]).ok);
        assert!(verify(&ping, OTHER_KEY, None, &[]).ok);
        assert_eq!(ping[0], CMD_PING);
        assert_eq!(raw_tag(&ping), Some(PUBLIC_TAG));
        assert_eq!(verify(&ping, KEY, None, &[]).param, Some(PROTO_VERSION));
        assert_eq!(&ping[8..12], &nonce);
        let mut forged = Codec::new(KEY).click();
        forged[0] = CMD_PING;
        assert!(!verify(&forged, KEY, None, &[]).ok);
        let mut tag_forged = Codec::new(KEY).click();
        tag_forged[4] = PUBLIC_TAG as u8;
        tag_forged[5] = (PUBLIC_TAG >> 8) as u8;
        tag_forged[6] = (PUBLIC_TAG >> 16) as u8;
        assert!(!verify(&tag_forged, KEY, None, &[]).ok);

        let mut rng = StdRng::seed_from_u64(7);
        for _ in 0..400 {
            let mut blob = [0u8; 64];
            rng.fill(&mut blob[..]);
            let v = verify(&blob, KEY, None, &[]);
            assert!(!(v.ok && v.cmd != Some(CMD_PING)));
        }
    }

    #[test]
    fn timing_payload_clamps() {
        assert_eq!(
            decode_timing(&Codec::new(KEY).timing(5, 16, 10, 31), KEY),
            Some((5, 16, 10, 31))
        );
        assert_eq!(
            decode_timing(&Codec::new(KEY).timing(0, 0, 0, 0), KEY),
            Some((1, 1, 1, 1))
        );
        assert_eq!(
            decode_timing(&Codec::new(KEY).timing(999, 999, 999, 999), KEY),
            Some((254, 254, 254, 254))
        );
        assert_eq!(
            decode_timing(&Codec::new(KEY).timing(1, 254, 1, 254), KEY),
            Some((1, 254, 1, 254))
        );
        assert_eq!(decode_timing(&[1, 2, 3], KEY), None);
        assert_ne!(
            decode_timing(&Codec::new(KEY).timing(5, 16, 10, 31), OTHER_KEY),
            Some((5, 16, 10, 31))
        );
    }

    #[test]
    fn pong_parser_matches_protocol() {
        let mut cdc = Codec::new(KEY);
        let (_ping, nonce) = cdc.ping(Some([9, 8, 7, 6]));
        let fp = key_fingerprint(KEY);
        let mut reply = [0u8; 64];
        reply[0] = CMD_PONG;
        reply[1] = PROTO_VERSION;
        reply[2] = FIRMWARE_VERSION;
        reply[4] = PUBLIC_TAG as u8;
        reply[5] = (PUBLIC_TAG >> 8) as u8;
        reply[6] = (PUBLIC_TAG >> 16) as u8;
        reply[7] = 8;
        reply[8..12].copy_from_slice(&nonce);
        reply[12] = fp as u8;
        reply[13] = (fp >> 8) as u8;
        reply[14] = (fp >> 16) as u8;
        let info = parse_pong(&reply, KEY, Some(&nonce)).unwrap();
        assert_eq!(info.proto, Some(PROTO_VERSION));
        assert_eq!(info.firmware, Some(FIRMWARE_VERSION));
        assert_eq!(info.key_match, Some(true));
        assert_eq!(info.nonce, nonce);
        assert_eq!(info.error, None);
        let wrong = parse_pong(&reply, OTHER_KEY, Some(&nonce)).unwrap();
        assert_eq!(wrong.key_match, Some(false));
        assert_eq!(wrong.error, None);
        let bad_nonce = parse_pong(&reply, KEY, Some(&[0xFF; 4])).unwrap();
        assert!(bad_nonce.error.as_deref().unwrap_or("").contains("nonce"));
        assert!(parse_pong(&Codec::new(KEY).click(), KEY, None).is_none());
        assert!(parse_pong(&[1, 2], KEY, None).is_none());
        let mut notag = reply;
        notag[4] = 0;
        notag[5] = 0;
        notag[6] = 0;
        assert!(parse_pong(&notag, KEY, None).unwrap().error.is_some());

        let identifier = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        reply[21..37].copy_from_slice(&identifier);
        assert_eq!(parse_pong(&reply, KEY, None).unwrap().board_id, None);
        reply[17..21].copy_from_slice(&CAP_BOARD_ID.to_le_bytes());
        let expected = hex::encode(identifier);
        assert_eq!(
            parse_pong(&reply, KEY, None).unwrap().board_id.as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(parse_pong(&reply[..36], KEY, None).unwrap().board_id, None);
    }

    #[test]
    fn aim_move_packet_roundtrips_signed_deltas() {
        let mut cdc = Codec::new(KEY);
        let pkt = cdc.aim_move(-321, 654);
        let v = verify(&pkt, KEY, None, &[]);
        assert!(v.ok);
        assert_eq!(v.cmd, Some(CMD_AIM_MOVE));
        let body = payload(&pkt, KEY);
        assert_eq!(i16::from_le_bytes([body[0], body[1]]), -321);
        assert_eq!(i16::from_le_bytes([body[2], body[3]]), 654);
        assert_eq!(CAP_AIM_MOVE, 1 << 7);
    }

    #[test]
    fn diag_and_stats_frames() {
        let mut cdc = Codec::new(KEY);
        let pkt = cdc.diag(3000, true);
        let v = verify(&pkt, KEY, None, &[]);
        assert!(v.ok);
        assert_eq!(v.cmd, Some(CMD_DIAG));
        let body = payload(&pkt, KEY);
        assert_eq!(u16::from_be_bytes([body[0], body[1]]), 3000);
        assert_eq!(body[2], 1);
        let long = cdc.diag(999999, true);
        let long_body = payload(&long, KEY);
        assert_eq!(u16::from_be_bytes([long_body[0], long_body[1]]), 30000);

        let mut frame = [0u8; 64];
        frame[0] = CMD_DIAG_DATA;
        frame[1] = PROTO_VERSION;
        frame[2] = FIRMWARE_VERSION;
        frame[4] = PUBLIC_TAG as u8;
        frame[5] = (PUBLIC_TAG >> 8) as u8;
        frame[6] = (PUBLIC_TAG >> 16) as u8;
        frame[8] = 7;
        frame[9] = 0x22;
        frame[10] = 0x01;
        frame[11] = 0x02;
        frame[12] = 0;
        frame[13] = 1;
        frame[14..18].copy_from_slice(&[0x04, 0x00, 0x64, 0x00]);
        frame[20..24].copy_from_slice(&[0x04, 0x00, 0x64, 0x00]);
        frame[26] = 200;
        let info = parse_diag_frame(&frame).unwrap();
        assert_eq!(info.length, 7);
        assert_eq!(info.count, 0x0122);
        assert!(!info.forwarded);
        assert!(info.filtered);
        assert_eq!(info.first, [4, 0, 100, 0]);
        assert_eq!(info.total, 1);
        assert!(parse_diag_frame(&Codec::new(KEY).click()).is_none());
        assert!(parse_diag_frame(&frame[..2]).is_none());
        let mut bad_tag = frame;
        bad_tag[4] = 0;
        bad_tag[5] = 0;
        bad_tag[6] = 0;
        assert!(parse_diag_frame(&bad_tag).is_none());
        let text = format_report_samples(&[info], Some(1.0));
        assert!(text.contains("filtered"));
        assert!(text.contains("len=7 count=290"));
    }
}
