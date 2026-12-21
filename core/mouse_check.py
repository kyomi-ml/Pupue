"""Read-only view of the mouse reports received by the board."""

import sys
import time
from dataclasses import dataclass

from .diagnostics import board_health_rows, print_rows
from .hidlink import RawHidLink
from .terminal_panel import TerminalPanel


_BUTTONS = ((1, "Left"), (2, "Right"), (4, "Middle"), (8, "Back"), (16, "Forward"))
_BUTTON_MASK = sum(bit for bit, _ in _BUTTONS)
_STEPS = tuple((f"{name} button", bit) for bit, name in _BUTTONS) + (("Wheel up", 1), ("Wheel down", -1))
_WINDOWS_BUTTON_FLAGS = ((0x001, 0x002), (0x004, 0x008), (0x010, 0x020), (0x040, 0x080), (0x100, 0x200))
_LONG_HOLD_S = 5.0
_QUICK_PAIR_MS = 80
_STATUS_GAP_S = 1.0


def _buttons(mask):
    return ", ".join(name for bit, name in _BUTTONS if mask & bit) or "None"


def _coverage_row(completed):
    remaining = _BUTTON_MASK & ~completed
    if remaining:
        return "Press and release", _buttons(remaining), "muted"
    return "Button cycles", "All five observed", "good"


def board_connect_issue(link):
    interfaces = getattr(link, "list_interfaces", lambda: [])()
    if interfaces:
        return "The configured USB identity is present, but its controller interface could not be opened. Check the profile."
    return "The configured controller was not found. Check the board connection and USB profile."


def board_handshake_issue(info):
    if info.get("key_match") is False:
        return "The controller key does not match the current profile."
    if info.get("proto") is not None:
        return "The controller responded with an incompatible protocol. Check its firmware version."
    return "The controller interface opened, but the firmware did not answer the handshake."


def board_state(board):
    if "usb_host_ready" not in board:
        return "Board link confirmed; Host status requires newer telemetry", "muted"
    if not board["usb_host_ready"]:
        return "USB Host Shield initialization failed", "warn"
    if not board["usb_host_running"]:
        return "USB Host Shield is ready; USB bus is not running", "warn"
    if not board["mouse_ready"]:
        return "USB Host bus is active; a mouse is not ready", "warn"
    return "USB Host Shield and physical mouse are connected", "good"


class MouseSteps:
    def __init__(self):
        self.restart()

    def restart(self):
        self.completed = []
        self.clear_baseline()
        self._hint = ""

    def clear_baseline(self):
        self._released = False
        self._wheel_count = None

    def _advance(self, passed):
        if len(self.completed) < len(_STEPS):
            self.completed.append(passed)
            self._released = False
            self._hint = ""

    def skip(self):
        self._advance(False)
        self.clear_baseline()

    def update(self, board):
        step = len(self.completed)
        if step >= len(_STEPS) or "physical_buttons" not in board:
            return
        wheel_count = board["wheel_events"]
        previous_wheel, self._wheel_count = self._wheel_count, wheel_count
        if not board["mouse_ready"]:
            self.clear_baseline()
            return
        if not board["physical_recent"]:
            return
        action = _STEPS[step][1]
        if step < len(_BUTTONS):
            down = bool(board["physical_buttons"] & action)
            if not down:
                self._released = True
            elif self._released:
                self._advance(True)
        elif previous_wheel is not None and wheel_count > previous_wheel:
            if board["last_wheel"] * action > 0:
                self._advance(True)
            else:
                self._hint = "The latest wheel report has the opposite direction."
        elif wheel_count == 65535:
            self._hint = "The board wheel counter is full. This step cannot be verified in this session."

    def rows(self, confirmed=None):
        passed = sum(self.completed)
        skipped = len(self.completed) - passed
        items = [("Steps passed", f"{passed}/{len(_STEPS)} · skipped {skipped}", None)]
        step = len(self.completed)
        if step == len(_STEPS):
            if skipped or confirmed is not None and confirmed != _BUTTON_MASK:
                return items + [("Physical test", "Incomplete", "warn")]
            return items + [("Physical test", "Complete", "good")]
        action = _STEPS[step][0]
        advice = "Release, then press and hold until confirmed" if step < len(_BUTTONS) else "Scroll one step"
        items.append((f"Step {step + 1}", f"{action} · {advice}", "brand"))
        if self._hint:
            items.append(("Test note", self._hint, "warn"))
        return items


