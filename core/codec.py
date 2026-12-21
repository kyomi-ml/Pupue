"""
RawHID packet codec — protocol v5 (must match firmware/src/main.cpp).

Protocol history (v1 → v5)
--------------------------
v5 keeps the v4 frame layout. The colour trigger path is byte-for-byte
unchanged. An experimental relative-move command introduced in an intermediate
build is not part of this protocol any more.
v1 framed the command channel with a single static XOR byte plus a CRC-8, and
the key sat in plain text in `config.json` *and* in the PlatformIO build flags.
Any local process that could open the board's vendor HID interface could
therefore fire clicks through it. v2 keeps the same 64-byte, Report-ID-less
frame (the USB interface is unchanged, so the mouse passthrough is untouched)
but adds:

  * a 32-bit key,
  * a per-frame sequence number (a repeat of the previous frame is dropped),
  * a keyed 24-bit tag instead of a plaintext CRC,
  * a `CMD_PING` / `PONG` handshake so the client can prove *which* firmware is
    on the board and whether its key matches, instead of silently doing nothing.

v4 (current) replaces the 24-bit tag with a 40-bit MAC bound to the PING
session nonce and adds the board-side trigger commands. The v2 frame diagram
below is kept as history; see `Codec.build()` for the current layout:

    [0] cmd^k0   [1] param^k1   [2..3] seq^k2k3
    [4..8] mac40 ^ keystream   [9] len^k0   [10..] payload ^ keystream

v2 frame (historical):

    [0]     cmd     ^ k0        k0..k3 = key bytes, little endian
    [1]     param   ^ k1
    [2]     seq_hi  ^ k2
    [3]     seq_lo  ^ k3
    [4..6]  tag24   ^ k0,k1,k2  tag24 = mix32(cmd, param, seq, key) & 0xFFFFFF
    [7]     len     ^ k3        payload length
    [8..]   payload bytes, byte i XOR'd with k[i % 4]
    rest    keystream padding (ignored by the firmware, makes frames unique)

Commands:

    0x01 CMD_CLICK       fire LMB with the board's randomized timing
    0x02 CMD_SET_TIMING  payload [0..3] = dmin, dmax, hmin, hmax (1..254)
    0x03 CMD_PING        payload = 4-byte nonce. The ONLY command that is not
                         authenticated (public tag) - deliberate: a client
                         holding the wrong key still gets a reply and is then
                         told "key mismatch", and a v1 board (which does not
                         know PING) is reported as "old firmware".
    0xFF CMD_NOISE       accepted (authenticated), then ignored
    0x83 CMD_PONG        board -> PC reply: proto, firmware version, nonce echo,
                         key fingerprint (24 bits of the keyed hash)
"""

import threading

PROTO_VERSION = 5
FIRMWARE_VERSION = 7

CMD_CLICK = 0x01
CMD_SET_TIMING = 0x02
CMD_PING = 0x03
CMD_DIAG = 0x04
CMD_FRAME_POLICY = 0x05
CMD_STATS = 0x06
CMD_TRIGGER_STATE = 0x07
CMD_SET_GATE = 0x08
CMD_TRIGGER_STOP = 0x09
CMD_SAVE = 0x0A
CMD_LOAD = 0x0B
CMD_SELFTEST = 0x0C
CMD_BOARD_REGISTER = 0x0E
CMD_NOISE = 0xFF
CMD_PONG = 0x83
CMD_DIAG_DATA = 0x84
CMD_STATS_DATA = 0x86
CMD_SELFTEST_DATA = 0x8C

# Capability bits reported in PONG bytes 17..20. A board that reports none is
# treated as a legacy v4 board (all v4 features are assumed); this keeps old
# firmware usable while letting new clients avoid sending unknown commands.
CAP_BOARD_TRIGGER = 1 << 0
CAP_EEPROM = 1 << 1
CAP_STATS = 1 << 2
CAP_DIAG = 1 << 3
CAP_FRAME_POLICY = 1 << 4
CAP_SELFTEST = 1 << 5
CAP_WATCHDOG = 1 << 6
CAP_BOARD_ID = 1 << 8
BOARD_ID_SIZE = 16
# A pre-capability v4 board had board trigger, EEPROM, stats, diag and
# frame policy, but not the later POST/WDT reporting bits. Do not claim
# commands it does not implement.
LEGACY_V4_CAPS = (CAP_BOARD_TRIGGER | CAP_EEPROM | CAP_STATS | CAP_DIAG |
                  CAP_FRAME_POLICY)

