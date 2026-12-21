"""Console dashboard checks through in-memory streams and fake Windows calls."""

import ctypes
import io
import os
from types import SimpleNamespace
from unittest.mock import Mock, patch

from core import __version__, terminal_panel as terminal
from core.ui.resources import ResourceMonitor, _busiest, _zone


class Console(io.StringIO):
    encoding = "utf-8"

    def isatty(self):
        return True


def run(h):
    _resource_checks(h)
    _visual_checks(h)
    status = (("Session", "Armed", "good"), ("Capture", "Display 2 · 10×10", None),
              ("Controller", "Connected", "good"))
    keys = ("Exit Ctrl+Alt+Q", "Disarm Ctrl+Shift+X", "Panic Ctrl+Alt+Backspace")
    h.section("terminal: fallback and restoration")
    redirected = io.StringIO()
    h.eq("redirected output never opens a dashboard", terminal.TerminalPanel.open(redirected),
         None)
    h.eq("fallback emits no escape characters", redirected.getvalue(), "")
    with patch.object(terminal, "_prep_terminal", return_value=None):
        h.eq("a TTY without VT support uses plain output", terminal.TerminalPanel.open(Console()),
             None)

    stream = Console()
    restore = Mock()
    size = Mock(return_value=os.terminal_size((80, 18)))
    with patch.object(terminal, "_prep_terminal", return_value=(restore, size)):
        panel = terminal.TerminalPanel.open(stream, animate=False)
    h.truthy("VT mode enters the alternate screen and hides the cursor",
             stream.getvalue().startswith("\x1b[?1049h\x1b[?25l"))

    h.section("terminal: status, bounded logs, updates and resize")
    for i in range(175):
        panel.write_log(f"message {i}")
    panel.write_log("valid \x1b[31mred\x1b[0m\x1b]0;injected-title\x07 \x9b2Jtext\x08",
                    "WARNING")
    with patch.object(terminal.time, "monotonic", return_value=5.0):
        h.truthy("first frame was drawn", panel.render(status, keys))
        h.falsy("consecutive updates in the same interval are throttled", panel.render(status, keys))
    lines = stream.getvalue()
    plain = terminal._ESCAPES.sub("", lines)
    h.check("dashboard identifies the version and shows status/keys",
            all(item in plain for item in (f"Pupue  v{__version__}", "Сеанс",
                                           "Display 2 · 10×10", "Exit Ctrl+Alt+Q")))
    h.check("dashboard renders the log border and removes terminal commands from log data",
            "Журнал" in lines and "valid red text" in lines and "injected-title" not in lines
            and "\x07" not in lines and "\x08" not in lines and "\x9b" not in lines)
    h.eq("the recent log has a fixed limit", len(panel._lines), 150)
    with patch.object(terminal.time, "monotonic", return_value=6.0):
        h.falsy("an unchanged frame avoids writing", panel.render(status, keys))
    size.return_value = os.terminal_size((25, 16))
    with patch.object(terminal.time, "monotonic", return_value=7.0):
        h.truthy("a smaller terminal redraws even with the same status", panel.render(status, keys))
    prior = len(stream.getvalue())
    changed = (("Session", "Paused", "warn"), *status[1:])
    with patch.object(terminal.time, "monotonic", return_value=7.3):
        h.truthy("a status change is written", panel.render(changed, keys))
    update = stream.getvalue()[prior:]
    h.check("a status change rewrites its row only",
            "\x1b[2;1H" in update and "Пауза" in update and "\x1b[1;1H" not in update)
    prior = len(stream.getvalue())
    with patch.object(terminal.time, "monotonic", return_value=7.6):
        h.truthy("opening a shorter panel is written", panel.render(status, (), heading="Diagnostics"))
    tail = stream.getvalue()[prior:]
    h.check("switching to a shorter panel clears the leftover rows",
            tail.endswith(f"\x1b[{len(panel._last_frame) + 1};1H\x1b[J"))
    narrow = panel._frame(24, 16, status, keys)
    h.check("every narrow display row fits and the exit instructions stay visible",
            len(narrow) <= 16 and
            all(sum(map(terminal._cell, terminal._ESCAPES.sub("", row))) <= 24 for row in narrow)
            and any("Exit Ctrl+Alt+Q" in terminal._ESCAPES.sub("", row) for row in narrow))
    h.eq("keys stay with their labels when each group fits",
         terminal._footer_lines(keys, 35), list(keys))
    tiny = panel._frame(2, 4, status, keys)
    h.check("tiny consoles avoid writing beyond their column or row count",
            len(tiny) <= 4 and
            all(sum(map(terminal._cell, terminal._ESCAPES.sub("", row))) <= 2 for row in tiny))
    with_gate = (("Gate [G]", "xbutton2", "brand"), *status)
    normal_gate = [terminal._ESCAPES.sub("", row)
                   for row in panel._frame(70, 18, with_gate, keys)]
    h.eq("the gate and its key sit immediately beneath the title",
         normal_gate[1], "● Кнопка [G] М5 · вперёд")
    h.check("the gate sits above the remaining status and log",
            normal_gate[3].startswith("● Сеанс") and
            any("Журнал" in row for row in normal_gate[4:]))
    short_gate = [terminal._ESCAPES.sub("", row)
                  for row in panel._frame(18, 2, with_gate, keys)]
    h.eq("a two-row viewport still shows the gate and shortcut",
         short_gate[1:], ["Кнопка [G] М5"])
    narrow_gate = [terminal._ESCAPES.sub("", row)
                   for row in panel._frame(12, 3, with_gate, keys)]
    h.eq("a very narrow viewport keeps the full gate hint and key on successive rows",
         narrow_gate[1:], ["Кнопка [G]", "М5"])
    size.return_value = os.terminal_size((80, 18))
    with patch.object(terminal, "_prep_terminal", return_value=(Mock(), size)):
        animated = terminal.TerminalPanel.open(Console(), animate=True)
    with patch.object(terminal.time, "monotonic", return_value=animated._opened_at):
        animated.render(status, keys, force=True)
        first = animated._last_frame
    with patch.object(terminal.time, "monotonic", return_value=animated._opened_at + 0.012):
        h.falsy("the animated panel also caps writes", animated.render(status, keys))
    with patch.object(terminal.time, "monotonic", return_value=animated._opened_at + 0.06):
        h.truthy("the colours change at a fraction of a column of travel", animated.render(status, keys))
        h.check("the stripe edges blend between columns", first[0] != animated._last_frame[0])
    second_phase = animated._opened_at + 0.5 / terminal._SHIMMER_SPEED
    with patch.object(terminal.time, "monotonic", return_value=second_phase):
        animated.render(status, keys, force=True)
        second = animated._last_frame
    first_text = [terminal._ESCAPES.sub("", row) for row in first]
    second_text = [terminal._ESCAPES.sub("", row) for row in second]
    white, turquoise = "\x1b[38;2;255;255;255m", "\x1b[38;2;64;224;208m"
    h.check("the same line contains both moving stripes in every frame",
            first_text[1:] == second_text[1:] and f"Pupue  v{__version__}" in first_text[0]
            and first[0] != second[0]
            and all(white in title and turquoise in title for title in (first[0], second[0])))
    h.check("the title keeps its identity while the decorative Monitor suffix settles",
            "Мониторинг" not in first_text[0] and second_text[0].endswith("Мониторинг"))
    diagnostic = panel._frame(40, 4, status * 4, ["[D] Back", "[R] Save report"], heading="Diagnostics")
    h.check("a short diagnostics screen preserves both actions",
            "Диагностика" in terminal._ESCAPES.sub("", diagnostic[0])
            and "[R] Сохранить отчёт" in terminal._ESCAPES.sub("", diagnostic[-1]))
    h.check("the viewport clears using the native terminal background",
            "\x1b[49m\x1b[2J" in animated._stream.getvalue()
            and "\x1b[48;2;0;0;0m" not in animated._stream.getvalue())
    h.check("key caps stand out by weight within the shared foreground colour",
            "\x1b[1m[P]\x1b[22m" in terminal._paint_hotkeys("[P] Pause", "muted"))
    animated.close()
    panel.close()
    panel.close()
    h.check("close resets style, restores the cursor and switches to the main buffer",
            stream.getvalue().endswith("\x1b[0m\x1b[?25h\x1b[?1049l"))
    h.eq("cleanup is idempotent and restores terminal mode once", restore.call_count, 1)

    class BrokenConsole(Console):
        def write(self, text):
            raise OSError("test stream failure")

    broken = BrokenConsole()
    restore = Mock()
    with patch.object(terminal, "_prep_terminal", return_value=(restore, size)):
        h.eq("failed initial drawing falls back without leaving alternate mode",
             terminal.TerminalPanel.open(broken), None)
    h.eq("failed initial drawing still restores terminal mode", restore.call_count, 1)

    h.section("terminal: focus-aware animation")
    focus = Mock(return_value=False)
    adaptive = terminal.TerminalPanel(Console(), Mock(), size, focus=focus)
    began = adaptive._opened_at
    with patch.object(terminal.time, "monotonic", return_value=began):
        h.truthy("the background dashboard paints its first frame", adaptive.render(status, keys))
        h.eq("the background animation interval is 250 ms", adaptive.refresh_interval, 0.25)
    with patch.object(terminal.time, "monotonic", return_value=began + 0.06):
        h.falsy("background animation skips the next foreground frame", adaptive.render(status, keys))
        h.eq("the foreground check is cached", focus.call_count, 1)
    focus.return_value = True
    with patch.object(terminal.time, "monotonic", return_value=began + 0.11):
        h.truthy("returning focus renders before the prior background deadline", adaptive.render(status, keys))
        h.eq("the active animation interval returns to 30 Hz", adaptive.refresh_interval, 1 / 30)
    focus.reset_mock()
    static = terminal.TerminalPanel(Console(), Mock(), size, animate=False, focus=focus)
    h.eq("static rendering retains its fixed interval", static.refresh_interval, 0.2)
    h.falsy("static rendering does not probe focus", focus.called)
    adaptive.close()
    static.close()

    _motion_checks(h, size)
    _frame_pacing(h, size)

    if os.name == "nt":
        import msvcrt

        h.section("terminal: native Windows viewport")
        flags = []

        def get_mode(_handle, result):
            result._obj.value = 0x0002
            return True

        def set_mode(_handle, value):
            flags.append(value)
            return True

        def get_screen(_handle, result):
            buffer = result._obj
            buffer.size.x, buffer.size.y = 120, 300
            buffer.window.Left, buffer.window.Top = 10, 4
            buffer.window.Right, buffer.window.Bottom = 47, 21
            return True

        kernel = SimpleNamespace(GetConsoleMode=get_mode, SetConsoleMode=set_mode,
                                 GetConsoleScreenBufferInfo=get_screen)
        with patch.object(ctypes, "WinDLL", return_value=kernel), patch.object(
                msvcrt, "get_osfhandle", return_value=123), patch.object(
                Console, "fileno", return_value=77):
            panel = terminal.TerminalPanel.open(Console())
        h.eq("native sizing uses visible coordinates and counts both edges",
             panel._size(), os.terminal_size((38, 18)))
        panel.close()
        h.eq("native VT flags preserve existing output flags and restore the original mode",
             flags, [0x0007, 0x0002])


