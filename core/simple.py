"""Minimal board-owned trigger loop.

This is the small path: capture the centre zone, run the one-rule RGB detector,
and tell the board "colour present / colour gone". Nothing else. The board owns
the physical gate (XButton2), the click delay/hold, the rate limit and the
colour TTL. There is no confirmation window, no reaction delay, no GUI, tray,
overlay, status file or board-stat poll here.

Why a separate loop instead of shrinking ``Engine``?  ``Engine`` carries the
reconnect/watchdog/status/tray machinery; the trigger itself is only a few
lines.  Keeping this file small makes the hot path easy to audit, while the
normal application remains the safe/default entry point.

``CMD_NOISE`` packets are sent at random gaps from ``noise_min_gap_ms`` ..
``noise_max_gap_ms``.  The firmware authenticates them and then ignores them;
they never touch the mouse, the gate, the click timing or the click counters.
They are protocol liveness/traffic padding, not an anti-cheat or stealth
feature.
"""

import os
import random
import threading
import time

from . import codec, config, diagnostics, hotkeys, screen, wintimer
from .runtime.capture import CaptureMonitor
from .runtime.pacing import FramePacer, capture_rate
from .runtime.health import HealthMonitor
from .runtime.priority import ProcessPriority
from .ui.dashboard import DashboardMixin
from .hidlink import RawHidLink, confirm_stop

EXIT_OK = 0
EXIT_FAIL = 1
EXIT_NO_BOARD = 2

RECONNECT_S = 2.0
NOISE_TAIL_MAX = 8
STATE_REFRESH_DIVISOR = 3000.0   # refresh at ~TTL/3 while the colour is there


