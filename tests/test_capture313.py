"""Capture pacing under slow reads. Deterministic clock, no desktop or devices."""
from contextlib import redirect_stdout
from io import StringIO
from types import SimpleNamespace
from unittest.mock import patch

from core.diagnostics import capture_rows
from core.runtime.pacing import FramePacer
from core.simple import SimpleTrigger
from tests.fakes import FakeCapture
from tests.test_simple import Hotkeys, make_cfg
from tests.test_v251_timing import Clock


def _overdue(h, fps):
    clock = Clock()
    camera = FakeCapture()
    starts = []
    original = camera.grab

    def grab():
        starts.append(clock())
        clock.now += {2: .034, 4: .681}.get(len(starts), .004)
        return original()

    camera.grab = grab
    trigger = SimpleTrigger(make_cfg(dry_run=True, capture_fps=fps, poll_ms=2),
                            clock=clock, sleeper=clock.wait, capture=camera, hotkeys_mod=Hotkeys(),
                            environment=SimpleNamespace(poll=lambda now: None))
    with (patch("core.simple.RawHidLink", side_effect=AssertionError("unexpected device")),
          patch("core.simple.wintimer.begin", return_value=False),
          patch("core.runtime.capture.threading"), redirect_stdout(StringIO())):
        h.eq(f"{fps} FPS bounded session", trigger.run(seconds=1.1), 0)

    gaps = [b - a for a, b in zip(starts, starts[1:])]
    h.truthy("no catch-up after an overrun", len(gaps) > 5 and all(g >= 1 / fps - 1e-10 for g in gaps))
    h.check("brief positive sleep after an overdue completed frame", .034 < gaps[1] < .035)
    h.check("a major spike does not lose another poll", .681 < gaps[3] < .682)
    h.near("next slot starts on recovered clock", gaps[4], 1 / fps, 1e-10)
    h.eq("real long inter-frame gap stays in statistics", trigger.capture_result()["gaps_over_100ms"], 1)
    h.check("all waits are bounded, positive and non-spinning", all(0 < d <= .002 for d in clock.waits))


def _pressure(h):
    for fps in (30, 60, 75, 90, 120):
        pacer = FramePacer(fps)
        now = 0.
        for count, limited in ((1, False), (7, False), (8, True), (3, True), (2, False)):
            for i in range(16):
                if not pacer.take(now):
                    raise AssertionError("deadline missed")
                pacer.observe_read(681 if i < count else 1)
                now = pacer.deadline
            active = limited and fps > 60
            h.eq(f"{fps} FPS · pressure after {count} slow samples", pacer.limited, active)
            h.eq("selected rate remains unchanged", pacer.rate, fps)
            h.eq("continuous pressure retains full poll sleep after late grabs",
                 pacer.sleep_delay(now + .1, .002, True), .002 if active else .00025)

    pacer = FramePacer(75)
    # The rolling guard enters on the eighth slow read, without waiting for a block boundary.
    for _ in range(8):
        pacer.take(pacer.deadline or 0.)
        pacer.observe_read(11.)
    h.near("current slot extended on entry", pacer.deadline, 7 / 75 + 1 / 60, 1e-10)
    pacer.configure(90)
    h.falsy("switching rates discards previous slow samples", pacer.limited)
    h.near("manual cap wins immediately without granting a burst", pacer.deadline, 7 / 75 + 1 / 90, 1e-10)
    pacer.configure(75)
    trigger = SimpleTrigger(make_cfg(dry_run=True, capture_fps=75),
                            capture=FakeCapture(), hotkeys_mod=Hotkeys(),
                            detector=SimpleNamespace(ratio_present=lambda frame: (False, 0.)))
    trigger._frame_pacer = pacer
    # Charge only the time inside grab() to the guard.
    def reading(i, length):
        tick = i * .02
        with patch("core.runtime.capture.time", SimpleNamespace(perf_counter=iter((0., length, .02, .02)).__next__)):
            trigger.clock = lambda: tick
            trigger._capture_tick(tick)

    pacer.deadline = None
    for i in range(16):
        reading(i, .011)
    h.truthy("slow desktop reads activate the guard", trigger.capture_health()["capture_limited"])
    h.truthy("diagnostics identify temporary 60 FPS", "60 FPS" in str(capture_rows(trigger.capture_health())))
    for i in range(16, 32):
        reading(i, .003)
    h.eq("all test frames processed successfully", (trigger._frames, trigger._errors), (32, 0))
    h.falsy("normal reads restore original rate automatically", trigger.capture_health()["capture_limited"])
    # Eight slow frames then fourteen quick ones used the 60 FPS slot.
    h.eq("only reads under relief are counted", trigger.capture_result()["limited_frames"], 8 + 14)
    for i in range(32, 48):
        reading(i, .012)
    trigger.paused = True
    trigger._reset_frame_gap()
    h.falsy("pause clears transient pressure", pacer.limited)
    h.eq("pause preserves the cumulative count", trigger.capture_health()["limited_frames"], 8 + 14 + 8)
    h.eq("load management leaves the profile unchanged", trigger.cfg.get("capture_fps"), 75)

    trigger.paused = False
    trigger.cfg.data["capture_fps"] = 120
    trigger._apply_capture_limit()
    for _ in range(16):
        pacer.observe_read(8.)
    h.truthy("slow 120 FPS reads enter the lower cap", pacer.limited)
    delays = sum(trigger.capture_health()["slow_counts"].values())
    n = trigger._interval_count
    for i in range(17):
        t = 20 + i / 60
        trigger._frame_processed(t, t - .005, 5, 0, False)
    h.eq("regular 60 FPS relief frames are not labeled delays",
         sum(trigger.capture_health()["slow_counts"].values()), delays)
    h.eq("raw histogram still counts every interval", trigger._interval_count - n, 16)
    trigger._frame_processed(t + .030, t + .025, 5, 0, False)
    h.eq("real late frames still count during relief",
         sum(trigger.capture_health()["slow_counts"].values()), delays + 1)


def run(h):
    h.section("capture: keep polling and frame starts independent after late reads")
    _pressure(h)
    pacer = FramePacer(75)
    h.eq("idle before the first capture uses the poll interval", pacer.sleep_delay(1, .002, False), .002)
    pacer.take(1.)
    h.near("ordinary sleep is bounded by the frame deadline",
           pacer.sleep_delay(1.013, .002, True), 1 / 75 - .013, 1e-10)
    h.eq("no early frame", pacer.take(1.013), False)
    h.eq("failed capture keeps the configured wait", pacer.sleep_delay(1.04, .002, False), .002)
    h.eq("idle waits stay normal after repeated stalls", pacer.sleep_delay(10, .002, False), .002)
    for fps in (30, 60, 75, 90, 120, 144, 240):
        _overdue(h, fps)
