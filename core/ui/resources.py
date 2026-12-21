"""Optional, local Windows telemetry. Never read a counter in the paint loop."""

import ctypes as c
import math
import os
import re
import threading
import time


class _Memory(c.Structure):
    _fields_ = [("length", c.c_uint32), ("load", c.c_uint32), ("values", c.c_uint64 * 7)]


class _Value(c.Structure):
    _fields_ = [("status", c.c_uint32), ("number", c.c_double)]


class _Item(c.Structure):
    _fields_ = [("name", c.c_wchar_p), ("value", _Value)]


def _busiest(samples):
    # GPU Engine instances are per process. Sum each engine across processes
    # before choosing the busiest one, preserving physical adapter identities.
    engines = {}
    for name, value in samples:
        match = re.fullmatch(r"pid_\d+_(luid_.*_phys_\d+_eng_\d+)_engtype_.*", name, re.I)
        if match and math.isfinite(value) and value >= 0:
            engine = match[1]
            engines[engine] = engines.get(engine, 0) + value
    return min(100, max(engines.values())) if engines else None


def _zone(samples):
    # ACPI thermal zones are not CPU package or GPU die measurements.
    values = [value - 273.15 for _, value in samples if 230 < value < 430]
    return max(values) if values else None


class _Counters:
    def __init__(self):
        self.kernel = c.WinDLL("kernel32")
        self.previous = None
        self.query = c.c_void_p()
        self.gpu = c.c_void_p()
        self.zone = c.c_void_p()
        try:
            self.pdh = c.WinDLL("pdh", winmode=0x800)  # System32 only
            if self.pdh.PdhOpenQueryW(None, c.c_size_t(), c.byref(self.query)):
                self.query = c.c_void_p()
                return
            for handle, path in ((self.gpu, r"\GPU Engine(*)\Utilization Percentage"),
                                 (self.zone, r"\Thermal Zone Information(*)\Temperature")):
                if self.pdh.PdhAddEnglishCounterW(self.query, path, c.c_size_t(), c.byref(handle)):
                    handle.value = None
        except (AttributeError, OSError):
            self.close()

    def close(self):
        if self.query:
            self.pdh.PdhCloseQuery(self.query)
            self.query.value = None

    def _values(self, handle):
        if not handle:
            return
        get = self.pdh.PdhGetFormattedCounterArrayW
        size, count = c.c_uint32(), c.c_uint32()
        args = handle, 0x200, c.byref(size), c.byref(count)  # PDH_FMT_DOUBLE
        if get(*args, None) & 0xFFFFFFFF != 0x800007D2 or not 0 < size.value <= 4 << 20:
            return
        buffer = c.create_string_buffer(size.value)
        if get(*args, buffer) or count.value * c.sizeof(_Item) > len(buffer):
            return
        for item in (_Item * count.value).from_buffer(buffer):
            if item.value.status in (0, 1):
                yield item.name or "", item.value.number

    def sample(self):
        idle, kernel, user = c.c_uint64(), c.c_uint64(), c.c_uint64()
        cpu = ram = gpu = zone = None
        if self.kernel.GetSystemTimes(c.byref(idle), c.byref(kernel), c.byref(user)):
            total = kernel.value + user.value
            if self.previous:
                elapsed, waiting = total - self.previous[0], idle.value - self.previous[1]
                if elapsed > 0 and 0 <= waiting <= elapsed:
                    cpu = (elapsed - waiting) * 100 / elapsed
            self.previous = total, idle.value
        else:
            self.previous = None
        memory = _Memory(length=c.sizeof(_Memory))
        if self.kernel.GlobalMemoryStatusEx(c.byref(memory)):
            ram = memory.load
        if self.query and not self.pdh.PdhCollectQueryData(self.query):
            gpu = _busiest(self._values(self.gpu))
            zone = _zone(self._values(self.zone))
        self.last_cpu = cpu
        return " · ".join(f"{key} {value:.0f}{suffix}" if value is not None else f"{key} —"
                          for key, value, suffix in (("CPU", cpu, "%"), ("RAM", ram, "%"),
                                                     ("GPU", gpu, "%"), ("ACPI", zone, "°C")))


class ResourceMonitor:
    def __init__(self):
        self._stop = threading.Event()
        self._worker = None
        self._requested = 0
        self._latest = None
        self._cpu = ()

    def cpu_history(self):
        latest = self._latest
        return self._cpu if latest and time.monotonic() - latest[0] <= 3 else ()

    def status(self):
        if os.name != "nt" or self._stop.is_set():
            return "Нет данных"
        self._requested = time.monotonic()
        if self._worker is None or not self._worker.is_alive():
            self._latest = None
            self._cpu = ()
            self._worker = threading.Thread(target=self._run, name="PupueSystem", daemon=True)
            self._worker.start()
        latest = self._latest
        if latest is None:
            return "Сбор данных…"
        return latest[1] if self._requested - latest[0] <= 3 else "Нет свежих данных"

    def _run(self):
        counters = None
        try:
            counters = _Counters()
            while not self._stop.is_set() and time.monotonic() - self._requested <= 2:
                start = time.monotonic()
                self._latest = start, counters.sample()
                if counters.last_cpu is not None:
                    self._cpu = (*self._cpu[-59:], counters.last_cpu)
                else:
                    self._cpu = ()
                if self._stop.wait(1):
                    break
        except (OSError, ValueError, AttributeError, c.ArgumentError):
            self._stop.set()
        finally:
            if counters:
                counters.close()

    def close(self):
        self._stop.set()
