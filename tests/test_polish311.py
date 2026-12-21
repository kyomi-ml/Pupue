"""3.1.11 polish checks: live settings, priority, magnifier and capture silence."""

import os
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import numpy as np

from core import config, diagnostics
from core.detect import Detector
from core.runtime import priority
from core.simple import SimpleTrigger
from tests.fakes import FakeCapture, FakeLink
from tests.test_dashboard import _type
from tests.test_simple import Hotkeys, make_cfg
from tests.test_terminal_panel import Console, terminal
from tests.test_v251_timing import Clock


def _priority_api(current=0x0020):
    calls = []

    def put(handle, value):
        calls.append((handle, value))
        return 1

    return (17, lambda handle: current, put), calls


def _priority_tests(h):
    h.section("3.1.11: armed process priority and fallback")
    api, calls = _priority_api()
    p = priority.ProcessPriority()
    with patch.object(p, "_api", return_value=api):
        h.truthy("armed session raises Windows priority class", p.raise_for_trigger())
        h.check("previous class is remembered and raised once",
                p.raised and calls == [(17, priority.HIGH_PRIORITY_CLASS)])
        h.truthy("raising twice is idempotent", p.raise_for_trigger() and len(calls) == 1)
        h.truthy("disarm restores the previous class", p.restore() and not p.raised)
        h.eq("restored value matches the previous class", calls[-1], (17, 0x0020))
        h.falsy("restore without a raise is harmless", p.restore())

    api, calls = _priority_api(current=0x0100)
    p = priority.ProcessPriority()
    with patch.object(p, "_api", return_value=api):
        h.falsy("realtime priority is never lowered", p.raise_for_trigger())
        h.eq("no set call for a realtime process", calls, [])

    api, calls = _priority_api(current=0)
    p = priority.ProcessPriority()
    with patch.object(p, "_api", return_value=api):
        h.falsy("idle processes are not promoted", p.raise_for_trigger())

    p = priority.ProcessPriority()
    with patch.object(p, "_api", return_value=None):
        h.falsy("unsupported platforms silently skip priority",
                p.raise_for_trigger() or p.restore())

    failing = (17, lambda handle: 0x0020, lambda handle, value: 0)
    p = priority.ProcessPriority()
    with patch.object(p, "_api", return_value=failing):
        h.falsy("a refused priority change stays silent", p.raise_for_trigger())
        h.falsy("a failed promotion is not remembered", p.raised)


def _silence_tests(h):
    h.section("3.1.11: silent capture reopens without waiting for three faults")
    tr = SimpleTrigger(make_cfg(dry_run=True), capture=FakeCapture(present=False),
                       hotkeys_mod=Hotkeys(), clock=lambda: 100.0)
    tr.capture.grab = lambda: None
    tr._last_grab_at = tr._last_grab_end = 100.0
    tr._capture_tick(100.05)
    h.check("a fresh read is not treated as silence",
            tr.capture is not None and tr._silent_ticks == 0)
    tr._capture_tick(100.16)
    h.check("first tick past the silence threshold arms the watchdog",
            tr.capture is not None and tr._silent_ticks == 1)
    tr._capture_tick(100.17)
    h.check("second silent tick closes the capture around 150 ms",
            tr.capture is None and tr._capture_retry_at == 100.17)
    h.eq("silent reopen does not count as a three-fault failure", tr._capture_failures, 0)

    clock = Clock()
    camera = FakeCapture(present=False)
    original = camera.grab

    def slow_grab():
        clock.now += 0.20
        return original()

    camera.grab = slow_grab
    cfg = make_cfg(dry_run=True)
    tr = SimpleTrigger(cfg, capture=camera, detector=Detector(cfg),
                       hotkeys_mod=Hotkeys(), clock=clock)
    tr._capture_tick(100.0)
    end = tr._last_grab_end
    h.check("a slow read completes normally", tr.capture is camera and end == clock.now)
    tr._capture_tick(clock.now + 0.14)
    h.check("silence is measured from the end of the read, not its start",
            tr.capture is camera and tr._silent_ticks == 0)