class _BoardButtonHealth:
    def __init__(self):
        self._mask = 0
        self._baseline = False
        self._pending = self.completed = 0
        self._since = {}
        self._unverified = None

    def interrupt(self, reason):
        if self._mask:
            self._unverified = (self._mask, reason)
        self._mask = 0
        self._baseline = False
        self._pending = self.completed = 0
        self._since.clear()

    def update(self, now, board):
        if not board.get("mouse_ready"):
            self.interrupt("mouse disconnected")
        elif not board["physical_recent"]:
            self._since.clear()
        else:
            # buttons_seen is cumulative since boot. A session needs a fresh
            # released -> held -> released sequence for each physical button.
            mask = board["physical_buttons"] & _BUTTON_MASK
            if self._baseline:
                self.completed |= self._pending & ~mask
                self._pending |= mask & ~self._mask
                self._pending &= mask
            self._baseline = True
            self._mask = mask
            self._since = {bit: self._since.get(bit, now) for bit, _ in _BUTTONS if self._mask & bit}

    def rows(self, now, *, disconnected=False, fresh=True):
        if disconnected and self._mask:
            unverified = (self._mask, "board status replies stopped")
        else:
            unverified = self._unverified
        items = []
        if unverified is not None:
            mask, reason = unverified
            items.append(("Last release check", f"{_buttons(mask)} · release not seen before {reason}", "warn"))
        if not disconnected and fresh:
            holds = [f"{name} {now - self._since[bit]:.1f} s" for bit, name in _BUTTONS
                     if bit in self._since and now - self._since[bit] >= _LONG_HOLD_S]
            if holds:
                items.append(("Long hold", ", ".join(holds) + " · release the button to check", "warn"))
        elif not disconnected and self._mask:
            items.append(("Live button check", "Held in last fresh report · move mouse to verify release", "muted"))
        return items


class MouseObservation:
    def __init__(self, guided=False):
        self._board = None
        self._last_at = None
        self._rate = None
        self._dropped = 0
        self._steps = MouseSteps() if guided else None
        self._button_health = _BoardButtonHealth()

    def skip_step(self):
        if self._steps is not None:
            self._steps.skip()

    def restart_steps(self):
        if self._steps is not None:
            self._steps.restart()
        self._button_health = _BoardButtonHealth()

    def finish(self, reason="observation ended"):
        self._button_health.interrupt(reason)

    def update(self, now, board):
        previous = self._board
        elapsed = None if self._last_at is None else now - self._last_at
        self._rate = None
        if elapsed is not None and 0 < elapsed <= _STATUS_GAP_S:
            count = (board["reports"] - previous["reports"]) & 0xFFFF
            losses = (board["dropped"] - previous["dropped"]) & 0xFFFF
            self._rate = count / elapsed if count <= 10000 * elapsed else None
            if losses <= 10000 * elapsed:
                self._dropped += losses
        self._board, self._last_at = board, now
        interrupted = previous is not None and not 0 < elapsed <= _STATUS_GAP_S
        disconnected = previous is not None and any(previous.get(name) != board.get(name)
                                                    for name in ("mouse_disconnects", "usb_disconnects"))
        if disconnected:
            self._button_health.interrupt("USB connection changed")
        elif interrupted:
            self._button_health.interrupt("board status resumed after a gap")
        if "physical_buttons" in board:
            self._button_health.update(now, board)
        else:
            self._button_health.interrupt("button telemetry became unavailable")
        if self._steps is not None:
            if interrupted or disconnected:
                self._steps.clear_baseline()
            self._steps.update(board)

    def rows(self, now):
        items = [("Mode", "Only status requests · automatic input is disabled in this session", "good")]
        board = self._board
        if board is None or now - self._last_at > _STATUS_GAP_S:
            items.append(("Status", "Waiting for board data", "warn"))
            if board is not None:
                items.append(("Board link", "Status replies stopped", "warn"))
            return items + self._button_health.rows(now, disconnected=True)
        status, tone = board_state(board)
        items.append(("Connection", status, tone))
        rate = "—" if self._rate is None else f"{self._rate:.0f}/s"
        items.extend([("Reports", f"{rate} · size {board['mouse_len'] or '—'} bytes", None),
                      ("Dropped", f"{self._dropped} during this check · {board['dropped']} from board", None)])
        if "physical_buttons" not in board:
            return items + [("Details", "Update board firmware for button and wheel telemetry", "warn"),
                            ("Click timing", "Use the direct USB button test for Windows event intervals", "muted")]
        fresh = board["mouse_ready"] and board["physical_recent"]
        items.append(("Buttons held" if fresh else "Stale button mask", _buttons(board["physical_buttons"]),
                      None if fresh else "muted"))
        items.append(("Buttons seen", _buttons(board["buttons_seen"]), None))
        if board["mouse_ready"]:
            items.append(_coverage_row(self._button_health.completed))
        items.append(("Wheel", f"last {board['last_wheel']:+d} · {board['wheel_events']} events since boot", None))
        if not board["physical_recent"]:
            items.append(("Input", "Waiting for a fresh physical report", "muted"))
        if self._steps is not None:
            items.extend(self._steps.rows(self._button_health.completed))
        items.extend(self._button_health.rows(self._last_at, fresh=fresh))
        items.append(("Click timing", "Board snapshots can miss clicks · use the direct USB button test", "muted"))
        return items + board_health_rows(board)


