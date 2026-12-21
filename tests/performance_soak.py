"""Windows terminal soak: synthetic data and a memory sink only. Run via python -B."""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import sys
import time


class Memory(c.Structure):
    _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [
        (name, c.c_size_t) for name in (
            "peak_ws", "ws", "peak_pool", "pool", "peak_nonpaged", "nonpaged",
            "pagefile", "peak_pagefile", "private")]


class Counters:
    def __init__(self):
        dll = c.WinDLL("kernel32", use_last_error=True)

        def bind(name, result, *args):
            operation = getattr(dll, name)
            operation.restype, operation.argtypes = result, args
            return operation

        self.process = bind("GetCurrentProcess", w.HANDLE)()
        self.memory = bind("K32GetProcessMemoryInfo", w.BOOL, w.HANDLE, c.POINTER(Memory), w.DWORD)
        self.handles = bind("GetProcessHandleCount", w.BOOL, w.HANDLE, c.POINTER(w.DWORD))
        self.open = bind("OpenThread", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
        self.close = bind("CloseHandle", w.BOOL, w.HANDLE)
        self.times = bind("GetThreadTimes", w.BOOL, w.HANDLE, *([c.POINTER(c.c_uint64)] * 4))

    def sample(self):
        info, count = Memory(), w.DWORD()
        info.cb = c.sizeof(info)
        if not (self.memory(self.process, c.byref(info), info.cb)
                and self.handles(self.process, c.byref(count))):
            raise c.WinError(c.get_last_error())
        return dict(private_bytes=info.private, working_set_bytes=info.ws, handles=count.value)

    def writer_time(self, handle):
        created, ended, kernel, user = (c.c_uint64() for _ in range(4))
        if not self.times(handle, c.byref(created), c.byref(ended), c.byref(kernel), c.byref(user)):
            raise c.WinError(c.get_last_error())
        return (kernel.value + user.value) * 1e-7


class Sink:
    encoding = "utf-8"
    writes = amount = 0

    def write(self, text):
        self.writes += 1
        self.amount += len(text.encode("utf-8"))
        return len(text)

    def flush(self):
        pass


def run(root, seconds):
    sys.path.insert(0, str(root))
    from core import __version__
    from core.terminal_panel import TerminalPanel
    from core.ui.async_panel import AsyncPanel

    counters, sink = Counters(), Sink()
    before = counters.sample()
    focused, size = True, (120, 30)
    target = TerminalPanel(sink, lambda: None, lambda: os.terminal_size(size),
                           animate=False, focus=lambda: focused)
    panel = AsyncPanel(target)
    writer = None
    controls = ("[P] Pause", "[D] Diagnostics", "[/] Команды", "[H] Помощь", "[K] Кратко",
                "[S] Настройки", "[U] Профили", "[T] Stop colour check",
                "[F] Firmware wizard")
    rows = [("Gate [G]", "xbutton2", "brand"), ("Session", "Monitoring", "good"),
            ("Controller", "Offline by request", "muted"), ("Capture", "fixture · display 1 · 5×5 · 60 fps", "good"),
            ("Last frame", "No match", "muted"), ("Frames", "", None), ("Trigger", "off", "muted"),
            ("FPS · 30 с", "Мин. 59 · Сред. 59,9 · Макс. 60 FPS", "brand"), ("Profile", "Основной", None)]
    samples = []
    frames = calls = blocks = 0
    previous = -1
    longest = 0.0
    try:
        writer = counters.open(0x0800, False, panel._thread.native_id)  # THREAD_QUERY_LIMITED_INFORMATION
        if not writer:
            raise c.WinError(c.get_last_error())
        panel.set_history([60, 59, 60, 60, 60] * 6)
        for line in ("Synthetic status", "Waiting for a frame", "View only"):
            panel.write_log(line)
        start = time.perf_counter()
        main0, writer0, process0 = time.thread_time(), counters.writer_time(writer), time.process_time()

        def snapshot():
            return dict(elapsed_s=round(time.perf_counter() - start, 4),
                        process_cpu_s=round(time.process_time() - process0, 5),
                        caller_cpu_s=round(time.thread_time() - main0, 5),
                        writer_cpu_s=round(counters.writer_time(writer) - writer0, 5),
                        writes=sink.writes, output_bytes=sink.amount, **counters.sample())

        samples.append(snapshot())
        checkpoint = 10
        while True:
            now = time.perf_counter()
            elapsed = now - start
            if elapsed >= seconds:
                break
            if elapsed >= checkpoint:
                samples.append(snapshot())
                checkpoint += 10
            # Every ten seconds: large and narrow layouts, focus loss and
            # recovery, a diagnostics view. Alternate static and moving text.
            slot = int(elapsed)
            change = slot != previous
            if change:
                previous = slot
                size = ((120, 30), (80, 25), (57, 18), (120, 30), (120, 30))[slot // 2 % 5]
                focused = slot % 10 < 5
                if slot % 10 == 0:
                    panel.configure(theme="aqua", speed="normal", shimmer=bool(slot // 10 % 2),
                                    fps_cap=60, eco=False)
            frames = int(elapsed * 60) + 1
            if change or panel.ready_to_render():
                rows[5] = ("Frames", f"{frames} captured · 0 errors", None)
                heading = "Diagnostics" if slot % 10 == 4 else None
                panel.render(rows, controls, heading=heading, force=change)
                calls += 1
            duration = time.perf_counter() - now
            longest = max(longest, duration)
            blocks += duration > 0.1
            if panel.closed:
                raise RuntimeError(f"terminal closed early: {panel.error}")
            time.sleep(min(0.002, seconds - elapsed))
        samples.append(snapshot())
    finally:
        panel.close()
        if writer:
            counters.close(writer)
    if panel.error or not sink.writes or panel._thread.is_alive():
        raise RuntimeError("writer failure")
    end = samples[-1]
    warm = samples[2] if seconds >= 40 else samples[0]
    return dict(version=__version__, duration_s=end["elapsed_s"], synthetic_hz=60,
                frames=frames, submissions=calls, caller_blocks_over_100ms=blocks,
                longest_caller_ms=round(longest * 1000, 3),
                cpu_percent_of_one_core={k: round(end[k + "_cpu_s"] * 100 / end["elapsed_s"], 3)
                                         for k in ("process", "caller", "writer")},
                output_bytes=end["output_bytes"], writes=end["writes"],
                warmup_s=warm["elapsed_s"], warm_private_delta=end["private_bytes"] - warm["private_bytes"],
                warm_handle_delta=end["handles"] - warm["handles"],
                before_open=before, after_close=counters.sample(), samples=samples)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--seconds", type=int, default=300, choices=range(1, 1801), metavar="N")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    result = run(args.root.resolve(strict=True), args.seconds)
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in result.items() if k != "samples"}))