def _zone_tests(h):
    h.section("3.1.11: diagnostic zone magnifier")
    frame = np.zeros((10, 5, 4), dtype=np.uint8)
    frame[0, 0] = (250, 100, 250, 255)
    cfg = make_cfg(dry_run=True)
    tr = SimpleTrigger(cfg, capture=FakeCapture(present=False),
                       detector=Detector(cfg), hotkeys_mod=Hotkeys())
    tr._diag_on = True
    tr._observe_zone(frame, 0.2)
    sample = tr._zone_sample
    h.check("diagnostic capture keeps a bounded magnifier sample",
            sample and sample["width"] == 5 and sample["height"] == 10)
    rows = diagnostics.zone_rows(sample, 5, 10, (0, 0), cfg.get("color"), 60)
    text = "\n".join(row[1] for row in rows)
    h.check("matching pixel is highlighted in the magnifier",
            "◆" in text and "·" in text and "5×10" in text)
    tr._diag_on = False
    tr._observe_zone(frame, 0.2)
    h.truthy("sample is dropped outside diagnostics", tr._zone_sample is None)
    h.eq("empty magnifier waits for a frame", diagnostics.zone_rows(None, 5, 10, (0, 0), (0, 0, 0), 60)[0][0],
         "Зона")
    tr._diag_on = True
    tr.console_key = lambda: "-"
    with patch.object(tr, "_refresh_diag"), patch.object(tr, "_draw"):
        tr._terminal_action()
        h.eq("left arrow moves the zone one pixel left", tr.cfg.get("zone_offset_x"), -1)
        h.truthy("magnifier move marks the position for saving", tr._zone_dirty)
    from core.ui.editor import Editor
    editor = Editor(make_cfg(dry_run=True), "settings")
    editor._jump("zone_offset_x")
    editor.handle("+")
    h.eq("editor also moves zone offsets one pixel at a time",
         editor.draft["zone_offset_x"], 1)


def _measuring_tests(h):
    h.section("3.1.11: measured click path report")
    snapshot = {"session": "Armed", "profile": "Loaded", "controller": "Connected",
                "capture": "Open", "fps": 60.0, "frames": 10, "errors": 0, "board": {}}
    summary = {"capture": (9, 2.0, 3.0), "detect": (9, 0.5, 0.8),
               "click": (12, 4.0, 9.0)}
    rows = {label: (value, tone) for label, value, tone in diagnostics.rows(snapshot, summary)}
    h.truthy("measured path exposes p50 and p95 with sample count",
             rows["Measured path"][0] == "p50 4.00 ms · p95 9.00 ms · n=12")
    h.truthy("measured path has a healthy tone under the target",
             rows["Measured path"][1] == "good")
    h.falsy("click stage is not duplicated in the per-stage list", "Click path" in rows)
    summary["click"] = (12, 4.0, 60.0)
    rows = {label: (value, tone) for label, value, tone in diagnostics.rows(snapshot, summary)}
    h.eq("slow measured tail is marked as a warning", rows["Measured path"][1], "warn")


def _session():
    folder = TemporaryDirectory()
    path = Path(folder.name) / "config.json"
    cfg = make_cfg(dry_run=False)
    cfg.path = str(path)
    cfg.data["hid_serial"] = "sealed"
    cfg.save()
    link = FakeLink(connected=True)
    capture = FakeCapture(present=False)
    panel = terminal.TerminalPanel(Console(), lambda: None,
                                   lambda: os.terminal_size((120, 32)), animate=False)
    tr = SimpleTrigger(cfg, link=link, capture=capture, hotkeys_mod=Hotkeys(),
                       panel=panel, console_key=lambda: "")
    messages = []
    tr._say = messages.append
    tr._warn = messages.append
    return folder, tr, link, capture, panel, messages, path