@dataclass
class _ButtonTiming:
    pressed_at: float | None = None
    last_down_ms: int | None = None
    presses: int = 0
    quick_pairs: int = 0
    repeated_down: int = 0
    first_event: bool = True
    unmatched_up: int = 0
    last_interval_ms: int | None = None
    last_quick_ms: int | None = None


class _DirectButtonTiming:
    def __init__(self):
        self.buttons = {bit: _ButtonTiming() for bit, _ in _BUTTONS}
        self.completed = self.leading_up = 0
        self.unverified = 0
        self.ambiguous = 0

    def interrupt(self):
        for bit, item in self.buttons.items():
            if item.pressed_at is not None:
                self.unverified |= bit
            item.pressed_at = item.last_down_ms = None
            item.first_event = True

    def update(self, now, message_ms, flags):
        if flags is None:
            self.interrupt()
            return
        for (bit, item), (down_flag, up_flag) in zip(self.buttons.items(), _WINDOWS_BUTTON_FLAGS):
            down, up = flags & down_flag, flags & up_flag
            if not (down or up):
                continue
            first, item.first_event = item.first_event, False
            if down and up:
                self.ambiguous += 1
                if item.pressed_at is not None:
                    self.unverified |= bit
                item.pressed_at = item.last_down_ms = None
            elif up:
                if item.pressed_at is not None:
                    self.completed |= bit
                elif first:
                    # The press may predate this measurement or a polling gap.
                    self.leading_up |= bit
                else:
                    item.unmatched_up += 1
                    item.last_down_ms = None
                item.pressed_at = None
            elif down:
                if item.pressed_at is not None:
                    item.repeated_down += 1
                    continue
                if item.last_down_ms is not None:
                    interval = (message_ms - item.last_down_ms) & 0xFFFFFFFF
                    item.last_interval_ms = interval
                    if interval <= _QUICK_PAIR_MS:
                        item.quick_pairs += 1
                        item.last_quick_ms = interval
                item.pressed_at, item.last_down_ms = now, message_ms
                item.presses += 1

    def rows(self, now):
        items = [_coverage_row(self.completed)]
        if self.leading_up:
            items.append(("Initial release", _buttons(self.leading_up) + " · press not observed", "muted"))
        for bit, name in _BUTTONS:
            item = self.buttons[bit]
            elapsed = None if item.pressed_at is None else now - item.pressed_at
            text = f"{item.presses} presses · {item.quick_pairs} quick pairs"
            if item.last_quick_ms is not None:
                text += f" · last quick {item.last_quick_ms} ms"
            elif item.last_interval_ms is not None:
                text += f" · last interval {item.last_interval_ms} ms"
            if item.repeated_down:
                text += f" · {item.repeated_down} repeats without release"
            if item.unmatched_up:
                text += f" · {item.unmatched_up} releases without press"
            if elapsed is not None:
                text += f" · held {elapsed:.1f} s"
            warn = item.quick_pairs or item.repeated_down or item.unmatched_up or (
                elapsed is not None and elapsed >= _LONG_HOLD_S)
            items.append((name, text, "warn" if warn else None))
        if self.unverified:
            items.append(("Release check", f"{_buttons(self.unverified)} · release not seen before an interruption", "warn"))
        if self.ambiguous:
            items.append(("Ambiguous packets", f"{self.ambiguous} simultaneous down and up markers omitted", "muted"))
        return items


def direct_button_devices(cfg):
    """List USB mouse names for the same device order as the direct benchmark."""
    from .mouse_bench import _direct_mice

    return [item.name for item in _direct_mice(cfg)]


