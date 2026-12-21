"""Bounded local performance history. Sampled by the existing journal worker."""
import math
import os
import threading
import time
from collections import deque


_PHASES = {"startup": "запуск", "environment": "проверка дисплея", "USB": "связь с платой",
           "capture": "захват экрана", "detector": "обработка кадра", "status": "обновление статуса",
           "dashboard": "подготовка панели", "console": "ввод терминала", "other": "ожидание цикла"}
_GROUPS = {"Pupue terminal": "panel", "Pupue journal": "journal", "PupueSystem": "counters",
           "Pupue local index": "checks", "Pupue backup": "checks", "Pupue loop health": "journal",
           "Pupue displays": "checks", "Pupue report": "checks"}
_LABELS = {"main": "Основной цикл", "panel": "Терминал", "journal": "Журнал и контроль",
           "checks": "Проверки и копии", "counters": "Счётчики ПК", "other": "Прочее"}
_MIB = 1024 * 1024


class _Windows:
    """Read only our own process. Each short-lived thread handle is closed immediately."""
    def __init__(self):
        import ctypes as c
        from ctypes import wintypes as w

        class Memory(c.Structure):  # PROCESS_MEMORY_COUNTERS_EX
            _fields_ = [("size", w.DWORD), ("faults", w.DWORD)] + [
                (key, c.c_size_t) for key in ("peak_ws", "ws", "peak_pool", "pool", "peak_nonpaged",
                                             "nonpaged", "pagefile", "peak_pagefile", "private")]

        dll = c.WinDLL("kernel32", winmode=0x800)

        def bind(name, result, *args):
            fn = getattr(dll, name)
            fn.restype, fn.argtypes = result, args
            return fn

        self._system = bind("GetSystemTimes", w.BOOL, *([c.POINTER(c.c_uint64)] * 3))
        self._last_system = None
        self.system_cpu = None
        self.process = bind("GetCurrentProcess", w.HANDLE)()
        self.c, self.memory, self.count = c, Memory(size=c.sizeof(Memory)), w.DWORD()
        self.usage = bind("K32GetProcessMemoryInfo", w.BOOL, w.HANDLE, c.POINTER(Memory), w.DWORD)
        self.handles = bind("GetProcessHandleCount", w.BOOL, w.HANDLE, c.POINTER(w.DWORD))
        self.open = bind("OpenThread", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
        self.owner = bind("GetProcessIdOfThread", w.DWORD, w.HANDLE)
        self.close = bind("CloseHandle", w.BOOL, w.HANDLE)
        self.times = bind("GetThreadTimes", w.BOOL, w.HANDLE, *([c.POINTER(c.c_uint64)] * 4))

    def read(self):
        c = self.c
        sample, threads = {}, {}
        # Aggregate counters only. No enumeration of other applications.
        idle, kernel, user = (c.c_uint64() for _ in range(3))
        self.system_cpu = None
        if self._system(c.byref(idle), c.byref(kernel), c.byref(user)):
            total = kernel.value + user.value
            if self._last_system is not None:
                elapsed = total - self._last_system[0]
                unused = idle.value - self._last_system[1]
                if elapsed and 0 <= unused <= elapsed:
                    self.system_cpu = round(100 * (elapsed - unused) / elapsed, 2)
            self._last_system = total, idle.value
        else:
            self._last_system = None
        if self.usage(self.process, c.byref(self.memory), self.memory.size):
            sample.update(private_bytes=self.memory.private, working_set_bytes=self.memory.ws)
        if self.handles(self.process, c.byref(self.count)):
            sample["handles"] = self.count.value
        created, end, kernel, user = (c.c_uint64() for _ in range(4))
        for thread in threading.enumerate():
            group = "main" if thread is threading.main_thread() else _GROUPS.get(thread.name)
            if not group or not thread.native_id:
                continue
            handle = self.open(0x0800, False, thread.native_id)
            if handle:
                try:
                    if (self.owner(handle) == os.getpid()
                            and self.times(handle, c.byref(created), c.byref(end),
                                           c.byref(kernel), c.byref(user))):
                        threads[group, created.value, thread.native_id] = (kernel.value + user.value) * 1e-7
                finally:
                    self.close(handle)
        return sample, threads


def _cpu(previous, now, total, threads):
    if not previous or now <= previous[0]:
        return {}
    started, old_total, old_threads = previous
    scale = 100 / (now - started)
    values = {"total": max(0.0, total - old_total) * scale}
    for key, seconds in threads.items():
        if key in old_threads:
            group = key[0]
            values[group] = values.get(group, 0) + max(0.0, seconds - old_threads[key]) * scale
    if threads:
        # Short-lived workers and native library threads are included in process time.
        values["other"] = max(0.0, values["total"] - sum(v for k, v in values.items() if k != "total"))
    return {name: round(value, 2) for name, value in values.items()}


def _growth(samples, key, threshold):
    """Report persistent growth only after at least two minutes, never assert a leak."""
    if len(samples) < 25 or samples[-1][0] - samples[0][0] < 120:
        return None
    data = [item.get(key) for _, item in samples]
    if None in data:
        return None
    # Compare medians of five batches. A spike or one-time allocation is not a trend.
    medians = [sorted(data[i:i + 5])[2] for i in range(0, 25, 5)]
    if medians[-1] - medians[0] >= threshold and all(a < b for a, b in zip(medians, medians[1:])):
        return medians[-1] - medians[0]
    return None


class Performance:
    def __init__(self):
        self._native = None
        self._previous = None
        self._memory = deque(maxlen=25)
        self._p95, self._p99 = deque(maxlen=30), deque(maxlen=30)
        self._intervals = 0
        self._limit = None
        self.latest = {}
        self.charts = (), ()
        self.cpu_history = ()

    def _resources(self, now):
        if self._previous and now - self._previous[0] < 5:
            return {}
        if self._native is None:
            try:
                self._native = _Windows() if os.name == "nt" else False
            except (OSError, AttributeError):
                self._native = False
        data, threads = self._native.read() if self._native else ({}, {})
        total = time.process_time()
        cpu = _cpu(self._previous, now, total, threads)
        self._previous = now, total, threads
        self._memory.append((now, data))
        system = getattr(self._native, "system_cpu", None)
        if type(system) not in (float, int):
            system = None
        self.cpu_history = (*self.cpu_history[-29:], system) if system is not None else ()
        return {"cpu": cpu, "memory": data, "system_cpu": system,
                "growth_bytes": _growth(self._memory, "private_bytes", 16 * _MIB),
                "growth_handles": _growth(self._memory, "handles", 16)}

    def sample(self, tr, now):
        """One component owns samples. Publish complete, immutable-by-convention snapshots."""
        count = tr._interval_count
        if tr._capture_hz != self._limit:
            if self._limit is not None:
                self._intervals = count  # Discard the mixed interval spanning the switch.
            self._limit = tr._capture_hz
            self._p95.clear()
            self._p99.clear()
            self.charts = (), ()
        added = count - self._intervals
        self._intervals = count
        peak = 0
        if added > 0 and not tr.paused:
            values = sorted(tr._measurements.series("frame_gap", limit=added))
            if values:
                peak = round(values[-1], 3)
                for q, buf in ((0.95, self._p95), (0.99, self._p99)):
                    buf.append(values[math.ceil(q * len(values)) - 1])
                self.charts = tuple(self._p95), tuple(self._p99)
        panel = tr.panel
        drawing = getattr(panel, "render_started", None)
        render_ms = (time.perf_counter() - drawing) * 1000 if isinstance(drawing, (float, int)) else 0
        slow = getattr(panel, "slow_renders", 0)
        longest = getattr(panel, "max_render_ms", 0)
        if not isinstance(longest, (float, int)) or not isinstance(slow, int):
            slow, longest = 0, 0
        stall = getattr(tr, "_last_stall", None)
        probe = getattr(getattr(tr, "_environment", None), "_probe", None)
        layout_max = getattr(probe, "max_ms", 0)
        layout_slow = getattr(probe, "slow", 0)
        self.latest = dict(self.latest, **self._resources(now), limit=self._limit,
                           render_slow=slow, recent_peak_ms=peak, peak_frame=getattr(tr, "_peak_frame", None),
                           layout_slow=layout_slow if type(layout_slow) is int else 0,
                           layout_max_ms=round(layout_max, 2) if type(layout_max) in (float, int) else 0,
                           render_max_ms=round(max(render_ms, longest), 2),
                           render_blocked=render_ms > 100, stall=stall,
                           frame_p95_ms=round(self._p95[-1], 2) if self._p95 else None,
                           frame_p99_ms=round(self._p99[-1], 2) if self._p99 else None)


def _fmt(n):
    return f"{n:.2f}".replace(".", ",")


def rows(data, *, brief=False):
    if not data:
        return []
    result = []
    cpu, mem = data.get("cpu", {}), data.get("memory", {})
    if cpu:
        result.append(("CPU · Pupue", _fmt(cpu["total"]) + " % одного ядра", "brand"))
        if not brief:
            result.extend((label, _fmt(cpu[group]) + " %", None)
                          for group, label in _LABELS.items() if group in cpu)
    elif not brief:
        result.append(("CPU · Pupue", "Первый замер через 5 секунд", "muted"))
    if not brief and data.get("system_cpu") is not None:
        result.append(("CPU · весь ПК", _fmt(data["system_cpu"]) + " %", None))
    if "private_bytes" in mem:
        result.append(("Память", f"{_fmt(mem['private_bytes'] / _MIB)} МиБ выделено · "
                       f"{_fmt(mem['working_set_bytes'] / _MIB)} МиБ в ОЗУ", None))
    if "handles" in mem:
        result.append(("Дескрипторы", str(mem["handles"]), None))
    event = data.get("peak_frame")
    if event:
        late = event["start_late_ms"]
        detail = "после перерыва" if event["interrupted"] else (
            f"опоздание {_fmt(late)} мс" if late is not None else "нет данных о старте")
        result.append(("Пик кадра", f"{_fmt(event['gap_ms'])} мс · чтение {_fmt(event['capture_ms'])} мс · {detail}", None))
    if data.get("growth_bytes"):
        result.append(("Рост памяти", f"+{_fmt(data['growth_bytes'] / _MIB)} МиБ · проверьте динамику", "warn"))
    if data.get("growth_handles"):
        result.append(("Рост объектов", f"+{data['growth_handles']} дескрипторов · проверьте динамику", "warn"))
    if data.get("layout_slow") or (not brief and data.get("layout_max_ms")):
        result.append(("Опрос экранов", f"макс. {_fmt(data['layout_max_ms'])} мс · >100 мс × {data['layout_slow']}",
                       "warn" if data.get("layout_slow") else None))
    if data.get("stall"):
        event = data["stall"]
        result.append(("Задержка цикла", f"{_PHASES.get(event['phase'], 'не определено')} · "
                       f"от {event['ms']} мс", "warn"))
    if not brief or data.get("render_slow") or data.get("render_blocked"):
        result.append(("Вывод панели", f"макс. {_fmt(data['render_max_ms'])} мс · >100 мс × {data['render_slow']}",
                       "warn" if data.get("render_blocked") else None))
    return result
