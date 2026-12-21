"""Screen geometry and capture using synthetic display frames."""

import sys
import types
from unittest.mock import Mock, patch

import numpy as np

from core import screen as screen_mod
from tests.test_simple_pause import PauseRig


class _patch:
    """Temporarily replace an attribute on a module."""

    def __init__(self, obj, name, value):
        self.obj, self.name, self.value = obj, name, value

    def __enter__(self):
        self.old = getattr(self.obj, self.name)
        setattr(self.obj, self.name, self.value)
        return self.value

    def __exit__(self, *exc):
        setattr(self.obj, self.name, self.old)
        return False


class FakeMss:
    monitors = [dict(left=0, top=0, width=1920, height=1080)] * 2

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def grab(self, monitor):
        pixels = bytearray(monitor["height"] * monitor["width"] * 4)
        return self.cls_image(pixels, monitor)

    def close(self):
        pass


def run(h):
    fake_mss = types.ModuleType("mss")
    fake_mss.mss = FakeMss
    with (patch.dict(sys.modules, {"mss": fake_mss}),
          _patch(screen_mod, "screen_size", lambda: (1920, 1080)),
          _patch(screen_mod, "dpi_scale", lambda: 1.0),
          _patch(screen_mod, "_display_scale_pct", lambda *_: 100)):
        _run_capture_checks(h)
        _run_recovery_checks(h)
        _run_retry_checks(h)
    _run_environment_checks(h)


