"""Console writer tests. No Windows input, screen or HID access."""
import os
from threading import Event, current_thread
from unittest.mock import Mock, patch

from core import terminal_panel as vt
from core.ui.async_panel import AsyncPanel
from tests.test_terminal_panel import Console


class SlowConsole(Console):
    def __init__(self):
        super().__init__()
        self.started, self.release = Event(), Event()
        self.writes = []
        self.timeout = False

    def write(self, text):
        if text not in (vt._ENTER, vt._LEAVE):
            self.writes.append((current_thread(), vt._ESCAPES.sub("", text)))
            if len(self.writes) == 1:
                self.started.set()
                if not self.release.wait(3):
                    self.timeout = True
        return super().write(text)


def run(h):
    h.section("Terminal: delayed writes, focus changes and shutdown")
    stream = SlowConsole()
    restore = Mock()
    sizes = [os.terminal_size((110, 22))]
    with patch.object(vt, "_prep_terminal", return_value=(restore, lambda: sizes[-1])):
        panel = vt.TerminalPanel.open(stream, threaded=True, animate=False)
    h.truthy("main console can use one dedicated writer", isinstance(panel, AsyncPanel))
    keys = ["[P] Pause"]
    try:
        panel.render([("Session", "Armed", "good")], keys, force=True)
        h.truthy("writer receives initial frame", stream.started.wait(2))
        panel.write_log("important message", "WARN")
        panel.configure(theme="ice", speed="normal", eco=False, shimmer=False)
        sizes.append(os.terminal_size((70, 18)))
        for n in range(100):
            panel.render([("Session", "Armed", "good"), ("Status", f"stale-{n}", None)],
                         keys, force=n == 0)
        rows = [["Session", "Paused", "warn"], ["Status", "latest", None]]
        keys[0] = "[P] Resume"
        panel.set_history(range(35))
        panel.render(rows, keys)
        rows[1][1] = keys[0] = "changed afterwards"
        h.falsy("submissions return while the writer is blocked", stream.timeout)
        h.eq("no second writer starts", len(stream.writes), 1)
    finally:
        stream.release.set()
        panel.close()
        panel.close()
    h.eq("only initial and latest states are painted", len(stream.writes), 2)
    last = stream.writes[-1][1]
    h.truthy("pause, controls and warnings survive coalescing",
             all(s in last for s in ("[P] Продолжить", "latest", "important message")))
    h.falsy("no stale frame or mutable row references",
            "stale-" in last or "changed afterwards" in last)
    h.truthy("frames rendered by writer only",
             all(thread is panel._thread for thread, text in stream.writes))
    h.eq("resize noticed by the writer", panel._panel._last_size, (70, 18))
    h.eq("latest history bounded", panel._panel._history, tuple(range(5, 35)))
    h.eq("no rendering error", panel.error, None)
    h.eq("original terminal restored only once", restore.call_count, 1)
    h.truthy("worker exits and the terminal is restored before handoff",
             panel.closed and not panel._thread.is_alive() and stream.getvalue().endswith(vt._LEAVE))
    h.falsy("no post-close frames", panel.render([], [], force=True))

    stream = Console()
    restore = Mock()
    real = vt.TerminalPanel(stream, restore, lambda: os.terminal_size((80, 25)))
    panel = AsyncPanel(real)
    with patch.object(real, "_frame", side_effect=ValueError("broken screen")):
        panel.render([("Session", "Paused", "warn")], keys, force=True)
        panel.close()
    h.eq("writer errors visible to caller without leaking content", panel.error, "ValueError")
    h.truthy("error closes worker without losing terminal state",
             panel.closed and restore.call_count == 1 and not panel.ready_to_render())

    # Backgrounding changes decorative work only. The first changed row is
    # still delivered without animating or redrawing unchanged text.
    stream = Console()
    size = lambda: os.terminal_size((124, 26))
    real = vt.TerminalPanel(stream, lambda: None, size, focus=lambda: False)
    first = real._opened_at
    data = [("Session", "Armed", "good"), ("Frames", "1 captured", None)]
    with patch.object(vt.time, "monotonic", return_value=first):
        real.render(data, ["[P] Pause"])
    with patch.object(vt.time, "monotonic", return_value=first + 0.26):
        h.falsy("no writes for an idle background", real.render(data, ["[P] Pause"]))
        data[-1] = ("Frames", "8 captured", None)
    with patch.object(vt.time, "monotonic", return_value=first + 0.52):
        h.truthy("changed background counters still update", real.render(data, ["[P] Pause"]))
    real.close()
