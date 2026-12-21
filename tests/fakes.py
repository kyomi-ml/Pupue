"""Shared fixtures for the test suite: fake HID device, fake link, fake capture."""

import sys
import types

from core import codec as _codec


# --- fake hidapi -----------------------------------------------------------------
class FakeHIDException(Exception):
    """Mirrors hid.HIDException, which is NOT an OSError."""


class _FailureState:
    """State shared by every device a FakeHIDModule opens."""

    def __init__(self, fail_next=0, fail_all=False, short_write=False,
                 except_cls=None, key=_codec and 0x5EED1234,
                 answer_ping=True, proto=_codec.PROTO_VERSION,
                 firmware=_codec.FIRMWARE_VERSION, key_fp=None,
                 diag_frames=None, build_id=0xBEEF,
                 nonce=b"\x00\x00\x00\x00"):
        self.fail_next = fail_next
        self.fail_all = fail_all
        self.short_write = short_write
        self.except_cls = except_cls or FakeHIDException
        # board behaviour (protocol v4: MAC bound to the session nonce). The
        # nonce is replaced by whatever the client sends in PING.
        self.key = key
        self.nonce = bytes(nonce)[:4].ljust(4, b"\x00")
        self.answer_ping = answer_ping
        self.proto = proto
        self.firmware = firmware
        self.key_fp = key_fp
        self.build_id = build_id
        self.replies = []
        # (length, count, forwarded, sample) tuples for CMD_DIAG answers
        self.diag_frames = diag_frames if diag_frames is not None else [
            (6, 4242, True, [0x00, 0x00, 0x02, 0x00]),
            (7, 6, False, [0x04, 0x00, 0x64, 0x00]),
        ]

    def take_failure(self):
        """True when this write must fail (and consumes one injected failure)."""
        if self.fail_all:
            return True
        if self.fail_next > 0:
            self.fail_next -= 1
            return True
        return False

    def handle_write(self, payload):
        """Emulate the board: answer PING and CMD_DIAG."""
        if len(payload) < 12:
            return
        if self.answer_ping and payload[0] == _codec.CMD_PING \
                and _codec.raw_tag(payload) == _codec.PUBLIC_TAG:
            # adopt the session nonce the client just sent: every later frame's
            # MAC is bound to it (protocol v4)
            self.nonce = bytes(payload[8:12])
            fp = (self.key_fp if self.key_fp is not None
                  else _codec.key_fingerprint(self.key))
            reply = bytearray(64)
            reply[0] = _codec.CMD_PONG
            reply[1] = self.proto
            reply[2] = self.firmware
            reply[4] = _codec.PUBLIC_TAG & 0xFF
            reply[5] = (_codec.PUBLIC_TAG >> 8) & 0xFF
            reply[6] = (_codec.PUBLIC_TAG >> 16) & 0xFF
            reply[7] = 8
            reply[8:12] = payload[8:12]              # echo the nonce
            reply[12] = fp & 0xFF
            reply[13] = (fp >> 8) & 0xFF
            reply[14] = (fp >> 16) & 0xFF
            reply[15] = self.build_id & 0xFF
            reply[16] = (self.build_id >> 8) & 0xFF
            self.replies.append(reply)
            return

        # CMD_DIAG: answer with one CMD_DIAG_DATA frame per configured length
        cmd, _param, _seq, ok = _codec.verify(payload, self.key,
                                              nonce=self.nonce)
        if ok and cmd == _codec.CMD_DIAG:
            for index, (length, count, forwarded, sample) in enumerate(
                    self.diag_frames):
                frame = bytearray(64)
                frame[0] = _codec.CMD_DIAG_DATA
                frame[1] = self.proto
                frame[2] = self.firmware
                frame[4] = _codec.PUBLIC_TAG & 0xFF
                frame[5] = (_codec.PUBLIC_TAG >> 8) & 0xFF
                frame[6] = (_codec.PUBLIC_TAG >> 16) & 0xFF
                frame[8] = length
                frame[9] = count & 0xFF
                frame[10] = (count >> 8) & 0xFF
                frame[11] = (0x01 if forwarded else 0x02)
                frame[12] = index
                frame[13] = len(self.diag_frames)
                frame[14:18] = bytes(sample[:4])
                frame[20:24] = bytes(sample[:4])
                frame[26] = 200
                self.replies.append(frame)


