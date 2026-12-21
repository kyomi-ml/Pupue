"""Deterministic tests of optional workers and quiet terminals, no devices or real key reads."""
from pathlib import Path
import os
import subprocess
import sys
import time
from threading import Event, current_thread
from types import SimpleNamespace
from unittest.mock import Mock, patch

from core import console_input, screen
from core.runtime.performance import Performance
from tests.test_dashboard import _session
from tests.test_simple import make_cfg


def _memory(h):
    probe = """
import os,sys
from types import SimpleNamespace
from unittest.mock import patch
import pupue
from core import simple
assert 'numpy' not in sys.modules
def start(cfg):
    assert os.environ.get('OPENBLAS_NUM_THREADS') == expected
    return 17
with patch.object(simple,'run_simple',start):
    for env,expected in [({},'1'),({'OPENBLAS_NUM_THREADS':'3'},'3'),
                             ({'OMP_NUM_THREADS':'2'},None)]:
        with patch.dict(os.environ,env):
            initial=os.environ.copy()
            assert pupue.run_simple(SimpleNamespace())==17
            assert os.environ.copy()==initial
    with patch.object(simple,'run_simple',side_effect=RuntimeError()):
        try:
            pupue.run_simple(SimpleNamespace())
        except RuntimeError:
            assert 'OPENBLAS_NUM_THREADS' not in os.environ
"""
    env = {k:v for k,v in os.environ.items() if k not in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS", "GOTO_NUM_THREADS")}
    p = subprocess.run([sys.executable, "-B", "-c", probe], capture_output=True, timeout=15, env=env,
                       cwd=Path(__file__).resolve().parents[1])
    h.eq("pool hint for standard startup, environment restored on exceptions and overrides respected",
         (p.returncode, p.stderr[-300:]), (0, b""))


def _console(h):
    kernel = SimpleNamespace(WaitForSingleObject=Mock(return_value=258), GetConsoleWindow=Mock(return_value=1),
                             PeekConsoleInputW=Mock(return_value=False), ReadConsoleInputW=Mock())
    reader = console_input._WindowsConsole(33, kernel, Mock())
    h.eq("empty console", reader(), "")
    h.eq("wait is strictly nonblocking", kernel.WaitForSingleObject.call_args.args, (33, 0))
    h.eq("no host message on empty polls", kernel.PeekConsoleInputW.call_count, 0)
    for result in (0xffffffff, 0):
        kernel.WaitForSingleObject.return_value = result
        h.eq("normal peek if signaled or unsupported", reader(), "")
    h.eq("normal peek retained", kernel.PeekConsoleInputW.call_count, 2)
    h.eq("no speculative reads", kernel.ReadConsoleInputW.call_count, 0)


def _observe(h):
    old, new, stale = ((1,),), ((2,),), ((3,),)
    with (patch.object(screen, "_display_layout", return_value=old) as layout,
          patch.object(screen, "_sleep_offset_ms", return_value=0) as offset):
        watcher = screen.CaptureEnvironment()
        begin, resume = Event(), Event()
        caller = current_thread()
        def slow():
            if current_thread() is caller:
                return new
            begin.set()
            resume.wait(2)
            return stale

        layout.side_effect = slow
        with watcher.monitor():
            probe = watcher._probe
            try:
                h.eq("ordinary monitor polling returns before slow Win32 call", watcher.poll(0), None)
                h.truthy("query dispatched", begin.wait(1))
                offset.return_value = 1000
                h.eq("sleep notification remains immediate", watcher.poll(.2), "resume")
                h.truthy("sleep stays latched", watcher.resume_pending())
                watcher.acknowledge_resume()
            finally:
                resume.set()
            deadline = time.monotonic() + 1
            while probe.latest is None and time.monotonic() < deadline:
                time.sleep(.001)
            h.truthy("stale query completed", probe.latest)
            h.eq("stale query ignored after resume", watcher.poll(.3), None)
            h.eq("fresh baseline retained", watcher._layout, new)
            layout.side_effect = None
            layout.return_value = old
            h.eq("another query starts", watcher.poll(.8), None)
            deadline = time.monotonic() + 1
            change = None
            while change is None and time.monotonic() < deadline:
                change = watcher.poll(.9)
                time.sleep(.001)
            h.eq("fresh display change is reported", change, "display")
            h.eq("event only once", watcher.poll(1), None)
        h.falsy("no surviving worker", probe.thread.is_alive())
        h.eq("observer detached", watcher._probe, None)
        with patch.object(screen.threading.Thread,"start",side_effect=RuntimeError):
            layout.return_value = new
            with watcher.monitor():
                h.eq("resource exhaustion fallback retains display monitoring", watcher.poll(2), "display")


def _charts(h):
    tr = _session(make_cfg(dry_run=True, ui_resources=False))
    try:
        p = Performance()
        tr._recorder = SimpleNamespace(performance=p)
        p._native = SimpleNamespace(read=lambda: ({}, {}), system_cpu=None)
        for i in range(35):
            p._native.system_cpu = i
            p._resources(i * 5)
        h.eq("bounded aggregate CPU chart", p.cpu_history, tuple(range(5, 35)))
        with patch.object(tr.panel,"cpu_history",return_value=(83,)) as detailed:
            chart = tr._detail_rows("performance")
            h.eq("no extra PDH subscription for CPU alone", detailed.call_count, 0)
            h.eq("aggregate CPU displayed", dict((k,v) for k,v,_ in chart)["CPU · система"].samples, p.cpu_history)
            tr._resources_on = True
            tr._detail_rows("performance")
            h.eq("explicit resources retain detailed counters", detailed.call_count, 1)
    finally:
        tr.panel.close()


def run(h):
    h.section("process memory, idle console and nonblocking layout checks")
    _memory(h)
    _console(h)
    _observe(h)
    _charts(h)
