"""Whole-session counters from the journal worker. No per-frame work or extra files."""
from collections import Counter
import math


_STAGES = ("capture", "detector", "before_capture", "between_ticks")
_FIELDS = frozenset(("start_s", "end_s", "active_s", "limit", "fps", "p95_ms", "p99_ms",
                     "gaps", "peak_ms", "render_slow", "cpu", "system_cpu", "private_mib",
                     "handles", "stalls", *_STAGES))
_MAX = 64


def valid(points):
    """Treat optional local history as untrusted when displaying a saved session."""
    if not isinstance(points, (list, tuple)) or not 1 <= len(points) <= _MAX + 1:
        return False
    prev = 0
    for p in points:
        if not isinstance(p, dict) or p.keys() != _FIELDS:
            return False
        for key, value in p.items():
            if value is None and key in ("fps", "p95_ms", "p99_ms", "cpu", "system_cpu", "private_mib", "handles"):
                continue
            if type(value) not in (int, float) or not 0 <= value < 2**53:
                return False
        if p["start_s"] < prev or p["end_s"] <= p["start_s"] or p["active_s"] > p["end_s"] - p["start_s"] + .002:
            return False
        prev = p["end_s"]
    return True


def _percentiles(hist):
    total = sum(hist.values())
    if not total:
        return None, None
    count, p95 = 0, None
    for bucket in sorted(hist):
        count += hist[bucket]
        if p95 is None and count * 100 >= 95 * total:
            p95 = bucket / 10
        if count * 100 >= 99 * total:
            return p95, bucket / 10


class _Window:
    def __init__(self, start):
        self.start = self.end = start
        self.limit = None
        self.frames = self.active = self.peak = 0
        self.memory = self.handles = None
        self.totals = Counter()
        self.hist = Counter()

    def extend(self, other):
        """Combine raw counts, never average FPS or percentiles."""
        self.end = other.end
        if self.limit is None:
            self.limit = other.limit
        elif other.limit is not None and self.limit != other.limit:
            self.limit = 0
        self.frames += other.frames
        self.active += other.active
        self.peak = max(self.peak, other.peak)
        self.totals.update(other.totals)
        self.hist.update(other.hist)
        self.memory, self.handles = other.memory, other.handles
        return self

    def summary(self):
        def avg(key):
            n = self.totals[key + "_n"]
            return round(self.totals[key] / n, 2) if n else None

        p95, p99 = _percentiles(self.hist) if self.limit and self.active else (None, None)
        return dict(start_s=self.start / 1000, end_s=self.end / 1000, active_s=self.active / 1000,
                    limit=self.limit or 0, fps=round(1000 * self.frames / self.active, 2)
                    if self.limit and self.active else None,
                    p95_ms=p95, p99_ms=p99, peak_ms=round(max(self.peak, max(self.hist, default=0) / 10), 2),
                    cpu=avg("cpu"), system_cpu=avg("system_cpu"), private_mib=self.memory, handles=self.handles,
                    **{k: self.totals[k] for k in ("gaps", "stalls", "render_slow", *_STAGES)})