def _resource_checks(h):
    h.section("terminal: optional telemetry, themes and economy")
    engine = "luid_0x0_0x1_phys_0_eng_0_engtype_3D"
    h.eq("sum processes on the same GPU engine only",
         _busiest([("pid_11_" + engine, 40), ("pid_22_" + engine, 32),
                   ("pid_11_" + engine.replace("eng_0", "eng_1"), 50)]), 72)
    h.eq("missing GPU counters are unavailable", _busiest([]), None)
    h.eq("thermal zones expressed in Kelvin", round(_zone([("zone", 307)])), 34)
    h.eq("out-of-range temperature is omitted", _zone([("zone", 0)]), None)
    monitor = ResourceMonitor()
    monitor._latest = float("-inf"), "stale"
    monitor._worker = Mock()
    h.falsy("stale data never displayed", "stale" in monitor.status())
    monitor.close()
    panel = terminal.TerminalPanel(Console(), lambda: None, lambda: os.terminal_size((80, 18)),
                                   focus=lambda: False)
    panel.configure(theme="violet", speed="fast", eco=True)
    h.eq("economy limits background render to 1 Hz", panel.refresh_interval, 1)
    h.truthy("no sampler while the console is in background",
             "в фоне" in panel.resource_status() and panel._resources is None)
    h.eq("stationary stripes in background", panel._phase(panel._opened_at + 1), 0.0)
    panel._focused = True
    h.truthy("faster stripe speed takes effect", panel._phase(panel._opened_at + 1) > terminal._SHIMMER_SPEED)
    h.truthy("accent is scoped to the current panel",
             "195;155;255" in "".join(panel._frame(80, 15, [], [], phase=0)) and
             "195;155;255" not in "".join(terminal._BAND_COLORS))
    panel._resources = Mock()
    panel.close()
    h.eq("closing the panel stops the sampler", panel._resources.close.call_count, 1)


