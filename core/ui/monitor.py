"""Full-screen terminal monitor. All text is measured in console cells."""
from functools import lru_cache
from itertools import zip_longest

from ..runtime.pacing import CAPTURE_HZ
from ..terminal_panel import (_AFTERIMAGE, _DEFAULT_BG, _ESCAPES, _NORMAL, _SUBCELLS,
                              _cell, _clip, _footer_lines, _paint, _paint_hotkeys, _striped, _text)
from . import ru
from .instruments import _tile


_LOGO = (
    "###  #  # ###  #  # ####",
    "#  # #  # #  # #  # #   ",
    "###  #  # ###  #  # ### ",
    "#    #  # #    #  # #   ",
    "#     ##  #     ##  ####",
)


def _intro(panel, now, width, room):
    """Draw into unused log space only. Never cover an event or delay startup."""
    if (now is None or not panel._intro or room < len(_LOGO) or width < 2 * len(_LOGO[0])
            or panel._title_started_at is None):
        return []
    elapsed = (now - panel._title_started_at) * panel._speed
    if not 0 <= elapsed < 0.88:
        return []
    fade = min(1.0, (0.88 - elapsed) / 0.30)
    front = elapsed * 70
    left = " " * max(0, (width - 2 * len(_LOGO[0])) // 2)
    tiles = []
    for column in range(len(_LOGO[0])):
        alpha = min(1.0, max(0.0, (front - column) / 5))
        flash = max(0.0, 1.0 - abs(front - column - 5) / 7)
        color = tuple(int(c + (255 - c) * flash) for c in panel._accent)
        tiles.append(_tile(color, alpha * fade * 0.9) if alpha * fade > 0.01 else _DEFAULT_BG)
    return [left + "".join((tiles[i] if mark == "#" else _DEFAULT_BG) + "  "
                           for i, mark in enumerate(row)) + _DEFAULT_BG for row in _LOGO]


@lru_cache(maxsize=128)
def _width(text):
    return sum(map(_cell, _ESCAPES.sub("", text)))


def _between(first, last, width):
    return first + " " * max(1, width - _width(first) - _width(last)) + last


def _meter(history, accent, gap, cap=CAPTURE_HZ):
    """Use background colour cells, which do not need a block glyph in the font."""
    return _meter_tiles(tuple(history)[-30:], tuple(accent), 59 if gap >= 59 else 35 if gap >= 35 else 30, cap)


@lru_cache(maxsize=8)
def _meter_tiles(history, accent, gap, cap):
    tint = (26, 30, 37) if max(accent)-min(accent)<32 else (21, 36, 38)
    track = "\x1b[48;2;%d;%d;%dm " % tint
    tiles = [track] * (30 - len(history))
    for sample in history:
        fraction = min(1.0, max(0.0, sample / cap))
        brightness = 0.22 + 0.78 * fraction ** 3
        r, g, b = (round(channel * brightness) for channel in accent)
        tiles.append(f"\x1b[48;2;{r};{g};{b}m ")
    if gap >= 59:
        return (_DEFAULT_BG + " ").join(tiles) + _DEFAULT_BG
    if gap < 35:
        return "".join(tiles) + _DEFAULT_BG
    return (_DEFAULT_BG + " ").join("".join(tiles[i:i + 5]) for i in range(0, 30, 5)) + _DEFAULT_BG


def _aligned(groups, width):
    sizes = [max(map(_width, col)) for col in zip_longest(*groups, fillvalue="")]
    free = width - sum(sizes)
    if len(sizes) > 1 and free >= 2 * (len(sizes) - 1):
        gap = min(9, free // (len(sizes) - 1))
        return ["".join(text + " " * (size - _width(text) + gap)
                        for text, size in zip(group, sizes)).rstrip() for group in groups]


@lru_cache(maxsize=32)
def _footer(shortcuts, width):
    # Keep navigation together, with mode switches underneath.
    groups = [[], []]
    for shortcut in shortcuts:
        key = shortcut.split(" ", 1)[0]
        groups[key in ("[T]", "[F]", "[U]", "[S]")].append(ru.shortcut(shortcut))
    if all(groups):
        aligned = _aligned(groups, width)
        if aligned:
            return aligned
    for gap in (5, 4, 3, 2):
        lines = [row for group in groups for row in _footer_lines(group, width, " " * gap)]
        if len(lines) <= 2:
            return lines
    actions = [ru.shortcut(shortcut) for shortcut in shortcuts]
    wrapped = _footer_lines(actions, width, "  ")
    # Balance the last row without using any extra log space.
    if len(wrapped) > 2:
        count = (len(actions) + len(wrapped) - 1) // len(wrapped)
        grid = [actions[i:i + count] for i in range(0, len(actions), count)]
        return _aligned(grid, width) or wrapped
    return wrapped


def monitor(panel, width, height, rows, shortcuts, phase, motion_now):
    gate = next((name for name, *_ in rows if name in ("Gate", "Gate [G]")), None)
    data = {name: (_text(value), tone) for name, value, tone in rows}
    essential = {gate, "Session", "Controller", "Capture", "Last frame", "Frames",
                 "Trigger", "Profile", "FPS · 30 с"}
    if not gate or not essential <= data.keys():
        return None
    extras = [name for name, *_ in rows if name not in essential]
    pad = "   " if panel._density == "air" and width >= 104 else (
        "  " if width >= 84 and panel._density != "tight" else " ")
    span = width - 2 * len(pad)
    wide = span >= 94
    footer = _footer(tuple(shortcuts), span)
    # The compact arrangement keeps the two headings and all readings. Spend
    # spare rows on frames and spacing only after reserving the shortcuts and log.
    required = (11 if wide else 15) + len(extras) + len(footer)
    inline_limit = not wide and height == required - 1
    if inline_limit:
        required -= 1
    if height < required:
        return None
    spare = height - required
    framed = wide or spare >= 4
    if framed and not wide:
        spare -= 2
    airy = panel._density != "tight"
    rail, box = panel._palette[3], panel._box
    stripes = panel._animate and (not panel._eco or panel._focused)
    offset = -int(phase * len(panel._palette[0])) if stripes else 0
    lines = []

    def paint(text):
        lines.append(pad + panel._stationary(text, offset + len(lines) * _SUBCELLS))

    def item(name, cells, caption=None):
        value, tone = data[name]
        title = caption or ru.title(name)
        if name != "Profile" and name != "Ресурсы ПК":
            value = ru.value(value)
        indent = {"air": 15, "tight": 11}.get(panel._density, 13)
        label_width = max(min(indent, max(12, cells - 31)), _width(title) + 2)
        if name == "Controller" and _width(value) > cells - label_width:
            value = value.replace("прошивка ", "ПО ").replace("протокол ", "прот. ")
            if _width(value) > cells - label_width:
                value = value.replace(" · прот. ", " / П").replace(" · ПО ", "  ПО ")
        value = _clip(value, max(0, cells - label_width), panel._ellipsis)
        if name == "Frames":
            value = panel._frame_counter(value, motion_now)
        text, _, key = title.partition(" [")
        caption = _AFTERIMAGE[3] + text + _NORMAL
        if key:
            caption += " " + _paint_hotkeys("[" + key)
        return caption + " " * (label_width - _width(title)) + _paint(value, tone)

    value, tone = data["Session"]
    state = panel._dot + "  Сеанс · " + ru.value(value)
    title = panel._title(span, None, motion_now)
    available = span - _width(title) - 2
    if _width(state) > available:
        state = panel._dot + " " + ru.value(value)
    status = _clip(state, available, panel._ellipsis)
    paint(_between(title, _paint(status, tone), span))
    if airy and spare >= 4:
        lines.append("")

    capture, tone = data["Capture"]
    left, sep, speed = capture.rpartition(" · ")
    if sep and speed.endswith(" fps"):
        data["Capture"] = left, tone
        rate = ru.value(speed)
    else:
        rate = ""
    cap = panel._fps_cap
    data["limit"] = (f"{cap} FPS · {1000 / cap:.2f} мс".replace(".", ","), None)
    setup = [gate, "Controller", "Trigger", "Profile"]
    if rows[0][0] == "Controller":
        setup[:2] = reversed(setup[:2])
    acquisition = ["Capture", "Last frame", "Frames", "limit"]
    if inline_limit:
        acquisition.pop()
        rate = f"Лимит {cap} FPS" + ("  ·  " + rate if rate else "")
    groups = [("УПРАВЛЕНИЕ", setup), ("ЗАХВАТ", acquisition)]
    if rows[0][0] == "Capture":
        groups.reverse()

    def section(label, names, size, column, row):
        cells = size - 4
        header = panel._section(size, label, rate if label == "ЗАХВАТ" else "", framed=framed)
        result = [header]
        edge = rail + box["v"] if framed else " "
        fill = panel._card_fill if framed else ""
        clear = _DEFAULT_BG if fill else ""
        for index, name in enumerate(names, 1):
            content = item(name, cells, captions.get(name))
            if name in ("Profile", "limit"):
                content = panel._transition(content, motion_now, cells)
            pos = offset + (row + index + column + 2) * _SUBCELLS
            # The counter normally changes on every draw. Avoid evicting
            # static labels and log rows to remember one-use digit strings.
            line = (_striped(content, pos, panel._palette) if name == "Frames"
                    else panel._stationary(content, pos))
            result.append(fill + edge + " " + line + " " * (cells + 1 - _width(content)) + edge + clear)
        if framed:
            result.append(fill + rail + box["bl"] + box["h"] * (size - 2) + box["br"] + clear)
        return result

    captions = {"Capture": "Источник", "limit": "Лимит"}
    if wide:
        left_width = (span - 2) // 2
        right_width = span - 2 - left_width
        first = section(*groups[0], left_width, 0, len(lines))
        second = section(*groups[1], right_width, left_width + 2, len(lines))
        lines.extend(pad + a + "  " + b for a, b in zip(first, second))
    else:
        for label, names in groups:
            lines.extend(pad + line for line in section(label, names, span, 0, len(lines)))
    for label in extras:
        paint(item(label, span))
    if airy and spare >= 6:
        lines.append("")
    label = "FPS · 30 с"
    description = data[label][0]
    # The meter is a stationary layer. Use empty cells before the first sample.
    gap = span - _width(label) - _width(description) - 4
    if gap >= 30:
        tiles = _meter(panel._history, panel._accent, gap, cap)
        start = offset + len(lines) * _SUBCELLS
        end = start + (span - _width(description)) * _SUBCELLS
        lines.append(pad + _between(panel._stationary(label, start) + "  " + tiles,
                                    panel._stationary(description, end), span))
    else:
        paint(_between(label, _clip(description, span - _width(label) - 1, panel._ellipsis), span))
    if airy and spare >= 5:
        lines.append("")
    lines.append(pad + panel._section(span, "Журнал"))
    space = height - len(lines) - len(footer) - 1
    recent = list(panel._lines)[-space:]
    for i, (stamp, level, message, at) in enumerate(recent):
        age = None
        if motion_now is not None and i == len(recent) - 1 and level == "INFO":
            age = motion_now - at
        if age is not None or (panel._animate and panel._focused):
            paint(panel._log_line(stamp, level, message, span, age))
        else:
            # Reuse the complete clipped row. Width and position can change
            # when the terminal resizes or a new message scrolls the log.
            pos = offset + len(lines) * _SUBCELLS
            key = ("log", stamp, level, message, span, pos)
            line = panel._static_paint.get(key)
            if line is None:
                line = _striped(panel._log_line(stamp, level, message, span), pos, panel._palette)
                panel._remember_paint(key, line)
            lines.append(pad + line)
    if not recent and space:
        paint(" Ожидание событий")
    if not any(level in ("WARN", "ERROR") for _, level, *_ in recent):
        room = height - len(lines) - len(footer) - 1
        logo = _intro(panel, motion_now, span, room)
        if logo:
            lines.extend([""] * ((room - len(logo)) // 2))
            lines.extend(pad + row for row in logo)
    lines.extend([""] * (height - len(lines) - len(footer) - 1))
    lines.append(pad + panel._section(span, "Клавиши"))
    for row in footer:
        lines.append(pad + panel._actions(row, offset + len(lines) * _SUBCELLS))
    return lines