class SimpleTrigger(DashboardMixin, HealthMonitor, CaptureMonitor):
    """A small, console-only board trigger.

    The constructor accepts ``link``/``capture``/``detector`` so tests can run
    the real loop against fakes; production callers leave them as ``None``.
    """

    def __init__(self, cfg, log=None, link=None, capture=None, detector=None,
                 hotkeys_mod=None, clock=None, sleeper=None, panel=None, console_key=None,
                 allow_flash=True, start_armed=True, start_paused=False,
                 modes=None, timeline=None, environment=None, resume_on_gate_release=False):
        self.cfg = cfg
        self.log = log
        self.link = link
        self.capture = capture
        self.detector = detector
        self._output_lock = threading.Lock()
        self.hotkeys = hotkeys_mod or hotkeys
        self.clock = clock or time.perf_counter
        self._environment = screen.CaptureEnvironment(clock=self.clock) if environment is None else environment
        self.sleep = sleeper or time.sleep
        self.panel = panel
        self.console_key = console_key
        self.allow_flash = allow_flash
        self.dry_run = bool(cfg.get("dry_run", False))

        self.armed = start_armed and not start_paused
        self.paused = start_paused
        self._resume_after_pause = start_paused and start_armed
        # Console keys toggle the halves independently, and only while this
        # terminal is the active window (the key reader drains its own input).
        self._commands = {("p", "з"): ("p", "_toggle_pause"),
                          ("t", "е"): ("t", "_toggle_trigger"),
                          ("d", "в"): ("d", "_toggle_diag"),
                          ("r", "к"): ("r", "_save_diagnostic_report"),
                          ("b", "и"): ("b", "_toggle_comparison"),
                          ("m", "ь"): ("m", "_open_mouse_observation")}
        self._latch = {}
        self.trigger_on, self._diag_on = (
            modes if modes is not None else (True, False))
        self._init_health(timeline)
        self._init_capture_monitor()
        self.running = True
        self.exit_code = EXIT_OK
        self.error = ""

        self._exit = False
        self.flash_requested = False
        self.gate_edit_requested = False
        self.resume_armed_after_edit = False
        self._state_sent = None
        self._state_at = 0.0
        self._next_noise = 0.0
        self._next_reconnect = 0.0
        self._next_auto_arm = 0.0
        # A cable glitch disarms the board (fail-safe). Remember that the
        # session was armed so a healthy reconnect can resume it without the
        # user touching the gate; any deliberate disarm clears the flag.
        self._auto_resume_after_reconnect = resume_on_gate_release and not start_paused
        self._next_background_capture = 0.0
        self._capture_retry_at = None
        self._priority = ProcessPriority()
        self._board_stats = {}
        self._last_present = None
        self._zone_dirty = False
        toggle = str(cfg.get("toggle_key", "") or "").strip()
        local_keys = {hotkeys.VK[name] for name in "ptadcgfrbmwvshku"}
        self._toggle_key = "" if hotkeys._vk(toggle) in local_keys else toggle
        self._toggle_edge = True
        gate = cfg.gate_button()
        kind, _ = codec.gate_kind(gate)
        gated = not cfg.get("always_enabled", False)
        self._pc_gate = codec.gate_hotkey_name(gate) if kind == "key" and gated else ""
        self._board_gate = kind == "mouse" and gated
        self._frames = 0
        self._errors = 0
        self._noise_sent = 0
        self._last_warn_at = -1.0
        self._setup_done = False
        self._firmware = None
        self._protocol = None
        self._capture_error = False
        self._disarmed_reason = "" if start_armed else "previous session was disarmed"
        self._stop_confirmed = None
        self._next_panel_refresh = 0.0
        self._next_console_poll = 0.0
        self._timer_started = False
        self._init_dashboard()

    # --- output -------------------------------------------------------------
    def _emit(self, message, level):
        if self.panel is not None and self.panel.closed:
            self.panel = None
        if self.panel is not None:
            self.panel.write_log(message, level)
        else:
            print(message, flush=True)

    def _say(self, message):
        if self.log:
            try:
                self.log.info(message)
            except Exception:
                pass
        self._emit(message, "ERROR" if message.startswith("error: ") else "INFO")

    def _warn(self, message):
        now = self.clock()
        if now - self._last_warn_at >= 1.0:
            self._last_warn_at = now
            if self.log:
                try:
                    self.log.warning(message)
                except Exception:
                    pass
            self._emit("warning: " + message, "WARN")

    def _fail(self, message, code=EXIT_FAIL):
        self._record("Startup or controller check failed")
        self.error = message
        self.exit_code = code
        self._say("error: " + message)
        return False

    # --- setup --------------------------------------------------------------
    def setup(self):
        """Open the board/capture and push the board-side trigger policy."""
        if not self.dry_run and not self.cfg.get("board_trigger", False):
            return self._fail(
                "board_trigger is false; the simple path needs the board-side "
                "trigger (set board_trigger=true or use pupue.py)")
        self._timer_started = wintimer.begin(1)

        if not self.dry_run and not self._open_board():
            if self.armed:
                return False
            self.exit_code = EXIT_OK
            self.error = ""

        if self.capture is None:
            try:
                self.capture = self._new_capture()
            except Exception as e:
                return self._fail(
                    f"capture unavailable: {type(e).__name__}: {e}")

        if self.detector is None:
            try:
                from . import detect
                self.detector = detect.Detector(self.cfg)
            except Exception as e:
                return self._fail(
                    f"detector unavailable: {type(e).__name__}: {e}")

        if not self.dry_run:
            # Clear any colour or press left by a previous session before arming.
            self._stop_confirmed = confirm_stop(self.link)
            if not self._stop_confirmed:
                self.link.close()
                if self.armed:
                    return self._fail("controller stop could not be verified before arming")
            if self.armed:
                if not self._push_policy():
                    return False
                self._stop_confirmed = None
                self._priority.raise_for_trigger()
            self._next_noise = self.clock() + self._noise_gap()
        self._setup_done = True
        self._record("Session started")
        self._record("Profile verified" if self.cfg.source_ok and not getattr(self.cfg, "profile_restricted", False)
                     else "Restricted profile")
        self._record("Screen capture and detector initialized")
        if self.dry_run:
            self._say("simple trigger: dry-run, screen capture only")
        else:
            self._say(
                    "simple trigger: gate={gate} mode={mode} board_click={armed} "
                "noise={noise} ttl={ttl}ms".format(
                    gate=self.cfg.gate_button(),
                    mode=self.cfg.get("trigger_mode", "edge"),
                    armed="on" if self.armed else "off",
                    noise="on" if self.cfg.get("noise_enabled", True) else "off",
                    ttl=self.cfg.trigger_ttl_ms()))
            gate = "none" if self.cfg.get("always_enabled", False) else self.cfg.gate_button()
            self._say(f"hold {gate} to trigger")
        if self.console_key is not None and self.panel is None:
            self._say(" · ".join(self._main_shortcuts()))
        return True

    def _open_board(self):
        if self.link is None:
            self.link = RawHidLink(self.cfg, self.log)
        if not self.link.connected():
            try:
                opened = self.link.connect()
            except Exception as e:
                opened = False
                self.error = f"{type(e).__name__}: {e}"
            if not opened:
                return self._fail(
                    "board not found"
                    + (f": {getattr(self.link, 'last_error', '')}"
                       if getattr(self.link, "last_error", "") else ""),
                    EXIT_NO_BOARD)

        info = self.link.handshake()
        if not info.get("ok"):
            self.link.close()
            return self._fail(
                "handshake failed: "
                + (info.get("error") or "no PONG from the board"),
                EXIT_NO_BOARD)
        fw = info.get("firmware")
        if fw is not None and int(fw) != int(codec.FIRMWARE_VERSION):
            self.link.close()
            return self._fail(
                f"board firmware v{fw}, this client needs v"
                f"{codec.FIRMWARE_VERSION} (reflash firmware/)",
                EXIT_NO_BOARD)
        expected = self.cfg.expected_build()
        if expected and info.get("build") != expected:
            self.link.close()
            return self._fail("controller firmware fingerprint does not match this profile", EXIT_NO_BOARD)

        if (hasattr(type(self.link), "read_selftest") and hasattr(type(self.link), "has_cap")
                and self.link.has_cap(codec.CAP_SELFTEST)):
            post = self.link.read_selftest(timeout_ms=150)
            if post and post.get("safe_boot") is True:
                self.link.close()
                if post.get("manual_mouse_only"):
                    return self._fail("Режим только мыши. Перезапустите плату, отпустив M4 и M5.", EXIT_NO_BOARD)
                return self._fail("Safe boot · physical mouse only. After 20 stable seconds restart the board.",
                                  EXIT_NO_BOARD)
        self._firmware = fw
        self._protocol = info.get("proto")
        self._board_was_connected = True
        self._health.verified(self.clock())
        self._record("Board handshake confirmed")
        return True

    def _background_monitoring(self):
        return not self.dry_run and not self.armed

    def _push_policy(self, arm=True, quiet=False):
        """Push timing + the complete board gate policy; confirm it is armed."""
        try:
            self.link.set_timing(*self.cfg.timing())
        except Exception as e:
            if not arm or quiet:
                self._warn(f"live set_timing failed: {type(e).__name__}: {e}")
                return False
            return self._fail(f"set_timing failed: {type(e).__name__}: {e}")

        pin = self.cfg.mouse_report_len()
        if pin:
            try:
                self.link.set_frame_policy(pin)
            except Exception as e:
                self._warn(f"set_frame_policy failed: {type(e).__name__}: {e}")

        hold = self.cfg.get("trigger_mode", "edge") == "hold"
        kwargs = dict(
            gate_button=self.cfg.gate_button(),
            hold_mode=hold,
            dry_run=False,
            gate_required=self._board_gate,
            arm=bool(arm),
            interval_ms=int(self.cfg.get("hold_click_interval_ms", 150) or 150),
            jitter_ms=int(self.cfg.get("interval_jitter_ms", 20) or 0),
            max_per_sec=self.cfg.max_clicks_per_sec(),
            ttl_ms=self.cfg.trigger_ttl_ms(),
            pin_len=pin,
        )
        if hold:
            # Pause humanisation belongs to repeats only: in edge mode a skipped
            # draw would lose the one click a new appearance gets. The board
            # applies it to the hold rhythm.
            try:
                chance = min(1.0, max(0.0, float(self.cfg.get("click_pause_chance", 0) or 0)))
            except (TypeError, ValueError):
                chance = 0.0
            kwargs["pause_pct"] = int(round(chance * 100))

        # CMD_SET_GATE can occasionally be delivered out of order with the
        # following CMD_STATS.  Retry and confirm via the board's own flags,
        # instead of assuming the first write armed it.
        for attempt in range(4):
            try:
                accepted = self.link.set_gate(**kwargs)
            except Exception as e:
                accepted = False
                self._warn(f"set_gate failed: {type(e).__name__}: {e}")
            if accepted:
                if not arm:
                    # Updating an already disarmed board: never confirm by
                    # reading trigger_on, because arm=False leaves it false.
                    return True
                try:
                    info = self.link.read_stats(timeout_ms=300)
                except Exception:
                    info = None
                if info and info.get("trigger_on"):
                    return True
            if attempt < 3:
                self.sleep(0.05)
        if not arm or quiet:
            self._warn("the board did not accept the updated trigger policy")
            return False
        return self._fail(
            "the board did not confirm the trigger policy "
            "(reflash firmware v%d?)" % codec.FIRMWARE_VERSION)

    def _recover(self):
        """Verify a reopened link and clear any stale colour/press.

        The caller then decides whether a session that was armed before the
        loss may be re-armed. An explicit disarm never reaches this path.
        """
        if not self._open_board():
            return False
        self._state_sent = None
        self._last_present = None
        self._next_noise = self.clock() + self._noise_gap()
        self._stop_confirmed = confirm_stop(self.link)
        if self._stop_confirmed:
            self._record("Board recovered and disarmed")
            return True
        self._record("Board reconnected without STOP confirmation")
        self._warn("board did not confirm stop after reconnect")
        self.link.close()
        return False

    # --- hotkeys ------------------------------------------------------------
    def _record(self, label):
        self._timeline.record(self.clock(), label)

    def _disarm(self, reason):
        # Only a link loss may be resumed automatically. Pause, toggle,
        # display change and mouse observation are explicit user choices.
        if reason not in ("board disconnected", "board state write failed"):
            self._auto_resume_after_reconnect = False
        with self._output_lock:
            if not self.armed:
                if not self.dry_run:
                    self._priority.restore()
                return
            self.armed = False
        self._disarmed_reason = reason
        if not self.dry_run:
            self._priority.restore()
        self._last_present = None
        self._state_sent = None
        board_status = ""
        if not self.dry_run:
            self._stop_confirmed = confirm_stop(self.link)
            board_status = ("; board stop confirmed" if self._stop_confirmed
                            else "; board stop unconfirmed")
            self._record("Board STOP confirmed" if self._stop_confirmed else "Board STOP unconfirmed")
        self._record(f"Session disarmed ({reason})")
        try:
            self.hotkeys.beep(200, 120)
        except Exception:
            pass
        self._say(f"disarmed ({reason}){board_status}")

    def _arm(self):
        if (self.armed or self._mouse_observation is not None or
                not self.dry_run and (self._environment.resume_pending() or self._capture_retry_at is not None)):
            return
        if self.paused:
            return
        if not self.dry_run and self.link is not None and self.link.connected():
            gate = self._gate_held()
            if gate is not False:
                self._say("Gate held. The controller stays disarmed." if gate else
                          "Gate status unavailable. The controller stays disarmed.")
                return
        if self.dry_run or (self.link is not None and self.link.connected() and self._push_policy()):
            self._board_stats = {}
            with self._output_lock:
                self.armed = True
            self._auto_resume_after_reconnect = False
            self._stop_confirmed = None
            if not self.dry_run:
                self._priority.raise_for_trigger()
            self._record("Session armed")
            self._disarmed_reason = ""
            try:
                self.hotkeys.beep(520, 90)
            except Exception:
                pass
            self._say("armed")
        else:
            status = "board disconnected"
            if self.link is not None and self.link.connected():
                self._stop_confirmed = confirm_stop(self.link)
                status = ("board stop confirmed" if self._stop_confirmed
                          else "board stop unconfirmed")
                self.link.close()
            self._say(f"arm failed; still disarmed; {status}")

    def _gate_held(self):
        if self._board_gate:
            stats = self.link.read_stats(timeout_ms=100)
            return stats.get("gate_held") if stats else None
        return bool(self._pc_gate and self.hotkeys.is_down(self._pc_gate))

    def _auto_arm_ready(self):
        """True only when a reconnect may safely re-arm without the user."""
        try:
            return self._gate_held() is False
        except Exception:
            return False

    def _check_hotkeys(self):
        if not self._toggle_key:
            return
        if getattr(getattr(self, "_editor", None), "page", None) == "bind":
            self._toggle_edge = False
            return
        down = self.hotkeys.is_down(self._toggle_key)
        if down and self._toggle_edge:
            self._toggle_edge = False
            if self.armed:
                self._disarm("toggle")
            else:
                self._arm()
        elif not down:
            self._toggle_edge = True

    def _toggle_pause(self):
        if not self.paused:
            with self._output_lock:
                self._resume_after_pause = self.armed
                self.paused = True
            self._board_stats = {}
            self._last_present = None
            self._diag_rows = []
            self._colour_fps = None
            self._disarm("pause")
            self._record("Session paused")
            self._say("paused")
            return

        restore_arm = (self._resume_after_pause and self._mouse_observation is None and
                       (self.dry_run or self._stop_confirmed is True))
        if restore_arm and not self.dry_run and (self.link is None or not self.link.connected()):
            restore_arm = False
        with self._output_lock:
            self.paused = False
            self._toggle_edge = False
        self._diag_rows = []
        self._next_diag = 0.0
        self._diag_at = None
        self._colour_fps = None
        self._resume_after_pause = False
        if restore_arm:
            self._arm()
            if not self.armed:
                self._disarmed_reason = "resume failed"
        elif self._stop_confirmed is False:
            self._disarmed_reason = "board stop unconfirmed"
        self._record("Pause ended")
        self._say("resumed" if self.armed or self.dry_run else "monitoring resumed; controller disarmed")

    def _toggle_trigger(self):
        """Turn the colour trigger on/off while keeping the board armed."""
        self.trigger_on = not self.trigger_on
        if not self.trigger_on:
            self._last_present = None
            self._report_state(False)
            self._say("colour trigger off")
        else:
            self._say("colour trigger on")
        self._draw(force=True)

    def _toggle_diag(self):
        """Switch between the dashboard and the diagnostic screen."""
        if self._mouse_observation is not None:
            self._mouse_observation.finish()
            self._mouse_observation = None
            self._refresh_diag(self.clock(), print_rows=self.panel is None)
            self._draw(force=True)
            return
        if self._comparison_rows is not None:
            self._comparison_rows = None
            self._draw(force=True)
            return
        self._diag_on = not self._diag_on
        self._next_diag = 0.0
        self._diag_at = None
        self._colour_fps = None
        self._diag_rows = []
        self._comparison_rows = None
        if not self._diag_on:
            self._commit_zone()
        if self._diag_on:
            self._report_status = ""
            if self.panel is None:
                self._say(" · ".join(self._diagnostics_shortcuts()))
                if self.paused or not self._setup_done:
                    self._refresh_diag(self.clock(), print_rows=True)
        self._draw(force=True)

    def _draw_diagnostics(self, now, force):
        if self._mouse_observation is not None:
            rows, heading = self._mouse_status_rows(now), "Mouse observation"
        elif self._comparison_rows is not None:
            rows, heading = self._comparison_rows, "Compare reports"
        else:
            if not self._diag_rows:
                self._refresh_diag(now)
            rows, heading = self._diag_rows, "Diagnostics"
        try:
            self.panel.render(rows, self._diagnostics_shortcuts(), force=force, heading=heading)
        except (OSError, ValueError):
            self.panel.close()
            self.panel = None

    def _mouse_status_rows(self, now):
        state = ("Paused", "warn") if self.paused else ("Monitoring", "good")
        return [("Session", *state), *self._mouse_observation.rows(now)]

    def _shift_zone(self, key):
        """Move the capture zone by one pixel from the diagnostics screen."""
        dx, dy = {"-": (-1, 0), "+": (1, 0), "[": (0, -1), "]": (0, 1)}[key]
        low, high = config.RANGES["zone_offset_x"]
        x = max(low, min(high, int(self.cfg.get("zone_offset_x", 0)) + dx))
        low, high = config.RANGES["zone_offset_y"]
        y = max(low, min(high, int(self.cfg.get("zone_offset_y", 0)) + dy))
        self.cfg.data["zone_offset_x"], self.cfg.data["zone_offset_y"] = x, y
        self._zone_dirty = True
        if self.capture is not None:
            self._release_capture()
            self._reset_frame_gap()
            self._capture_retry_at = self.clock()
        self._next_diag = 0.0
        self._refresh_diag(self.clock())
        self._draw(force=True)

    def _commit_zone(self):
        if not self._zone_dirty:
            return
        self._zone_dirty = False
        try:
            self.cfg.save()
        except (OSError, ValueError) as error:
            self._warn(f"zone position was not saved: {type(error).__name__}: {error}")

    def _open_mouse_observation(self):
        from .mouse_check import MouseObservation

        self._disarm("mouse observation")
        self._mouse_observation = MouseObservation()
        self._next_mouse_status = 0.0
        if self.panel is None:
            self._say(" · ".join(self._diagnostics_shortcuts()))
            diagnostics.print_rows(self._mouse_status_rows(self.clock()))
        self._draw(force=True)

    def _diagnostics_shortcuts(self):
        keys = ["[D/Esc] Back"]
        if self.running and self._setup_done:
            keys.append(self._pause_hint())
        if self._comparison_rows is None and self._mouse_observation is None:
            keys.extend(("[R] Save report", "[B] Compare last two"))
            if not self.dry_run and self.running and self._setup_done:
                keys.append("[M] Observe mouse")
        return keys

    # --- noise --------------------------------------------------------------
    def _noise_gap(self):
        try:
            return max(0.001, float(self.cfg.noise_gap_s()))
        except Exception:
            return random.uniform(0.09, 0.35)

    def _tick_noise(self, now):
        if not self.cfg.get("noise_enabled", True):
            return
        if self.link is None or not self.link.connected():
            return
        if now < self._next_noise:
            return
        # Junk payload: authenticated by the codec, then deliberately ignored
        # by CMD_NOISE in the firmware.  It never changes gate/click state.
        try:
            param = random.randrange(256)
            tail = os.urandom(random.randint(0, NOISE_TAIL_MAX))
            if self.link.send_noise(param=param, tail=tail):
                self._noise_sent += 1
        except Exception as e:
            self._warn(f"noise send failed: {type(e).__name__}: {e}")
        self._next_noise = now + self._noise_gap()

    # --- board state --------------------------------------------------------
    def _report_state(self, present, now=None, frame_started=None):
        """Send a colour edge at once and refresh it at ~TTL/3 while present."""
        if self.dry_run or not self.armed:
            return
        if present and self._environment.resume_pending():
            return
        now = self.clock() if now is None else now
        ttl = self.cfg.trigger_ttl_ms()
        refresh = max(0.05, ttl / STATE_REFRESH_DIVISOR)
        if (self._state_sent == present
                and (not present or now - self._state_at < refresh)):
            return
        started = time.perf_counter()
        try:
            ok = self.link.trigger_state(bool(present), ttl)
        except Exception as e:
            ok = False
            self._warn(f"trigger_state failed: {type(e).__name__}: {e}")
        finally:
            self._measurements.elapsed("notify", started)
        if ok:
            if present and frame_started is not None:
                self._measurements.observe("click", (time.perf_counter() - frame_started) * 1000)
            self._state_sent = bool(present)
            self._state_at = now
        else:
            self._auto_resume_after_reconnect = self.armed and not self.paused
            self._disarm("board state write failed")
            self.link.close()

    def _maybe_reconnect(self, now):
        if now < self._next_reconnect:
            return
        self._health.reconnecting()
        self._next_reconnect = now + RECONNECT_S
        try:
            ok = self.link.try_connect()
        except Exception:
            ok = False
        if ok and self._recover():
            self._health.verified(self.clock())
            if self._auto_resume_after_reconnect and not self.paused:
                self._next_auto_arm = self.clock() + RECONNECT_S
                if self._auto_arm_ready():
                    self._arm()
                if self.armed:
                    self._say("board reconnected; trigger re-armed")
                else:
                    self._say("board reconnected; re-arming when the gate is released")
            else:
                self._say("board reconnected; trigger remains disarmed")
        elif ok:
            self._health.failed_verification()
        else:
            self._state_sent = None

    # --- main tick ----------------------------------------------------------
    def _terminal_action(self):
        raw = self.console_key()
        key = raw.lower()
        if self._dashboard_key(key, raw):
            return
        if self._diag_on and self._mouse_observation is None and key in ("-", "+", "[", "]"):
            self._shift_zone(key)
            return
        native = getattr(self.console_key, "edge_events", False) is True
        if key == "\x1b" and self._diag_on:
            self._toggle_diag()
            return
        for names, (physical, action) in self._commands.items():
            if key not in names:
                continue
            # Terminal input requests the action. Physical key state suppresses
            # typematic repeats across the empty console polls while it is held.
            available = self.running and self._setup_done
            if action == "_toggle_diag":
                available = True
            elif action == "_save_diagnostic_report":
                available = self._diag_on and self._comparison_rows is None and self._mouse_observation is None
            elif action == "_toggle_comparison":
                available = self._diag_on and self._mouse_observation is None
            elif action == "_open_mouse_observation":
                available = (available and self._diag_on and not self.dry_run
                             and self._comparison_rows is None and self._mouse_observation is None)
            if available and (native or not self._latch.get(action)):
                self._latch[action] = not native
                getattr(self, action)()
            break
        for _names, (_physical, action) in self._commands.items():
            if self._latch.get(action) and not self.hotkeys.is_down(_physical):
                self._latch[action] = False
        if key in ("g", "п"):
            self.gate_edit_requested = True
            self.resume_armed_after_edit = self._resume_after_pause if self.paused else self.armed
            self._exit = True
        elif self.allow_flash and key in ("f", "а"):
            self.flash_requested = True
            self._exit = True

    def tick(self):
        now = self.clock()
        self._last_tick = now
        self._phase = "environment"
        change = self._environment.poll(now)
        if change is not None:
            self._handle_environment_change(change, now)
        if not self._exit and self.console_key is not None and now >= self._next_console_poll:
            # The console buffers key events. Poll only the menu reader at 10 Hz.
            self._next_console_poll = now + 0.1
            self._phase = "console"
            self._terminal_action()
        if self._exit:
            with self._output_lock:
                self.running = False
            return
        if self.paused:
            self._reset_frame_gap()
            return
        self._retry_capture(now)
        self._phase = "USB"
        self._collect_diag(now)
        if not self.dry_run and self._mouse_observation is None:
            self._check_hotkeys()

        if not self.dry_run:
            if self.link is None or not self.link.connected():
                if self._board_was_connected:
                    self._board_was_connected = False
                    self._board_stats = {}
                    self._firmware = self._protocol = None
                    self._availability.board_lost()
                    self._health.lost()
                    self._record("Controller connection lost")
                    if self._mouse_observation is not None:
                        self._mouse_observation.finish("controller disconnected")
                if self.armed and not self.paused:
                    self._auto_resume_after_reconnect = True
                self._disarm("board disconnected")
                if self.link is not None:
                    self._maybe_reconnect(now)
            else:
                if self.armed:
                    self._tick_noise(now)
                elif (self._auto_resume_after_reconnect
                      and now >= self._next_auto_arm):
                    # The board is back but the gate was held (or arming was
                    # not confirmed) when the reconnect happened. Retry at a
                    # human pace; never spin on the HID link.
                    self._next_auto_arm = now + RECONNECT_S
                    if self._auto_arm_ready():
                        self._arm()

        self._capture_tick(now)

    def _apply_capture_limit(self):
        """Adjust acquisition clocks, leaving the input and status poll periods intact."""
        self._capture_hz = capture_rate(self.cfg.get("capture_fps"))
        if self._frame_pacer is not None:
            self._frame_pacer.configure(self._capture_hz)
        self._gap_budget_ms = max(1500 / self._capture_hz, 2 * int(self.cfg.get("poll_ms", 2)))
        self._diag_at = self._colour_fps = self._sample_started = None
        self._fps_history.clear()
        self._reset_frame_gap()

    def _request_backup(self):
        recorder = getattr(self, "_recorder", None)
        if recorder:
            recorder.request_backup()
        else:
            self._say("Копирование доступно в обычном сеансе Pupue")

    def _dashboard_extension(self, name):
        from .runtime.journal import panel_rows
        return panel_rows(self, name)

    def _run_loop(self, seconds):
        """One tick, a nonblocking panel update if due, then sleep."""
        deadline = None if seconds is None else self.clock() + max(0.0, float(seconds))
        poll_s = max(0.001, int(self.cfg.get("poll_ms", 2)) / 1000.0)
        self._frame_pacer = FramePacer(self._capture_hz)
        while self.running and not self._exit:
            previous_frames = self._frames
            self.tick()
            self._draw()
            # Do not attribute normal scheduler waits to terminal output.
            self._phase = "other"
            now = self.clock()
            if self._exit or not self.running or (deadline is not None and now >= deadline):
                break
            delay = self._frame_pacer.sleep_delay(now, poll_s, self._frames != previous_frames)
            self.sleep(delay if deadline is None else min(delay, deadline - now))
            if deadline is not None and self.clock() >= deadline - 1e-9:
                break

    def run(self, seconds=None):
        """Run until Ctrl+C, a console tool is requested, or the duration expires."""
        try:
            self._draw(force=True)
            if self.setup():
                self._start_watch()
                self._draw(force=True)
                self._run_loop(seconds)
        except KeyboardInterrupt:
            return EXIT_OK
        finally:
            self._frame_pacer = None
            self.stop()
            self._draw(force=True)
        if not self._setup_done and seconds is None and self.console_key is not None:
            if self.panel is None:
                commands = "Press D for diagnostics or G to change the gate"
                if self.allow_flash:
                    commands += " or F to flash Leonardo"
                print(commands, flush=True)
            try:
                while not self._exit:
                    self._terminal_action()
                    self._draw()
                    self.sleep(0.1)
            except KeyboardInterrupt:
                return EXIT_OK
        if seconds is not None and self.dry_run and not self._exit:
            import json
            result = self.capture_result()
            # Return stdout to the caller before writing the final JSON result.
            if self.panel is not None:
                self.panel.close()
            print("PUPUE_CAPTURE " + json.dumps(result, allow_nan=False), flush=True)
            if not result["ok"]:
                self.error = self.error or "capture did not meet the minimum health criteria"
                return EXIT_FAIL
        return EXIT_OK if self._setup_done or self._exit else self.exit_code

    def stop(self):
        with self._output_lock:
            self.running = False
            self.armed = False
        self._commit_zone()
        self._priority.restore()
        self._auto_resume_after_reconnect = False
        if not self.dry_run and self.link is not None:
            if self.link.connected():
                self._stop_confirmed = confirm_stop(self.link)
                if self._stop_confirmed:
                    self._say("board stop confirmed")
                else:
                    self._say("board stop unconfirmed")
            self.link.close()
        self._stop_watch()
        if self.capture is not None:
            try:
                self.capture.close()
            except Exception:
                pass
        if self._timer_started:
            wintimer.end()
            self._timer_started = False
        if self._setup_done:
            self._say(
                f"stopped: frames={self._frames} noise={self._noise_sent} "
                f"errors={self._errors}")


