"""Exercise the actual VT frame, including layouts that use colour cells for history."""
import os
from unittest.mock import patch

from core import terminal_panel as vt
from core.ui.monitor import _meter
from tests.test_dashboard import _plain, _session
from tests.test_simple import make_cfg


def run(h):
    h.section("2.5.1: responsive console monitor")
    tr = _session(make_cfg(), (122, 32))
    panel = tr.panel
    tr.capture.name = "mss"
    tr.capture.box = (0, 0, 5, 5)
    tr._frames = 8630
    tr._last_present = False
    tr._colour_fps = 29.6
    tr._fps_history.extend([28, 29, 27, 29.45, 28.7] * 6)
    tr._controller_status = lambda now: ("Connected · FW 6 · protocol 5", "good")
    tr._session_status = lambda now: ("Paused", "warn") if tr.paused else ("Armed", "good")
    for message in ("simple trigger: gate=xbutton2 mode=hold board_click=on noise=on ttl=300ms",
                    "hold xbutton2 to trigger", "colour gone (ratio 0.00)"):
        panel.write_log(message)
    tr._draw(force=True)
    view = _plain(tr)
    h.truthy("two balanced groups with current rate and explicit limit",
             all(label in view for label in ("УПРАВЛЕНИЕ", "ЗАХВАТ", "Источник", "29,6 FPS", "60 FPS",
                                             "М5 · вперёд", "Мин. 27", "Сред. 28,4", "Макс. 29 FPS")))
    h.falsy("no unavailable block glyphs or raw setup keys",
            any(c in view for c in "▁▂▃▄▅▆▇█�") or "xbutton" in view or "board_click" in view)
    last = view.splitlines()[-2:]
    h.truthy("key hints aligned", last[0].index("[D]") == last[1].index("[U]"))
    h.truthy("opening menu and firmware hints intact", "[F]" in last[1] and "[/]" in last[0])
    h.eq("newest sample rightmost", len(panel._history), 30)
    for w, height in ((122, 32), (99, 20), (80, 25), (57, 18)):
        panel._size = lambda: os.terminal_size((w, height))
        tr._draw(force=True)
        frame = panel._last_frame
        plain = _plain(tr)
        h.truthy(f"sections and current readings fit {w}x{height}", all(word in plain for word in (
            "УПРАВЛЕНИЕ", "ЗАХВАТ", "Журнал", "Клавиши", "29,6 FPS", "Лимит", "60 FPS",
            "Цвет не найден", "[G]", "[P] Пауза", "[D]", "[F]")))
        h.eq(f"panel fills but does not scroll {w}x{height}", len(frame), height)
        h.truthy(f"full rows stay within {w} columns", all(
            sum(map(vt._cell, line)) < w for line in plain.splitlines()))
        h.falsy("no global black or internal animation markers", any(
            "\x1b[48;2;0;0;0m" in row or "\x1b[2:" in row for row in frame))
        h.truthy("only meter tiles paint cells and each restores background", all(
            "\x1b[48;" not in row or ("FPS" in vt._ESCAPES.sub("", row)
                                      and row.rfind(vt._DEFAULT_BG) > row.rfind("\x1b[48;"))
            for row in frame))
        if w >= 80:
            edges = [sum(map(vt._cell, row.rstrip())) for row in plain.splitlines()
                     if row.strip().startswith(("╭", "│", "╰"))]
            h.truthy("all frame edges align", len(edges) >= 6 and len(set(edges)) == 1)
    panel._size = lambda: os.terminal_size((122, 32))
    for gap, expected in ((30, 30), (35, 35), (59, 59)):
        strip = _meter([22.5, 30.0], (64, 224, 208), gap)
        h.eq("meter width " + str(gap), len(vt._ESCAPES.sub("", strip)), expected)
        h.truthy("meter restores terminal background", strip.endswith(vt._DEFAULT_BG))
    for label in ("capture", "controller", "status"):
        tr.cfg.data["ui_order"] = label
        tr._draw(force=True)
        layout = _plain(tr)
        if label == "capture":
            h.truthy("custom order places capture on left", layout.index("ЗАХВАТ") < layout.index("УПРАВЛЕНИЕ"))
        else:
            h.eq("custom order in control group", layout.index("Плата") < layout.index("Кнопка"), label == "controller")
    tr.cfg.data["profile_name"] = "界" * 25 + "\x1b[2J"
    tr._resources_on = True
    tr._dashboard_note = "Контрольная проверка"
    with patch.object(panel, "resource_status", return_value="CPU 10% · GPU 40% · RAM 52%"):
        for w, height in ((48, 15), (64, 16), (66, 22), (80, 25), (96, 20), (100, 25), (121, 30), (170, 55)):
            panel._size = lambda: os.terminal_size((w, height))
            tr._draw(force=True)
            plain = _plain(tr)
            h.truthy(f"size respected at {w}x{height}", len(panel._last_frame) <= height and all(
                sum(map(vt._cell, vt._ESCAPES.sub("", row))) < w for row in panel._last_frame))
            h.truthy("retains pause and diagnostics", "[P] Пауза" in plain and "[D]" in plain)
            if w >= 80:
                h.truthy("live hardware and notification rows", "CPU 10%" in plain and "Контрольная проверка" in plain)
        tr.paused = True
        tr._draw(force=True)
        paused = _plain(tr)
        h.truthy("paused state replaces live frame rate", "[P] Продолжить" in paused and "29,6 FPS" not in paused)
    panel.close()