class DirectButtonTest:
    """Observe button transitions from a selected USB mouse, without generating input."""

    def __init__(self, cfg, device=None, *, expected_name=None):
        from .mouse_bench import _RawMouseWindow, _direct_mice, _select_direct_mouse

        mouse = _select_direct_mouse(_direct_mice(cfg), device)
        if expected_name is not None and mouse.name != expected_name:
            raise ValueError("The direct USB mouse list changed. Select the device again.")
        self.name = mouse.name
        self._timing = _DirectButtonTiming()
        self._last_poll = time.monotonic()
        self._window = _RawMouseWindow(mouse, button_events=self._button_event)

    def _button_event(self, message_ms, flags):
        self._timing.update(time.monotonic(), message_ms, flags)

    def poll(self, timeout=0.05):
        now = time.monotonic()
        if now - self._last_poll > _STATUS_GAP_S:
            self._timing.interrupt()
        self._last_poll = now
        self._window.poll(timeout)
        if self._window.removed:
            self._timing.interrupt()
            return False
        return True

    def rows(self):
        items = [("Direct USB", self.name, "brand"),
                 ("Instructions", "Release all buttons first, then press one at a time.", "muted"),
                 ("Quick pairs", f"Same button pressed twice within {_QUICK_PAIR_MS} ms · verify one deliberate press", "muted"),
                 ("Long holds", f"Hold warning begins after {_LONG_HOLD_S:g} s · release the button to check", "muted")]
        return items + self._timing.rows(time.monotonic())

    def finish(self):
        self._timing.interrupt()

    def close(self):
        self._window.close()


def run_direct_button_test(cfg, *, seconds=None, device=None):
    from .simple import _console_key_reader

    panel = test = None
    try:
        test = DirectButtonTest(cfg, device)
        panel = TerminalPanel.open(animate=bool(cfg.get("ui_shimmer", True)))
        read_key = _console_key_reader()
        duration = seconds if seconds is not None else (3.0 if read_key is None else None)
        deadline = None if duration is None else time.monotonic() + duration
        draw_at = 0.0
        while True:
            now = time.monotonic()
            if deadline is not None and now >= deadline:
                break
            if read_key is not None and read_key().lower() in ("d", "в", "\x1b"):
                break
            if not test.poll():
                print_rows(test.rows())
                print("The selected USB mouse disconnected.", file=sys.stderr)
                return 2
            if now >= draw_at:
                rows = test.rows()
                if panel is not None:
                    panel.render(rows, ["[D] Back", "[Esc] Back"], heading="Direct USB button test")
                else:
                    print_rows(rows)
                draw_at = now + (panel.refresh_interval if panel is not None else 1.0)
        test.finish()
        if panel is None:
            print_rows(test.rows())
        return 0
    except KeyboardInterrupt:
        return 0
    except (OSError, ValueError) as error:
        print(f"Direct USB mouse test unavailable. {error}", file=sys.stderr)
        return 2
    finally:
        if panel is not None:
            panel.close()
        if test is not None:
            test.close()


def run_mouse_check(cfg, *, seconds=None, link=None, guided=False):
    """Poll status without arming, capturing the screen, or sending mouse input."""
    from .simple import _console_key_reader

    link = RawHidLink(cfg) if link is None else link
    panel = None
    try:
        if not link.connect():
            print(board_connect_issue(link), file=sys.stderr)
            return 2
        identity = link.handshake()
        if not identity.get("ok"):
            print(board_handshake_issue(identity), file=sys.stderr)
            return 2
        panel = TerminalPanel.open(animate=bool(cfg.get("ui_shimmer", True)))
        read_key = _console_key_reader()
        lifetime = seconds if seconds is not None else (3.0 if read_key is None else None)
        deadline = None if lifetime is None else time.monotonic() + lifetime
        observation = MouseObservation(guided=guided)
        shortcuts = ["[D] Back", "[Esc] Back"]
        if guided:
            shortcuts.extend(["[S] Skip step", "[R] Restart steps"])
        heading = "Physical mouse test" if guided else "Mouse observation"
        poll_at = draw_at = 0.0
        received = False
        key = ""
        while True:
            now = time.monotonic()
            if deadline is not None and now >= deadline:
                break
            key = read_key().lower() if read_key is not None else ""
            if key in ("d", "в", "\x1b"):
                break
            if guided and key in ("s", "ы"):
                observation.skip_step()
            elif guided and key in ("r", "к"):
                observation.restart_steps()
            request = now >= poll_at
            if request:
                poll_at = now + (0.125 if guided else 0.25)
            stats = link.poll_stats(request=request)
            if stats is not None:
                if stats["trigger_on"] or stats["state"]:
                    print("Observation stopped because the board is armed or busy.", file=sys.stderr)
                    return 2
                received = True
                observation.update(now, stats)
            if now >= draw_at:
                rows = observation.rows(now)
                if panel is not None:
                    panel.render(rows, shortcuts, heading=heading)
                else:
                    print_rows(rows)
                draw_at = now + (panel.refresh_interval if panel is not None else 1.0)
            time.sleep(0.01)
        if not received and key not in ("d", "в", "\x1b"):
            print("The controller answered the handshake, but returned no status replies during observation.",
                  file=sys.stderr)
            return 2
        return 0
    except KeyboardInterrupt:
        return 0
    finally:
        if panel is not None:
            panel.close()
        link.close()
