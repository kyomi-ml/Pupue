"""Replay deterministic one-second samples without real devices or user profiles."""

from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

from core.runtime import journal
from core.runtime.health import ConnectionHealth


def _session(folder, duration, change, *, initial=0, failed=False):
    tick = 0
    clock = lambda: tick
    tr = SimpleNamespace(clock=clock, _health=ConnectionHealth(), link=None, _board_stats={},
                         _phase="capture", paused=False, dry_run=True, error=False, _frames=0,
                         _errors=initial, _loop_stalls=0, _reopens=0, _gap_count=0,
                         _longest_gap_ms=0, _switches=0)
    session = journal.Session(tr, folder)
    writes = []
    save = session.save

    def observe(status, failure=None):
        save(status, failure)
        writes.append((tick, journal.read(session.file)))

    def wait(seconds):
        nonlocal tick
        if seconds != 1 or tick >= duration:
            return True
        tick += 1
        tr._frames += 30
        change(tr, tick)
        return False

    # Run the real writer in the virtual clock and finish it before __exit__.
    with (patch.object(journal, "time", SimpleNamespace(monotonic=clock)),
          patch.object(session.stop, "wait", wait), patch.object(session, "save", observe),
          patch.object(session, "_index", lambda: None)):
        with session:
            session.thread.join(timeout=5)
            if session.thread.is_alive():
                raise AssertionError("Session writer did not finish")
            tr._frames += 1
            tr.error = failed
    if session.error:
        raise AssertionError("Session recording failed")
    return writes


def run(h):
    h.section("session journal: coalesce frequent incidents without losing samples")
    with TemporaryDirectory() as root:
        folder = Path(root)
        normal = _session(folder, 33, lambda tr, tick: None)
        h.eq("regular checkpoints and final save", [t for t, _ in normal], [0, 15, 30, 33])
        h.eq("healthy exit", normal[-1][1]["status"], "ok")

        def noisy(tr, tick):
            tr._gap_count += 5
            tr._errors += 1
            tr._longest_gap_ms = 100 + tick
            if tick == 6:
                tr._loop_stalls += 1

        writes = _session(folder, 48, noisy)
        h.eq("a burst never reschedules the checkpoint", [t for t, _ in writes],
             [0, 1, 16, 31, 46, 48])
        h.eq("first incident saved immediately", writes[1][1]["incident"]["errors"], 1)
        h.eq("stall retained at the next checkpoint", writes[2][1]["samples"][6]["stalls"], 1)
        final = writes[-1][1]
        h.eq("shutdown commits changes since the last checkpoint",
             (final["status"], final["incident"]["gaps"], final["samples"][-1]["frames"]),
             ("warning", 240, 1441))
        h.eq("one sample per second plus start and exit", len(final["samples"]), 50)
        h.eq("replay includes every error", sum(event["changes"].get("errors", 0)
                                                 for event in journal.replay(final)), 48)

        def intermittent(tr, tick):
            if tick in (2, 3, 21):
                tr._errors += 1

        writes = _session(folder, 23, intermittent, failed=True)
        h.eq("isolated incidents still flush immediately", [t for t, _ in writes], [0, 2, 17, 21, 23])
        h.eq("fault status bypasses throttling", (writes[-1][1]["status"], writes[-1][1]["failure"]),
             ("fault", "runtime"))
        writes = _session(folder, 95, noisy, initial=1)
        h.eq("initial fault is already durable", writes[0][1]["incident"]["errors"], 1)
        h.eq("continuous faults stay bounded", [t for t, _ in writes], [0, 15, 30, 45, 60, 75, 90, 95])
        h.eq("history remains bounded", len(writes[-1][1]["samples"]), 90)
