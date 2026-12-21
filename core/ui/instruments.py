"""Passive dashboard instruments. Never query a device or sample the PC here."""

import math
from dataclasses import dataclass
from functools import lru_cache


def _tile(accent, intensity):
    channels = ";".join(str(round(channel * intensity)) for channel in accent)
    return f"\x1b[48;2;{channels}m"


@dataclass(frozen=True)
class Series:
    samples: tuple
    scale: float
    unit: str
    empty: str = "Ожидание замеров"

    def summary(self):
        if not self.samples:
            return self.empty
        data = self.samples
        digits = 2 if self.unit == "мс" else 1

        def display(value):
            return f"{value:.{digits}f}".replace(".", ",")

        return (f"{display(data[-1])} {self.unit} · мин. {display(min(data))}"
                f" · ср. {display(sum(data) / len(data))} · макс. {display(max(data))}")

    @lru_cache(maxsize=12)
    def chart(self, width, height, accent, background):
        """One sample per column, newest at right. Empty slots have no bar."""
        span = min(width, 60 if self.unit == "мс" else 30)
        values = self.samples[-span:]
        high = max(self.scale, max(values, default=0), 0.001)
        # Zoom in near a stable target but leave room for jitter and real zeroes.
        floor = max(0.0, min(values, default=0) - high * 0.05) if self.unit != "%" else 0
        bars = [0.0] * (span - len(values)) + [(v - floor) * height / (high - floor) for v in values]
        lines = []
        for row in reversed(range(height)):
            previous = ""
            line = []
            for index, bar in enumerate(bars):
                alpha = max(0.0, min(1.0, bar - row))
                tile = _tile(accent, 0.09 + alpha * 0.91)
                if tile != previous:
                    line.append(tile)
                    previous = tile
                line.append(" " * ((index + 1) * width // span - index * width // span))
            lines.append("".join(line) + background)
        return tuple(lines)


def performance(fps, measurements, cpu, limit, dry_run, *, charts=None):
    def series(data, scale, unit, empty="Ожидание замеров"):
        samples = tuple(x for x in data if math.isfinite(x) and x >= 0)
        return Series(samples, scale, unit, empty)

    frame = series(measurements.series("frame_gap", limit=60), 1000 / limit, "мс")
    ranked = sorted(frame.samples)
    if ranked:
        p95 = ranked[math.ceil(0.95 * len(ranked)) - 1]
        p99 = ranked[math.ceil(0.99 * len(ranked)) - 1]
        tail = f"p95 {p95:.2f} мс · p99 {p99:.2f} мс · n={len(ranked)}".replace(".", ",")
    else:
        tail = "Ожидание замеров"
    rows = [
        ("Частота", series(tuple(fps)[-30:], limit, "FPS"), "brand"),
        ("Интервал кадров", frame, "brand"),
        ("Пики интервала", tail, None),
        ("USB · ответ", series(measurements.series("usb", limit=60), 1, "мс",
                               "Плата отключена в режиме проверки" if dry_run else "Нет замеров USB"), "brand"),
        ("CPU · система", series(cpu[-30:], 100, "%", "Пока нет данных о загрузке"), "brand"),
        ("Шкала", "Новые замеры справа · у каждого графика свой масштаб", "muted"),
    ]
    if charts:
        rows.extend([
            ("P95 · кадр", series(charts[0], 1000 / limit, "мс"), "brand"),
            ("P99 · кадр", series(charts[1], 1000 / limit, "мс"), "brand"),
            ("История", "До 30 замеров · по одной точке за секунду с кадрами", "muted"),
        ])
    return rows


class MouseView:
    """Highlight only current reports. Never replay a previous wheel event on entry."""

    def __init__(self):
        self._source = None
        self._events = None
        self._flash_until = 0
        self._wheel = 0
        self.buttons = None

    def update(self, observation, now, paused):
        from ..mouse_check import _STATUS_GAP_S
        board = observation._board
        fresh = (not paused and board and observation._last_at is not None
                 and 0 <= now - observation._last_at <= _STATUS_GAP_S
                 and board.get("mouse_ready") and board.get("physical_recent"))
        self.buttons = board.get("physical_buttons") if fresh else None
        if self._source is not observation or self.buttons is None:
            self._source = observation
            self._events = None
            self._flash_until = 0
        events = board.get("wheel_events") if fresh else None
        if events is not None and self._events is not None and events > self._events:
            self._wheel = board.get("last_wheel", 0)
            self._flash_until = now + 0.32
        elif now >= self._flash_until:
            self._wheel = 0
        self._events = events

    def lines(self, accent, background):
        mask = self.buttons or 0

        def button(bit, label):
            return _tile(accent, 0.37) + label + background if mask & bit else label

        wheel = "^" if self._wheel > 0 else "v" if self._wheel < 0 else "o"
        names = ((1, "ЛКМ"), (2, "ПКМ"), (4, "СКМ"), (8, "М4"), (16, "М5"))
        state = "Кнопки отпущены" if self.buttons is not None else "Ожидание свежих данных"
        if mask:
            state = "Нажаты " + " ".join(name for bit, name in names if mask & bit)
        direction = "вверх" if self._wheel > 0 else "вниз" if self._wheel < 0 else "—"
        return [
            "        .-----------.",
            f"       / {button(1, 'ЛКМ')} |{button(4, wheel)}| {button(2, 'ПКМ')} \\      " + state,
            f"    {button(16, 'М5')} |-----+-+-----|      Колесо  {direction}",
            f"    {button(8, 'М4')} |             |      М4  назад  ·  М5  вперёд",
            "       \\             /",
            "        '-----------'",
        ]
