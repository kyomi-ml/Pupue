"""RawHID link (protocol v2+): wire format, interface selection, hidapi error
handling, auto-reconnect, PING/PONG handshake and diagnostics.

Uses a fake `hid` module — no hardware needed.
"""

import sys
import threading
import time
from unittest.mock import Mock, patch

from core import codec
from core.hidlink import RawHidLink, confirm_stop
from tests import fakes

KEY = 0x5EED1234
NONCE = b"\x11\x22\x33\x44"


class Cfg:
    def __init__(self, vid=0x1038, pid=0x1820, key=KEY):
        self._vid, self._pid, self._key = vid, pid, key

    def vid(self):
        return self._vid

    def pid(self):
        return self._pid

    def auth_key(self):
        return self._key

    def get(self, k, d=None):
        return self._key if k == "auth_key" else d


def _link(**kw):
    link = RawHidLink(Cfg(**kw), None)
    # protocol v4: frames are MAC'd with the session nonce, so pin a known one
    # and verify with the same value (NONCE)
    link.codec.nonce = NONCE
    return link


def _status_failures(h):
    h.section("hidlink: status freshness and I/O loss")
    for mode in ("poll", "read"):
        for operation in ("read", "write"):
            link = _link()
            device = link.device = Mock()
            device.write.return_value = 65
            device.read.return_value = []
            getattr(device, operation).side_effect = OSError("controller unavailable")
            if mode == "poll":
                link.poll_stats(request=True)
                link.poll_stats()
            else:
                link.read_stats()
            h.eq(f"{mode} on failed {operation} retires the handle and pending request",
                 (link.connected(), device.close.call_count, link._stats_pending_until,
                  link.stats_io_error_count, link.stats_timeout_count), (False, 1, None, 1, 0))

    link = _link()
    device = link.device = Mock()
    device.write.return_value = 65
    status = bytearray(64)
    status[0] = codec.CMD_STATS_DATA
    status[4:7] = codec.PUBLIC_TAG.to_bytes(3, "little")
    device.read.side_effect = [[], status, [], status, [], bytearray(status)]
    with patch("core.hidlink.time.monotonic", side_effect=[10.0, 10.02, 10.16, 11.0, 11.2, 12.0, 12.01]):
        link.poll_stats(request=True)
        link.poll_stats()
        reply = link.poll_stats()
        h.eq("host scheduling delay is measured separately and a queued valid frame is not lost",
             (round(reply["roundtrip_ms"]), round(reply["poll_delay_ms"]), reply["late"],
              link.stats_timeout_count), (160, 140, True, 0))
        link.poll_stats(request=True)
        link.poll_stats()
        h.eq("a timeout without data is counted once and does not invalidate a live handle",
             (link.stats_timeout_count, link.connected()), (1, True))
        status[23] = 1
        link.poll_stats(request=True)
        reply = link.poll_stats()
        h.eq("a stale late packet cannot satisfy the following request",
             (reply["trigger_on"], reply["late"], device.read.call_count), (False, False, 6))
    device.read.side_effect = None
    device.read.return_value = []
    with patch("core.hidlink.time.monotonic", side_effect=[1.0, 1.0, 1.0, 1.6]):
        h.eq("sync request timeouts have their own counter and do not close a responsive handle",
             (link.read_stats(), link.stats_sync_timeout_count, link.connected()), (None, 1, True))

    link = _link()
    link._hid = Mock()
    device = link._hid.device.return_value
    device.set_nonblocking.side_effect = OSError("invalid mode")
    with patch.object(link, "_find_path", return_value=b"device"):
        h.eq("failed setup closes a half-open handle",
             (link.try_connect(), device.close.call_count, link.connected()), (False, 1, False))


