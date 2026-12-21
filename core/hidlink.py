"""
RawHID link to the board — with auto-reconnect (improvement #9) and
firmware timing configuration (improvement #7).

Opens the vendor-page interface (usage_page >= 0xFF00) exactly like the
original client, and can push the click delay/hold timing to the board via
CMD_SET_TIMING so no reflash is needed to change timing.

Connection handling never raises: connect()/try_connect() return False when
the board is absent, so the trigger loop can keep scanning and pick the
board up whenever it (re)appears.

Firmware/OS error note
----------------------
hidapi reports failures by raising `hid.HIDException`, which derives straight
from `Exception` — *not* from `OSError`. Catching only OSError (as an earlier
revision did) let a yanked cable or a busy device escape as a crash from the
middle of the trigger loop, so every wire call here catches Exception and
lowers a `reconnect` flag instead.
"""

import threading
import time

from . import codec, config

# A failing automatic reconnect attempt (device still gone) is not retried more
# often than this, so a missing board cannot turn clicks into an enumerate storm.
RECONNECT_BACKOFF_S = 0.5

# hidapi write() should report the report-ID byte plus the 64-byte payload.
# Some backends return only the payload length, so both are accepted; anything
# lower means the report was truncated and is treated as a failure.
EXPECTED_WRITE_LEN = 65
MIN_WRITE_LEN = 64


def confirm_stop(link):
    """Request STOP and confirm that the board reports no active trigger or press."""
    try:
        if link is None or not link.connected() or not link.trigger_stop():
            return False
        for _ in range(2):
            info = link.read_stats(timeout_ms=100)
            if (info and info.get("trigger_on") is False
                    and info.get("color_present") is False and info.get("state") == 0):
                return True
    except Exception:
        pass
    return False