def _console_key_reader():
    from .console_input import open_console_input

    return open_console_input()


def _console_session(cfg, log, seconds, warnings, console_key, allow_flash, armed,
                     paused, notice, modes=None, timeline=None, resume_on_gate_release=False):
    from .terminal_panel import TerminalPanel

    panel = TerminalPanel.open(animate=bool(cfg.get("ui_shimmer", True)), threaded=True,
                               focus=getattr(console_key, "focused", None))
    try:
        for warning in warnings:
            if log:
                log.warning("Config: %s", warning)
            if panel is None:
                print(f"Config: {warning}", flush=True)
            else:
                panel.write_log(f"Config: {warning}", "WARN")
        trigger = SimpleTrigger(cfg, log, panel=panel, console_key=console_key,
                                allow_flash=allow_flash, start_armed=armed, start_paused=paused,
                                modes=modes, timeline=timeline,
                                resume_on_gate_release=resume_on_gate_release)
        if notice:
            trigger._say(notice)
        if getattr(cfg, "runtime_services", False):
            from .runtime.journal import Session
            with trigger._environment.monitor(), Session(trigger) as recorder:
                recorder.result = trigger.run(seconds=seconds)
            return trigger, recorder.result, panel is not None
        return trigger, trigger.run(seconds=seconds), panel is not None
    finally:
        if panel is not None:
            panel.close()