def _mouse_metadata(h):
    h.section("hidlink: optional host mouse information without blocking status polls")
    link = _link()
    device = link.device = Mock()
    device.write.return_value = 65
    status = bytearray(64)
    status[0:3] = bytes((codec.CMD_STATS_DATA, codec.PROTO_VERSION, codec.FIRMWARE_VERSION))
    status[4:7] = codec.PUBLIC_TAG.to_bytes(3, "little")
    status[37] = status[54] = 1
    status[39] = 7
    mouse = bytearray(status)
    mouse[0] = codec.CMD_SELFTEST_DATA
    mouse[16:26] = bytes((1, 1, 0x34, 0x12, 0x78, 0x56, 1, 8, 8, 3))
    disconnected = bytearray(status)
    disconnected[39] = 1
    wrong_version = bytearray(disconnected)
    wrong_version[1] = 0
    device.read.side_effect = (status, mouse, wrong_version, disconnected)
    link.firmware = {"ok": True, "capabilities": 0, "proto": codec.PROTO_VERSION, "firmware": codec.FIRMWARE_VERSION}
    link.poll_stats(request=True)
    link.poll_stats()
    h.falsy("a legacy controller is never queried for optional mouse data", link.request_mouse_info())
    link.firmware["capabilities"] = codec.CAP_SELFTEST
    h.truthy("a new controller can report downstream information", link.request_mouse_info())
    h.eq("issuing a metadata request does not wait on a read", device.read.call_count, 1)
    h.eq("a selftest response is not mistaken for an ordinary status", link.poll_stats(), None)
    h.eq("mouse metadata is extracted from the optional self-test extension",
         (link.mouse_info["mouse_vid"], link.mouse_info["mouse_pid"], link.mouse_info["mouse_report_len"]),
         (0x1234, 0x5678, 8))
    link.poll_stats(request=True)
    h.eq("wrong protocol status is not a trusted observation", link.poll_stats(), None)
    h.falsy("a fresh disconnected status replaces the previous mouse data", link.poll_stats()["mouse_ready"])
    h.eq("a disconnected device has no stale downstream identity", link.mouse_info, None)
    h.truthy("independent board resources are still available without a mouse", link.request_mouse_info())
    resources = bytearray(mouse)
    resources[17:26] = bytes(9)
    resources[26:29] = bytes((1, 0x34, 0x02))
    device.read.side_effect = (resources,)
    link.poll_stats()
    h.eq("disconnected self-test reports stack without a phantom device",
         (link.peak_stack_bytes, link.mouse_info), (0x234, None))
    link.close()
    h.eq("disconnection invalidates stack telemetry", link.peak_stack_bytes, None)


