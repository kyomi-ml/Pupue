"""A small VT dashboard for the console entry point."""

import os
import re
import sys
import textwrap
import time
import unicodedata
from collections import deque
from functools import lru_cache

from . import __version__
from .config import DEFAULT_CAPTURE_FPS
from .ui import ru
from .ui.instruments import MouseView, Series


_DEFAULT_BG = "\x1b[49m"
_ENTER = "\x1b[?1049h\x1b[?25l" + _DEFAULT_BG + "\x1b[2J"
_LEAVE = "\x1b[0m\x1b[?25h\x1b[?1049l"
_LEVELS = {"INFO": None, "DEBUG": "muted", "WARN": "warn", "ERROR": "error"}
_WHITE = (255, 255, 255)
_SILVER = (214, 224, 238)
_TURQUOISE = (64, 224, 208)
_ACCENT = {"aqua": _TURQUOISE, "ice": (115, 192, 255), "mint": (92, 238, 165),
           "violet": (195, 155, 255), "mono": (159, 169, 180), "silver": _SILVER}
_SHIMMER_SPEED = 0.22
_BAND_WIDTH = 18
_SUBCELLS = 16
_STRIPE_HZ = 30
_FOREGROUND_INTERVAL = 1 / _STRIPE_HZ
_BACKGROUND_INTERVAL = 0.25
_STATIC_INTERVAL = 0.2
_FOCUS_CHECK_INTERVAL = 0.1
_TEXT_ENTRANCE = _STATIC_INTERVAL
_COUNTER_ROLL = 0.15
_COUNTER_REST = 0.125
_DIM = "\x1b[2m"
_NORMAL = "\x1b[22m"
_PAINT_CODES = re.compile(r"(\x1b\[(?:1|2(?::[0-5])?|22|49|48;2(?:;\d{1,3}){3})m)")
_AFTERIMAGE = tuple(f"\x1b[2:{index}m" for index in range(6))
_FRAME_COUNT = re.compile(r"[0-9]+(?= (?:captured|frames|проверено|кадров)\b)")
_DIGIT_RISE = str.maketrans("0123456789", "⁰¹²³⁴⁵⁶⁷⁸⁹")
_DIGIT_ENTER = str.maketrans("0123456789", "₀₁₂₃₄₅₆₇₈₉")
_ROLL_GLYPHS = "A4Q2N5X7K9"

_ESCAPES = re.compile(
    r"(?:\x1b\[|\x9b)[0-?]*[ -/]*[@-~]"
    r"|(?:\x1b\]|\x9d)[^\x07\x1b\x9c]*(?:\x07|\x1b\\|\x9c|$)"
    r"|(?:\x1b[PX^_]|[\x90\x98\x9e\x9f])[^\x1b\x9c]*(?:\x1b\\|\x9c|$)"
    r"|\x1b[ -/]*[0-~]"
)
_UNICODE_BORDER = ("┌", "─", "┐", "│", "└", "┘")
_ASCII_BORDER = ("+", "-", "+", "|", "+", "+")
_UNICODE_BOX = {"tl": "╭", "tr": "╮", "bl": "╰", "br": "╯", "h": "─", "v": "│"}
_ASCII_BOX = {"tl": "+", "tr": "+", "bl": "+", "br": "+", "h": "-", "v": "|"}
_HOTKEY = re.compile(r"(\[[^\]\s]{1,12}\])")
_SGR = re.compile(r"\x1b\[(?:1|2|22|49|[34]8;2(?:;\d{1,3}){3})m")
_RESET = "\x1b[0m"
# Partial edits are deliberately limited to the panel's unambiguous single-cell
# alphabet. Combining sequences, CJK, emoji and unusual attributes get a full row.
_COMPLEX_ROW = re.compile(r"[^\x20-\x7e\u0400-\u045f·«»×…‒–—→←↑↓›◆●╭╮╰╯─│┌┐└┘⁰¹²³⁴⁵⁶⁷⁸⁹₀-₉]")