def _run_capture_checks(h):
    h.section("screen: geometry")
    with _patch(screen_mod, "screen_size", lambda: (1920, 1080)):
        h.eq("zone_box(10) is the reference 10x10 box at the centre",
             screen_mod.zone_box(10), (955, 535, 10, 10))
        h.eq("zone_box(1) is the single centre pixel",
             screen_mod.zone_box(1), (960, 540, 1, 1))
        h.eq("zone_box(2) is 2x2", screen_mod.zone_box(2), (959, 539, 2, 2))
        h.eq("centre pixel", screen_mod.center_pixel(), (960, 540))
        h.eq("oversized zone is clamped to the display per axis",
             screen_mod.zone_box(10000), (0, 0, 1920, 1080))
        h.eq("negative zone treated as 1 px",
             screen_mod.zone_box(-3), (960, 540, 1, 1))
        box = screen_mod.zone_box(82)
        h.check("box stays inside the screen",
                box[0] >= 0 and box[1] >= 0 and box[0] + box[2] <= 1920
                and box[1] + box[3] <= 1080)
        h.eq("zone offset moves the box",
             screen_mod.zone_box(10, 1, 100, 50), (1055, 585, 10, 10))

    with _patch(screen_mod, "screen_size", lambda: (1920, 1080)):
        h.eq("a (w, h) pair makes a non-square zone",
             screen_mod.zone_box((3, 10)), (959, 535, 3, 10))
        h.eq("the same box via size + height",
             screen_mod.zone_box(3, height=10), (959, 535, 3, 10))
        h.eq("the same box positionally (the reference call shape)",
             screen_mod.zone_box(3, 1, 0, 0, 10), (959, 535, 3, 10))
        h.eq("a wide flat box is legal too",
             screen_mod.zone_box((10, 3)), (955, 539, 10, 3))
        h.eq("offsets still apply to a non-square box",
             screen_mod.zone_box((3, 10), 1, 100, 50), (1059, 585, 3, 10))
        h.eq("a non-square box is clamped to the display per axis",
             screen_mod.zone_box((3, 10000)), (959, 0, 3, 1080))
        h.eq("dims() normalises a scalar", screen_mod.dims(7), (7, 7))
        h.eq("dims() normalises a pair", screen_mod.dims([3, 10]), (3, 10))
        h.eq("dims() never returns a 0-wide axis", screen_mod.dims(0), (1, 1))
        h.eq("dims() never returns a negative axis",
             screen_mod.dims(-5, -9), (1, 1))

    with patch.object(screen_mod, "monitor_rect", return_value=(1920, 0, 1920, 1080)) as desktop:
        h.eq("monitor 2 has its own centre",
             screen_mod.zone_box(10, monitor=2), (2875, 535, 10, 10))
        h.eq("zone_box consults the monitor layout once", desktop.call_count, 1)
        h.eq("monitor_size follows the selected monitor",
             screen_mod.monitor_size(2), (1920, 1080))
        h.eq("the offset cannot push the box off the monitor",
             screen_mod.zone_box(10, monitor=2, offset_x=-100000)[0], 1920)
        h.eq("the offset is clamped on the right edge too",
             screen_mod.zone_box(10, monitor=2, offset_x=100000)[0], 3830)
    with _patch(screen_mod, "screen_size", lambda: (320, 200)):
        box = screen_mod.zone_box(200)
        h.check("small screen: box fits",
                box[2] <= 320 and box[3] <= 200 and box[0] >= 0 and box[1] >= 0)

    h.check("dpi_scale is a positive number",
            isinstance(screen_mod.dpi_scale(), float)
            and screen_mod.dpi_scale() > 0)
    mons = screen_mod.list_monitors()
    h.check("list_monitors sees at least the primary",
            bool(mons) and mons[0]["index"] == 1)
    h.check("monitor geometry is positive",
            all(m["width"] > 0 and m["height"] > 0 for m in mons))

    w, hgt = screen_mod.screen_size()
    h.check("screen_size() returns positive pixels", w > 0 and hgt > 0,
            f"{w}x{hgt}")
    h.check("DPI awareness was attempted", screen_mod.DPI_AWARE is not None)

    h.section("screen: mss backend")
    cap = screen_mod.MssCapture(10)
    h.eq("backend name", cap.name, "mss")
    h.eq("zone box", cap.box, screen_mod.zone_box(10))
    frame = cap.grab()
    h.eq("grab returns HxWx4", frame.shape, (10, 10, 4))
    h.eq("grab returns uint8", frame.dtype, np.uint8)
    frame[0, 0] = 123
    next_frame = cap.grab()
    h.eq("each grab owns an independent snapshot", next_frame[0, 0].tolist(), [0] * 4)
    cap.set_zone(40)
    h.eq("set_zone updates the box", cap.box, screen_mod.zone_box(40))
    h.eq("set_zone updates the frame shape", cap.grab().shape, (40, 40, 4))
    cap.set_zone((3, 10))
    h.eq("a non-square zone is grabbed as HxW", cap.grab().shape, (10, 3, 4))
    h.eq("the backend reports the zone it grabbed", cap.zone_size, (3, 10))
    cap.close()
    h.no_raise("close() twice is safe", cap.close)
    cap = screen_mod.MssCapture(10, monitor=1, offset_x=2, offset_y=-3)
    h.eq("the mss backend honours the zone offset", cap.box,
         screen_mod.zone_box(10, 1, 2, -3))
    cap.close()

    h.section("screen: backend factory")
    cap = screen_mod.make_capture(6)
    h.eq("factory returns the MSS capture", cap.name, "mss")
    h.eq("a scalar size makes a square capture", cap.zone_size, (6, 6))
    cap.close()
    cap = screen_mod.make_capture((3, 10))
    h.eq("a (w, h) pair reaches the backend intact", cap.zone_size, (3, 10))
    h.eq("and the grab is exactly that shape", cap.grab().shape, (10, 3, 4))
    cap.close()

    cap = screen_mod.make_capture((7, 11), monitor=1, offset_x=3, offset_y=-4)
    h.eq("factory preserves explicit offsets and monitor", cap.box,
         screen_mod.zone_box((7, 11), 1, 3, -4))
    cap.close()

    primary = {"left": 0, "top": 0, "width": 1920, "height": 1080, "is_primary": True}
    right = {"left": 1920, "top": -100, "width": 1600, "height": 900}
    with (patch.object(FakeMss, "monitors", [primary, right, primary]),
          patch.object(screen_mod, "_mss_displays", side_effect=AssertionError("second MSS context"))):
        cap = screen_mod.make_capture((40, 20), monitor=2)
        h.eq("a secondary display uses the current MSS context and ordered indices",
             (cap.monitor, cap.box), (2, (2700, 340, 40, 20)))
        cap.close()
    with patch.object(FakeMss, "monitors", [primary, primary]):
        cap = screen_mod.make_capture((40, 20), monitor=2)
        h.eq("reopening after disconnect reconstructs the primary capture rectangle",
             (cap.monitor, cap.box), (1, (940, 530, 40, 20)))
        cap.close()


