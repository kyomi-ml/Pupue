"""Verify incremental VT updates using a single-row, in-memory terminal."""
import os
import re
from unittest.mock import patch

from core import terminal_panel as vt
from tests.test_terminal_panel import Console

_TOKENS = re.compile(r"\x1b\[[\d;]*[HmK]|.")


def _screen(stream):
    """Model the SGR subset used by the dashboard, including background tiles."""
    cells = {}
    col = 1
    weight = fg = bg = None
    for token in _TOKENS.findall(stream):
        if not token.startswith("\x1b"):
            cells[col] = (token, weight, fg, bg)
            col += 1
        elif token.endswith("H"):
            col = int(token[2:-1].split(";")[1])
        elif token.endswith("K"):
            cells = {key: value for key, value in cells.items() if key < col}
        elif token == "\x1b[0m":
            weight = fg = bg = None
        elif token == vt._DEFAULT_BG:
            bg = None
        elif token.startswith("\x1b[48;"):
            bg = token
        elif token.startswith("\x1b[38;"):
            fg = token
        elif token in (vt._NORMAL, vt._DIM, "\x1b[1m"):
            weight = None if token == vt._NORMAL else token
        else:
            raise AssertionError("unknown VT attribute")
    return cells


def _spans(h):
    h.section("Terminal: style-safe cell updates")
    fg = "\x1b[38;2;24;180;157m"
    bg = "\x1b[48;2;21;36;38m"
    prefix = fg + "\x1b[1m" + "Управление" + " " * 34 + bg
    suffix = " проверено " + vt._DEFAULT_BG + vt._NORMAL + " " * 39 + fg + "│"
    for first, last in (
        ("0005", "0018"),
        ("999", "1000"),
        ("117711", "2"),
        ("", "Пауза"),
        ("Ответ", ""),
        ("59" + vt._NORMAL + "А", "60" + vt._NORMAL + "В"),
        (vt._NORMAL + "7", vt._DIM + "7"),
        (fg + "●", fg.replace("180", "181") + "●"),
        (bg + " ", bg.replace("36", "39") + " "),
        ("A" + fg + "B", fg + "AB"),
    ):
        old = prefix + first + suffix
        new = prefix + last + suffix
        delta = vt._row_update(2, new, old)
        h.eq("patch reproduces complete cells and SGR", _screen(old + delta), _screen(new))
        h.truthy("delta fits full-row budget",
                 len(delta.encode()) <= len(vt._row_update(2, new).encode()))
    old = prefix + "1701" + suffix
    change = vt._row_update(2, prefix + "1702" + suffix, old)
    h.truthy("one digit inherits accent, tile and bold weight",
             "170" not in change and "проверено" not in change and "\x1b[K" not in change
             and fg in change and bg in change and "\x1b[1m" in change)
    h.truthy("shorter lines erase stale tails",
             vt._row_update(2, prefix + "8", old).endswith("\x1b[K"))
    for symbol in ("界", "е\u0301", "👍🏽", "🧑‍💻", "\x1b[3m"):
        old = prefix + symbol + "0" + suffix
        new = prefix + symbol + "1" + suffix
        h.eq("complex text stays on the whole-row path",
             vt._row_update(2, new, old), vt._row_update(2, new))


def _render(h):
    stream = Console()
    size = [120, 30]
    panel = vt.TerminalPanel(stream, lambda: None, lambda: os.terminal_size(size), animate=False)
    panel.set_history([60] * 30)
    rows = [("Gate [G]", "xbutton2", "brand"), ("Session", "Armed", "good"),
            ("Controller", "Connected · FW 6 · protocol 5", "good"),
            ("Capture", "mss · display 1 · 5×5 · 60 fps", "good"),
            ("Last frame", "No match", "muted"), ("Trigger", "on", "good"),
            ("FPS · 30 с", "Мин. 59 · Сред. 59,9 · Макс. 60 FPS", "brand"),
            ("Profile", "Основной", None)]
    keys = ["[P] Pause", "[D] Diagnostics", "[F] Firmware wizard"]

    def draw(n, *, force=False):
        at = stream.tell()
        status = rows + [("Frames", f"{n} captured · 0 errors", None)]
        with patch.object(vt.time, "monotonic", return_value=n):
            panel.render(status, keys, force=force)
        return stream.getvalue()[at:]

    draw(7100)
    previous = panel._last_frame
    delta = draw(7101)
    whole = "".join(vt._row_update(i, b) for i, (a, b) in enumerate(
        zip(previous, panel._last_frame), 1) if a != b)
    h.truthy("counter refresh costs less than half the prior bytes",
             0 < len(delta.encode()) < len(whole.encode()) / 2)
    size[0] = 115
    h.truthy("resize repaints full view and clears old edges", "\x1b[2J" in draw(7102))
    h.truthy("forced redraw still includes all controls", "[P]" in vt._ESCAPES.sub("", draw(7103, force=True)))
    original = panel._section(60, "Журнал")
    h.truthy("decorations reused", original is panel._section(60, "Журнал"))
    panel.configure(theme="violet", speed="normal", eco=False)
    h.falsy("theme invalidates paint cache", panel._static_paint)
    h.truthy("new theme takes effect immediately", panel._section(60, "Журнал") != original)
    for n in range(250):
        panel._stationary(f"Измерение {n}", 0)
    h.truthy("static cache remains bounded", len(panel._static_paint) <= 96)
    panel.close()
    h.falsy("no session text retained on close", panel._static_paint)


def run(h):
    _spans(h)
    _render(h)