def _row_update(row, line, old=None):
    """Reconstruct the style at a changed span without repainting its neighbours."""
    full = f"\x1b[{row};1H"
    # Short rows and moving gradients usually have no profitable common prefix.
    if (old is None or len(line) < 64 or line[:32] != old[:32]
            or (line[:100] != old[:100] and line[-48:] != old[-48:])):
        return full + line + "\x1b[K"
    # The first 32 code points already match. Skip blocks of unchanged ANSI
    # text in native string comparisons before identifying the exact cell.
    start, limit = 32, min(len(line), len(old))
    while start + 64 <= limit and line[start:start + 64] == old[start:start + 64]:
        start += 64
    while start < limit and line[start] == old[start]:
        start += 1
    # A colour transition can differ in the middle of an SGR sequence.
    escape = line.rfind("\x1b", 0, start)
    if escape > line.rfind("m", 0, start):
        start = escape
    before = line[:start]
    new_part, old_part = line[start:], old[start:]
    prefix = _SGR.sub("", before)
    if (not prefix or _COMPLEX_ROW.search(prefix) or _COMPLEX_ROW.search(_SGR.sub("", new_part))
            or _COMPLEX_ROW.search(_SGR.sub("", old_part))):
        return full + line + "\x1b[K"
    weight = fg = bg = ""
    for code in _SGR.findall(before):
        if code.startswith("\x1b[38;"):
            fg = code
        elif code.startswith("\x1b[48;"):
            bg = code
        elif code == _DEFAULT_BG:
            bg = ""
        else:
            weight = "" if code == _NORMAL else code
    # Reuse a suffix only if it starts in exactly the same column and style.
    # Otherwise repaint through the end and erase any stale trailing cells.
    end = "\x1b[K"
    if len(new_part) == len(old_part) and _SGR.findall(new_part) == _SGR.findall(old_part):
        stop = len(new_part)
        while stop and new_part[stop - 1] == old_part[stop - 1]:
            stop -= 1
        if new_part.rfind("\x1b", 0, stop) <= new_part.rfind("m", 0, stop):
            new_part = new_part[:stop]
            end = ""
    update = f"\x1b[{row};{len(prefix) + 1}H" + _RESET + fg + bg + weight + new_part + _RESET + end
    return update if len(update) <= len(line) else full + line + "\x1b[K"


def _text(value):
    value = str(value)
    # Printable Unicode excludes the escape, control and formatting characters
    # that require filtering. Still normalize runs of spaces on both paths.
    if value.isprintable():
        return " ".join(value.split())
    cleaned = _ESCAPES.sub("", value)
    return " ".join("".join(
        " " if unicodedata.category(char) in ("Cc", "Cf", "Cs") else char
        for char in cleaned).split())


@lru_cache(maxsize=512)
def _cell(char):
    if unicodedata.category(char) in ("Mn", "Me"):
        return 0
    return 2 if unicodedata.east_asian_width(char) in ("W", "F") else 1


def _trim(text, width):
    if width <= 0:
        return ""
    # No cell occupies more than two columns. Common panel text is single-cell.
    if len(text) * 2 <= width or (len(text) <= width and not _COMPLEX_ROW.search(text)):
        return text
    for i, char in enumerate(text):
        width -= _cell(char)
        if width < 0:
            return text[:i]
    return text


def _pad(text, width):
    text = _trim(text, width)
    return text + " " * max(0, width - sum(map(_cell, text)))


def _clip(text, width, ellipsis):
    trimmed = _trim(text, width)
    if trimmed != text and width > 0:
        return _trim(trimmed, width - 1).rstrip() + ellipsis
    return trimmed


def _footer_lines(shortcuts, width, separator="  |  "):
    if isinstance(shortcuts, str):
        return textwrap.wrap(_text(shortcuts), width=width)
    lines = []
    for shortcut in shortcuts:
        parts = textwrap.wrap(_text(shortcut), width=width)
        if lines and len(parts) == 1:
            joined = f"{lines[-1]}{separator}{parts[0]}"
            if sum(map(_cell, joined)) <= width:
                lines[-1] = joined
                continue
        lines.extend(parts)
    return lines


def _paint(text, tone):
    return f"\x1b[1m{text}\x1b[22m" if tone and tone != "muted" else text


def _paint_hotkeys(text, tone=None):
    """Keep key caps distinct while using the shared foreground colour."""
    out = []
    for part in _HOTKEY.split(text):
        if not part:
            continue
        if part.startswith("[") and part.endswith("]"):
            out.append(_paint(part, "key"))
        else:
            out.append(_paint(part, tone))
    return "".join(out)


def _foreground(mix, intensity=1.0, accent=_TURQUOISE):
    red, green, blue = (round((a + (b - a) * mix) * intensity)
                        for a, b in zip(_WHITE, accent))
    return f"\x1b[38;2;{red};{green};{blue}m"


def _band_mix(position):
    # Keep both colours at full strength between the soft stripe edges.
    distance = abs(position - _BAND_WIDTH / 2)
    blend = max(0.0, min(1.0, (6.0 - distance) / 3.0))
    return blend * blend * (3.0 - 2.0 * blend)