def _visual_checks(h):
    h.section("terminal: appearance, transitions and compact log")
    panel = terminal.TerminalPanel(Console(), Mock(), lambda: os.terminal_size((122, 32)))
    begin = panel._opened_at
    with patch.object(terminal.time, "monotonic", return_value=begin):
        for _ in range(24):
            panel.write_log("Repeated message")
    h.truthy("consecutive repeats use one row and keep the original animation deadline",
             len(panel._lines) == 1 and panel._lines[-1][2] == "×24  Repeated message"
             and panel._lines[-1][-1] == begin)
    panel.write_log("Repeated message", "WARN")
    panel.write_log("Repeated message")
    h.eq("log grouping cannot hide changes of severity", len(panel._lines), 3)
    panel.configure(theme="aqua", speed="normal", eco=False, color="#000000",
                    stripe_width="wide", glow="bright", motion="strong")
    h.truthy("dark accents remain legible on a black terminal", min(panel._accent) >= 110)
    h.eq("wide band sampled at sub-cell resolution", len(panel._palette[0]), 26 * terminal._SUBCELLS)
    panel.configure(theme="aqua", speed="normal", eco=False, color="#40E0D0", stripe_width="narrow")
    h.eq("narrow bands accept an exact custom accent", panel._accent, (64, 224, 208))
    panel._lines.clear()
    rows = [("Gate", "xbutton2", "brand"), ("Session", "Monitoring", "good"),
            ("Controller", "Connected", "good"), ("Capture", "mss", None),
            ("Last frame", "No match", None), ("Frames", "12 captured", None),
            ("Trigger", "on", None), ("Profile", "Профиль", None),
            ("FPS · 30 с", "Ожидание", "brand")]
    with patch.object(terminal.time, "monotonic", return_value=begin):
        panel.render(rows, ["[P] Pause"], force=True)
    with patch.object(terminal.time, "monotonic", return_value=begin + 0.3):
        panel.render(rows, ["[P] Pause"], force=True)
    colored = lambda: sum("\x1b[48;2;" in row for row in panel._last_frame)
    h.falsy("intro respects the native background between tiles",
            any("\x1b[48;2;0;0;0m" in row for row in panel._last_frame))
    h.truthy("brief logo shares the log area without hiding pause", colored() == 6 and
             "[P] Пауза" in terminal._ESCAPES.sub("", panel._last_frame[-1]))
    with patch.object(terminal.time, "monotonic", return_value=begin + 0.31):
        panel.write_log("Предупреждение", "WARN")
        panel.render(rows, ["[P] Pause"], force=True)
    h.truthy("an alert takes priority over the logo", colored() == 1 and
             "Предупреждение" in terminal._ESCAPES.sub("", "".join(panel._last_frame)))
    with patch.object(terminal.time, "monotonic", return_value=begin + 0.36):
        panel.render(rows[1:4], ["[P] Pause"], heading="Diagnostics", force=True)
    h.truthy("page switches start a non-blocking transition with immediately readable status",
             panel._transition_at is not None and
             "Наблюдение" in terminal._ESCAPES.sub("", panel._last_frame[1]))
    with patch.object(terminal.time, "monotonic", return_value=begin + 0.38):
        panel.render([("Session", "Paused", "warn")], ["[P] Resume"], heading="Diagnostics", force=True)
    h.truthy("pause instantly cancels a page transition",
             panel._transition_at is None and "[P] Продолжить" in terminal._ESCAPES.sub("", panel._last_frame[-1]))
    panel.close()


