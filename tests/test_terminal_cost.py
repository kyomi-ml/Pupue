"""In-memory rendering checks. Run this file with a source root to compare revisions."""
import hashlib
import json
import os
from pathlib import Path
from statistics import median
import sys
import time
from types import SimpleNamespace
import unicodedata
from unittest.mock import patch

if __name__ == "__main__":
    sys.path.insert(0, str(Path(sys.argv[1]).resolve()))

from core import terminal_panel as vt
from tests.test_terminal_panel import Console
from tests.test_vt_delta import _screen


def _rows():
    return [("Gate [G]", "xbutton2", "brand"), ("Session", "Monitoring", "good"),
            ("Controller", "Offline by request", "muted"), ("Capture", "fixture · display 1 · 5×5 · 60 fps", "good"),
            ("Last frame", "No match", "muted"), ("Frames", "6000 captured · 0 errors", None),
            ("Trigger", "off", "muted"), ("FPS · 30 с", "Мин. 59 · Сред. 59,9 · Макс. 60 FPS", "brand"),
            ("Profile", "Основной", None)]


_KEYS = ("[P] Pause", "[D] Diagnostics", "[/] Команды", "[H] Помощь", "[K] Кратко",
         "[S] Настройки", "[U] Профили", "[T] Stop colour check")


def run(h):
    h.section("Terminal: cached rows and Unicode fast paths")
    for text in ("abc", "  Ж  § «ячейка»   ", "a\tb\r\n", "a\x1b[34mblue\x1b[m", "A\u2066B\ud800",
                 "界e\u0301🙃", "─ │ ┌ ╮ ₀"):
        reference = "".join(" " if unicodedata.category(c) in ("Cc", "Cf", "Cs") else c
                            for c in vt._ESCAPES.sub("", text))
        h.eq("printable and untrusted text sanitized identically", vt._text(text), " ".join(reference.split()))
        for width in range(1, len(text) * 2 + 1):
            stop = next((i for i in range(len(text)) if sum(map(vt._cell, text[:i + 1])) > width), len(text))
            if vt._trim(text, width) != text[:stop]:
                raise AssertionError(f"cell width mismatch for {text!r} at width {width}")
    for offset in (32, 63, 64, 95, 96, 97, 159, 160, 161, 735):
        prefix = "\x1b[38;2;60;60;60m" + "ю" * offset + "\x1b[38;2;34;23;"
        a, b = prefix + "200mabc", prefix + "250mabc"
        h.eq("a colour change crossing a block boundary", _screen(a + vt._row_update(2, b, a)), _screen(b))
    panel = vt.TerminalPanel(Console(), lambda: None, lambda: os.terminal_size((120, 30)), animate=False)
    rows = _rows()
    panel.write_log("Repeated entry")
    with patch.object(panel, "_log_line", wraps=panel._log_line) as log:
        panel.render(rows, _KEYS, force=True)
        for i in range(140):
            rows[5] = ("Frames", f"{i} captured · 0 errors", None)
            panel.render(rows, _KEYS, force=True)
        h.eq("a moving counter does not evict unchanged logs", log.call_count, 1)
        panel.write_log("Repeated entry")
        panel.render(rows, _KEYS, force=True)
        h.eq("repeat updates the log", log.call_count, 2)
        h.truthy("new multiplier visible", "×2" in vt._ESCAPES.sub("", "".join(panel._last_frame)))
    for width in (72, 120, 98, 144):
        panel.write_log(f"Mixed width 界 {width} " * 7)
        warm = panel._frame(width, 32, rows, _KEYS)
        panel._static_paint.clear()
        h.eq("cache survives resize and scroll", warm, panel._frame(width, 32, rows, _KEYS))
    panel.close()


def _bench(hidden, animated, width):
    """Fixed status, changing count, FPS and log. Compare hash after normalizing version/time."""
    now = 0.0
    clock = SimpleNamespace(monotonic=lambda: now, strftime=lambda fmt: "12:34:56")
    with patch.object(vt, "time", clock), patch.object(vt, "__version__", "3.1.0"):
        stream = Console()
        panel = vt.TerminalPanel(stream, lambda: None, lambda: os.terminal_size((width, 30)),
                                 animate=animated, focus=lambda: not hidden)
        panel.configure(theme="aqua", speed="normal", shimmer=animated, eco=False, fps_cap=60)
        rows = _rows()
        for i in range(17):
            panel.write_log("Событие " + str(i))
        count = 1500
        step = 1 / (1 if hidden else 30 if animated else 5) + 1e-6
        for i in range(-60, count):
            if not i:
                start = time.perf_counter()
            now = (i + 60) * step
            if i % 50 == 0:
                panel.write_log("Новое сообщение " + str(i))
            rows[3] = ("Capture", f"fixture · display 1 · 5×5 · 58,{int(now) % 10} fps", "good")
            rows[5] = ("Frames", f"{6000 + int(now * 60)} captured · 0 errors", None)
            panel.set_history(tuple(57 + ((j + int(now)) % 30) / 10 for j in range(30)))
            panel.render(rows, _KEYS)
        duration = time.perf_counter() - start
        panel.close()
        return duration * 1e6 / count, hashlib.sha256(stream.getvalue().encode()).hexdigest()


if __name__ == "__main__":
    for name, args in (("visible", (False, False, 120)), ("hidden", (True, False, 120)),
                       ("narrow", (False, False, 77)), ("animated", (False, True, 120))):
        trials = [_bench(*args) for _ in range(3)]
        assert len({digest for _, digest in trials}) == 1
        print(json.dumps(dict(mode=name, us=round(median(t for t, _ in trials), 2), sha256=trials[0][1])))