def _accent_rgb(theme, color=""):
    if not isinstance(color, str) or not re.fullmatch(r"#[a-fA-F0-9]{6}", color):
        return _ACCENT.get(theme, _TURQUOISE)
    channels = tuple(bytes.fromhex(color[1:]))
    # Keep a readable luminance on black, including during dark HEX previews.
    light = sum(channel * weight for channel, weight in zip(channels, (0.21, 0.72, 0.07)))
    lift = max(0, (118 - light) / max(1, 255 - light))
    return tuple(round(channel + (255 - channel) * lift) for channel in channels)


@lru_cache(maxsize=12)
def _palette(theme, color="", glow="soft", stripe_width="normal"):
    accent = _accent_rgb(theme, color)
    width = {"narrow": 12, "wide": 26}.get(stripe_width, _BAND_WIDTH)
    strength = {"off": 0.0, "bright": 0.22}.get(glow, 0.10)
    # The silver-white theme keeps the same moving light, but with a quieter
    # contrast so the glassy frame and readings stay more legible than the
    # wave itself.
    faint = 0.62 if theme == "silver" else 0.47 + strength

    def band(opacity):
        return tuple(_foreground(_band_mix(sample * _BAND_WIDTH / (width * _SUBCELLS)), opacity, accent)
                     for sample in range(width * _SUBCELLS))

    afterimages = {code: band(opacity + strength * (1 - opacity))
                   for code, opacity in zip(_AFTERIMAGE, (0.32, 0.46, 0.60, 0.73, 0.87, 0.98))}
    return band(1.0), band(faint), afterimages, _foreground(1.0, faint, accent)


_DEFAULT_PALETTE = _palette("aqua")
_BAND_COLORS, _FAINT_COLORS, _AFTERIMAGE_COLORS, _RAIL_COLOR = _DEFAULT_PALETTE


def _afterimage(text, progress):
    step = round(progress * (len(_AFTERIMAGE) - 1))
    return _AFTERIMAGE[step] + text + _NORMAL


def _striped(line, offset, palette=_DEFAULT_PALETTE):
    band, faint, afterimages, _ = palette
    out = []
    position = offset
    previous = None
    colors = band
    stripe_size = len(colors)
    for segment in _PAINT_CODES.split(line):
        if segment == _DIM:
            colors = faint
            continue
        if segment in afterimages:
            colors = afterimages[segment]
            continue
        if segment.startswith("\x1b"):
            if segment == _NORMAL:
                colors = band
            out.append(segment)
            continue
        if segment.isascii() and segment.isspace():
            out.append(segment)
            position += len(segment) * _SUBCELLS
            continue
        body = segment.rstrip(" ")
        for char in body:
            width = _cell(char)
            if width and not char.isspace():
                color = colors[position % stripe_size]
                if color != previous:
                    out.append(color)
                    previous = color
            out.append(char)
            position += width * _SUBCELLS
        if body is not segment:
            padding = len(segment) - len(body)
            out.append(" " * padding)
            position += padding * _SUBCELLS
    return "".join(out)


def _reveal(text, age, veil, trail=2):
    if not 0 <= age < _TEXT_ENTRANCE:
        return text
    travelled = len(text) * age / _TEXT_ENTRANCE
    index = min(int(travelled), len(text))
    if index == len(text):
        return text
    beat = int(age / _FOREGROUND_INTERVAL)
    leading = text[index]
    if not leading.isalnum() or _cell(leading) != 1:
        front = leading
    elif travelled - index >= 0.5:
        front = _afterimage(leading, travelled - index)
    else:
        front = _afterimage(_ROLL_GLYPHS[(index + beat) % len(_ROLL_GLYPHS)], travelled - index)
    pending = "".join(
        (_ROLL_GLYPHS[(index + column + beat + 1) % len(_ROLL_GLYPHS)] if column < 2 else veil)
        if char.isalnum() and _cell(char) == 1 else char
        for column, char in enumerate(text[index + 1:]))
    start = max(0, index - trail)
    tail = "".join(_afterimage(text[i], 0.68 + 0.31 * (index - i) / trail)
                   for i in range(start, index))
    return text[:start] + tail + front + _DIM + pending + _NORMAL


def _rolling_digits(source, target, width, progress, raised):
    source, target = source.rjust(width), target.rjust(width)
    outgoing_fraction = 0.35
    if progress < outgoing_fraction:
        digits = source
        translation = _DIGIT_RISE if progress >= 0.12 else None
        opacity = 1 - progress / outgoing_fraction
    else:
        digits = target
        translation = _DIGIT_ENTER if progress < 0.72 else None
        opacity = (progress - outgoing_fraction) / (1 - outgoing_fraction)
    if raised and translation is not None:
        digits = digits.translate(translation)
    return "".join(new if old == new else _afterimage(digit, opacity)
                   for old, new, digit in zip(source, target, digits))