def run_simple(cfg, log=None, seconds=None, startup_warnings=(), allow_flash=True):
    """Run Simple and handle console tools after capture and HID have stopped."""
    deadline = None if seconds is None else time.monotonic() + max(0.0, float(seconds))
    armed = True
    resume_on_gate_release = False
    paused = False
    notice = ""
    modes = None
    timeline = diagnostics.Timeline()
    try:
        console_key = _console_key_reader()
        while True:
            remaining = None if deadline is None else max(0.0, deadline - time.monotonic())
            trigger, code, used_panel = _console_session(
                cfg, log, remaining, startup_warnings, console_key, allow_flash, armed, paused, notice,
                modes=modes, timeline=timeline, resume_on_gate_release=resume_on_gate_release)
            if not trigger.gate_edit_requested and not getattr(trigger, "settings_reload_requested", False):
                break

            from .gate_settings import edit_gate

            modes = (trigger.trigger_on, trigger._diag_on)
            if trigger.gate_edit_requested:
                print("Opening the gate editor.", flush=True)
                changed = edit_gate(cfg)
                notice = f"Gate set to {cfg.gate_button()}." if changed else "Gate edit canceled."
            else:
                notice = "Settings applied."
            armed = trigger.resume_armed_after_edit and (trigger.dry_run or trigger._stop_confirmed is True)
            paused = trigger.paused
            gate = codec.gate_hotkey_name(cfg.gate_button())
            resume_on_gate_release = (
                armed and not paused and not trigger.dry_run and bool(gate)
                and not cfg.get("always_enabled", False) and hotkeys.is_down(gate)
            )
            if resume_on_gate_release:
                armed = False
                notice += " Monitoring resumed. Release the gate to re-arm."
            if paused:
                notice += " The session remains paused."
            elif not armed and not trigger.dry_run and not resume_on_gate_release:
                notice += " Monitoring resumed. The controller stays disarmed."
            if deadline is not None and time.monotonic() >= deadline:
                return EXIT_OK
            startup_warnings = ()
    except (EOFError, KeyboardInterrupt):
        return EXIT_OK
    except Exception:
        import traceback
        traceback.print_exc()
        return EXIT_FAIL
    else:
        if trigger.flash_requested:
            from .firmware_update import run_wizard

            result = run_wizard(cfg=cfg)
            if seconds is None:
                try:
                    input("Press Enter to close...")
                except (EOFError, KeyboardInterrupt):
                    pass
            return result
        if used_panel:
            if code != EXIT_OK:
                print(f"Pupue startup failed: {trigger.error}", flush=True)
            else:
                print(f"Pupue stopped · {trigger._frames} frames · {trigger._errors} errors", flush=True)
    return code