class Trend:
    """One-minute buckets, doubling resolution in time as the session grows."""
    def __init__(self):
        self._width = 60_000
        self._completed = []
        self._rows = ()
        self._window = None
        self._published = self._last_published_gaps = 0
        self.points = ()

    def observe(self, point, tr, perf, final=False):
        ms, frames = point["ms"], point["frames"]
        active = not point["paused"] and tr.trigger_on
        rate = tr._capture_hz
        render = getattr(getattr(tr, "panel", None), "slow_renders", None) if final else None
        counters = dict(tr._slow_counts, gaps=point["gaps"], stalls=point["stalls"],
                        render_slow=render if type(render) is int else perf.get("render_slow", 0))
        w = self._window
        if w is None:
            self._window = _Window(ms)
            self._base = tr._intervals.copy()
            self._published = ms
        else:
            # Drop samples straddling a pause, disabled capture or a rate change.
            # Keep zero-frame time in a running session so a stall isn't hidden.
            elapsed = ms - w.end
            if elapsed < 0:
                return
            if self._rate != rate:
                w.limit = 0
            elif active and self._active:
                if w.limit is None:
                    w.limit = rate
                elif w.limit != rate:
                    w.limit = 0
                w.active += elapsed
                w.frames += max(0, frames - self._frames)
            w.end = ms
            for key, count in counters.items():
                w.totals[key] += max(0, count - self._counts.get(key, 0))
            if point["gap_ms"] > self._peak:
                w.peak = max(w.peak, point["gap_ms"])
            if not final:
                w.peak = max(w.peak, perf.get("recent_peak_ms", 0))
                for key, value in (("cpu", perf.get("cpu", {}).get("total")), ("system_cpu", perf.get("system_cpu"))):
                    if value is not None and math.isfinite(value):
                        w.totals[key] += value
                        w.totals[key + "_n"] += 1
            mem = perf.get("memory", {})
            if "private_bytes" in mem:
                w.memory = round(mem["private_bytes"] / 2**20, 2)
            w.handles = mem.get("handles", w.handles)
        self._active, self._rate, self._frames = active, rate, frames
        self._counts, self._peak = counters, point["gap_ms"]
        if w is None or w.end <= w.start:
            return
        close = w.end - w.start >= self._width
        # The existing cumulative histogram is copied only on the journal worker.
        # Publish partial intervals too, including a short run's last few seconds.
        if not (close or final or not self.points or ms // 15_000 > self._published // 15_000
                or point["gaps"] > self._last_published_gaps):
            return
        hist = tr._intervals.copy()
        w.hist = Counter({i: n - self._base[i] for i, n in enumerate(hist) if n > self._base[i]})
        self._published, self._last_published_gaps = ms, point["gaps"]
        if close:
            self._completed.append(w)
            self._rows += (w.summary(),)
            self._base, self._window = hist, _Window(ms)
            if len(self._completed) == _MAX:
                blocks = self._completed
                self._completed = [a.extend(b) for a, b in zip(blocks[::2], blocks[1::2])]
                self._rows = tuple(b.summary() for b in self._completed)
                self._width *= 2
            self.points = self._rows
        else:
            self.points = self._rows + (w.summary(),)


def _fmt(number):
    return "—" if number is None else f"{number:g}".replace(".", ",")


def _time(seconds):
    m, s = divmod(int(seconds), 60)
    return f"{m}:{s:02d}"


def rows(points):
    if not points:
        return []
    last = points[-1]
    result = [("История", f"{_time(last['end_s'])} · интервалы >100 мс × {sum(p['gaps'] for p in points)}", "brand")]
    usable = [p for p in points if p["active_s"] >= 45 and p["fps"] is not None]
    if usable:
        usable = [p for p in usable if p["limit"] == usable[-1]["limit"]]
    if len(usable) >= 2:
        first, end = usable[0], usable[-1]
        for label, p in (("Первый замер", first), ("Последний", end)):
            result.append((label, f"{_time(p['start_s'])}–{_time(p['end_s'])} · {_fmt(p['fps'])} FPS · "
                           f"P99 {_fmt(p['p99_ms'])} мс", None))
        if first["private_mib"] is not None and end["private_mib"] is not None:
            result.append(("Память за период", f"{_fmt(first['private_mib'])} → {_fmt(end['private_mib'])} МиБ · "
                           f"дескрипторы {_fmt(first['handles'])} → {_fmt(end['handles'])}", None))
    else:
        result.append(("Сравнение", "Нужны два замера от 45 с при одном лимите", "muted"))
    worst = max(points, key=lambda p: p["peak_ms"])
    if worst["peak_ms"] > 100:
        result.append(("Пик интервала", f"{_fmt(worst['peak_ms'])} мс · {_time(worst['start_s'])}–"
                       f"{_time(worst['end_s'])} от старта", "warn"))
    return result



def report_lines(points):
    columns = ("active_s", "limit", "fps", "p95_ms", "p99_ms", "peak_ms", "gaps", "render_slow",
               "cpu", "system_cpu", "private_mib", "handles")
    yield ""
    yield "Динамика сеанса · время от запуска в минутах и секундах"
    yield "Период | Активно, с | Лимит | FPS | P95, мс | P99, мс | Пик, мс | Кадр >100 мс | Панель >100 мс | CPU Pupue, % ядра | CPU ПК, % | МиБ | Дескрипторы"
    for p in points:
        span = _time(p["start_s"]) + "–" + _time(p["end_s"])
        yield span + " | " + " | ".join(_fmt(p[k]) for k in columns)
    yield "Память и дескрипторы приведены на конец периода. Прочерк означает отсутствие сравнимых данных."
    yield "Лимит 0 означает паузу, отсутствие захвата или смену частоты. Верхняя граница шкалы P95 и P99 равна 200 мс."