class FakeDevice:
    """Records everything the client writes to the board."""

    def __init__(self, path, state=None, except_cls=None):
        self.path = path
        self.writes = []
        self.closed = False
        self.state = state or _FailureState(except_cls=except_cls)
        self.nonblocking = None

    def set_nonblocking(self, flag):
        self.nonblocking = flag

    def read(self, size=64, timeout_ms=0):
        """hidapi-style read: a list of ints, or [] when nothing is waiting."""
        if not self.state.replies:
            return []
        reply = self.state.replies.pop(0)
        return list(reply[:size])

    def write(self, data):
        if self.state.take_failure():
            raise self.state.except_cls("device is not open")
        if self.state.short_write:
            return 4
        self.writes.append(bytes(data))
        # a real board answers CMD_PING with a PONG frame
        self.state.handle_write(bytes(data[1:]) if data else b"")
        return len(data)

    def close(self):
        self.closed = True

    # convenience
    def payloads(self):
        """The 64-byte payloads (report-ID byte stripped)."""
        return [w[1:] for w in self.writes]


class FakeHIDModule:
    """Stand-in for the `hid` module: enumerate() + device()."""

    HIDException = FakeHIDException

    def __init__(self, interfaces=None, present=True, fail_next=0, fail_all=False,
                 short_write=False, except_cls=None, open_raises=False,
                 all_devices=None, key=0x5EED1234, answer_ping=True,
                 proto=_codec.PROTO_VERSION, firmware=_codec.FIRMWARE_VERSION,
                 key_fp=None, diag_frames=None,
                 build_id=0xBEEF, nonce=b"\x00\x00\x00\x00"):
        # interfaces: list of enumerate() dicts
        self._interfaces = interfaces if interfaces is not None else [
            {"path": b"vendor-path", "usage_page": 0xFFC0, "usage": 0x0C00,
             "interface_number": 0, "product_string": "Rival 3",
             "manufacturer_string": "SteelSeries"},
            {"path": b"mouse-path", "usage_page": 0x0001, "usage": 0x0002,
             "interface_number": 1, "product_string": "Rival 3",
             "manufacturer_string": "SteelSeries"},
        ]
        # what a no-argument enumerate() returns (the whole HID namespace)
        self._all = all_devices if all_devices is not None else self._interfaces
        self.present = present
        # one shared budget/behaviour across reconnects (like a flaky cable)
        self.state = _FailureState(fail_next, fail_all, short_write, except_cls,
                                   key=key, answer_ping=answer_ping, proto=proto,
                                   firmware=firmware, key_fp=key_fp,
                                   diag_frames=diag_frames,
                                   build_id=build_id, nonce=nonce)
        self.open_raises = open_raises
        self.opened = []
        self.devices = []
        self.enumerate_calls = 0

    @property
    def fail_next(self):
        return self.state.fail_next

    @fail_next.setter
    def fail_next(self, value):
        self.state.fail_next = value

    def enumerate(self, vid=0, pid=0):
        self.enumerate_calls += 1
        if not vid and not pid:
            return list(self._all)          # whole-namespace scan
        if not self.present:
            return []
        return list(self._interfaces)

    def device(self):
        dev = FakeDevice(b"vendor-path", state=self.state)
        if self.open_raises:
            dev.open_path = _raise_open
        else:
            dev.open_path = lambda path: self.opened.append(path)
        self.devices.append(dev)
        return dev

    def payloads(self):
        """Every payload written since the first open."""
        out = []
        for dev in self.devices:
            out.extend(dev.payloads())
        return out