# button bit index used by the board's own gate (bit n = 1 << n in the HID
# button byte). This is the PHYSICAL button on the wire, not a Windows key.
# Names AND the numeric virtual-key codes other tools use ("0x06" = XButton2)
# are accepted, so a hotkey written for another script can be pasted in.
GATE_BUTTONS = {
    "left": 0, "lmb": 0, "0x01": 0,
    "right": 1, "rmb": 1, "0x02": 1,
    "middle": 2, "mmb": 2, "wheel": 2, "0x04": 2,
    "xbutton1": 3, "m4": 3, "back": 3, "0x05": 3,
    "xbutton2": 4, "m5": 4, "forward": 4, "0x06": 4,
    "none": 0xFF,
}
# the reverse, for the board's gate bit -> a Windows VK (XButton2 <-> 0x06)
GATE_VK = {0: "0x01", 1: "0x02", 2: "0x04", 3: "0x05", 4: "0x06"}

# Keyboard gates. The board can only see MOUSE buttons on the wire - it has no
# idea what the keyboard does - so a key gate is evaluated on the PC and the
# board is told "gate not required" (it still owns timing, jitter and rate).
# Both sides ("lalt") and raw codes ("0xA4" = VK_LMENU) are accepted.
KEY_GATES = {
    "lalt": "lalt", "leftalt": "lalt", "left_alt": "lalt",
    "ralt": "ralt", "rightalt": "ralt", "right_alt": "ralt",
    "alt": "alt",
    "lctrl": "lctrl", "rctrl": "rctrl", "ctrl": "ctrl", "control": "ctrl",
    "lshift": "lshift", "rshift": "rshift", "shift": "shift",
    "0xa4": "lalt", "0xa5": "ralt", "0x12": "alt",
    "0xa2": "lctrl", "0xa3": "rctrl", "0x11": "ctrl",
    "0xa0": "lshift", "0xa1": "rshift", "0x10": "shift",
}


def gate_kind(name, default=("mouse", 4)):
    """How the gate must be evaluated: ("mouse", bit) | ("key", name) | ("none", None).

    An unrecognised value falls back to XButton2 (the gate the spec asks for),
    never to "no gate" - a typo must not silently remove the gate.
    """
    if default is None:
        default = ("mouse", 4)
    key = str(name if name is not None else "").strip().lower()
    if key in ("none", "off", "disabled"):
        return ("none", None)
    if key in GATE_BUTTONS:
        bit = GATE_BUTTONS[key]
        return ("none", None) if bit == 0xFF else ("mouse", bit)
    if key in KEY_GATES:
        return ("key", KEY_GATES[key])
    try:                                  # "6" as well as "0x06"
        code = int(key, 16) if key.startswith("0x") else int(key, 10)
    except (TypeError, ValueError):
        return default
    if f"0x{code:02x}" in GATE_BUTTONS:
        bit = GATE_BUTTONS[f"0x{code:02x}"]
        return ("none", None) if bit == 0xFF else ("mouse", bit)
    if f"0x{code:02x}" in KEY_GATES:
        return ("key", KEY_GATES[f"0x{code:02x}"])
    return default


def gate_bit_for(name, default=4):
    """Resolve a gate name or code ("xbutton2", "0x06", "6") to a bit index.

    A keyboard gate has no bit: 0xFF, which the firmware reads as "no gate".
    """
    kind, val = gate_kind(name, default=("mouse", default))
    if kind == "mouse":
        return val
    return 0xFF


def gate_hotkey_name(name):
    """The gate as a Windows key name for the PC-side check ("" if none)."""
    kind, val = gate_kind(name)
    if kind == "none":
        return ""
    if kind == "key":
        return val
    return {0: "left", 1: "right", 2: "middle", 3: "xbutton1",
            4: "xbutton2"}.get(val, "")

# report lengths the firmware's learner tracks (0..15 bytes)
MAX_TRACKED_LEN = 16
# pseudo-length of the sampler's summary frame (total report count)
DIAG_SUMMARY_LEN = 0xFF

PACKET_SIZE = 64
MAX_PAYLOAD = PACKET_SIZE - 10         # v4: 10-byte header, then payload

# sent un-authenticated with CMD_PING so a wrong-key client still gets an answer
PUBLIC_TAG = 0x5A17C3

_MASK32 = 0xFFFFFFFF