def run(h):
    _status_failures(h)
    _mouse_metadata(h)
    h.section("hidlink: no hidapi installed")
    saved = sys.modules.get("hid")
    sys.modules["hid"] = None                  # makes `import hid` fail
    try:
        link = _link()
        h.falsy("connect() returns False without hidapi", link.connect())
        h.falsy("connected() is False", link.connected())
        h.check("last_error mentions the import",
                "hidapi" in (link.last_error or ""))
        h.falsy("send_noise() is safe without a device", link.send_noise())
        h.falsy("send_click_guarded() is safe", link.send_click_guarded())
        h.eq("list_interfaces() returns []", link.list_interfaces(), [])
        h.falsy("handshake() fails cleanly", link.handshake()["ok"])
        h.no_raise("close() is safe", link.close)
    finally:
        if saved is None:
            sys.modules.pop("hid", None)
        else:
            sys.modules["hid"] = saved

    h.section("hidlink: interface selection")
    duplicates = fakes.FakeHIDModule(interfaces=[
        {"path": b"first", "usage_page": 0xFFC0, "serial_number": "first"},
        {"path": b"second", "usage_page": 0xFFC0, "serial_number": "second"},
    ])
    selection = _link()
    h.raises("an ambiguous controller selection fails closed", ConnectionError,
             lambda: selection._find_path(duplicates))
    selection.serial = "second"
    h.eq("an explicit serial selects one controller", selection._find_path(duplicates), b"second")
    fake = fakes.install_fake_hid(interfaces=[
        {"path": b"mouse", "usage_page": 0x0001, "usage": 2, "interface_number": 1},
        {"path": b"vendor", "usage_page": 0xFFC0, "usage": 0x0C00,
         "interface_number": 0},
    ])
    try:
        link = _link()
        h.check("connect() succeeds", link.connect())
        h.check("connected() is True", link.connected())
        h.eq("the vendor (0xFFC0) interface is opened, not the first one",
             fake.opened, [b"vendor"])
        h.eq("reconnects counted once", link.reconnects, 1)
        h.eq("list_interfaces returns both", len(link.list_interfaces()), 2)
        h.check("nonblocking mode was requested",
                fake.devices[-1].nonblocking is True)
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: no interface found")
    fake = fakes.install_fake_hid(interfaces=[
        {"path": b"mouse", "usage_page": 0x0001, "usage": 2, "interface_number": 1},
    ])
    try:
        link = _link()
        h.falsy("connect() fails without a vendor interface", link.connect())
        h.check("last_error explains it",
                "not found" in (link.last_error or ""), link.last_error)
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(present=False)
    try:
        h.falsy("connect() fails when the board is absent", _link().connect())
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(open_raises=True)
    try:
        link = _link()
        h.falsy("a failing open_path is reported, not raised", link.connect())
        h.check("last_error records the failure",
                "open failed" in (link.last_error or ""))
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(interfaces=[
        {"path": b"bad", "usage_page": "not-a-number"},
        {"path": b"vendor", "usage_page": 0xFFC0},
    ])
    try:
        link = _link()
        h.check("garbage usage_page values are tolerated", link.connect())
        h.eq("the valid vendor interface is still found",
             fake.opened, [b"vendor"])
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: wire format (protocol v2+)")
    fake = fakes.install_fake_hid()
    try:
        link = _link()
        link.connect()
        dev = fake.devices[-1]

        link.click()
        h.eq("click() writes 65 bytes (report ID + 64)", len(dev.writes[-1]), 65)
        h.eq("report ID byte is 0x00", dev.writes[-1][0], 0x00)
        payload = dev.payloads()[-1]
        h.eq("click payload is 64 bytes", len(payload), 64)
        cmd, _param, _seq, ok = codec.verify(payload, KEY, nonce=NONCE)
        h.check("the click frame is authenticated", ok)
        h.eq("the click frame carries CMD_CLICK", cmd, codec.CMD_CLICK)

        link.set_timing(5, 16, 10, 31)
        payload = dev.payloads()[-1]
        h.eq("timing decodes back to the requested values",
             codec.decode_timing(payload, KEY), (5, 16, 10, 31))
        h.eq("timing frame carries CMD_SET_TIMING",
             codec.verify(payload, KEY, nonce=NONCE)[0], codec.CMD_SET_TIMING)

        h.check("send_noise() reports success",
                link.send_noise(param=7, tail=b"\x01\x02"))
        payload = dev.payloads()[-1]
        cmd, param, _seq, ok = codec.verify(payload, KEY, nonce=NONCE)
        h.check("noise frame is authenticated", ok)
        h.eq("noise command byte", cmd, codec.CMD_NOISE)
        h.eq("noise param", param, 7)
        h.falsy("noise is never a click", codec.firmware_accepts(payload, KEY, nonce=NONCE))
        h.eq("packets_sent counted", link.packets_sent, 3)
        seqs = [codec.verify(p, KEY, nonce=NONCE)[2] for p in dev.payloads()]
        h.eq("sequence numbers increase", seqs, sorted(seqs))
        h.eq("sequence numbers are unique", len(set(seqs)), len(seqs))
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: alternate auth key")
    fake = fakes.install_fake_hid(key=42)
    try:
        link = RawHidLink(Cfg(key=42), None)
        link.connect()
        link.click()
        payload = fake.devices[-1].payloads()[-1]
        h.check("click is valid for the configured key",
                codec.firmware_accepts(payload, 42))
        h.falsy("click is invalid for another key",
                codec.firmware_accepts(payload, KEY, nonce=NONCE))
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: handshake (PING/PONG)")
    fake = fakes.install_fake_hid()
    try:
        link = _link()
        link.connect()
        info = link.handshake()
        h.check("handshake succeeds against a matching board", info["ok"], str(info))
        h.eq("protocol version reported", info["proto"], codec.PROTO_VERSION)
        h.eq("firmware version reported", info["firmware"],
             codec.FIRMWARE_VERSION)
        h.check("key match reported", info["key_match"] is True)
        h.eq("no error", info["error"], "")
        h.check("a PING frame was actually written",
                any(codec.verify(p, KEY, nonce=NONCE)[0] == codec.CMD_PING
                    for p in fake.devices[-1].payloads()))
    finally:
        fakes.remove_fake_hid()

    # old firmware: no PONG at all
    fake = fakes.install_fake_hid(answer_ping=False)
    try:
        link = _link()
        link.connect()
        info = link.handshake(timeout_ms=50)
        h.falsy("handshake fails when the board never answers", info["ok"])
        h.check("the error mentions old firmware",
                "pre-v2" in info["error"] or "no PONG" in info["error"],
                info["error"])
    finally:
        fakes.remove_fake_hid()

    # v2 board built with another AUTH_KEY
    fake = fakes.install_fake_hid(key=KEY)
    try:
        link = RawHidLink(Cfg(key=KEY ^ 0xFF), None)
        link.connect()
        info = link.handshake(timeout_ms=50)
        h.falsy("handshake fails on a key mismatch", info["ok"])
        h.check("the error names the auth_key",
                "auth_key" in info["error"], info["error"])
        h.check("the key mismatch is reported explicitly",
                info["key_match"] is False)
    finally:
        fakes.remove_fake_hid()

    # a board whose protocol is newer/older
    fake = fakes.install_fake_hid(proto=9)
    try:
        link = _link()
        link.connect()
        info = link.handshake(timeout_ms=50)
        h.falsy("handshake fails on a protocol mismatch", info["ok"])
        h.check("the protocol mismatch is spelled out",
                "protocol" in info["error"], info["error"])
    finally:
        fakes.remove_fake_hid()

    # replies that are not PONGs must be ignored, not mistaken for success
    fake = fakes.install_fake_hid(answer_ping=False)
    try:
        link = _link()
        link.connect()
        fake.state.replies.append(bytearray(64))       # garbage reply
        fake.state.replies.append(bytes([0x83] + [0] * 63))   # PONG without tag
        info = link.handshake(timeout_ms=50, tries=1)
        h.check("garbage replies are not accepted as a PONG", not info["ok"],
                str(info))
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: hid.HIDException is not an OSError")
    fake = fakes.install_fake_hid(fail_all=True)
    try:
        link = _link()
        link.connect()
        ok = h.no_raise("send_noise() swallows HIDException", link.send_noise)
        h.falsy("send_noise() returns False on a dead device", ok)
        h.check("the link is marked dead so the engine reconnects",
                link.connected() is False)
        h.check("last_error is populated", bool(link.last_error))
        h.no_raise("send_click_guarded() swallows HIDException",
                   link.send_click_guarded)
        info = h.no_raise("handshake() swallows HIDException", link.handshake)
        h.falsy("handshake() reports failure", (info or {}).get("ok"))
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(fail_all=True, except_cls=OSError)
    try:
        link = _link()
        link.connect()
        h.falsy("OSError from hidapi is handled too", link.send_noise())
        h.falsy("click path handles OSError", link.send_click_guarded())
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: short writes are failures")
    fake = fakes.install_fake_hid(short_write=True)
    try:
        link = _link()
        link.connect()
        h.falsy("a truncated report is not reported as sent",
                link.send_click_guarded())
        h.check("last_error mentions the short write",
                "short" in (link.last_error or "").lower(), link.last_error)
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: auto-reconnect on a click")
    fake = fakes.install_fake_hid(fail_next=1)
    try:
        link = _link()
        link.connect()
        h.eq("one open so far", link.reconnects, 1)
        h.check("click succeeds after an automatic reconnect",
                link.send_click_guarded())
        h.eq("a second open happened", link.reconnects, 2)
        h.check("the retried click is on the wire",
                bool(fake.devices[-1].writes))
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(present=False)
    try:
        link = RawHidLink(Cfg(), None)
        h.falsy("connect() fails while the board is away", link.connect())
        before = fake.enumerate_calls
        for _ in range(5):
            link.send_click_guarded()
        h.check("failed reconnect attempts are throttled",
                fake.enumerate_calls - before <= 1,
                f"{fake.enumerate_calls - before} enumerations")
        time.sleep(0.6)
        link.send_click_guarded()
        h.check("a later attempt is allowed after the backoff",
                fake.enumerate_calls - before >= 1)
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: close() and writes after close")
    fake = fakes.install_fake_hid()
    try:
        link = _link()
        link.connect()
        dev = fake.devices[-1]
        link.close()
        h.falsy("connected() is False after close", link.connected())
        h.check("the device handle was closed", dev.closed)
        h.falsy("send_noise() after close returns False", link.send_noise())
        h.raises("click() after close raises", ConnectionError, link.click)
        h.no_raise("close() is idempotent", link.close)
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: concurrent clicks")
    fake = fakes.install_fake_hid()
    try:
        link = _link()
        link.connect()
        dev = fake.devices[-1]
        errors = []

        def worker():
            try:
                for _ in range(20):
                    link.click()
            except Exception as e:                   # pragma: no cover
                errors.append(repr(e))

        threads = [threading.Thread(target=worker) for _ in range(4)]
        for t in threads:
            t.start()
        for t in threads:
            t.join(timeout=10)
        h.eq("no errors from concurrent writers", errors, [])
        h.eq("all 80 reports landed", len(dev.writes), 80)
        h.check("every report is an authenticated click",
                all(codec.firmware_accepts(p, KEY, nonce=NONCE) for p in dev.payloads()))
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: diagnostics")
    fake = fakes.install_fake_hid(interfaces=[
        {"path": b"mouse", "usage_page": 0x0001, "usage": 2, "interface_number": 1,
         "product_string": "Rival 3", "manufacturer_string": "SteelSeries"},
    ])
    try:
        info = _link().diagnose()
        h.check("device reported present", info["device_present"])
        h.falsy("vendor interface reported missing", info["vendor_present"])
        h.check("hint points at the vendor-driver failure mode",
                "RawHID" in info["hint"] and "check-identity" in info["hint"],
                info["hint"])
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid()
    try:
        info = _link().diagnose()
        h.check("vendor interface detected", info["vendor_present"])
        h.eq("no hint when everything is fine", info["hint"], "")
        text = h.no_raise("diagnosis_text renders", _link().diagnosis_text)
        h.check("diagnosis_text names the vendor interface",
                "RawHID" in (text or ""))
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(present=False)
    try:
        info = _link().diagnose()
        h.falsy("absent device reported", info["device_present"])
        h.check("hint mentions the board being absent",
                "not plugged in" in info["hint"], info["hint"])
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: wrong-firmware detection (flashed PID mismatch)")
    fake = fakes.install_fake_hid(present=False, all_devices=[
        {"path": b"m", "vendor_id": 0x1038, "product_id": 0x1824,
         "usage_page": 1, "usage": 2, "product_string": "Rival 3"},
        {"path": b"m2", "vendor_id": 0x1038, "product_id": 0x1824,
         "usage_page": 0xFFC0, "usage": 0x0C00, "product_string": "Rival 3"},
        {"path": b"other", "vendor_id": 0x046D, "product_id": 0x1234,
         "usage_page": 1, "usage": 2, "product_string": "Mouse"},
    ])
    try:
        link = _link()                      # configured for 0x1820
        info = link.diagnose()
        h.eq("candidate PIDs of the same vendor are reported",
             [(c["vid"], c["pid"]) for c in info["other_pids"]],
             [(0x1038, 0x1824)])
        h.check("hint says the firmware identity differs",
                "flashed" in info["hint"], info["hint"])
        h.check("hint names the flashed PID", "0x1824" in info["hint"],
                info["hint"])
        h.check("hint suggests the fix", "config.json" in info["hint"],
                info["hint"])
        h.eq("other vendors are ignored", len(info["other_pids"]), 1)
    finally:
        fakes.remove_fake_hid()

    sys.modules["hid"] = None
    try:
        h.no_raise("diagnose() never raises without hidapi", _link().diagnose)
        h.no_raise("diagnosis_text() never raises without hidapi",
                   _link().diagnosis_text)
    finally:
        sys.modules.pop("hid", None)

    h.section("hidlink: handshake exposes the build fingerprint")
    # this is what `--pin-build` and the engine's expected_build check rely on
    fake = fakes.install_fake_hid(build_id=0x1234)
    try:
        link = _link()
        link.connect()
        hs = link.handshake()
        h.check("the handshake result carries a build id", "build" in hs,
                str(hs))
        h.eq("the build id is the one the board reported", hs["build"], 0x1234)
        h.check("and the handshake still reports success", hs["ok"], str(hs))
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: confirm board stop")
    link = fakes.FakeLink(connected=True)
    idle = {"trigger_on": False, "color_present": False, "state": 0}
    pending = dict(idle, state=1)
    with patch.object(link, "read_stats", side_effect=[pending, idle]) as stats:
        h.truthy("STOP waits for the pending press to clear", confirm_stop(link))
    h.eq("STOP sends one command and checks fresh status twice",
         (link.trigger_stop_calls, stats.call_count), (1, 2))
    with patch.object(link, "read_stats", return_value=pending):
        h.falsy("a written STOP with a pending click is unconfirmed", confirm_stop(link))
    with patch.object(link, "read_stats", return_value=None):
        h.falsy("a written STOP with no telemetry is unconfirmed", confirm_stop(link))
    with patch.object(link, "trigger_stop", return_value=False), patch.object(
            link, "read_stats", return_value=idle) as stats:
        h.falsy("failed STOP write remains unconfirmed", confirm_stop(link))
    h.falsy("failed STOP write does not poll stale statistics", stats.called)
    link = _link()
    link.device = fakes.FakeDevice(b"vendor-path")
    frame = bytearray(64)
    frame[0] = codec.CMD_STATS_DATA
    frame[4:7] = codec.PUBLIC_TAG.to_bytes(3, "little")
    frame[22] = 1
    with patch.object(link.device, "read", side_effect=[[], frame[:21], frame]):
        info = link.read_stats(timeout_ms=100)
    h.eq("status ignores a frame missing the press flags", info and info["state"], 1)

    h.section("hidlink: report sampler (CMD_DIAG)")
    # the fake board must share the pinned session nonce (protocol v4 MAC)
    fake = fakes.install_fake_hid(nonce=NONCE)
    try:
        link = _link()
        link.connect()
        frames = link.collect_diag(200, reset=True)
        h.eq("the board's diag frames are collected", len(frames), 2)
        h.eq("the busiest length comes with its count",
             max(f["count"] for f in frames), 4242)
        h.check("the forwarded flag comes through",
                any(f["forwarded"] for f in frames))
        h.check("the filtered flag comes through",
                any(f["filtered"] for f in frames))
        h.check("a CMD_DIAG frame was written",
                any(codec.verify(p, KEY, nonce=NONCE)[0] == codec.CMD_DIAG
                    for p in fake.devices[-1].payloads()))

        text = codec.format_report_samples(frames, 0.2)
        h.check("the rendered table mentions both lengths",
                " 6 " in text and " 7 " in text, text)
        h.eq("legacy boards can return a complete sample without the summary",
             link.last_diag_error, None)
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(nonce=NONCE, diag_frames=[
        (6, 42, True, [0, 0, 0, 0]), (codec.DIAG_SUMMARY_LEN, 50, False, [0, 0, 0, 0]),
    ])
    original_write = fake.state.handle_write

    def report_with_summary(payload):
        original_write(payload)
        for reply in fake.state.replies:
            reply[13] = 1      # modern firmware does not count the summary as a row

    try:
        link = _link()
        link.connect()
        with patch.object(fake.state, "handle_write", report_with_summary):
            frames = link.collect_diag(100, reset=False)
        h.eq("modern summary is read after the advertised rows",
             [frame["length"] for frame in frames], [6, codec.DIAG_SUMMARY_LEN])
        h.eq("a complete modern sample has no error", link.last_diag_error, None)
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(nonce=NONCE, diag_frames=[(6, 42, True, [0, 0, 0, 0])])
    original_write = fake.state.handle_write

    def report_with_missing_row(payload):
        original_write(payload)
        fake.state.replies[0][13] = 2

    try:
        link = _link()
        link.connect()
        with patch.object(fake.state, "handle_write", report_with_missing_row):
            frames = link.collect_diag(100, reset=False, extra_timeout_s=0.1)
        h.eq("the sampler returns rows even if some are missing", len(frames), 1)
        h.eq("the sampler identifies an incomplete reply", link.last_diag_error,
             "board returned 1 of 2 sample rows")
    finally:
        fakes.remove_fake_hid()

    fake = fakes.install_fake_hid(diag_frames=[])
    try:
        link = _link()
        link.connect()
        h.eq("no diag frames -> empty result (no crash)",
             link.collect_diag(100, extra_timeout_s=0.1), [])
        h.eq("missing diagnostics reply is visible", link.last_diag_error,
             "board did not return samples")
    finally:
        fakes.remove_fake_hid()

    h.section("hidlink: describe()")
    fake = fakes.install_fake_hid()
    try:
        link = _link()
        h.check("describe() reports disconnected",
                "disconnected" in link.describe())
        link.connect()
        h.check("describe() reports connected", "connected" in link.describe())
        link.last_error = "x"
        link.close()
        h.check("describe() includes the last error",
                "last=x" in link.describe(), link.describe())
    finally:
        fakes.remove_fake_hid()