def _raise_open(path):
    raise FakeHIDException("open failed")


def install_fake_hid(monkeypatch_module=None, **kw):
    """Put a FakeHIDModule into sys.modules['hid'] and return it."""
    fake = FakeHIDModule(**kw)
    module = types.ModuleType("hid")
    module.enumerate = fake.enumerate
    module.device = fake.device
    module.HIDException = FakeHIDException
    sys.modules["hid"] = module
    return fake


def remove_fake_hid():
    sys.modules.pop("hid", None)


# --- fake link / capture for the engine tests ------------------------------------
class FakeLink:
    """Duck-typed RawHidLink for the engine tests.

    `board_present` is the physical state (what `connect()` would find);
    `connected()` reports whether a handle is currently open, exactly like
    RawHidLink. Unplugging the board therefore means clearing `board_present`,
    not calling `set_connected(False)`.
    """

    def __init__(self, connected=True, fail_clicks=0, reconnect_on_fail=False,
                 timing_ok=True, board_present=None, firmware_ok=True,
                 firmware=None, proto=None):
        self._connected = connected
        self.board_present = connected if board_present is None else board_present
        self.click_calls = 0        # attempts (including failed ones)
        self.clicked = 0            # clicks that actually reached the wire
        self.payloads = []
        self.timing = []
        self.noise = []
        self.reconnects = 0
        self.packets_sent = 0
        self.last_error = None
        self.fail_clicks = fail_clicks
        self.reconnect_on_fail = reconnect_on_fail
        self.timing_ok = timing_ok
        self.connect_calls = 0
        # handshake (PING/PONG)
        self.handshake_calls = 0
        self.firmware_ok = firmware_ok
        self.firmware_version = (_codec.FIRMWARE_VERSION if firmware is None
                                else firmware)
        self.proto = _codec.PROTO_VERSION if proto is None else proto
        self.firmware = None       # filled by handshake(), like RawHidLink
        # protocol v4 board state / call logs
        self.stats_calls = 0
        self.dropped_frames = 0
        self.mouse_len = 8
        self.pinned_len = None
        self.last_delay_ms = 7
        self.last_hold_ms = 18
        self.frame_policy = []
        self.gate_calls = []
        self.gate_calls_unused = None
        self.accept_gate = True
        self.trigger_on = False
        self.trigger_color = False
        self.gate_held = False
        self.trigger_clicks = 0
        self.trigger_states = []
        self.trigger_stop_calls = 0
        self.save_calls = 0
        self.load_calls = 0

    # connection
    def connect(self):
        self.connect_calls += 1
        if self.board_present:
            self._connected = True
            self.reconnects += 1
            return True
        self._connected = False
        return False

    def connected(self):
        return self._connected

    def close(self):
        self._connected = False

    def handshake(self, timeout_ms=400, tries=2):
        """Same shape as RawHidLink.handshake(); configurable outcome."""
        self.handshake_calls += 1
        if self.firmware_ok:
            info = {"ok": True, "proto": self.proto,
                    "firmware": self.firmware_version, "key_match": True,
                    "error": ""}
        else:
            info = {"ok": False, "proto": None, "firmware": None,
                    "key_match": None,
                    "error": "no PONG from the board - old firmware?"}
        self.firmware = info
        return info

    def set_connected(self, flag):
        """Simulate (un)plugging the cable.

        Only the physical state changes: like RawHidLink, the handle stays
        closed until someone calls connect(), which is what makes the engine's
        reconnect ticker (and its timing re-push) observable.
        """
        self.board_present = flag
        if not flag:
            self._connected = False

    # commands
    def set_timing(self, dmin, dmax, hmin, hmax):
        if not self._connected:
            raise ConnectionError("device not connected")
        if not self.timing_ok:
            raise OSError("timing write failed")
        self.timing.append((dmin, dmax, hmin, hmax))
        return 65

    def send_click_guarded(self):
        self.click_calls += 1
        if self.fail_clicks > 0:
            self.fail_clicks -= 1
            if self.reconnect_on_fail:
                self._connected = True
                self.reconnects += 1
            self.last_error = "fake click failure"
            return False
        if not self._connected:
            self.last_error = "device not connected"
            return False
        self.payloads.append(("click",))
        self.clicked += 1
        self.packets_sent += 1
        return True

    def send_noise(self, param=0, tail=b""):
        if not self._connected:
            return False
        self.noise.append((param, bytes(tail)))
        self.packets_sent += 1
        return True

    # --- protocol v4 commands the engine may call ---------------------------
    def poll_stats(self, *, request=False):
        return self.read_stats() if request else None

    def read_stats(self, timeout_ms=200):
        if not self._connected:
            return None
        self.stats_calls += 1
        return {
            "proto": _codec.PROTO_VERSION, "firmware": _codec.FIRMWARE_VERSION,
            "clicks": self.clicked, "dropped": self.dropped_frames,
            "mouse_len": self.mouse_len, "pinned_len": self.pinned_len,
            "last_delay_ms": self.last_delay_ms, "last_hold_ms": self.last_hold_ms,
            "trusted_mask": 0x0040, "reports": 1234, "state": 0,
            "trigger_on": self.trigger_on, "color_present": self.trigger_color,
            "gate_held": self.gate_held, "hold_mode": False, "dry_run": False,
            "gate_bit": 4, "trigger_clicks": self.trigger_clicks,
            "trigger_blocked": 0, "trigger_interval_ms": 150, "trigger_cap": 12,
            "cmd_locked": 0, "nonce_xor": 0,
        }

    def set_frame_policy(self, length=0):
        if not self._connected:
            return False
        self.pinned_len = length or None
        self.frame_policy.append(length)
        return True

    def set_gate(self, **kw):
        if not self._connected:
            return False
        if not self.accept_gate:
            return False
        self.gate_calls.append(kw)
        self.trigger_on = bool(kw.get("arm", True))
        return True

    def trigger_state(self, present, ttl_ms=400, stop=False):
        if not self._connected:
            return False
        self.trigger_states.append((bool(present), int(ttl_ms), bool(stop)))
        self.trigger_color = bool(present) and not stop
        return True

    def trigger_stop(self):
        if not self._connected:
            return False
        self.trigger_stop_calls += 1
        self.trigger_on = False
        self.trigger_color = False
        return True

    def save_policy(self):
        if not self._connected:
            return False
        self.save_calls += 1
        return True

    def load_policy(self):
        if not self._connected:
            return False
        self.load_calls += 1
        return True

    def list_interfaces(self):
        return [{"path": b"vendor-path", "usage_page": 0xFFC0, "usage": 0x0C00,
                 "interface": 0, "product": "Rival 3", "manufacturer": "SteelSeries"}]

    def diagnosis_text(self):
        return "fake diagnosis"


class FakeCapture:
    """Screen stand-in: `present` decides whether the target colour is there.

    `grab()` returns a real BGRA frame (the configured target colour or black)
    so the *real* Detector runs against it - the engine test then covers
    capture -> detection -> click instead of stubbing the detector out.
    """

    name = "fake"
    box = (0, 0, 11, 11)
    TARGET_BGRA = (250, 100, 250, 255)      # matches config color [250,100,250]

    def __init__(self, present=False, fail_grab=False, fail_build=False,
                 size=11):
        self.present = present
        self.fail_grab = fail_grab
        self.grab_calls = 0
        self.close_calls = 0
        self.closed = False
        self.size = size

    def grab(self):
        import numpy as np
        self.grab_calls += 1
        if self.fail_grab:
            raise OSError("display mode changed")
        if self.present:
            return np.tile(np.array(self.TARGET_BGRA, np.uint8),
                           (self.size * self.size, 1)).reshape(self.size,
                                                               self.size, 4)
        return np.zeros((self.size, self.size, 4), np.uint8)

    def close(self):
        self.close_calls += 1
        self.closed = True