def _edit(tr, field, key="+"):
    _type(tr, "/настройки\r")
    tr._editor._jump(field)
    _type(tr, key + "\r")
    _type(tr, "\r")


def _live_tests(h):
    h.section("3.1.11: live settings without restarting the session")
    folder, tr, link, capture, panel, messages, path = _session()
    try:
        with patch("core.simple.wintimer.begin", return_value=False), \
                patch.object(tr._priority, "raise_for_trigger", return_value=True) as raise_priority, \
                patch.object(tr._priority, "restore", return_value=True) as restore_priority:
            h.truthy("armed fake board session starts", tr.setup())
            h.eq("setup raises priority while armed", raise_priority.call_count, 1)

            before = len(link.timing)
            _edit(tr, "delay_min_ms")
            h.eq("timing edit is saved", tr.cfg.get("delay_min_ms"), 2)
            h.check("timing is pushed to the armed board immediately",
                    len(link.timing) == before + 1 and link.timing[-1] == tr.cfg.timing())
            h.check("timing edit keeps the session armed without reload",
                    not tr._exit and not tr.settings_reload_requested and tr.armed)

            old_detector = tr.detector
            _edit(tr, "color_tolerance")
            h.check("tolerance edit rebuilds the detector live",
                    tr.detector is not old_detector and tr.detector.tol == tr.cfg.get("color_tolerance"))
            h.check("tolerance edit keeps the session running", not tr._exit and tr.armed)

            _edit(tr, "color", key="+")
            h.eq("colour edit replaces the detector target",
                 tuple(int(c) for c in tr.detector.color), tuple(tr.cfg.get("color")))

            _edit(tr, "zone_width")
            h.eq("zone edit updates the capture dimensions", tr.cfg.zone_px(simple=True), (8, 10))
            h.check("zone edit releases capture for the next tick",
                    tr.capture is None and tr._capture_retry_at is not None and not tr._exit)
            replacement = FakeCapture(present=False)
            with patch.object(tr, "_new_capture", return_value=replacement) as reopen:
                tr._retry_capture(tr.clock())
                h.check("capture reopens with the new zone",
                        tr.capture is replacement and reopen.call_count == 1)

            _edit(tr, "capture_fps")
            h.check("FPS edit takes effect live",
                    tr.cfg.get("capture_fps") == 75 and tr._capture_hz == 75
                    and getattr(panel, "_fps_cap", 75) == 75 and not tr._exit)

            _edit(tr, "ui_order")
            h.check("appearance edit applies without reload",
                    tr.cfg.get("ui_order") == "capture" and not tr._exit)

            tr._disarm("toggle")
            h.eq("disarm restores process priority", restore_priority.call_count, 1)
            tr._disarm("toggle")
            h.eq("restore still runs when the session is already disarmed",
                 restore_priority.call_count, 2)
            h.eq("appearance and timing were persisted", config.load(path).get("ui_order"), "capture")
            tr._apply_edits({"profile_name": "preset"})
            h.check("naming a preset applies in place without a restart",
                    not tr._exit and not tr.settings_reload_requested
                    and tr.cfg.get("profile_name") == "preset")
            from core.ui.editor import requires_reload
            h.falsy("a preset name alone never requires a reload",
                    requires_reload({"profile_name": "preset"}))
            h.falsy("live appearance, zone and timing edits need no reload",
                    requires_reload({"ui_theme": "ice", "delay_min_ms": 2,
                                     "zone_offset_x": 1}))
            h.truthy("a key binding edit still requires a reload",
                     requires_reload({"gate_button": "xbutton1"}))
            h.truthy("a reload-causing edit wins over a preset rename",
                     requires_reload({"profile_name": "preset", "toggle_key": "f10"}))
        tr.stop()
    finally:
        folder.cleanup()


def run(h):
    _priority_tests(h)
    _silence_tests(h)
    _zone_tests(h)
    _measuring_tests(h)
    _live_tests(h)
