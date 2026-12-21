"""Replay session counters with a virtual clock. No live capture, input or devices."""
import json
from contextlib import redirect_stdout
import io
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

from core.runtime.trend import Trend, valid
from core.runtime import journal
from core import diagnostics
from tests.test_dashboard import _session, _type, _plain
from tests.test_simple import make_cfg


class _Recording:
    def __init__(self):
        self.trend = Trend()
        self.tr = SimpleNamespace(_intervals=[0] * 2001, _capture_hz=60, trigger_on=True,
                                  _slow_counts=dict(capture=0, detector=0, before_capture=0,
                                                    between_ticks=0))
        self.perf = dict(cpu={"total": 2}, memory={"private_bytes": 251 * 1024**2, "handles": 200},
                         render_slow=0, system_cpu=5)
        self.point = dict(ms=0, frames=0, paused=False, gaps=0, stalls=0, gap_ms=0, errors=0)
        self.trend.observe(self.point.copy(), self.tr, self.perf)

    def step(self, bins=((167, 60),), *, paused=False, enabled=True, slow=0, final=False):
        self.tr.trigger_on = enabled
        self.point["ms"] += 1000
        self.point["paused"] = paused
        self.perf["render_slow"] += slow
        if enabled and not paused:
            for index, n in bins:
                self.tr._intervals[index] += n
                self.point["frames"] += n
                self.point["gap_ms"] = max(self.point["gap_ms"], round(index / 10))
                if index > 1000:
                    self.point["gaps"] += n
                    self.tr._slow_counts["capture"] += n
        self.trend.observe(self.point.copy(), self.tr, self.perf, final=final)


def _windows(h):
    record = _Recording()
    for i in range(60):
        record.step(((167, 56), (200, 3), (350, 1)), slow=int(i == 23))
    for _ in range(60):
        record.step(((170, 60),))
    first, second = record.trend.points[:2]
    h.eq("endpoints use session time", (first["start_s"], first["end_s"], second["end_s"]), (0, 60, 120))
    h.eq("one minute of active capture", (first["active_s"], first["limit"], first["fps"]), (60, 60, 60))
    h.eq("nearest rank percentiles in ms", (first["p95_ms"], first["p99_ms"]), (20, 35))
    h.eq("previous histogram excluded", (second["p95_ms"], second["p99_ms"]), (17, 17))
    h.eq("slow writes counted once", (first["render_slow"], second["render_slow"]), (1, 0))
    h.eq("process and system counters",
         (first["cpu"], first["system_cpu"], first["private_mib"], first["handles"]), (2, 5, 251, 200))
    h.eq("sampling leaves producer histogram intact", sum(record.tr._intervals), 7200)
    record.step(((167, 59), (1200, 1)), final=True)
    last = record.trend.points[-1]
    h.eq("exit includes the partial interval and its incident",
         (last["start_s"], last["end_s"], last["gaps"]), (120, 121, 1))


def _activity(h):
    record = _Recording()
    for i in range(60):
        record.step(paused=10 <= i < 20, enabled=not 30 <= i < 40)
    first = record.trend.points[0]
    h.between("paused and disabled time excluded at sample boundaries", first["active_s"], 38, 40)
    h.eq("inactive seconds do not lower active rate", first["fps"], 60)
    for _ in range(60):
        record.step(paused=True)
    idle = record.trend.points[1]
    h.eq("idle minute does not invent a rate or reuse old delays",
         (idle["active_s"], idle["fps"], idle["p95_ms"], idle["p99_ms"]), (0, None, None, None))
    for i in range(60):
        if i == 30:
            record.tr._capture_hz = 30
        record.step(((333, 30),) if i >= 30 else ((167, 60),))
    mixed = record.trend.points[2]
    h.eq("different limits are not compared as one rate", (mixed["limit"], mixed["fps"]), (0, None))
    for _ in range(60):
        record.step(((333, 30),))
    pure = record.trend.points[3]
    h.eq("new steady rate available again", (pure["limit"], pure["fps"]), (30, 30))


