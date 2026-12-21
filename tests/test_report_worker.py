"""Delayed report I/O with an in-memory panel. No hardware, capture or user data."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event, current_thread
from unittest.mock import patch

from core import diagnostics
from core.runtime.health import _ReportJob
from core.runtime.journal import Session
from core.ui.async_panel import AsyncPanel
from tests.test_dashboard import _session
from tests.test_simple import make_cfg


def _fixture(root):
    tr = _session(make_cfg(dry_run=True))
    tr.panel = AsyncPanel(tr.panel)
    tr._recorder = Session(tr, root)
    tr._diag_on = tr.paused = True
    tr._draw(force=True)
    return tr


def _delayed(h, root):
    tr = _fixture(root)
    started, release, comparing, finish = (Event() for _ in range(4))
    seen = []

    def save(snapshot, summary, events):
        started.set()
        if not release.wait(5):
            raise TimeoutError
        seen.append((current_thread(), snapshot["frames"], snapshot["performance"]["cpu"]["total"]))
        return root / "report.txt"

    def compare():
        comparing.set()
        if not finish.wait(5):
            raise TimeoutError
        return [("Comparison", "Ready", None)]

    tr._recorder.performance.latest = dict(cpu={"total": 1.0}, render_max_ms=2, render_slow=0)
    tr._frames = 15
    try:
        with patch.object(diagnostics, "save_report", side_effect=save) as writer, \
                patch.object(diagnostics, "compare_recent_reports", side_effect=compare) as reader:
            tr._save_diagnostic_report()
            task = tr._report_job
            h.truthy("return while saving, with a durable non-daemon worker",
                     started.wait(2) and task.is_alive() and not task.daemon)
            tr._frames += 10
            tr._recorder.performance.latest["cpu"]["total"] = 2.0
            for _ in range(8):
                tr._save_diagnostic_report()
            h.eq("repeated R does not queue more work", writer.call_count, 1)
            tr._toggle_comparison()
            h.eq("B waits for the report pair before opening it", reader.call_count, 0)
            release.set()
            task.join(2)
            h.eq("save used only the original detached snapshot", seen, [(task, 15, 1.0)])
            tr._draw(force=True)
            h.truthy("paused panel receives the completion", "Saved report.txt" in tr._report_status)
            h.truthy("read now runs in the background", comparing.wait(2))
            second = tr._report_job
            tr._toggle_diag()
            h.eq("Escape dismisses a pending comparison", tr._comparison_rows, None)
            finish.set()
            second.join(2)
            tr._draw(force=True)
            h.eq("late read never opens a dismissed screen", tr._comparison_rows, None)
            h.eq("no idle reader or writer", tr._report_job, None)
            tr._toggle_comparison()
            if tr._report_job is not None:
                tr._report_job.join(2)
            tr._draw(force=True)
            h.eq("completed comparison displayed", tr._comparison_rows, [("Comparison", "Ready", None)])
    finally:
        release.set()
        finish.set()
        if tr._report_job is not None:
            tr._report_job.join(2)
        tr.panel.close()


def _errors(h, root):
    tr = _fixture(root)
    try:
        with patch.object(_ReportJob, "start", side_effect=RuntimeError("thread unavailable")):
            tr._save_diagnostic_report()
            h.eq("writer unavailable", tr._report_status, "Could not save report")
            h.eq("no stale worker", tr._report_job, None)
        with patch.object(diagnostics, "save_report", side_effect=OSError("private path")):
            tr._save_diagnostic_report()
            if tr._report_job is not None:
                tr._report_job.join(2)
            tr._draw(force=True)
            h.eq("report errors do not leak paths", tr._diag_rows[0][1], "Could not save report")
        with patch.object(diagnostics, "report_folder", return_value=root):
            tr._toggle_comparison()
            if tr._report_job is not None:
                tr._report_job.join(2)
            tr._draw(force=True)
            h.eq("helpful comparison error", tr._comparison_rows[0][1], "Save at least two reports with [R]")
    finally:
        tr.panel.close()


def _close_during_save(h, root):
    tr = _fixture(root)
    started, release = Event(), Event()
    real = diagnostics.save_report

    def save(*args):
        started.set()
        if not release.wait(5):
            raise TimeoutError
        return real(*args)

    with patch.object(diagnostics, "report_folder", return_value=root), \
            patch.object(diagnostics, "save_report", side_effect=save), \
            patch("core.diagnostics.image_info.bundled", return_value={}):
        try:
            tr._save_diagnostic_report()
            task = tr._report_job
            h.truthy("started before terminal close", started.wait(2))
        finally:
            tr.panel.close()
            release.set()
        task.join(3)
        h.falsy("last save finished", task.is_alive())
        txt = next(root.glob("pupue-*.txt"))
        h.truthy("paused TXT after close", "Paused" in txt.read_text(encoding="utf-8"))
        h.eq("JSON report after close", json.loads(txt.with_suffix(".json").read_bytes())["kind"],
             "pupue-diagnostics")


def run(h):
    h.section("Diagnostic reports: delayed I/O, failure and shutdown")
    with TemporaryDirectory() as folder:
        root = Path(folder)
        _delayed(h, root)
        _errors(h, root)
        _close_during_save(h, root)