def _run_recovery_checks(h):
    h.section("screen: MSS recovery and delay diagnostics")
    for error in (OSError("lost device"), PermissionError("desktop locked")):
        rig = PauseRig(dry_run=True)
        tr = rig.trigger
        tr.capture = screen_mod.make_capture((7, 9), offset_x=10)
        tr.capture.grab = Mock(side_effect=error)
        tr.setup()

        candidate = screen_mod.make_capture((7, 9), offset_x=10)
        with patch.object(tr, "_new_capture", return_value=candidate) as reopen:
            for _ in range(3):
                rig.tick()
            h.eq("three consecutive failures close MSS", (tr.capture, reopen.call_count), (None, 0))
            rig.tick()
            h.eq("recovery opens MSS with a new frame and clears the error",
                 (tr.capture.name, tr._frames, tr._capture_error, reopen.call_count),
                 ("mss", 1, False, 1))
            h.eq("reports retain legacy switch count at zero",
                 tr.capture_health()["switches"], 0)
        tr.stop()

    rig = PauseRig(dry_run=True, capture_fps=30)
    tr = rig.trigger
    tr._frame_processed(rig.now, rig.now, 0, 0, False)
    for interval in (0.026, 1 / 30, 0.049):
        rig.now += interval
        tr._frame_processed(rig.now, rig.now - 0.002, 1, 1, False)
    h.eq("regular 30 FPS intervals stay below the slow-frame threshold",
         sum(tr.capture_result()["slow_counts"].values()), 0)
    rig.now += 0.051
    tr._frame_processed(rig.now, rig.now - 0.050, 49, 1, False)
    h.eq("30 FPS flags delays above 50 ms", tr.capture_health()["slow_stage"], "capture")

    # An explicit 60 FPS profile keeps the stricter 25 ms delay threshold.
    rig = PauseRig(dry_run=True, capture_fps=60)
    tr = rig.trigger
    tr._frame_processed(rig.now, rig.now, 0, 0, False)
    for stage, before, capture, detect in [
            ("capture", 0, 23, 1), ("detector", 0, 1, 22),
            ("before_capture", 0, 1, 1), ("between_ticks", 24, 1, 1)]:
        tick = rig.now + before / 1000
        rig.now += 0.026
        tr._frame_processed(rig.now, tick, capture, detect, False)
        h.eq("slow interval distinguishes " + stage, tr.capture_health()["slow_stage"], stage)
    rig.now += 6
    tr._reset_frame_gap()
    tr._frame_processed(rig.now, rig.now, 1, 1, False)
    h.eq("old timing diagnosis expires", tr.capture_health()["diagnosis"], "waiting for frame")
    h.eq("no diagnosis assigned to paused time", sum(tr.capture_result()["slow_counts"].values()), 4)
    tr.paused = True
    h.eq("manual pause takes precedence over past measurements", tr.capture_health()["diagnosis"], "paused")


