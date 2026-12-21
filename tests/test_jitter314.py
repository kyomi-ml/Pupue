"""Capture pressure, timing attribution and UI scheduling on a simulated desktop."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from core import diagnostics
from core.runtime import journal
from core.runtime.pacing import FramePacer
from tests.test_dashboard import _session
from tests.test_simple import make_cfg


def _window(h):
    for offset in range(16):
        pacer = FramePacer(75)
        for _ in range(offset + 7):
            pacer.observe_read(3.)
        for _ in range(7):
            pacer.observe_read(11.)
        h.falsy(f"no early change, phase {offset}", pacer.limited)
        pacer.observe_read(11.)
        h.truthy(f"eighth slow read changes the cap, phase {offset}", pacer.limited)
        for _ in range(15):
            pacer.observe_read(1.)
        h.truthy("hold at least a full recovery window", pacer.limited)
        pacer.observe_read(1.)
        h.falsy("light workload returns to the saved cap", pacer.limited)
    for _ in range(500):
        pacer.observe_read(3.)
    pacer.observe_read(681.)
    h.falsy("a single long read cannot lower the cap", pacer.limited)
    for _ in range(6):
        pacer.observe_read(12.)
    pacer.reset_load()
    pacer.observe_read(12.)
    h.falsy("idle boundaries clear previous evidence", pacer.limited)


def _batch(h):
    m = diagnostics.Measurements()
    m.observe_frame(2., .1, None)
    h.eq("first frame has no synthetic interval", m.series("frame_gap"), ())
    for index in range(300):
        m.observe_frame(index, index / 2, 14.)
    for stage in ("capture", "detect", "frame_gap"):
        h.eq("timings remain bounded " + stage, m.summary()[stage][0], diagnostics.SAMPLE_LIMIT)
    m.observe_frame(float("inf"), float("nan"), -1.)
    h.eq("invalid timings ignored", [m.series(key, limit=1)[0] for key in ("capture", "detect", "frame_gap")],
         [299, 149.5, 14.])
    m.observe("capture", 45.)
    h.eq("a read can still be recorded independently", m.series("capture", limit=1), (45.,))


def _peak(h):
    tr = _session(make_cfg(dry_run=True, capture_fps=75))
    tr.clock = lambda: 10.1
    tr._frame_pacer = FramePacer(75)
    tr._started_at = 9.
    tr._frame_processed(10., 9.99, 2, .03, False)
    tr._last_grab_at = 9.995
    tr._frame_processed(10.0638, 10.010, 52., .3, False, 10.0115)
    peak = tr.capture_result()["peak_frame"]
    h.eq("capture dominates this 63.8 ms peak", peak,
         dict(at_ms=1064, gap_ms=63.8, limit=75, between_ticks_ms=10., before_capture_ms=1.5,
              capture_ms=52., detect_ms=.3, start_late_ms=3.167, interrupted=False))
    tr._frame_processed(10.098, 10.096, 1., .03, False)
    h.eq("a later slow tick cannot overwrite the peak", tr.capture_result()["peak_frame"], peak)
    h.eq("diagnostic report sees the peak before the next journal sample",
         tr._diagnostic_snapshot(tr.clock())["performance"]["peak_frame"], peak)
    with TemporaryDirectory() as root:
        session = tr._recorder = journal.Session(tr, Path(root))
        session.performance.latest = dict(peak_frame=None)
        session.snapshot(final=True)
        session.save("ok")
        h.eq("a last-second peak survives session close",
             journal.read(session.file)["performance"]["peak_frame"], peak)
        with patch("core.diagnostics.report_folder", return_value=Path(root)):
            report = diagnostics.save_report(tr._diagnostic_snapshot(tr.clock()), tr._measurements.summary())
        h.eq("report exports the same peak",
             json.loads(report.with_suffix(".json").read_bytes())["performance"]["peak_frame"], peak)
        h.truthy("human-readable peak in local report", "63,80" in report.read_text(encoding="utf-8"))
    tr._reset_frame_gap()
    tr._frame_processed(100., 99.99, 1., .1, False)
    h.eq("no gap spans a pause", tr.capture_result()["peak_frame"], peak)
    tr._empty_since = 100.01
    tr._frame_processed(100.2, 100.19, 9., .1, False, 100.19)
    peak = tr.capture_result()["peak_frame"]
    h.truthy("a gap across missing frames is marked", peak["interrupted"])
    h.eq("missing frames do not measure scheduling delay", peak["start_late_ms"], None)
    tr._empty_since = None
    tr._frame_processed(100.5, 100.49, 9., .1, True, 100.49)
    idle = tr.capture_result()["peak_frame"]
    h.eq("passive monitoring reports its own effective limit", idle["limit"], 30)
    h.eq("passive schedule does not claim an active deadline", idle["start_late_ms"], None)
    tr.panel.close()


def _draw(h):
    tr = _session(make_cfg(dry_run=True, capture_fps=75))
    tr.clock = lambda: 100.
    tr._last_sample = 99.99
    tr._frame_pacer = FramePacer(75)
    tr._frame_pacer.deadline = 100.001
    with (patch.object(type(tr.panel), "ready_to_render", return_value=True),
          patch.object(tr.panel, "render") as render):
        tr._draw()
        h.falsy("an ordinary refresh can wait until the imminent capture", render.called)
        tr._draw(force=True)
        h.eq("forced feedback bypasses deferral", render.call_count, 1)
        tr.paused = True
        tr._draw()
        h.eq("the paused panel is not starved", render.call_count, 2)
        tr.paused = False
        tr._frame_pacer.deadline = 100.
        tr._draw()
        h.eq("an already due frame never starves the panel", render.call_count, 3)
    tr.panel.close()


def run(h):
    h.section("frame spacing under desktop pressure")
    _window(h)
    _batch(h)
    _peak(h)
    _draw(h)