def _motion_checks(h, size):
    h.section("terminal: text arrival and frame-count motion")
    panel = terminal.TerminalPanel(Console(), Mock(), size)
    began = panel._opened_at + 1.0
    keys = ["[P] Pause"]

    def paint_at(elapsed, frames, capture=None):
        rows = [("Session", "Monitoring", "good"),
                ("Frames", f"{frames} captured · 0 errors", None)]
        with patch.object(terminal.time, "monotonic", return_value=began + elapsed):
            if capture:
                panel.write_log(*capture)
            panel.render(rows, keys, force=True)
        return [terminal._ESCAPES.sub("", line) for line in panel._last_frame]

    initial = paint_at(0, 19, ("Display reconnected", "INFO"))
    h.check("new log text starts to resolve while status and pause are already usable",
            any("[P] Пауза" in line for line in initial)
            and any("Наблюдение" in line for line in initial)
            and not any("Display reconnected" in line for line in initial))
    paint_at(0.055, 22)
    rising = paint_at(0.080, 24)
    following = paint_at(0.115, 27)
    h.check("outgoing digits rise and incoming digits enter low within the counter cells",
            any("¹⁹ проверено" in line for line in rising)
            and any("₂₇ проверено" in line for line in following))
    h.falsy("afterimage styling stays inside the renderer",
            any(sequence in panel._stream.getvalue() for sequence in terminal._AFTERIMAGE))
    settled = paint_at(0.22, 107, ("Controller blocked", "WARN"))
    h.check("newer frame samples do not starve the roll and warnings remain immediate",
            any("107 проверено" in line for line in settled)
            and any("Controller blocked" in line for line in settled)
            and any("Display reconnected" in line for line in settled))
    after = paint_at(0.285, 114)
    h.check("fast counters get a readable steady interval between rolls",
            any("114 проверено" in line for line in after))
    paint_at(0.45, 122)
    rising = paint_at(0.48, 122)
    h.check("an increment preserves unchanged high-order digits", any("1¹⁴ проверено" in line for line in rising))
    reset = paint_at(0.51, 0)
    h.check("a counter reset settles immediately at zero", any("0 проверено" in line for line in reset))
    panel.close()


