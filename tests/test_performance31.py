"""Local time-series and terminal checks. No devices or input hooks."""
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

from core import diagnostics
from core.runtime import journal
from core.runtime.performance import _growth, _cpu, rows
from core.ui.async_panel import AsyncPanel
from tests.test_dashboard import _session, _type, _plain
from tests.test_simple import make_cfg
from tests.test_terminal_panel import terminal, Console


def run(h):
    h.section("process counters, frame history and local reports")
    old = (0, 1, {("main", 2, 1): 0.1, ("panel", 3, 2): 0.2})
    new = {("main", 2, 1): 0.5, ("panel", 13, 2): 1.0}
    h.eq("new thread reusing a TID is never counted twice", _cpu(old, 5, 1.5, new),
         {"total": 10., "main": 8., "other": 2.})
    h.eq("no CPU guess before second sample", _cpu(None, 0, 1, new), {})
    h.eq("no division on identical clocks", _cpu(old, 0, 1, new), {})
    growth = [(i * 5, {"handles": i}) for i in range(25)]
    h.eq("five rising medians", _growth(growth, "handles", 16), 20)
    h.eq("missing counters", _growth(growth, "private_bytes", 16), None)
    h.eq("too short to warn", _growth(growth[:-1], "handles", 16), None)
    h.eq("one increase is not sustained", _growth([(i * 5, {"n": 40 * (i > 12)})
                                                    for i in range(25)], "n", 16), None)

    with TemporaryDirectory() as folder:
        tr = _session(make_cfg(dry_run=True, capture_fps=60), (100, 25))
        session = tr._recorder = journal.Session(tr, Path(folder))
        perf = session.performance
        perf._native = Mock()
        perf._native.read.return_value = (dict(private_bytes=1024**2, working_set_bytes=850000, handles=123), {})
        tr._phase = "console"
        tr._last_tick = 10
        with patch.object(tr, "clock", side_effect=[10.9, 11.2, 11.2, 11.2, 11.2, 11.2]), \
                patch.object(tr, "_watch_stop") as stop, patch.object(tr, "_record"):
            stop.wait.side_effect = [False, False, False, True]
            tr._watch_loop()
        h.eq("one notification per stall", tr._loop_stalls, 1)
        h.eq("phase of the blocked call", tr._last_stall, dict(phase="console", ms=1200))
        h.eq("watcher targets one second", round(stop.wait.call_args_list[1].args[0], 2), 0.1)
        for i in range(32):
            for n in range(1, 61):
                tr._interval_count += 1
                tr._measurements.observe("frame_gap", n)
            perf.sample(tr, float(i))
        h.eq("history bounded by 30 active samples", perf.charts, ((57,) * 30, (60,) * 30))
        h.eq("native sampling at most every five seconds", perf._native.read.call_count, 7)
        h.truthy("stalled phase mapped to label", "ввод терминала" in str(rows(perf.latest)))
        for command in ("процесс", "load", "графики", "charts"):
            _type(tr, "/" + command + "\r")
            process = command in ("процесс", "load")
            h.eq("command " + command, tr._palette_menu.detail, "load" if process else "performance")
            h.falsy("pause unaffected " + command, tr.paused)
            if not process:
                _type(tr, "]" * 7)
            h.truthy("rows present " + command, ("Дескрипторы" if process else "P99") in _plain(tr))
            _type(tr, "\x1b\x1b")
        session.snapshot()
        session.save("ok")
        h.eq("performance in bounded journal", journal.read(session.file)["performance"], perf.latest)
        with patch("core.diagnostics.report_folder", return_value=Path(folder)):
            diagnostics.save_report(tr._diagnostic_snapshot(tr.clock()), tr._measurements.summary(include_p99=True))
        exported = json.loads(next(Path(folder).glob("pupue-*.json")).read_bytes())
        h.eq("JSON report includes local counters", exported["performance"], perf.latest)
        h.truthy("TXT includes process summary",
                 "Дескрипторы" in next(Path(folder).glob("pupue-*.txt")).read_text(encoding="utf-8"))
        tr._capture_hz = 30
        tr._interval_count += 1
        perf.sample(tr, 32)
        h.eq("history drops mixed period after limit change", perf.charts, ((), ()))
        tr.paused = True
        tr._interval_count += 1
        perf.sample(tr, 33)
        h.eq("pause adds no samples", perf.charts, ((), ()))
        tr.panel.close()

    for animate in (False, True):
        panel = terminal.TerminalPanel(Console(), lambda: None, lambda: os.terminal_size((80, 25)),
                                       animate=animate, focus=lambda: False)
        writer = AsyncPanel(panel)
        writer.render([("Test", "123", None)], (), force=True)
        writer.close()
        h.eq(f"background rate, animation={animate}", writer.refresh_interval, 1.0)
        h.falsy(f"clean exit, animation={animate}", writer.error)
        h.eq(f"idle clock cleared, animation={animate}", writer.render_started, None)
        h.truthy(f"render timer, animation={animate}", writer.max_render_ms > 0)