def mix32(cmd: int, param: int, seq: int, key: int) -> int:
    """The keyed mixer used for tags/fingerprints (mirrored in the firmware)."""
    h = (key ^ 0x9E3779B9) & _MASK32
    h = ((h ^ (cmd & 0xFF)) * 0x85EBCA6B) & _MASK32
    h = ((h ^ (param & 0xFF)) * 0xC2B2AE35) & _MASK32
    h = ((h ^ (seq & 0xFF)) * 0x27D4EB2F) & _MASK32
    h = ((h ^ ((seq >> 8) & 0xFF)) * 0x165667B1) & _MASK32
    h ^= h >> 15
    h = (h * 0x2545F491) & _MASK32
    h ^= h >> 13
    return h & _MASK32


def tag24(cmd: int, param: int, seq: int, key: int) -> int:
    return mix32(cmd, param, seq, key) & 0xFFFFFF


def _rotl32(x: int, n: int) -> int:
    x &= _MASK32
    return ((x << n) | (x >> (32 - n))) & _MASK32


def mac40(key: int, nonce, cmd: int, param: int, seq: int, payload: bytes) -> int:
    """40-bit keyed MAC over the frame, bound to the session nonce.

    Two 32-bit lanes, each advanced with the SAME mixer the tag already used
    (so the firmware needs no new primitive and the existing mixer contract test
    covers this too). Mixing the handshake nonce in means a frame captured from
    one session is useless in another, and a forger needs the key AND the live
    nonce.

    This is engineering-grade integrity, not cryptography: the key lives in
    plain text in config.json, so treat it as "only my client can drive my
    board", not as a security boundary against someone who can read your files.
    """
    nonce = bytes(nonce or b"")[:4].ljust(4, b"\x00")
    n32 = int.from_bytes(nonce, "little")
    a = (key ^ n32 ^ 0x9E3779B9) & _MASK32
    b = (_rotl32(key, 7) ^ (~n32 & _MASK32) ^ 0x85EBCA6B) & _MASK32
    body = bytes([cmd & 0xFF, param & 0xFF, (seq >> 8) & 0xFF, seq & 0xFF,
                  len(payload) & 0xFF]) + bytes(payload)
    for i, x in enumerate(body):
        a = mix32((a + x + i) & _MASK32, b, 0x5A, key)
        b = mix32((b ^ x) & _MASK32, a, 0xC3, key)
    return ((a & 0xFFFFFF) | ((b & 0xFFFF) << 24)) & 0xFFFFFFFFFF


def key_fingerprint(key: int) -> int:
    """24-bit fingerprint of the key, reported by PONG.

    Lets the client say "the board is running a different key than config.json"
    instead of leaving the user with silent failures.
    """
    return mix32(0xA5A5, 0x5A5A, 0, key) & 0xFFFFFF


def _key_bytes(key: int):
    return (key & 0xFF, (key >> 8) & 0xFF, (key >> 16) & 0xFF, (key >> 24) & 0xFF)


def _pad(seq: int, key: int, start: int, count: int) -> bytes:
    """Per-frame keystream so identical commands never look identical."""
    out = bytearray()
    state = mix32(0x504144, start, seq, key)     # 'PAD'
    for _ in range(count):
        state = (state * 1664525 + 1013904223) & _MASK32
        out.append((state >> 16) & 0xFF)
    return bytes(out)


