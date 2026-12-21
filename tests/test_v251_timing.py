"""Deterministic capture timing tests, with no desktop, controller or real waits."""
from contextlib import redirect_stdout
from io import StringIO
import json
from types import SimpleNamespace
from unittest.mock import patch

from core.runtime.pacing import CAPTURE_HZ, FRAME_PERIOD, FramePacer
from core.simple import SimpleTrigger
from tests.fakes import FakeCapture
from tests.test_simple import Hotkeys, make_cfg


class Clock:
    def __init__(self):
        self.now = 100.0
        self.waits = []

    def __call__(self):
        return self.now

    def wait(self, seconds):
        if seconds <= 0 or len(self.waits) > 4000:
            raise AssertionError("capture scheduler is spinning")
        self.waits.append(seconds)
        self.now += seconds
        return False


def _spaced(starts):
    return len(starts) >= 2 and all(b - a >= 1 / 30 - 1e-10 for a, b in zip(starts, starts[1:]))


def _deadline(h):
    h.eq("default capture limit", CAPTURE_HZ, 60)
    h.near("default capture period in seconds", FRAME_PERIOD, 1 / 60, 1e-12)
    # The slot arithmetic is rate-relative: keep pinning it to 30 Hz so the
    # sub-slot rejection and boundary cases stay explicit.
    pacer = FramePacer(30)
    h.truthy("first frame is immediate", pacer.take(0.0))
    h.falsy("no repeated capture within a slot", pacer.take(0.016))
    h.near("a rejected attempt does not advance the deadline", pacer.remaining(0.016), 1 / 30 - 0.016, 1e-12)
    h.falsy("the previous 60 Hz slot is no longer available", pacer.take(1 / 60))
    h.truthy("exact boundary permits a frame", pacer.take(1 / 30))
    h.truthy("resume after long scheduler delay", pacer.take(12.345))
    h.falsy("no catch-up burst after long delay", pacer.take(12.346))
    h.near("next deadline based on actual recovery", pacer.remaining(12.345), 1 / 30, 1e-10)


def _dry_run(h, *, pause=False, stall=False, seconds=1.998):
    clock = Clock()
    starts, polls, keys = [], [], []
    camera = FakeCapture()
    original_grab = camera.grab

    def grab():
        starts.append(clock())
        # Charge the service time to the slot. One variant includes a slow frame.
        clock.now += 0.095 if stall and len(starts) == 6 else 0.004
        return original_grab()

    def console_key():
        keys.append(clock())
        return "p" if pause and len(keys) in (3, 7) else ""

    camera.grab = grab
    environment = SimpleNamespace(poll=polls.append)
    trigger = SimpleTrigger(make_cfg(dry_run=True, poll_ms=2, capture_fps=30),
                            clock=clock, sleeper=clock.wait, capture=camera,
                            hotkeys_mod=Hotkeys(), console_key=console_key, environment=environment)
    output = StringIO()
    with (patch("core.simple.RawHidLink") as hid,
          patch("core.simple.wintimer.begin", return_value=False),
          patch("core.runtime.capture.threading"), redirect_stdout(output)):
        code = trigger.run(seconds=seconds)
    h.eq("bounded synthetic run succeeded", code, 0)
    h.falsy("no controller in capture-only mode", hid.called)
    if seconds <= FRAME_PERIOD:
        h.eq(f"{seconds:g} s run performs exactly one capture", len(starts), 1)
        return
    record = json.loads(output.getvalue().split("PUPUE_CAPTURE ")[-1])
    h.eq("capture report counts actual grabs", record["frames"], len(starts))
    h.eq("capture report names the limit", record["fps_limit"], 30)
    h.truthy("actual grab starts respect 30 Hz", _spaced(starts))
    h.truthy("polling continues between frames", len(polls) > 5 * len(starts))
    h.check("no wait longer than configured poll period", max(clock.waits) <= 0.002 + 1e-10)
    h.eq("camera cleanup", camera.close_calls, 1)
    if pause:
        h.check("P suppresses all capture during pause", len(keys) >= 7 and
                not any(keys[2] <= when < keys[6] for when in starts))
        h.check("release and next P resume capture", not trigger.paused and starts[-1] > keys[6])
        h.eq("pause does not become a stall", record["gaps_over_100ms"], 0)
    elif stall:
        h.near("slow grab consumes its slot", starts[6] - starts[5], 0.095, 0.0021)
        h.check("late frame does not start a backlog", 57 <= len(starts) < 60)
        h.check("the live rate reflects a real delay", 26 < trigger._colour_fps < 29.5)
    else:
        h.eq("4 ms of capture work is included in each frame period", len(starts), int(seconds * 30))
        h.eq("the bounded report covers only the requested interval", record["frames_per_s"], 30.0)
        h.eq("regular 30 Hz capture is healthy", sum(record["slow_counts"].values()), 0)
        h.eq("only complete sampling windows are reported", len(trigger._fps_history), int(seconds) - 1)
        h.check("live rates reflect actual start intervals", all(abs(rate - 30) < 1e-8
                                                                 for rate in trigger._fps_history))


def run(h):
    h.section("2.5.1: acquisition limit with independent input polling")
    _deadline(h)
    _dry_run(h, seconds=0)
    _dry_run(h, seconds=FRAME_PERIOD)
    _dry_run(h, seconds=1)
    _dry_run(h, seconds=3)
    _dry_run(h, pause=True)
    _dry_run(h, stall=True)