def _frame_pacing(h, size):
    h.section("terminal: one frame deadline and stable decorative layers")
    panel = terminal.TerminalPanel(Console(), Mock(), size)
    start = panel._opened_at
    keys = ["[P] Pause"]
    starting = [("Session", "Starting", "muted"), ("Frames", "0 captured · 0 errors", None)]
    active = [("Session", "Monitoring", "good"), ("Frames", "8 captured · 0 errors", None)]
    with patch.object(terminal.time, "monotonic", return_value=start):
        panel.render(starting, keys)
        h.falsy("a blocking startup does not consume the title transition", panel._title_started_at is not None)
    with patch.object(terminal.time, "monotonic", return_value=start + 0.51):
        h.truthy("late rendering does not start a second external timer", panel.ready_to_render())
        panel.render(active, keys)
        h.eq("title entrance starts when dashboard is ready", panel._title_started_at, start + 0.51)
        h.falsy("the shared deadline is no longer ready immediately after rendering", panel.ready_to_render())
        rails = tuple(row for row in panel._last_frame if row.startswith(terminal._RAIL_COLOR))
    with patch.object(terminal.time, "monotonic", return_value=start + 0.528):
        h.falsy("active panel skips the old 60 Hz deadline", panel.ready_to_render())
    with patch.object(terminal.time, "monotonic", return_value=start + 0.535):
        h.truthy("a 10 ms late paint retains the original phase for the next frame", panel.ready_to_render())
        panel.render(active, keys)
    with patch.object(terminal.time, "monotonic", return_value=start + 0.554):
        panel.render(active, keys)
        h.check("decorative rails stay fixed while surrounding text animates", bool(rails)
                and rails == tuple(row for row in panel._last_frame if row.startswith(terminal._RAIL_COLOR)))
    paused = [("Session", "Paused", "warn"), ("Frames", "10 captured · 0 errors", None)]
    with patch.object(terminal.time, "monotonic", return_value=start + 0.556):
        panel.render(paused, ["[P] Resume"], force=True)
    plain = [terminal._ESCAPES.sub("", line) for line in panel._last_frame]
    h.check("a forced pause shows both the new action and exact count immediately",
            any("Пауза" in row for row in plain) and any("[P] Продолжить" in row for row in plain)
            and any("10 проверено" in row for row in plain))
    panel.close()