class Codec:
    """Stateful encoder: one instance per link (it owns the sequence counter)."""

    def __init__(self, key: int, seq: int = 0, nonce=b"\x00\x00\x00\x00"):
        self.key = int(key) & _MASK32
        self.seq = int(seq) & 0xFFFF
        # the trigger and console threads share one link/codec, so the
        # sequence counter needs its own guard: two frames with the same seq
        # would be dropped by the firmware's replay window
        self._seq_lock = threading.Lock()
        # session nonce from the last PING: the firmware mixes it into the MAC,
        # so frames from another session are rejected
        self.nonce = bytes(nonce or b"\x00\x00\x00\x00")[:4].ljust(4, b"\x00")
        self.k0, self.k1, self.k2, self.k3 = _key_bytes(self.key)

    # --- framing ---------------------------------------------------------
    def build(self, cmd: int, param: int = 0, payload: bytes = b"",
              seq=None, mac=None) -> bytes:
        """Assemble one 64-byte report (protocol v4 layout).

            [0] cmd^k0   [1] param^k1   [2..3] seq^k2k3
            [4..8] mac40 ^ keystream   [9] len^k0   [10..] payload ^ keystream

        The MAC covers cmd, param, seq, len and the payload, keyed with
        AUTH_KEY and mixed with the session nonce.
        """
        if seq is None:
            seq = self.next_seq()
        seq &= 0xFFFF
        payload = bytes(payload[:MAX_PAYLOAD])
        if mac is None:
            mac = mac40(self.key, self.nonce, cmd, param, seq, payload)
        buf = bytearray(PACKET_SIZE)
        buf[0] = cmd ^ self.k0
        buf[1] = param ^ self.k1
        buf[2] = ((seq >> 8) & 0xFF) ^ self.k2
        buf[3] = (seq & 0xFF) ^ self.k3
        ks = _pad(seq, self.key, 4, 5)
        for i in range(5):
            buf[4 + i] = ((mac >> (8 * i)) & 0xFF) ^ ks[i]
        buf[9] = len(payload) ^ self.k0
        key_bytes = (self.k0, self.k1, self.k2, self.k3)
        for i, b in enumerate(payload):
            buf[10 + i] = b ^ key_bytes[i % 4]
        pad_start = 10 + len(payload)
        for i, b in enumerate(_pad(seq, self.key, pad_start,
                                   PACKET_SIZE - pad_start)):
            buf[pad_start + i] = b ^ key_bytes[i % 4]
        return bytes(buf)

    def next_seq(self) -> int:
        with self._seq_lock:
            seq = self.seq
            self.seq = (self.seq + 1) & 0xFFFF
        return seq

    # --- commands ---------------------------------------------------------
    def click(self) -> bytes:
        return self.build(CMD_CLICK)

    def timing(self, dmin: int, dmax: int, hmin: int, hmax: int) -> bytes:
        """CMD_SET_TIMING with the four values clamped to 1..254.

        dmin/dmax = delay before the press, hmin/hmax = hold length; the
        firmware treats the max as exclusive.
        """
        def clamp(v):
            return max(1, min(254, int(v)))
        return self.build(CMD_SET_TIMING,
                          payload=bytes([clamp(dmin), clamp(dmax),
                                         clamp(hmin), clamp(hmax)]))

    def noise(self, param: int = 0, tail: bytes = b"") -> bytes:
        return self.build(CMD_NOISE, param=param, payload=tail)

    def diag(self, duration_ms: int = 3000, reset: bool = True) -> bytes:
        """CMD_DIAG: sample the raw reports the board sees, then send them back.

        Used by `python pupue.py --check-reports` to show *which* HID frames the
        mouse interface emits (and which of them the firmware actually
        forwards) — the tool for "the mouse jerks on its own while charging".
        """
        dur = max(100, min(30000, int(duration_ms)))
        payload = bytes([(dur >> 8) & 0xFF, dur & 0xFF, 1 if reset else 0])
        return self.build(CMD_DIAG, param=0, payload=payload)

    def frame_policy(self, length: int = 0) -> bytes:
        """CMD_FRAME_POLICY: pin which report length counts as the mouse.

        0 = automatic (the firmware's own learner decides), 3..15 = only frames
        of that exact length are forwarded. The deterministic escape hatch for
        "some other frame of the interface is being forwarded as a mouse
        report".
        """
        ln = int(length)
        if ln != 0 and not 3 <= ln < MAX_TRACKED_LEN:
            raise ValueError("Mouse reports must be 3..15 bytes or 0 for automatic detection")
        return self.build(CMD_FRAME_POLICY, param=0, payload=bytes([ln & 0xFF]))

    def stats(self) -> bytes:
        """CMD_STATS: ask the board for its own counters and last click timing."""
        return self.build(CMD_STATS, param=0, payload=b"")

    # --- board-side trigger ---------------------------------------------------
    def trigger_state(self, present: bool, ttl_ms: int = 0, stop: bool = False):
        """CMD_TRIGGER_STATE: the PC says only "colour present / gone".

        The board owns the gate, the mode and the press timing, and the state
        EXPIRES after `ttl_ms` unless refreshed — so a stalled or killed client
        stops the clicking by itself.
        """
        state = 0
        if present:
            state |= 0x01
        if stop:
            state |= 0x02
        ttl = max(0, min(5000, int(ttl_ms)))
        payload = bytes([state, (ttl >> 8) & 0xFF, ttl & 0xFF])
        return self.build(CMD_TRIGGER_STATE, param=1 if present else 0,
                          payload=payload)

    def set_gate(self, gate_button="xbutton2", hold_mode=False, dry_run=False,
                 gate_required=True, arm=False, interval_ms=150, jitter_ms=20,
                 max_per_sec=12, ttl_ms=400, pin_len=0, pause_pct=0):
        """CMD_SET_GATE: the whole board-side trigger policy in one frame.

        `pause_pct` is the share of repeats the BOARD skips on its own draw.
        Humanisation that stays on the PC is dead weight once the board owns the
        trigger: the PC never decides about an individual click any more.
        """
        bit = gate_bit_for(gate_button, default=4)
        flags = 0
        if hold_mode:
            flags |= 0x02
        if dry_run:
            flags |= 0x04
        if not gate_required:
            flags |= 0x08
        if arm:
            flags |= 0x01
        interval = max(1, min(60000, int(interval_ms)))
        jitter = max(0, min(5000, int(jitter_ms)))
        ttl = max(50, min(5000, int(ttl_ms)))
        cap = max(0, min(255, int(max_per_sec)))
        pause = max(0, min(100, int(pause_pct)))
        payload = bytes([
            bit & 0xFF,
            flags,
            (interval >> 8) & 0xFF, interval & 0xFF,
            (jitter >> 8) & 0xFF, jitter & 0xFF,
            cap,
            (ttl >> 8) & 0xFF, ttl & 0xFF,
            pause,
        ])
        if int(pin_len) != 0 and not 3 <= int(pin_len) < MAX_TRACKED_LEN:
            raise ValueError("Invalid mouse report length")
        return self.build(CMD_SET_GATE, param=int(pin_len), payload=payload)

    def trigger_stop(self) -> bytes:
        """CMD_TRIGGER_STOP: disarm the board and release immediately."""
        return self.build(CMD_TRIGGER_STOP, param=0, payload=b"")

    def save_policy(self) -> bytes:
        """CMD_SAVE: persist the current policy/timing in the board's EEPROM."""
        return self.build(CMD_SAVE, param=0, payload=b"")

    def load_policy(self) -> bytes:
        """CMD_LOAD: restore the persisted policy/timing from EEPROM."""
        return self.build(CMD_LOAD, param=0, payload=b"")

    def selftest(self) -> bytes:
        """CMD_SELFTEST: ask the board for its power-on self-test result."""
        return self.build(CMD_SELFTEST, param=0, payload=b"")

    def ping(self, nonce: bytes = None):
        """(packet, nonce) — a PLAINTEXT frame, deliberately.

        The handshake must work even when the two sides disagree about the key
        (otherwise the board would decode the PING as garbage and stay silent).
        So PING/PONG use the public tag and send cmd/version/nonce un-XOR'd; the
        PONG then reports the board's key fingerprint, which is how the client
        tells "old firmware" from "wrong auth_key".
        """
        if nonce is None:
            import os
            nonce = os.urandom(4)
        nonce = bytes(nonce[:4]).ljust(4, b"\x00")
        # remember the session nonce: every later frame's MAC is bound to it
        self.nonce = nonce
        buf = bytearray(PACKET_SIZE)
        buf[0] = CMD_PING
        buf[1] = PROTO_VERSION
        buf[4] = PUBLIC_TAG & 0xFF
        buf[5] = (PUBLIC_TAG >> 8) & 0xFF
        buf[6] = (PUBLIC_TAG >> 16) & 0xFF
        buf[7] = 4
        buf[8:12] = nonce
        return bytes(buf), nonce