def _prep_terminal(stream):
    """Return restoration and sizing functions if the stream supports VT output."""
    if not stream.isatty():
        return None
    if os.name != "nt":
        if os.environ.get("TERM", "") in ("", "dumb"):
            return None
        return (lambda: None), (lambda: os.get_terminal_size(stream.fileno()))

    import ctypes
    import msvcrt
    from ctypes import wintypes

    class Coord(ctypes.Structure):
        _fields_ = [("x", wintypes.SHORT), ("y", wintypes.SHORT)]

    class BufferInfo(ctypes.Structure):
        _fields_ = [("size", Coord), ("cursor", Coord), ("attributes", wintypes.WORD),
                    ("window", wintypes.SMALL_RECT), ("max_size", Coord)]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    get_mode, set_mode = kernel.GetConsoleMode, kernel.SetConsoleMode
    get_screen = kernel.GetConsoleScreenBufferInfo
    get_mode.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    set_mode.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    get_screen.argtypes = [wintypes.HANDLE, ctypes.POINTER(BufferInfo)]
    get_mode.restype = set_mode.restype = get_screen.restype = wintypes.BOOL
    handle = msvcrt.get_osfhandle(stream.fileno())
    mode = wintypes.DWORD()
    if not get_mode(handle, ctypes.byref(mode)):
        return None
    # ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING
    if not set_mode(handle, mode.value | 0x0001 | 0x0004):
        return None

    def size():
        buffer = BufferInfo()
        if get_screen(handle, ctypes.byref(buffer)):
            window = buffer.window
            return os.terminal_size((window.Right - window.Left + 1,
                                     window.Bottom - window.Top + 1))
        return os.get_terminal_size(stream.fileno())

    from .ui.console_font import adjust
    restore_font = adjust(stream)

    def restore():
        try:
            restore_font()
        finally:
            set_mode(handle, mode.value)

    return restore, size