def _run_retry_checks(h):
    h.section("screen: repeated layout changes and slow recovery calls")
    rig = PauseRig(dry_run=True)
    tr = rig.trigger
    with patch.object(tr, "_new_capture", side_effect=lambda: screen_mod.make_capture(5)) as new:
        for _ in range(2):
            tr._handle_environment_change("display", rig.now)
            tr._retry_capture(rig.now)
            rig.now += 0.125
        h.eq("two healthy display changes reopen immediately", new.call_count, 2)

    def offline():
        rig.now += 1.25  # The graphics driver returned after the original timeout.
        raise OSError("display offline")

    tr._handle_environment_change("display", rig.now)
    with patch.object(tr, "_new_capture", side_effect=offline) as new:
        for attempt, delay in enumerate((1, 2, 4, 5, 5), 1):
            tr._retry_capture(rig.now)
            due = rig.now + delay
            h.eq("backoff starts after failure and stays bounded", tr._capture_retry_at, due)
            rig.now += 0.5
            tr._handle_environment_change("display", rig.now)
            tr._retry_capture(rig.now)
            h.eq("layout notifications neither repeat nor postpone a failed open",
                 (new.call_count, tr._capture_retry_at, tr.capture), (attempt, due, None))
            rig.now = due

    tr._retry_capture(rig.now)
    h.truthy("the scheduled retry restores capture", tr.capture is not None)
    with patch.object(tr, "_new_capture", side_effect=PermissionError("denied")):
        tr._handle_environment_change("display", rig.now)
        tr._retry_capture(rig.now)
        h.eq("a successful reopen resets backoff", tr._capture_retry_at, rig.now + 1)
    with patch.object(tr._environment, "acknowledge_resume") as acknowledge:
        tr._handle_environment_change("resume", rig.now)
        tr._retry_capture(rig.now)
        h.truthy("resume bypasses an outstanding delay", acknowledge.called and tr.capture is not None)
    for _ in range(3):
        started = rig.now
        rig.now += 0.4
        tr._capture_fault(started, "failed grab")
    h.eq("slow grab failure preserves the full cooldown", tr._capture_retry_at, rig.now + 0.25)
    tr.stop()


def _run_environment_checks(h):
    h.section("screen: display and power changes")
    primary = ("DISPLAY1", 0, 0, 1920, 1080, 1)
    second = ("DISPLAY2", 1920, -180, 4480, 1260, 0)
    with (patch.object(screen_mod, "_sleep_offset_ms", return_value=0) as sleep,
          patch.object(screen_mod, "_display_layout", return_value=(primary, second)) as displays):
        state = screen_mod.CaptureEnvironment(clock=lambda: 0.0)
        h.eq("the first stable sample is quiet", state.poll(), None)
        displays.return_value = (primary,)
        h.eq("display enumeration is throttled between samples", state.poll(0.25), None)
        h.eq("removing the second monitor invalidates stored capture geometry", state.poll(0.5), "display")
        h.eq("an unchanged layout reports once", state.poll(1.0), None)

        displays.return_value = None
        h.eq("a transient display-enumeration error is quiet", state.poll(1.5), None)
        displays.return_value = (primary,)
        h.eq("an enumeration error does not reset display history", state.poll(2.0), None)

        sleep.return_value = 15
        h.falsy("normal Windows tick variation is not detected as sleep", state.resume_pending())
        sleep.return_value = 2500
        displays.return_value = (("DISPLAY1", 0, 0, 2560, 1440, 1),)
        h.check("the worker sees a sleep interval before the next layout poll", state.resume_pending())
        h.eq("wake is reported even before the next layout deadline", state.poll(2.1), "resume")
        sleep.return_value = None
        h.check("wake remains pending across a failed power sample", state.resume_pending())
        h.eq("wake stays latched until the session acknowledges it", state.poll(2.2), "resume")
        state.acknowledge_resume()
        sleep.return_value = 2503
        h.falsy("acknowledging a wake updates the sleep baseline", state.resume_pending())
        h.eq("the new resolution was captured in the wake event", state.poll(2.9), None)
        sleep.return_value = 7500
        h.eq("a later sleep cycle is independently detected", state.poll(3.0), "resume")