def raw_tag(pkt: bytes) -> int:
    """The tag field as it appears on the wire (no key applied)."""
    if not pkt or len(pkt) < 7:
        return -1
    return pkt[4] | (pkt[5] << 8) | (pkt[6] << 16)


def wire_mac(pkt: bytes, key: int) -> int:
    """The 40-bit MAC carried by a frame (keystream removed)."""
    if not pkt or len(pkt) < 9:
        return -1
    seq = ((pkt[2] ^ ((key >> 16) & 0xFF)) << 8) | (pkt[3] ^ ((key >> 24) & 0xFF))
    ks = _pad(seq, key, 4, 5)
    return sum((pkt[4 + i] ^ ks[i]) << (8 * i) for i in range(5))


# --- decoding (also the reference model for the firmware) --------------------
def verify(pkt: bytes, key: int, last_seq=None, nonce=b"\x00\x00\x00\x00"):
    """Decode a frame the way the firmware does.

    Returns (cmd, param, seq, ok). `ok` is False when the packet is too short,
    the MAC does not match (foreign client / wrong session) or it repeats
    `last_seq` (replay).

    CMD_PING is checked first and in plaintext: it carries the public tag and no
    key, so a board with a different key still answers it.
    """
    if not pkt or len(pkt) < 10:
        return (None, None, None, False)
    if pkt[0] == CMD_PING:
        return (CMD_PING, pkt[1], 0, raw_tag(pkt) == PUBLIC_TAG)

    k0, k1, k2, k3 = _key_bytes(key)
    cmd = pkt[0] ^ k0
    param = pkt[1] ^ k1
    seq = ((pkt[2] ^ k2) << 8) | (pkt[3] ^ k3)
    body = payload(pkt, key)
    expected = mac40(key, nonce, cmd, param, seq, body)
    if wire_mac(pkt, key) != expected:
        return (cmd, param, seq, False)
    if last_seq is not None and seq == last_seq:
        return (cmd, param, seq, False)
    return (cmd, param, seq, True)