class RawHidLink:
    CMD_CLICK = codec.CMD_CLICK
    CMD_SET_TIMING = codec.CMD_SET_TIMING
    CMD_NOISE = codec.CMD_NOISE
    CMD_PING = codec.CMD_PING

    def __init__(self, cfg, log=None):
        self.vid = cfg.vid()
        self.pid = cfg.pid()
        self.key = cfg.auth_key() if hasattr(cfg, "auth_key") else int(
            cfg.get("auth_key", config.DEFAULT_AUTH_KEY) or 0)
        self.log = log
        self.device = None
        self._hid = None
        # Optional stable board selector. Firmware has no unique MCU serial, so
        # this only works when the board builds with one; an empty value keeps
        # the historical "first vendor interface" behaviour.
        self.serial = str(cfg.get("hid_serial", "") or "").strip()
        self.identity = {}
        # protocol v4 encoder: owns the sequence number of the command channel.
        # The start is RANDOM: the board drops a frame whose sequence repeats the
        # previous one (replay guard), and a fresh process always starting at 0
        # would have its very first command thrown away whenever the board's last
        # sequence happened to be 0 - which looked like "the trigger misses the
        # first click after a restart".
        import random as _random
        self.codec = codec.Codec(self.key, seq=_random.randrange(0x10000))

        # diagnostics / engine hooks
        self.reconnects = 0          # successful opens (increments on every connect)
        self.last_error = None
        self.last_diag_error = None
        self.packets_sent = 0
        self._last_attempt = 0.0
        self.firmware = None         # handshake() result, when it was run
        # the GUI owns a "test click" button and the engine thread may click at
        # the same time; hidapi handles are not thread safe
        self._lock = threading.RLock()
        self._stats_pending_until = None
        self._stats_last_check = 0.0
        self._stats_needs_drain = False
        self.stats_timeout_count = 0
        self.stats_sync_timeout_count = 0
        self.stats_io_error_count = 0
        self._mouse_pending_until = None
        self._mouse_epoch = None
        self.mouse_info = None
        self.controller_health = None
        self.peak_stack_bytes = None

    # --- connection -----------------------------------------------------------
    def _find_path(self, hid):
        """Path of the vendor-defined (RawHID) interface, or None.

        If ``hid_serial`` is configured, only a matching interface is opened.
        This prevents a second identical board (or a spoofed collection) from
        silently taking over the command channel when two are plugged in.
        """
        matches = {}
        for dev in hid.enumerate(self.vid, self.pid):
            try:
                usage_page = int(dev.get("usage_page", 0) or 0)
                usage = int(dev.get("usage", 0) or 0)
            except (TypeError, ValueError):
                continue
            path = dev.get("path")
            if not path or usage_page != 0xFFC0 or usage not in (0, 0x0C00):
                continue
            serial = str(dev.get("serial_number", "") or "")
            if not self.serial or serial == self.serial:
                matches[path] = dev
        self.identity = {}
        if len(matches) > 1:
            raise ConnectionError("multiple matching RawHID controllers; specify a unique serial or connect one board")
        if not matches:
            return None
        path, dev = next(iter(matches.items()))
        self.identity = {"path": path, "serial": dev.get("serial_number"),
                         "product": dev.get("product_string"),
                         "manufacturer": dev.get("manufacturer_string"),
                         "interface": dev.get("interface_number")}
        return path

    def list_interfaces(self):
        """All HID interfaces of the configured VID/PID (diagnostics).

        The board exposes two: the mouse-ish HID collection and the vendor
        page 0xFFC0 RawHID collection the command channel uses. Never raises.
        """
        try:
            if self._hid is None:
                import hid
                self._hid = hid
            out = []
            for dev in self._hid.enumerate(self.vid, self.pid):
                out.append({
                    "path": dev.get("path"),
                    "usage_page": dev.get("usage_page"),
                    "usage": dev.get("usage"),
                    "interface": dev.get("interface_number"),
                    "product": dev.get("product_string"),
                    "manufacturer": dev.get("manufacturer_string"),
                    "serial": dev.get("serial_number"),
                })
            return out
        except Exception as e:
            self.last_error = f"{type(e).__name__}: {e}"
            return []

    def connect(self):
        """Import hidapi if needed and open the device. Never raises.

        Returns True when the board is connected, False otherwise (missing
        board / missing hidapi) — the engine retries on a timer.
        """
        if self._hid is None:
            try:
                import hid  # lazy import so selftest runs without hardware
            except ImportError as e:
                self.last_error = f"hidapi not installed: {e}"
                if self.log:
                    self.log.error("hidapi not installed: %s", e)
                return False
            self._hid = hid
        return self.try_connect()

    def try_connect(self):
        """Best-effort (re)open. Returns True on success, never raises."""
        with self._lock:
            self.close()
            try:
                self._open()
                self.reconnects += 1
                self.last_error = None
                # no backoff while the board is alive: a cable glitch must be
                # recoverable by the very next click
                self._last_attempt = 0.0
                return True
            except Exception as e:
                # hid.HIDException / OSError / AttributeError (hidapi missing) …
                self.last_error = f"{type(e).__name__}: {e}"
                if self.log:
                    self.log.debug("RawHID open failed: %s", e)
                self.device = None
                self._last_attempt = time.monotonic()
                return False

    def _open(self):
        hid = self._hid
        if hid is None:
            raise ConnectionError("hidapi not imported yet")
        path = self._find_path(hid)
        if path is None:
            raise ConnectionError(
                f"RawHID device {self.vid:#06x}:{self.pid:#06x} not found "
                "(is the board plugged in and flashed?)"
            )
        dev = hid.device()
        try:
            dev.open_path(path)
            dev.set_nonblocking(True)
        except Exception:
            try:
                dev.close()
            except Exception:
                pass
            raise
        self.device = dev

    def close(self):
        with self._lock:
            self._stats_pending_until = None
            self._stats_needs_drain = False
            self._mouse_pending_until = None
            self._mouse_epoch = None
            self.mouse_info = None
            self.controller_health = None
            self.peak_stack_bytes = None
            self.firmware = None
            if self.device is not None:
                try:
                    self.device.close()
                except Exception:
                    pass
                self.device = None

    def connected(self):
        return self.device is not None

    def _try_reconnect(self):
        """Best-effort reconnect; returns True on success.

        Only *failed* attempts are throttled (RECONNECT_BACKOFF_S), so a board
        that is simply unplugged cannot turn clicks into an enumerate storm,
        while a link that died mid-session is reopened immediately.
        """
        if time.monotonic() - self._last_attempt < RECONNECT_BACKOFF_S:
            return False
        return self.try_connect()

    # --- commands -------------------------------------------------------------
    def _write(self, payload):
        with self._lock:
            if self.device is None:
                raise ConnectionError("device not connected")
            # hidapi write() needs Report ID (0x00) prepended to the 64-byte report
            n = self.device.write(b"\x00" + payload)
            n = -1 if n is None else int(n)
            if n < MIN_WRITE_LEN:
                raise IOError(f"short RawHID write ({n} bytes)")
            self.packets_sent += 1
            return n

    @staticmethod
    def _write_ok(n):
        if n != EXPECTED_WRITE_LEN:
            # tolerated: some hidapi backends omit the report-ID byte
            pass
        return n >= MIN_WRITE_LEN

    def click(self):
        return self._write(self.codec.click())

    def set_timing(self, dmin, dmax, hmin, hmax):
        return self._write(self.codec.timing(dmin, dmax, hmin, hmax))

    def send_noise(self, param=0, tail=b""):
        """Send a CMD_NOISE packet. Never raises on wire errors.

        Best-effort: if the device is gone we drop the handle (so
        connected() turns False and the engine's reconnect ticker reopens
        it) and simply skip — noise is cosmetic.
        Returns True if the packet reached the wire.
        """
        if self.device is None:
            return False
        try:
            return self._write_ok(self._write(self.codec.noise(param, tail)))
        except Exception as e:
            # hid.HIDException is NOT an OSError — catch everything
            self.last_error = f"noise: {type(e).__name__}: {e}"
            if self.log:
                self.log.debug("noise write failed: %s", e)
            self.close()   # mark as disconnected -> engine reconnect loop
            return False

    # --- handshake ------------------------------------------------------------
    def handshake(self, timeout_ms=400, tries=2):
        """Ask the board who it is: PING -> PONG.

        Returns a dict:
            {"ok": bool, "proto": int|None, "firmware": int|None,
             "key_match": bool|None, "error": str}

        This is what turns "nothing happens" into an explicit message:
          * no PONG          -> the board runs v1 firmware (or is not ours)
          * key_match False  -> the board was built with a different AUTH_KEY
        Never raises.
        """
        out = {"ok": False, "proto": None, "firmware": None,
               "key_match": None, "build": None, "capabilities": 0,
               "board_id": None, "identity": dict(self.identity or {}), "error": ""}
        if self.device is None:
            out["error"] = "not connected"
            return out
        try:
            import time as _time
            for _ in range(max(1, tries)):
                packet, nonce = self.codec.ping()
                # hold the lock for the whole ping/pong exchange so a concurrent
                # stats poll or click cannot swallow the reply
                with self._lock:
                    self._write(packet)
                    deadline = _time.monotonic() + max(0.05, timeout_ms / 1000.0)
                    while _time.monotonic() < deadline:
                        reply = self.device.read(64)
                        if not reply:
                            time.sleep(0.001)
                            continue
                        info = codec.parse_pong(bytes(reply), self.key, nonce)
                        if info is None:
                            time.sleep(0.001)
                            continue
                        out["proto"] = info.get("proto")
                        out["firmware"] = info.get("firmware")
                        out["key_match"] = info.get("key_match")
                        out["build"] = info.get("build")
                        out["capabilities"] = int(info.get("capabilities") or 0)
                        if info.get("error"):
                            out["error"] = info["error"]
                            continue      # stale/foreign reply, keep listening
                        if out["proto"] != codec.PROTO_VERSION:
                            out["error"] = (
                                f"board speaks protocol v{out['proto']}, "
                                f"this build speaks v{codec.PROTO_VERSION}")
                            return out
                        if out["key_match"] is False:
                            out["error"] = ("auth_key mismatch: the board was "
                                            "built with a different AUTH_KEY")
                            return out
                        out["board_id"] = info.get("board_id")
                        out["ok"] = True
                        self.firmware = out
                        return out
                    out["error"] = ("no PONG from the board - it is running "
                                    "pre-v2 firmware, a different protocol, or "
                                    "the wrong interface was opened")
            return out
        except Exception as e:
            out["error"] = f"{type(e).__name__}: {e}"
            return out

    def register_board(self, board_id):
        """Store one diagnostics identifier on the supported bundled application."""
        if ((self.vid, self.pid) != (config.DEFAULT_VID, config.DEFAULT_PID)
                or not codec.valid_board_id(board_id)
                or not self.has_cap(codec.CAP_BOARD_ID)):
            return False
        try:
            return self._write_ok(self._write(self.codec.build(codec.CMD_BOARD_REGISTER, payload=board_id)))
        except Exception as e:
            self.last_error = f"board registration: {type(e).__name__}: {e}"
            return False

    # --- board statistics -----------------------------------------------------
    _POLL_WINDOW = 0.1

    def _stats_io_failure(self, operation, error):
        # Called while still holding _lock, so a reconnect cannot race with
        # invalidation and accidentally close the next, healthy handle.
        self.stats_io_error_count += 1
        self.last_error = f"{operation}: {type(error).__name__}: {error}"
        self.close()

    def _matching_reply(self, info):
        fw = self.firmware or {}
        return info is not None and all(fw.get(key) in (None, info.get(key)) for key in ("proto", "firmware"))

    def request_mouse_info(self):
        """Request the optional downstream data only after a regular status reply."""
        if not self._lock.acquire(blocking=False):
            return False
        try:
            if (self.device is None or self._stats_pending_until is not None or self._mouse_pending_until is not None
                    or not self.has_cap(codec.CAP_SELFTEST) or self._mouse_epoch is None):
                return False
            self._write(self.codec.selftest())
            self._mouse_pending_until = time.monotonic() + self._POLL_WINDOW
            return True
        except Exception as error:
            self._stats_io_failure("host mouse", error)
            return False
        finally:
            self._lock.release()

    def _poll_mouse_info(self):
        """Consume the optional self-test separately from time-sensitive status."""
        reply = bytes(self.device.read(64))
        info = codec.parse_selftest_frame(reply)
        if self._matching_reply(info) and codec.raw_tag(reply) == codec.PUBLIC_TAG:
            self.mouse_info = info if info.get("mouse_ready") is True else None
            self.controller_health = info
            self.peak_stack_bytes = info.get("peak_stack_bytes")
            self._mouse_pending_until = None
        elif time.monotonic() >= self._mouse_pending_until:
            self._mouse_pending_until = self.mouse_info = self.controller_health = None

    def poll_stats(self, *, request=False):
        """Drive a single outstanding status request without blocking the caller.

        Round trip is host-observed time, which includes the wait for the next
        poll. A valid reply already queued after a scheduler stall is late, not
        a lost reply. poll_delay_ms bounds the final unobserved interval.
        """
        if not self._lock.acquire(blocking=False):
            return None
        try:
            if self.device is None:
                return None
            if self._mouse_pending_until is not None:
                self._poll_mouse_info()
                if self._mouse_pending_until is not None:
                    return None
            if self._stats_pending_until is not None:
                reply = self.device.read(64)
                now = time.monotonic()
                info = codec.parse_stats_frame(bytes(reply)) if len(reply) >= 24 else None
                if self._matching_reply(info):
                    epoch = None
                    if "host_timeouts" in info:
                        epoch = (info["usb_disconnects"], info["mouse_disconnects"],
                                 info.get("mouse_ready"), info.get("mouse_len"))
                    if epoch != self._mouse_epoch:
                        self._mouse_epoch, self.mouse_info = epoch, None
                    info["late"] = now >= self._stats_pending_until
                    info["roundtrip_ms"] = max(0, now - self._stats_pending_until + self._POLL_WINDOW) * 1000
                    info["poll_delay_ms"] = max(0, now - self._stats_last_check) * 1000
                    self._stats_pending_until = None
                    return info
                self._stats_last_check = now
                if now >= self._stats_pending_until:
                    self._stats_pending_until = None
                    self._stats_needs_drain = True
                    self.stats_timeout_count += 1
            if request and self._stats_pending_until is None:
                # Status packets have no request ID. Discard delayed replies
                # queued after a previous timeout before sending a new request.
                if self._stats_needs_drain:
                    for _ in range(8):
                        if not self.device.read(64):
                            self._stats_needs_drain = False
                            break
                    else:
                        return None
                self._stats_last_check = time.monotonic()
                self._write(self.codec.stats())
                self._stats_pending_until = self._stats_last_check + self._POLL_WINDOW
        except Exception as e:
            self._stats_io_failure("stats poll", e)
        finally:
            self._lock.release()
        return None

    def read_stats(self, timeout_ms=500):
        """Ask the board for its counters and the timing it drew last.

        Returns codec.parse_stats_frame()'s dict (or None). Never raises: a
        missing/failed read just means "no stats this tick".

        The write+read pair is serialized with the click path, so a stats poll
        can never steal a PONG or interleave with a click packet.
        """
        with self._lock:
            if self.device is None:
                return None
            try:
                # Synchronous STOP/policy checks take precedence over a mouse
                # information query; its distinct response type is ignored.
                self._mouse_pending_until = None
                while self._stats_pending_until is not None:
                    self.poll_stats()
                    if self.device is None:
                        return None
                    if self._stats_pending_until is not None:
                        time.sleep(0.001)
                # Drop frames queued by earlier requests: the stats reply has no
                # request id, so a stale frame would otherwise be read as the
                # answer to this request (e.g. an old gate state from before
                # CMD_SET_GATE).
                drain_until = time.monotonic() + 0.02
                while time.monotonic() < drain_until:
                    if not self.device.read(64):
                        self._stats_needs_drain = False
                        break
                else:
                    self._stats_needs_drain = True
                    self.stats_sync_timeout_count += 1
                    return None
                self._write(self.codec.stats())
                deadline = time.monotonic() + max(0.05, timeout_ms / 1000.0)
                while time.monotonic() < deadline:
                    reply = self.device.read(64)
                    if not reply:
                        # Do not spin at 100% CPU for the whole timeout; the
                        # read itself is non-blocking.
                        time.sleep(0.001)
                        continue
                    # Bytes 22 and 23 carry the press and trigger state.
                    # A truncated frame cannot confirm that either is idle.
                    if len(reply) >= 24:
                        info = codec.parse_stats_frame(bytes(reply))
                        if self._matching_reply(info):
                            return info
                    time.sleep(0.001)
                self._stats_needs_drain = True
                self.stats_sync_timeout_count += 1
            except Exception as e:
                self._stats_io_failure("stats", e)
                if self.log:
                    self.log.debug("stats read failed: %s", e)
        return None

    def capabilities(self):
        """Capability bits from the last handshake.

        Old v4 firmware did not write bytes 17..20 of PONG, so a zero mask is
        treated as "legacy v4" and expanded to the features that existed before
        capability negotiation. This keeps a freshly flashed board from being
        downgraded just because the client is newer.
        """
        fw = self.firmware or {}
        caps = int(fw.get("capabilities") or 0)
        if caps == 0 and fw.get("ok") and int(fw.get("firmware") or 0) >= 4:
            return codec.LEGACY_V4_CAPS
        return caps

    def has_cap(self, bit):
        return bool(self.capabilities() & int(bit))

    def read_selftest(self, timeout_ms=500):
        """Run CMD_SELFTEST and return the board's POST result (or None).

        Boards with CAP_SELFTEST answer with CMD_SELFTEST_DATA. An older board
        simply ignores the unknown command; this method then returns None and
        the caller can say "firmware too old" instead of hanging.
        """
        with self._lock:
            if self.device is None:
                return None
            try:
                self._write(self.codec.selftest())
                deadline = time.monotonic() + max(0.05, timeout_ms / 1000.0)
                while time.monotonic() < deadline:
                    reply = self.device.read(64)
                    if not reply:
                        time.sleep(0.001)
                        continue
                    info = codec.parse_selftest_frame(bytes(reply))
                    if self._matching_reply(info) and codec.raw_tag(reply) == codec.PUBLIC_TAG:
                        self.controller_health = info
                        return info
                    time.sleep(0.001)
            except Exception as e:
                self._stats_io_failure("selftest", e)
                if self.log:
                    self.log.debug("selftest read failed: %s", e)
        return None

    def set_frame_policy(self, length=0):
        """Pin the report length the board forwards as the mouse (0 = auto)."""
        try:
            return self._write_ok(self._write(
                self.codec.frame_policy(length)))
        except Exception as e:
            self.last_error = f"frame policy: {type(e).__name__}: {e}"
            return False

    # --- board-side trigger ---------------------------------------------------
    def set_gate(self, **kw):
        """Push the whole board-side trigger policy (CMD_SET_GATE).

        Returns True when the board accepted it (i.e. the firmware is new enough
        to own the trigger); False means "fall back to PC-driven clicks".
        """
        try:
            return self._write_ok(self._write(self.codec.set_gate(**kw)))
        except Exception as e:
            self.last_error = f"set_gate: {type(e).__name__}: {e}"
            return False

    def trigger_state(self, present, ttl_ms=400, stop=False):
        """Tell the board whether the colour is present (CMD_TRIGGER_STATE)."""
        try:
            return self._write_ok(self._write(
                self.codec.trigger_state(present, ttl_ms, stop)))
        except Exception as e:
            self.last_error = f"trigger_state: {type(e).__name__}: {e}"
            return False

    def trigger_stop(self):
        """Disarm the board-side trigger and release immediately."""
        try:
            return self._write_ok(self._write(self.codec.trigger_stop()))
        except Exception as e:
            self.last_error = f"trigger_stop: {type(e).__name__}: {e}"
            return False

    def save_policy(self):
        """Ask the board to persist its policy/timing in EEPROM."""
        try:
            return self._write_ok(self._write(self.codec.save_policy()))
        except Exception as e:
            self.last_error = f"save_policy: {type(e).__name__}: {e}"
            return False

    def load_policy(self):
        """Ask the board to restore its EEPROM policy/timing."""
        try:
            return self._write_ok(self._write(self.codec.load_policy()))
        except Exception as e:
            self.last_error = f"load_policy: {type(e).__name__}: {e}"
            return False

    # --- report sampler -------------------------------------------------------
    def collect_diag(self, duration_ms=3000, reset=True, extra_timeout_s=4.0):
        """Run the board's report sampler and return the frames it reports.

        Each item: {length, count, forwarded, filtered, first, last, ...} — see
        codec.parse_diag_frame(). Partial data is returned with last_diag_error.
        """
        self.last_diag_error = None
        if self.device is None:
            self.last_diag_error = "board disconnected"
            return []
        try:
            with self._lock:
                drain_until = time.monotonic() + 0.02
                while time.monotonic() < drain_until and self.device.read(64):
                    pass
                self._write(self.codec.diag(duration_ms, reset))
        except Exception as e:
            self.last_error = self.last_diag_error = f"diag: {type(e).__name__}: {e}"
            if self.log:
                self.log.warning("diag command failed: %s", e)
            return []

        frames = {}
        total = None
        summary = None
        deadline = time.monotonic() + duration_ms / 1000.0 + extra_timeout_s
        while time.monotonic() < deadline:
            try:
                # the lock is only held per read, so clicks keep flowing while a
                # long capture is running
                with self._lock:
                    reply = self.device.read(64)
            except Exception as e:
                self.last_error = self.last_diag_error = f"diag read: {type(e).__name__}: {e}"
                break
            if not reply:
                time.sleep(0.005)
                continue
            info = codec.parse_diag_frame(bytes(reply))
            if info is None:
                time.sleep(0.001)
                continue
            if info["length"] == codec.DIAG_SUMMARY_LEN:
                summary = info
                total = info["index"]
                break
            frames[info["index"]] = info
            total = info["total"]
            if len(frames) >= total:
                # The firmware's summary follows the rows and is excluded from
                # their count. Bound the wait for older boards without it.
                deadline = min(deadline, time.monotonic() + 0.05)

        if self.last_diag_error is None:
            if total is None:
                self.last_diag_error = "board did not return samples"
            elif len(frames) < total:
                self.last_diag_error = f"board returned {len(frames)} of {total} sample rows"
        result = [frames[k] for k in sorted(frames)]
        if summary is not None:
            result.append(summary)
        return result

    def send_click_guarded(self):
        """Click with auto-reconnect on failure.

        Returns True if the packet reached the wire. After a successful
        reconnect the board is back on its power-on timing defaults, so the
        caller must re-push CMD_SET_TIMING — compare `reconnects` before and
        after (the engine does this).
        """
        try:
            return self._write_ok(self.click())
        except Exception as e:
            self.last_error = f"click: {type(e).__name__}: {e}"
            if self.log:
                self.log.debug("click write failed: %s", e)
        if self._try_reconnect():
            try:
                return self._write_ok(self.click())
            except Exception as e:
                self.last_error = f"click retry: {type(e).__name__}: {e}"
                if self.log:
                    self.log.debug("click retry failed: %s", e)
        return False

    def describe(self):
        """One-line state for logs / the GUI."""
        if self.connected():
            return (f"connected {self.vid:#06x}:{self.pid:#06x} "
                    f"(opens={self.reconnects}, sent={self.packets_sent})")
        return (f"disconnected {self.vid:#06x}:{self.pid:#06x} "
                f"(opens={self.reconnects}, last={self.last_error})")

    def other_candidates(self):
        """HID interfaces of this VID with a different PID (never raises).

        Used to explain the very common "board is flashed with a different
        identity than config.json expects" situation.
        """
        try:
            if self._hid is None:
                import hid
                self._hid = hid
            seen = {}
            for dev in self._hid.enumerate():
                vid = dev.get("vendor_id")
                pid = dev.get("product_id")
                if vid != self.vid or pid == self.pid or pid is None:
                    continue
                key = (vid, pid)
                entry = seen.setdefault(key, {
                    "vid": vid, "pid": pid,
                    "product": dev.get("product_string"),
                    "usage_pages": set(),
                })
                try:
                    entry["usage_pages"].add(int(dev.get("usage_page") or 0))
                except (TypeError, ValueError):
                    pass
            out = list(seen.values())
            for entry in out:
                entry["usage_pages"] = sorted(entry["usage_pages"])
            return out
        except Exception:
            return []

    def diagnose(self):
        """Explain why the command channel is (not) usable.

        Returns a dict with the enumerated interfaces, whether the vendor
        (usage_page >= 0xFF00) collection is among them, a human hint, and — on
        Windows — the driver/filter Windows bound to each interface.
        """
        info = {
            "vid": self.vid,
            "pid": self.pid,
            "interfaces": [],
            "vendor_present": False,
            "device_present": False,
            "other_pids": [],
            "driver_info": [],
            "hint": "",
        }
        interfaces = self.list_interfaces()
        info["interfaces"] = interfaces
        info["device_present"] = bool(interfaces)
        vendor = [d for d in interfaces
                  if int(d.get("usage_page") or 0) >= 0xFF00]
        info["vendor_present"] = bool(vendor)

        if interfaces:
            try:
                from . import winusb
                info["driver_info"] = winusb.device_instances(self.vid, self.pid)
            except Exception:
                pass

        if not interfaces:
            info["hint"] = (
                f"no HID interface for {self.vid:#06x}:{self.pid:#06x}. The board "
                "is not plugged in / not flashed, or Windows could not start it "
                "(Device Manager -> look for an error device)."
            )
            info["other_pids"] = self.other_candidates()
            for cand in info["other_pids"]:
                info["hint"] += (
                    f"\n  but a HID device with the same vendor is present: "
                    f"{cand['vid']:#06x}:{cand['pid']:#06x} "
                    f"({cand['product']!r}, usage_pages="
                    f"{cand['usage_pages']}) - the board is probably flashed "
                    f"with a different identity; reflash the current firmware "
                    f"or set hid_pid to {cand['pid']:#06x} in config.json"
                )
        elif not info["vendor_present"]:
            pages = ", ".join(
                f"usage_page={d.get('usage_page')}" for d in interfaces) or "?"
            info["hint"] = (
                f"the board enumerates ({pages}) but has NO RawHID command "
                "interface (usage_page >= 0xFF00). A vendor driver is very "
                "likely claiming that interface: Windows then reports Code 10 "
                "for it and hidapi cannot open it. Run "
                "'python pupue.py --check-identity' - it names the offending "
                "INF/filter and suggests a free PID."
            )
            for d in info["driver_info"]:
                if d.get("lower_filters") or d.get("upper_filters"):
                    info["hint"] += (
                        f"  [{d['model']}: filters="
                        f"{d['lower_filters'] + d['upper_filters']}]")
        return info

    def diagnosis_text(self):
        """`diagnose()` rendered as lines for the console / log."""
        info = self.diagnose()
        lines = [f"HID {self.vid:#06x}:{self.pid:#06x} - "
                 f"{len(info['interfaces'])} interface(s)"]
        for d in info["interfaces"]:
            kind = ("RawHID/vendor" if int(d.get("usage_page") or 0) >= 0xFF00
                    else "other")
            lines.append(f"  if={d['interface']} usage_page={d['usage_page']} "
                         f"usage={d['usage']} {kind} product={d['product']!r}")
        for d in info["driver_info"]:
            mi = f"MI_{d['mi']:02d}" if d["mi"] is not None else "device"
            stuff = [f"service={d['service']}"] if d["service"] else []
            if d["lower_filters"]:
                stuff.append("lower=" + ",".join(d["lower_filters"]))
            if d["upper_filters"]:
                stuff.append("upper=" + ",".join(d["upper_filters"]))
            lines.append(f"  {mi}: " + (" ".join(stuff) or "(no driver info)"))
        if info["hint"]:
            for line in info["hint"].splitlines():
                lines.append("  ! " + line if not line.startswith("  ") else line)
        return "\n".join(lines)