def _long_session(h):
    record = _Recording()
    duration = 4 * 3600 + 17
    largest = 0
    for second in range(1, duration + 1):
        # A quarter of each four-minute block has a different distribution.
        index = 220 if (second - 1) % 240 < 60 else 167
        bins = ((index, 59), (1200, 1)) if second % 67 == 0 else ((index, 60),)
        record.step(bins, slow=int(second % 97 == 0), final=second == duration)
        if second % 60 == 0:
            largest = max(largest, len(record.trend.points))
    points = record.trend.points
    h.check("bounded over four simulated hours", max(largest, len(points)) <= 65)
    h.eq("time range preserved", (points[0]["start_s"], points[-1]["end_s"]), (0, duration))
    h.truthy("no holes or overlaps", all(a["end_s"] == b["start_s"] for a, b in zip(points, points[1:])))
    h.eq("active seconds conserved", sum(row["active_s"] for row in points), duration)
    h.eq("gap counts conserved", sum(row["gaps"] for row in points), duration // 67)
    h.eq("panel delays conserved", sum(row["render_slow"] for row in points), duration // 97)
    h.eq("merged percentiles use combined samples", (points[0]["p95_ms"], points[0]["p99_ms"]), (22, 22))
    h.truthy("each summary retains the rate", all(row["fps"] == 60 for row in points))
    encoded = json.dumps(points, allow_nan=False, separators=(",", ":"))
    h.check("trend leaves room for 90 full samples in a 64 KiB journal", len(encoded) < 36 * 1024)


def _persist(h):
    with TemporaryDirectory() as folder:
        root = Path(folder)
        tr = _session(make_cfg(dry_run=True, capture_fps=60), (120, 35))
        tr.clock = lambda: now
        now = 0
        rec = tr._recorder = journal.Session(tr, root)
        rec.snapshot()
        for now in range(1, 63 * 60 + 13):
            tr._frames += 60
            tr._intervals[166] += 60
            tr._interval_count += 60
            memory = 200 + now // 60
            rec.performance.latest = dict(memory=dict(private_bytes=memory * 2**20, working_set_bytes=50 * 2**20, handles=123),
                                          render_max_ms=5, render_slow=0, cpu={"total": 3.1}, system_cpu=54)
            if now == 333:
                tr._gap_count += 1
                tr._longest_gap_ms = 680
                tr._slow_counts["between_ticks"] += 1
            rec.snapshot(final=now == 63 * 60 + 12)
        rec.save("ok")
        h.eq("bounded checkpoint even with a full replay", len(rec.samples), 90)
        h.truthy("whole recording still fits", rec.file.stat().st_size <= 65536)
        saved = journal.read(rec.file)
        points = saved["trend"]
        h.truthy("valid compact numeric dataset", valid(points))
        h.eq("full minutes and final partial interval", len(points), 64)
        h.eq("early event survives end of short replay",
             (sum(p["gaps"] for p in points), max(p["peak_ms"] for p in points)), (1, 680))
        h.eq("no counts duplicated across snapshots", sum(p["between_ticks"] for p in points), 1)
        h.eq("memory sampled over time", (points[0]["private_mib"], points[-1]["private_mib"]), (201, 263))
        with redirect_stdout(io.StringIO()) as buf:
            code = journal.show(str(rec.file))
        h.eq("offline replay succeeds", code, 0)
        h.eq("offline replay carries the trend", json.loads(buf.getvalue())["trend"], points)
        rec.previous = [(rec.file, saved)]
        h.truthy("last session shows early events",
                 "680" in str(journal.panel_rows(tr, "replay")))
        _type(tr, "/load\r")
        h.truthy("process page shows long history", "Первый замер" in _plain(tr))
        _type(tr, "\x1b\x1b")
        with patch("core.diagnostics.report_folder", return_value=root):
            output = diagnostics.save_report(tr._diagnostic_snapshot(now), {})
        structured = output.with_suffix(".json")
        h.eq("saved report full trend round trip", json.loads(structured.read_bytes())["trend"], points)
        h.truthy("local report has a readable table", "Динамика сеанса" in output.read_text("utf-8"))
        h.truthy("largest reports readable", all(f.stat().st_size <= 65536 for f in (output, structured)))
        for file in (output, structured):
            diagnostics._read_report(file)
        for bad in ([dict(points[0], fps="unsafe")], [dict(points[0], unknown=18)],
                    [dict(points[0], cpu=float("inf"))], [points[0]] * 66, [points[0], points[0]]):
            h.falsy("reject invalid optional fields", valid(bad))
        saved["trend"] = [dict(points[0], private_text="invalid")]
        rec.file.write_text(json.dumps(saved), encoding="utf-8")
        h.falsy("malformed history never reaches the terminal", "trend" in journal.read(rec.file))
        del saved["trend"]
        rec.file.write_text(json.dumps(saved), encoding="utf-8")
        h.eq("legacy session remains readable", journal.read(rec.file), saved)
        tr.panel.close()


def run(h):
    h.section("bounded long-session summaries")
    _windows(h)
    _activity(h)
    _long_session(h)
    _persist(h)