def payload(pkt: bytes, key: int) -> bytes:
    """The command payload, un-XOR'd (protocol v4: length at [9], data at [10])."""
    if len(pkt) < 10:
        return b""
    k0, k1, k2, k3 = _key_bytes(key)
    key_bytes = (k0, k1, k2, k3)
    length = pkt[9] ^ k0
    if length > MAX_PAYLOAD:
        length = MAX_PAYLOAD
    end = min(10 + length, len(pkt))
    return bytes(pkt[10 + i] ^ key_bytes[i % 4] for i in range(end - 10))


def decode_timing(pkt: bytes, key: int):
    """(dmin, dmax, hmin, hmax) as the firmware's setTimingFromPacket() reads
    them — raw values, before the firmware's 1..254 clamp. None if short."""
    body = payload(pkt, key)
    if len(body) < 4:
        return None
    return tuple(body[i] for i in range(4))


def firmware_accepts(pkt: bytes, key: int, nonce=b"\x00\x00\x00\x00") -> bool:
    """True only for a validly authenticated CMD_CLICK (mirrors processPacket)."""
    cmd, _param, _seq, ok = verify(pkt, key, nonce=nonce)
    return bool(ok) and cmd == CMD_CLICK


def parse_pong(pkt: bytes, key: int, nonce: bytes = None):
    """Validate a plaintext PONG frame from the board.

    Returns {proto, firmware, key_fp, nonce, key_match, error} or None when the
    frame is not a PONG at all. All keys are always present, so callers can
    index the result without checking.
    """
    out = {"cmd": None, "proto": None, "firmware": None, "key_fp": None,
           "nonce": b"", "key_match": None, "build": None,
           "capabilities": 0, "board_id": None, "error": None}
    if not pkt or len(pkt) < 8:
        return None
    if pkt[0] != CMD_PONG:
        return None
    out["cmd"] = CMD_PONG
    if raw_tag(pkt) != PUBLIC_TAG:
        out["error"] = "PONG without the public tag"
        return out
    out["proto"] = pkt[1]
    out["firmware"] = pkt[2]
    out["nonce"] = bytes(pkt[8:12])
    if len(pkt) >= 15:
        fp = pkt[12] | (pkt[13] << 8) | (pkt[14] << 16)
        out["key_fp"] = fp
        out["key_match"] = (fp == key_fingerprint(key))
    if len(pkt) >= 17:
        out["build"] = pkt[15] | (pkt[16] << 8)
    if len(pkt) >= 21:
        out["capabilities"] = (pkt[17] | (pkt[18] << 8) |
                               (pkt[19] << 16) | (pkt[20] << 24))
    if out["capabilities"] & CAP_BOARD_ID and len(pkt) >= 21 + BOARD_ID_SIZE:
        value = bytes(pkt[21:21 + BOARD_ID_SIZE])
        if valid_board_id(value):
            out["board_id"] = value.hex()
    if nonce is not None and out["nonce"] != bytes(nonce[:4]).ljust(4, b"\x00"):
        out["error"] = "nonce mismatch"
    return out


def valid_board_id(value):
    return isinstance(value, bytes) and len(value) == BOARD_ID_SIZE and value not in (
        bytes(BOARD_ID_SIZE), b"\xff" * BOARD_ID_SIZE)