class TerminalPanel:
    """Owns the alternate screen until close, with bounded local log history."""

    def __init__(self, stream, restore, size, animate=True, focus=None):
        self._stream = stream
        self._restore = restore
        self._size = size
        self._lines = deque(maxlen=150)
        self._repeat_signature = None
        self._repeat_count = 0
        self._next_render = 0.0
        self._scheduled_interval = None
        self._last_frame = None
        self._last_size = None
        self._animate = bool(animate)
        self._eco = False
        self._speed = 1.0
        self._palette = _DEFAULT_PALETTE
        self._static_paint = {}
        self._accent = _TURQUOISE
        self._silver = False
        self._card_fill = ""
        self._card_header = ""
        self._motion = "soft"
        self._intro = True
        self._trail = 2
        self._transition_at = None
        self._density = "normal"
        self._fps_cap = DEFAULT_CAPTURE_FPS
        self._mouse = MouseView()
        self._history = ()
        self._resources = None
        self._focus = focus
        self._focused = True
        self._focus_at = float("-inf")
        self._opened_at = time.monotonic()
        self._title_started_at = None
        self._counter_previous = None
        self._counter_roll = None
        self._counter_at = 0.0
        self._counter_after = 0.0
        self._last_heading = None
        self._scroll_offset = 0
        self.closed = False
        self._encoding = getattr(stream, "encoding", None) or "utf-8"

        def encodable(text):
            try:
                text.encode(self._encoding)
                return True
            except UnicodeError:
                return False

        # Pick each glyph group on its own: a legacy code page may have the box
        # drawing characters but not the round corners or the status dot.
        self._border = (_UNICODE_BORDER
                        if encodable("".join(_UNICODE_BORDER)) else _ASCII_BORDER)
        self._box = (_UNICODE_BOX
                     if encodable("╭╮╰╯─│") else _ASCII_BOX)
        self._ellipsis = "…" if encodable("…") else "~"
        self._dot = "●" if encodable("●") else "*"
        self._bullet = "◆" if encodable("◆") else "*"
        self._separator = "  ·  " if encodable("·") else "  |  "
        self._veil = "·" if encodable("·") else "."
        self._raised_digits = encodable("⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉")

    @classmethod
    def open(cls, stream=None, *, animate=True, focus=None, threaded=False):
        stream = sys.stdout if stream is None else stream
        try:
            terminal = _prep_terminal(stream)
        except (AttributeError, OSError, ValueError):
            return None
        if terminal is None:
            return None
        try:
            panel = cls(stream, *terminal, animate=animate, focus=focus)
        except Exception:
            terminal[0]()
            raise
        try:
            panel._write(_ENTER)
        except (OSError, ValueError):
            panel.close()
            return None
        if threaded:
            from .ui.async_panel import AsyncPanel
            try:
                return AsyncPanel(panel)
            except RuntimeError:
                panel.close()
                return None
        return panel

    def write_log(self, message, level="INFO"):
        """Buffer a plain message for the next render pass."""
        label = str(level).upper()
        label = {"WARNING": "WARN", "CRITICAL": "ERROR"}.get(label, label)
        if label not in _LEVELS:
            label = "INFO"
        message = _text(str(message)[:1024])
        if message:
            signature = label, message
            text = ru.value(message)
            if self._lines and signature == self._repeat_signature:
                self._repeat_count += 1
                written = self._lines[-1][-1]
                self._lines[-1] = time.strftime("%H:%M:%S"), label, f"×{self._repeat_count}  {text}", written
            else:
                self._repeat_signature = signature
                self._repeat_count = 1
                self._lines.append((time.strftime("%H:%M:%S"), label, text, time.monotonic()))

    def scroll(self, delta):
        self._scroll_offset = max(0, self._scroll_offset + delta)

    def configure(self, *, theme, speed, eco, shimmer=None, glow="soft", stripe_width="normal",
                  motion="soft", intro=True, density="normal", color="", fps_cap=DEFAULT_CAPTURE_FPS):
        self._static_paint.clear()
        self._silver = theme == "silver"
        # Keep the terminal's own background: the glass effect comes from the
        # thin frame, bright rules and the moving silver light, not from dark
        # filled cards that flatten the console.
        self._card_fill = ""
        self._card_header = ""
        self._palette = _palette(theme, color, glow, stripe_width)
        self._accent = _accent_rgb(theme, color)
        self._speed = {"slow": 0.5, "fast": 1.65}.get(speed, 1.0)
        self._eco = eco
        self._motion = motion
        self._trail = 0 if glow == "off" else 4 if glow == "bright" or motion == "strong" else 2
        self._density = density
        self._intro = intro
        self._fps_cap = fps_cap
        if shimmer is not None:
            self._animate = bool(shimmer)

    def set_mouse(self, observation, now, paused):
        self._mouse.update(observation, now, paused)

    def cpu_history(self):
        if self._eco and not self._focused:
            return ()
        self.resource_status()
        return self._resources.cpu_history() if self._resources else ()

    def set_history(self, samples):
        self._history = tuple(samples)[-30:]

    def resource_status(self):
        if self._eco and not self._focused:
            return "Замеры приостановлены в фоне"
        if self._resources is None:
            from .ui.resources import ResourceMonitor
            self._resources = ResourceMonitor()
        return self._resources.status()

    @property
    def refresh_interval(self):
        if not self._animate and not self._eco:
            return _STATIC_INTERVAL
        now = time.monotonic()
        if self._focus is not None and now >= self._focus_at:
            self._focus_at = now + _FOCUS_CHECK_INTERVAL
            try:
                self._focused = self._focus()
            except OSError:
                self._focused = True
        if self._eco:
            return (0.1 if self._animate else _STATIC_INTERVAL) if self._focused else 1.0
        return _FOREGROUND_INTERVAL if self._focused else _BACKGROUND_INTERVAL

    def _phase(self, now=None):
        if not self._animate or not self._focused:
            return 0.0
        now = time.monotonic() if now is None else now
        beat = int(max(0.0, now - self._opened_at) * _STRIPE_HZ)
        return (beat * _SHIMMER_SPEED * self._speed / _STRIPE_HZ) % 1.0

    def ready_to_render(self):
        """Let callers defer building status rows until the shared paint deadline."""
        if self.closed:
            return False
        interval = self.refresh_interval
        return (time.monotonic() >= self._next_render or self._scheduled_interval is None
                or interval < self._scheduled_interval)

    def _title(self, width, heading, motion_now):
        if width <= 0:
            return ""
        name = "Pupue" if self._silver else f"{self._bullet} Pupue"
        prefix = _trim(f"{name}  v{__version__}  ·  ", width)
        title = _trim(ru.title(heading or "Monitor"), width - sum(map(_cell, prefix)))
        if not heading and motion_now is not None and title and self._intro:
            if self._title_started_at is None:
                title = ""
            else:
                title = _reveal(title, motion_now - self._title_started_at, self._veil, self._trail)
        return _paint(prefix + title, "brand")

    def _section(self, width, caption, right="", *, framed=False):
        """A stationary heading with a flexible rule and an optional reading."""
        key = ("section", width, caption, right, framed)
        if key in self._static_paint:
            return self._static_paint[key]
        box = self._box
        rail = self._palette[3]
        accent = _foreground(1, accent=self._accent)
        edge = box["tl"] if framed else box["h"]
        end = box["h"] + box["tr"] if framed else ""
        label = " " + _trim(caption, width - 7) + " "
        left = rail + edge + box["h"] + accent + _paint(label, "brand") + rail
        space = width - 2 - len(end) - sum(map(_cell, label))
        if right and sum(map(_cell, right)) + 3 <= space:
            space -= sum(map(_cell, right)) + 2
            end = _foreground(0) + _paint(" " + right + " ", "brand") + rail + end
        result = left + box["h"] * space + end
        if framed and self._card_header:
            result = self._card_header + result + _DEFAULT_BG
        self._remember_paint(key, result)
        return result

    def _actions(self, row, phase):
        """Keep shortcuts anchored in the accent colour while their text shimmers."""
        cached = not self._animate or not self._focused
        if cached:
            token = ("keys", row, phase)
            if token in self._static_paint:
                return self._static_paint[token]
        parts = []
        key = _foreground(1, accent=self._accent)
        for index, chunk in enumerate(_HOTKEY.split(row)):
            if chunk:
                parts.append(key + _paint(chunk, "key") if index % 2
                             else _striped(chunk, phase, self._palette))
                phase += sum(map(_cell, chunk)) * _SUBCELLS
        result = "".join(parts)
        if cached:
            self._remember_paint(token, result)
        return result

    def _stationary(self, text, offset):
        if self._animate and self._focused:
            return _striped(text, offset, self._palette)
        key = ("line", text, offset)
        result = self._static_paint.get(key)
        if result is None:
            result = _striped(text, offset, self._palette)
            self._remember_paint(key, result)
        return result

    def _remember_paint(self, key, result):
        # Per-session only. Do not retain oversized input or unlimited log text.
        if len(result) > 4096:
            return
        if len(self._static_paint) >= 96:
            self._static_paint.clear()
        self._static_paint[key] = result

    def _frame_counter(self, value, now):
        match = _FRAME_COUNT.search(value)
        if match is None or now is None:
            return value
        count = int(match[0])
        previous, self._counter_previous = self._counter_previous, count
        start = self._counter_at
        if self._counter_roll is not None:
            if count < previous or now - start >= _COUNTER_ROLL:
                self._counter_roll = None
                self._counter_after = now + _COUNTER_REST
        elif previous is not None and count > previous and now >= self._counter_after:
            self._counter_roll = str(previous)
            self._counter_at = start = now
        if self._counter_roll is None:
            return value
        progress = (now - start) / _COUNTER_ROLL
        rolling = _rolling_digits(self._counter_roll, match[0], len(match[0]), progress, self._raised_digits)
        return value[:match.start()] + rolling + value[match.end():]

    def _log_line(self, timestamp, level, message, inner, age=None):
        """One log row, with a quiet timestamp and a coloured level badge."""
        tone = _LEVELS[level]
        level = {"DEBUG": "ТЕСТ", "INFO": "ИНФО", "WARN": "ВАЖНО", "ERROR": "СБОЙ"}[level]
        if inner >= 36:
            prefix = " " + _DIM + timestamp + _NORMAL + " " + _paint(f"{level:<5}", tone) + " "
            prefix_width = 16
        elif inner >= 22:
            prefix = _paint(f"{level:<5} ", tone)
            prefix_width = 6
        else:
            prefix = ""
            prefix_width = 0
        width = inner - prefix_width
        text = _clip(message, width, self._ellipsis)
        display = _reveal(text, age, self._veil, self._trail) if age is not None else text
        return prefix + _paint(display, tone) + " " * max(0, width - sum(map(_cell, text)))

    def _log_box(self, inner, rows, recent, motion_now):
        box = self._box
        caption = _trim(" Журнал ", inner - 2)
        used = 1 + sum(map(_cell, caption))
        top = (_paint(box["tl"] + box["h"], "muted")
               + _paint(caption, "brand")
               + _paint(box["h"] * max(0, inner - used), "muted")
               + _paint(box["tr"], "muted"))
        lines = [top]
        for index, (timestamp, level, message, written_at) in enumerate(recent):
            age = None
            if motion_now is not None and index == len(recent) - 1 and level in ("DEBUG", "INFO"):
                age = motion_now - written_at
            lines.append(_paint(box["v"], "muted")
                         + self._log_line(timestamp, level, message, inner, age)
                         + _paint(box["v"], "muted"))
        for _ in range(rows - len(recent)):
            lines.append(_paint(box["v"], "muted") + " " * inner
                         + _paint(box["v"], "muted"))
        lines.append(_paint(box["bl"] + box["h"] * inner + box["br"], "muted"))
        return lines

    def _transition(self, line, now, width):
        if self._transition_at is None or now is None:
            return line
        duration = 0.21 if self._motion == "strong" else 0.15
        progress = (now - self._transition_at) / duration
        if not 0 <= progress < 1:
            self._transition_at = None
            return line
        remaining = (1 - progress) ** 3
        shift = 0
        if self._motion == "strong":
            room = max(0, width - sum(map(_cell, _ESCAPES.sub("", line))))
            shift = min(room, round(remaining * 3))
        fade = _AFTERIMAGE[round((1 - 0.57 * remaining) * (len(_AFTERIMAGE) - 1))]
        # A bold segment ends with SGR 22. Continue fading after the segment.
        return " " * shift + fade + line.replace(_NORMAL, _NORMAL + fade) + _NORMAL

    def _frame(self, width, height, status_lines, shortcuts, phase=None, heading=None, motion_now=None):
        if phase is None:
            phase = self._phase()
        status_lines = tuple(status_lines)
        if (not heading and width >= 48 and height >= 15
                and any(label == "FPS · 30 с" for label, *_ in status_lines)):
            from .ui.monitor import monitor
            home = monitor(self, width, height, status_lines, shortcuts, phase, motion_now)
            if home is not None:
                return home
        rule = self._border[1]
        lines = [self._title(width, heading, motion_now)]
        rails = set()
        decorated = height >= 5 and width >= 24
        marker = f"{self._dot} " if decorated else ""

        statuses = iter(status_lines)
        first = next(statuses, None)
        if first is not None:
            label, value, tone = first
            raw_value = _text(value)
            short_gate = label in ("Gate", "Gate [G]") and width < 24
            label = ru.title(_text(label))
            value = ru.button(raw_value, compact=True) if short_gate else ru.value(raw_value)
            combined = f"{label} {value}"
            if _trim(combined, width) != combined and height >= 3:
                # The leading status keeps its whole label before the remaining rows.
                parts = [label, value]
                if decorated:
                    parts[0] = marker + parts[0]
                lines.extend(_paint_hotkeys(_clip(part, width, self._ellipsis), tone)
                             for part in parts)
            else:
                content = _clip(marker + combined, width, self._ellipsis)
                lines.append(_paint_hotkeys(content, tone))
        if height >= 8 and heading != "Мини":
            rails.add(len(lines))
            lines.append(rule * width)
        fixed_rows = len(lines)
        selected = None
        column = {"tight": 16, "air": 21}.get(self._density, 17)
        label_width = min(column if heading and heading != "Мини" else 10, max(1, width // 3))
        if heading == "Mouse observation" and width >= 55 and height >= 19:
            lines.extend(self._mouse.lines(self._accent, _DEFAULT_BG))
        for label, value, tone in statuses:
            series = value if isinstance(value, Series) else None
            if series is not None:
                value = series.summary()
            counter = label in ("Capture", "Frames")
            protected = tone in ("warn", "error") or label in ("Session", "Trigger", "Controller")
            if str(label).startswith("› "):
                selected = len(lines) - fixed_rows
                protected = True
            label = ru.title(_text(label))
            value = _text(value)
            if heading in (None, "Кратко", "Мини", "Diagnostics", "Compare reports", "Mouse observation",
                           "Physical mouse test", "Direct USB button test") and (
                    label != "Профиль" or heading == "Diagnostics"):
                value = ru.value(value)
            if width < 8:
                lines.append(_paint_hotkeys(_trim(f"{label} {value}", width), tone))
            else:
                value_width = max(0, width - sum(map(_cell, marker))
                                  - label_width - 2)
                line = ""
                if decorated:
                    line += (_paint(self._dot, tone) + " " if not heading or tone in ("warn", "error")
                             else "  ")
                caption = _pad(label, label_width)
                if heading and not protected and self._animate and (not self._eco or self._focused):
                    caption = _AFTERIMAGE[3] + caption + _NORMAL
                line += caption + "  "
                value = _clip(value, value_width, self._ellipsis)
                if counter:
                    value = self._frame_counter(value, motion_now)
                line += _paint(value, tone)
                lines.append(line if protected else self._transition(line, motion_now, width))
                if series is not None and width >= 36:
                    pad = " " * (width - value_width)
                    size = 4 if height >= 30 else 3 if height >= 22 else 1
                    lines.extend(pad + chart for chart in series.chart(value_width, size, self._accent, _DEFAULT_BG))

        footer = _footer_lines([ru.shortcut(key) for key in shortcuts], width, self._separator)
        if heading:
            footer = footer[:max(0, height - min(5, height // 2))]
            room = height - len(footer) - fixed_rows
            overflow = len(lines) - fixed_rows - room
            if room > 0 and overflow > 0:
                if selected is not None:
                    self._scroll_offset = max(0, selected - room // 2)
                self._scroll_offset = min(self._scroll_offset, overflow)
                start = self._scroll_offset
                first = fixed_rows + start
                lines = lines[:fixed_rows] + lines[first:first + room]
                hint = f"  ↑↓ {start + 1}–{start + room}/{overflow + room}"
                lines[0] = self._title(width, ru.title(heading) + hint, motion_now)
            else:
                self._scroll_offset = 0
            lines = lines[:height - len(footer)]
        else:
            free = height - len(lines)
            footer = footer[:max(0, min(height - 4, max(2, free)))]
            lines = lines[:height - len(footer)]
            log_rows = free - len(footer) - 2
            if log_rows >= 1 and width >= 10:
                recent = list(self._lines)[-log_rows:]
                rails.add(len(lines))
                rails.update(range(len(lines) + 1 + len(recent), len(lines) + log_rows + 2))
                lines.extend(self._log_box(width - 2, log_rows, recent, motion_now))
        if (heading and heading != "Мини" and width >= 28 and footer
                and len(lines) + len(footer) < height):
            rails.add(len(lines))
            lines.append(self._section(width, "Клавиши"))
        if not self._animate or self._eco and not self._focused:
            colors = self._palette[0]
            lines = [(self._palette[3] if index in rails else
                      colors[0] if index % 2 else colors[len(colors) // 2]) + line
                     for index, line in enumerate(lines)]
            offset = 0
        else:
            offset = -int(phase * len(self._palette[0]))
            lines = [self._palette[3] + line if row in rails
                     else _striped(line, offset + row * _SUBCELLS, self._palette)
                     for row, line in enumerate(lines)]
        for row in footer:
            lines.append(self._actions(row, offset + len(lines) * _SUBCELLS))
        return lines[:height]

    def _write(self, text):
        self._stream.write(text.encode(self._encoding, errors="replace").decode(self._encoding))
        self._stream.flush()

    def render(self, status_lines, shortcuts, *, force=False, heading=None):
        """Throttle the dashboard and repaint only the affected rows."""
        now = time.monotonic()
        if self.closed:
            return False
        interval = self.refresh_interval
        previous_interval = self._scheduled_interval
        faster = previous_interval is None or interval < previous_interval
        if not force and not faster and now < self._next_render:
            return False
        if previous_interval != interval:
            self._next_render = now + interval
        elif now >= self._next_render:
            # Retain frame phase after small overruns; skip work after larger stalls.
            missed = int((now - self._next_render) / interval)
            self._next_render += (missed + 1) * interval
        self._scheduled_interval = interval
        try:
            size = self._size()
        except (OSError, ValueError):
            size = os.terminal_size((88, 25))
        # Leave the final column free so a write cannot advance the cursor.
        width = max(1, min(size.columns - 1, 144))
        height = max(1, min(size.lines, 44))
        status_lines = tuple(status_lines)
        paused = any(label == "Session" and value == "Paused" for label, value, _ in status_lines)
        motion_now = now if self._animate and self._focused and not paused and self._motion != "off" else None
        if self._title_started_at is None and not any(label == "Session" and value == "Starting"
                                                      for label, value, _ in status_lines):
            self._title_started_at = now
        if heading != self._last_heading:
            self._scroll_offset = 0
            self._transition_at = motion_now if self._last_frame else None
            if self._last_heading == "Mouse observation":
                self._mouse = MouseView()
        if motion_now is None:
            self._transition_at = None
        if motion_now is None or heading != self._last_heading:
            self._last_heading = heading
            self._counter_previous = None
            self._counter_roll = None
            self._counter_after = 0.0
        frame = self._frame(width, height, status_lines, shortcuts,
                            phase=self._phase(now), heading=heading, motion_now=motion_now)
        viewport = (size.columns, size.lines)
        resized = viewport != self._last_size
        previous = self._last_frame or []
        if not force and not resized and frame == previous:
            return False
        clear = "\x1b[2J" if resized else ""
        changed_rows = (_row_update(row, line, previous[row - 1] if not force and not resized and row <= len(previous) else None)
                        for row, line in enumerate(frame, start=1)
                        if force or resized or row > len(previous) or line != previous[row - 1])
        tail = f"\x1b[{len(frame) + 1};1H\x1b[J" if not resized and len(frame) < len(previous) else ""
        output = _DEFAULT_BG + clear + "".join(changed_rows) + tail
        try:
            self._write(output)
        except (OSError, ValueError):
            self.close()
            return False
        self._last_frame = frame
        self._last_size = viewport
        return True

    def close(self):
        """Leave the alternate buffer and restore the original console mode."""
        if self.closed:
            return
        self.closed = True
        self._static_paint.clear()
        try:
            try:
                if self._resources is not None:
                    self._resources.close()
            finally:
                self._write(_LEAVE)
        except (OSError, ValueError):
            pass
        finally:
            try:
                self._restore()
            except (OSError, ValueError):
                pass