def parse_selftest_frame(pkt: bytes):
    """Parse CMD_SELFTEST_DATA; returns None for any other frame."""
    if not pkt or len(pkt) < 16 or pkt[0] != CMD_SELFTEST_DATA:
        return None
    flags = pkt[8] if len(pkt) > 8 else 0
    info = {
        "proto": pkt[1],
        "firmware": pkt[2],
        "flags": flags,
        "usb_ready": bool(flags & 0x01),
        "eeprom_ok": bool(flags & 0x02),
        "watchdog": bool(flags & 0x04),
        "rawhid": bool(flags & 0x08),
        "ee_magic": pkt[9] if len(pkt) > 9 else None,
        "ee_version": pkt[10] if len(pkt) > 10 else None,
        "build": (pkt[11] | (pkt[12] << 8)) if len(pkt) > 12 else None,
    }
    if len(pkt) >= 26 and pkt[16] == 1:
        info.update(mouse_ready=bool(pkt[17] & 1), mouse_vid=pkt[18] | (pkt[19] << 8),
                    mouse_pid=pkt[20] | (pkt[21] << 8), mouse_poll_ms=pkt[22],
                    mouse_report_len=pkt[23], mouse_last_len=pkt[24], mouse_format=pkt[25])
    if len(pkt) >= 29 and pkt[26] == 1:
        info["peak_stack_bytes"] = pkt[27] | (pkt[28] << 8)
    if len(pkt) >= 51 and pkt[29] == 1 and pkt[38] <= 8:
        def word(offset):
            return int.from_bytes(pkt[offset:offset + 2], "little")
        info.update(safe_boot=bool(pkt[30] & 1), eeprom_fault=bool(pkt[30] & 2),
                    host_recovery_pending=bool(pkt[30] & 4), crash_streak=pkt[31],
                    recovery_attempts=word(32), journal_seq=word(34), policy_commits=word(36),
                    fault_history=list(pkt[39:39 + pkt[38]]),
                    quick_edges=word(47), long_holds=word(49))
        if len(pkt) >= 64 and pkt[51] == 1:
            info.update(manual_mouse_only=bool(pkt[52] & 1), descriptor_known=bool(pkt[52] & 2),
                        descriptor_fallback=bool(pkt[52] & 4), last_poll_code=pkt[53],
                        poll_errors=word(54), learning_reports=word(56), other_reports=word(58),
                        policy_reports=word(60), usb_wakeups=pkt[62], movement_overflows=pkt[63])
    return info


# --- report-sampler diagnostics (CMD_DIAG / CMD_DIAG_DATA) -------------------
# A DIAG frame describes one tracked report length: length, count, flags, index,
# total, and the first/last sample bytes of that length (4 bytes each).
DIAG_SAMPLE_BYTES = 4
DIAG_FRAME_LEN = 24          # minimum meaningful frame length


def parse_diag_frame(pkt: bytes):
    """Decode one CMD_DIAG_DATA frame (plaintext, public tag).

    Returns {index, total, length, count, forwarded, filtered, first, last,
    reported} or None when the frame is not one of ours.
    """
    if not pkt or len(pkt) < DIAG_FRAME_LEN:
        return None
    if pkt[0] != CMD_DIAG_DATA:
        return None
    if raw_tag(pkt) != PUBLIC_TAG:
        return None
    last_at = 14 + 6                     # firmware keeps a 2-byte gap
    return {
        "proto": pkt[1],
        "firmware": pkt[2],
        "index": pkt[12],
        "total": pkt[13],
        "length": pkt[8],
        "count": pkt[9] | (pkt[10] << 8),
        "forwarded": bool(pkt[11] & 0x01),
        "filtered": bool(pkt[11] & 0x02),
        "first": bytes(pkt[14:14 + DIAG_SAMPLE_BYTES]),
        "last": bytes(pkt[last_at:last_at + DIAG_SAMPLE_BYTES]),
        "reported": pkt[26] if len(pkt) > 26 else 0,
    }


# --- board statistics (CMD_STATS / CMD_STATS_DATA) --------------------------
# The board reports what it actually did: how many clicks it executed, the
# delay/hold it drew for the last one, how many frames its report filter
# dropped, and which report length it currently treats as the mouse.
STATS_FRAME_LEN = 22


def parse_stats_frame(pkt: bytes):
    """Decode a CMD_STATS_DATA frame (plaintext, public tag). None if foreign."""
    if not pkt or len(pkt) < STATS_FRAME_LEN:
        return None
    if pkt[0] != CMD_STATS_DATA:
        return None
    if raw_tag(pkt) != PUBLIC_TAG:
        return None
    mouse_len = pkt[12]
    pinned_len = pkt[13]
    trg_flags = pkt[23] if len(pkt) > 23 else 0
    info = {
        "proto": pkt[1],
        "firmware": pkt[2],
        "clicks": pkt[8] | (pkt[9] << 8),
        "dropped": pkt[10] | (pkt[11] << 8),
        "mouse_len": None if mouse_len in (0, 0xFF) else mouse_len,
        "pinned_len": None if pinned_len in (0, 0xFF) else pinned_len,
        "last_delay_ms": pkt[14] | (pkt[15] << 8),
        "last_hold_ms": pkt[16] | (pkt[17] << 8),
        "trusted_mask": pkt[18] | (pkt[19] << 8),
        "reports": pkt[20] | (pkt[21] << 8),
        "state": pkt[22] if len(pkt) > 22 else 0,
        # board-side trigger (protocol v3+; current firmware is v4)
        "trigger_on": bool(trg_flags & 0x01),
        "color_present": bool(trg_flags & 0x02),
        "gate_held": bool(trg_flags & 0x04),
        "hold_mode": bool(trg_flags & 0x08),
        "dry_run": bool(trg_flags & 0x10),
        "gate_bit": pkt[24] if len(pkt) > 24 else None,
        "trigger_clicks": (pkt[25] | (pkt[26] << 8)) if len(pkt) > 26 else 0,
        "trigger_blocked": (pkt[27] | (pkt[28] << 8)) if len(pkt) > 28 else 0,
        "trigger_interval_ms": (pkt[29] | (pkt[30] << 8)) if len(pkt) > 30 else 0,
        "trigger_cap": pkt[31] if len(pkt) > 31 else 0,
        "cmd_locked": (pkt[32] | (pkt[33] << 8)) if len(pkt) > 33 else 0,
        "nonce_xor": pkt[34] if len(pkt) > 34 else None,
    }
    if len(pkt) >= 54 and pkt[37] == 1:
        health = pkt[39]

        def u16(offset):
            return pkt[offset] | (pkt[offset + 1] << 8)

        info.update(reset_flags=pkt[38], usb_host_ready=bool(health & 1),
                    usb_host_running=bool(health & 2), mouse_ready=bool(health & 4),
                    usb_disconnects=u16(40), mouse_disconnects=u16(42),
                    physical_buttons=u16(44), physical_recent=bool(pkt[36]),
                    last_wheel=pkt[46] - 256 if pkt[46] >= 128 else pkt[46],
                    wheel_events=u16(47), buttons_seen=u16(49),
                    eeprom_source=pkt[51], eeprom_generation=u16(52))
        if len(pkt) >= 64 and pkt[54] == 1:
            info.update(flash_bytes=u16(55), static_ram_bytes=u16(57),
                        min_free_ram_bytes=u16(59), malformed_reports=u16(61),
                        host_timeouts=pkt[63])
    return info


def button_name_for_bit(bit):
    """Reverse lookup of GATE_BUTTONS for displays."""
    for name in ("xbutton2", "xbutton1", "middle", "right", "left"):
        if GATE_BUTTONS.get(name) == bit:
            return name
    return f"bit{bit}" if bit is not None else "?"


def format_report_samples(frames, duration_s=None):
    """Human-readable table of the collected CMD_DIAG_DATA frames."""
    if not frames:
        return "no report samples received (the board did not answer CMD_DIAG)"
    summary = None
    rows = []
    for f in frames:
        if f["length"] == DIAG_SUMMARY_LEN:
            summary = f
        else:
            rows.append(f)
    rows.sort(key=lambda f: -f["count"])
    # the summary frame carries the exact total; the per-length sum is the
    # fallback for boards that do not send one
    total = summary["count"] if summary else sum(f["count"] for f in rows)
    if not rows:
        return (f"the board saw no reports at all in this window "
                f"(0 frames over {duration_s:.1f} s)" if duration_s
                else "the board saw no reports at all in this window")
    lines = []
    if duration_s:
        rate = total / duration_s if duration_s else 0
        lines.append(f"raw reports seen by the board over {duration_s:.1f} s: "
                     f"{total}  (~{rate:.0f}/s)")
    else:
        lines.append(f"raw reports seen by the board: {total}")
    lines.append("  len   count   status      first frame"
                 "                              last frame")
    for f in rows:
        first = " ".join(f"{b:02X}" for b in f["first"])
        last = " ".join(f"{b:02X}" for b in f["last"])
        if f["forwarded"]:
            status = "FORWARDED"
        elif f["filtered"]:
            status = "filtered"
        else:
            status = "-"
        lines.append(f"  {f['length']:>3}   {f['count']:>6}   {status:<10} "
                     f"{first:<36} {last}")
    ignored = [f for f in rows if not f["forwarded"]]
    if ignored:
        lines.append("")
        lines.append("=> these frames are NOT treated as mouse reports:")
        for f in ignored:
            lines.append(f"     len={f['length']} count={f['count']} "
                         f"{' '.join(f'{b:02X}' for b in f['first'])}")
    elif len(rows) == 1:
        lines.append("")
        lines.append("=> only one report length was seen: the mouse stream is "
                     "healthy")
    return "\n".join(lines)
