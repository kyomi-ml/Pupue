"""Measure aggregate reports for one directly attached mouse or the Pupue board."""

import ctypes
import json
import math
import re
import sys
import time
from ctypes import wintypes
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

from . import config, diagnostics
from .hidlink import RawHidLink
from .mouse_check import board_connect_issue, board_handshake_issue


_SCHEMA = "pupue.mouse-bench/1"
_MAX_SECONDS = 900
_MAX_BYTES = 8192
_RAW_FAILURE = 0xFFFFFFFF
_RAW_MOUSE_BYTES = 24
_RAW_MOUSE_BUTTON_FLAGS_OFFSET = 4
_USB_ID = re.compile(r"VID_([0-9a-f]{4})&PID_([0-9a-f]{4})", re.I)


class _RawDeviceItem(ctypes.Structure):
    _fields_ = [("handle", wintypes.HANDLE), ("kind", wintypes.DWORD)]


class _RawRegistration(ctypes.Structure):
    _fields_ = [("page", wintypes.USHORT), ("usage", wintypes.USHORT), ("flags", wintypes.DWORD),
                ("window", wintypes.HWND)]


class _RawHeader(ctypes.Structure):
    _fields_ = [("kind", wintypes.DWORD), ("size", wintypes.DWORD),
                ("device", wintypes.HANDLE), ("input_mode", wintypes.WPARAM)]


@dataclass(frozen=True)
class _DirectMouse:
    handle: int
    name: str


def _bind(library, name, result, *arguments):
    function = getattr(library, name)
    function.restype = result
    function.argtypes = arguments
    return function


def _load_user32():
    if sys.platform != "win32":
        raise OSError("Direct mouse measurement uses Windows Raw Input.")
    return ctypes.WinDLL("user32", use_last_error=True)


def _direct_mice(cfg=None):
    user32 = _load_user32()
    get_list = _bind(user32, "GetRawInputDeviceList", wintypes.UINT, ctypes.POINTER(_RawDeviceItem),
                     ctypes.POINTER(wintypes.UINT), wintypes.UINT)
    get_info = _bind(user32, "GetRawInputDeviceInfoW", wintypes.UINT, wintypes.HANDLE, wintypes.UINT,
                     ctypes.c_void_p, ctypes.POINTER(wintypes.UINT))
    size = ctypes.sizeof(_RawDeviceItem)
    count = wintypes.UINT()
    for _ in range(3):
        if get_list(None, ctypes.byref(count), size) == _RAW_FAILURE:
            raise ctypes.WinError(ctypes.get_last_error())
        if count.value == 0:
            return []
        raw_devices = (_RawDeviceItem * count.value)()
        found = get_list(raw_devices, ctypes.byref(count), size)
        if found != _RAW_FAILURE:
            break
    else:
        raise OSError("Windows mouse enumeration changed during the scan. Retry with the USB devices connected.")

    excluded = {(0x2341, 0x8036), (0x2A03, 0x8036), (config.DEFAULT_VID, config.DEFAULT_PID)}
    if cfg is not None:
        excluded.add((cfg.vid(), cfg.pid()))
    candidates = []
    for entry in raw_devices[:found]:
        if entry.kind != 0 or entry.handle is None:  # RIM_TYPEMOUSE
            continue
        length = wintypes.UINT()
        if get_info(entry.handle, 0x20000007, None, ctypes.byref(length)) == _RAW_FAILURE:  # RIDI_DEVICENAME
            continue
        if not 0 < length.value <= 4096:
            continue
        path_buffer = ctypes.create_unicode_buffer(length.value + 1)
        length.value += 1
        if get_info(entry.handle, 0x20000007, path_buffer, ctypes.byref(length)) == _RAW_FAILURE:
            continue
        path = path_buffer.value
        match = _USB_ID.search(path)
        if match is None or not path.lower().startswith("\\\\?\\hid#"):
            continue
        vid, pid = (int(value, 16) for value in match.groups())
        if (vid, pid) not in excluded:
            candidates.append((path, _DirectMouse(entry.handle, _product_name(vid, pid))))
    return [mouse for _, mouse in sorted(candidates, key=lambda item: item[0])]


def _product_name(vid, pid):
    try:
        import hid

        devices = hid.enumerate(vid, pid)
        for dev in devices:
            product = dev.get("product_string")
            if product:
                label = "".join(char for char in product[:80] if char.isprintable()).strip()
                if label:
                    return label
    except (ImportError, OSError):
        pass
    return "USB mouse"


def list_direct_mice(cfg=None):
    try:
        devices = _direct_mice(cfg)
    except OSError as error:
        print(str(error), file=sys.stderr)
        return 2
    if not devices:
        print("Windows Raw Input found no eligible directly attached USB mouse.", file=sys.stderr)
        return 2
    diagnostics.print_rows([(f"Device {index}", item.name, None) for index, item in enumerate(devices, 1)])
    return 0


def _select_direct_mouse(devices, device):
    if not devices:
        raise ValueError("Windows Raw Input found no eligible directly attached USB mouse.")
    if device is None and len(devices) != 1:
        raise ValueError("More than one USB mouse was found. List the mice and choose the device number.")
    number = 1 if device is None else device
    if type(number) is not int or not 1 <= number <= len(devices):
        raise ValueError("Choose a currently listed direct mouse device number.")
    return devices[number - 1]


class _RawMouseWindow:
    """Count one selected device and optionally inspect its button transitions."""

    def __init__(self, device, *, button_events=None):
        self.device = device.handle
        self.received = 0
        self.removed = False
        self.read_errors = 0
        self.window = None
        user32 = _load_user32()
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        cursor = wintypes.HANDLE
        intptr = ctypes.c_ssize_t
        handler = ctypes.WINFUNCTYPE(intptr, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)

        class WindowClass(ctypes.Structure):
            _fields_ = [("style", wintypes.UINT), ("callback", handler), ("class_extra", ctypes.c_int),
                        ("window_extra", ctypes.c_int), ("instance", wintypes.HINSTANCE), ("icon", wintypes.HICON),
                        ("cursor", cursor), ("brush", wintypes.HBRUSH), ("menu", wintypes.LPCWSTR),
                        ("name", wintypes.LPCWSTR)]

        self._get_raw = _bind(user32, "GetRawInputData", wintypes.UINT, wintypes.HANDLE, wintypes.UINT,
                              ctypes.c_void_p, ctypes.POINTER(wintypes.UINT), wintypes.UINT)
        self._def_proc = _bind(user32, "DefWindowProcW", intptr, wintypes.HWND, wintypes.UINT,
                               wintypes.WPARAM, wintypes.LPARAM)
        self._register = _bind(user32, "RegisterRawInputDevices", wintypes.BOOL,
                               ctypes.POINTER(_RawRegistration), wintypes.UINT, wintypes.UINT)
        self._destroy = _bind(user32, "DestroyWindow", wintypes.BOOL, wintypes.HWND)
        self._unregister_class = _bind(user32, "UnregisterClassW", wintypes.BOOL, wintypes.LPCWSTR,
                                       wintypes.HINSTANCE)
        self._peek = _bind(user32, "PeekMessageW", wintypes.BOOL, ctypes.POINTER(wintypes.MSG),
                           wintypes.HWND, wintypes.UINT, wintypes.UINT, wintypes.UINT)
        self._dispatch = _bind(user32, "DispatchMessageW", intptr, ctypes.POINTER(wintypes.MSG))
        self._wait = _bind(user32, "MsgWaitForMultipleObjectsEx", wintypes.DWORD, wintypes.DWORD,
                           ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD)
        register_class = _bind(user32, "RegisterClassW", wintypes.ATOM, ctypes.POINTER(WindowClass))
        create = _bind(user32, "CreateWindowExW", wintypes.HWND, wintypes.DWORD, wintypes.LPCWSTR,
                       wintypes.LPCWSTR, wintypes.DWORD, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                       wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, ctypes.c_void_p)
        get_instance = _bind(kernel, "GetModuleHandleW", wintypes.HINSTANCE, wintypes.LPCWSTR)

        self._header = _RawHeader()
        self._header_size = ctypes.sizeof(self._header)
        self._read_size = wintypes.UINT(self._header_size)
        self._button_events = button_events
        self._message_time = 0
        if button_events is not None:
            self._button_buffer = (ctypes.c_ubyte * (self._header_size + _RAW_MOUSE_BYTES))()
            self._buttons_offset = self._header_size + _RAW_MOUSE_BUTTON_FLAGS_OFFSET
        self._callback = handler(self._on_message)
        self._instance = get_instance(None)
        self._name = "PupueRawMouseBench"
        window_class = WindowClass(callback=self._callback, instance=self._instance, name=self._name)
        if not register_class(ctypes.byref(window_class)):
            raise ctypes.WinError(ctypes.get_last_error())
        self._registered = False
        try:
            self.window = create(0, self._name, "", 0, 0, 0, 0, 0, wintypes.HWND(-3), None, self._instance, None)
            if not self.window:
                raise ctypes.WinError(ctypes.get_last_error())
            registration = _RawRegistration(1, 2, 0x2100, self.window)  # RIDEV_INPUTSINK | RIDEV_DEVNOTIFY
            if not self._register(ctypes.byref(registration), 1, ctypes.sizeof(registration)):
                raise ctypes.WinError(ctypes.get_last_error())
            self._registered = True
        except BaseException:
            self.close()
            raise

    def _on_message(self, window, message, wparam, lparam):
        if message == 0xFF:  # WM_INPUT
            self._read_size.value = self._header_size
            read = self._get_raw(lparam, 0x10000005, ctypes.byref(self._header), ctypes.byref(self._read_size),
                                 self._header_size)  # RID_HEADER
            if read == self._header_size:
                if self._header.kind == 0 and self._header.device == self.device:
                    self.received += 1
                    if getattr(self, "_button_events", None) is not None:
                        self._read_buttons(lparam)
            else:
                self.read_errors += 1
                if getattr(self, "_button_events", None) is not None:
                    self._button_events(self._message_time, None)
        elif message == 0xFE and wparam == 2 and lparam == self.device:  # removal of the selected mouse
            self.removed = True
        return self._def_proc(window, message, wparam, lparam)

    def _read_buttons(self, handle):
        self._read_size.value = len(self._button_buffer)
        flags = None
        try:
            read = self._get_raw(handle, 0x10000003, self._button_buffer, ctypes.byref(self._read_size),
                                 self._header_size)  # RID_INPUT
            if read != len(self._button_buffer):
                self.read_errors += 1
            else:
                flags = ctypes.c_uint16.from_buffer(self._button_buffer, self._buttons_offset).value & 0x03FF
        finally:
            ctypes.memset(self._button_buffer, 0, len(self._button_buffer))
        if flags is None or flags:
            self._button_events(self._message_time, flags)

    def poll(self, timeout):
        limit = max(0, math.ceil(min(timeout, 0.1) * 1000))
        if self._wait(0, None, limit, 0x04FF, 0x0004) == _RAW_FAILURE:  # QS_ALLINPUT | MWMO_INPUTAVAILABLE
            raise ctypes.WinError(ctypes.get_last_error())
        message = wintypes.MSG()
        for _ in range(512):
            if not self._peek(ctypes.byref(message), self.window, 0, 0, 1):  # PM_REMOVE
                break
            self._message_time = message.time
            self._dispatch(ctypes.byref(message))
        count, self.received = self.received, 0
        return count

    def close(self):
        if self._registered:
            remove = _RawRegistration(1, 2, 0x0001, None)  # RIDEV_REMOVE
            self._register(ctypes.byref(remove), 1, ctypes.sizeof(remove))
            self._registered = False
        if self.window:
            self._destroy(self.window)
            self.window = None
        self._unregister_class(self._name, self._instance)


class _RateSummary:
    def __init__(self):
        self.covered = 0.0
        self.reports = 0
        self.drops = 0
        self.interruptions = 0
        self._time = 0.0
        self._count = 0
        self._active_rates = []

    def add(self, elapsed, count, drops=0):
        # Multiple input batches may share a timestamp. Preserve all events
        # and advance coverage only when the clock advances.
        if elapsed < 0:
            return
        self.covered += elapsed
        self.reports += count
        self.drops += drops
        self._time += elapsed
        self._count += count
        if self._time >= 1:
            if self._count:
                self._active_rates.append(self._count / self._time)
            self._clear_interval()

    def interrupt(self):
        self.interruptions += 1
        self._clear_interval()

    def _clear_interval(self):
        self._time = 0.0
        self._count = 0

    def report(self, source, duration):
        active = sorted(self._active_rates)
        return {"schema": _SCHEMA, "source": source, "duration_s": round(duration, 3),
                "observed_s": round(self.covered, 3), "reports": self.reports,
                "parser_rejections": self.drops if source == "board" else None,
                "interruptions": self.interruptions, "active_windows": len(active),
                "active_p50_per_s": round(active[math.ceil(0.50 * len(active)) - 1], 2) if active else None,
                "active_p95_per_s": round(active[math.ceil(0.95 * len(active)) - 1], 2) if active else None}


def _measure_direct(cfg, seconds, device):
    window = _RawMouseWindow(_select_direct_mouse(_direct_mice(cfg), device))
    rates = _RateSummary()
    # Windows CPython 3.12 monotonic() can be coarser than USB report intervals.
    clock = time.perf_counter
    started = previous = clock()
    try:
        while previous - started < seconds and not window.removed:
            received = window.poll(seconds - (previous - started))
            now = clock()
            if now - previous <= 1:
                rates.add(now - previous, received)
            else:
                rates.interrupt()
            previous = now
        rates.interruptions += window.read_errors + int(window.removed)
        if window.removed:
            print("The selected mouse disconnected during measurement.", file=sys.stderr)
        duration = previous - started
        complete = rates.covered >= duration * 0.9
        if not complete and not window.removed:
            print("Direct Windows measurement has incomplete time coverage.", file=sys.stderr)
        return rates.report("direct", duration), complete and not window.removed
    finally:
        window.close()


def _measure_board(cfg, seconds):
    link = RawHidLink(cfg)
    try:
        if not link.connect():
            raise ValueError(board_connect_issue(link))
        handshake = link.handshake()
        if not handshake.get("ok"):
            raise ValueError(board_handshake_issue(handshake))
        conditions = diagnostics.report_conditions("usb-host", firmware=handshake.get("firmware"),
                                                   protocol=handshake.get("proto"))
        rates = _RateSummary()
        started = now = time.monotonic()
        next_request = started
        previous = None
        while now - started < seconds:
            stats = link.poll_stats(request=now >= next_request)
            if now >= next_request:
                next_request = now + 0.25
            if stats is not None:
                if "firmware" not in conditions or "protocol" not in conditions:
                    reported = diagnostics.report_conditions(firmware=stats.get("firmware"), protocol=stats.get("proto"))
                    for field, value in reported.items():
                        conditions.setdefault(field, value)
                if stats["trigger_on"] or stats["state"]:
                    print("Measurement stopped because the board is armed or busy.", file=sys.stderr)
                    return dict(rates.report("board", now - started), conditions=conditions), False
                if previous is not None:
                    at, reports, drops = previous
                    elapsed = now - at
                    count = (stats["reports"] - reports) & 0xFFFF
                    rejected = (stats["dropped"] - drops) & 0xFFFF
                    if 0 < elapsed <= 1 and rejected <= count <= 10000 * elapsed:
                        rates.add(elapsed, count, rejected)
                    else:
                        rates.interrupt()
                previous = now, stats["reports"], stats["dropped"]
            time.sleep(0.01)
            now = time.monotonic()
        if rates.covered == 0:
            print("The board returned too few status replies to measure the mouse.", file=sys.stderr)
        elif rates.covered < (now - started) * 0.9 - 0.6:
            print("USB Host measurement has incomplete time coverage.", file=sys.stderr)
        rates.interruptions += link.stats_timeout_count
        duration = now - started
        complete = rates.covered > 0 and rates.covered >= duration * 0.9 - 0.6
        return dict(rates.report("board", duration), conditions=conditions), complete
    finally:
        link.close()


def _save_report(report):
    directory = diagnostics.report_folder() / "mouse-bench"
    directory.mkdir(parents=True, exist_ok=True)
    now = datetime.now().astimezone()
    path = directory / f"mouse-{report['source']}-{now:%Y%m%d-%H%M%S-%f}.json"
    config._replace_file(path, (json.dumps(report, indent=2, allow_nan=False) + "\n").encode("utf-8"))
    return path


def _read_report(path, source):
    with Path(path).open("rb") as file:
        raw = file.read(_MAX_BYTES + 1)
    if len(raw) > _MAX_BYTES:
        raise ValueError("Mouse bench report exceeds 8 KiB.")
    report = json.loads(raw)
    if not isinstance(report, dict) or report.get("schema") != _SCHEMA or report.get("source") != source:
        raise ValueError(f"Expected a Pupue {source} mouse bench report.")
    for name in ("duration_s", "observed_s", "reports", "active_windows", "interruptions"):
        value = report.get(name)
        if type(value) not in (int, float) or not 0 <= value <= 100_000_000:
            raise ValueError(f"Invalid mouse bench value for {name}.")
    for name in ("reports", "active_windows", "interruptions"):
        if type(report[name]) is not int:
            raise ValueError(f"Invalid mouse bench count for {name}.")
    if not 0 <= report["observed_s"] <= report["duration_s"] <= _MAX_SECONDS + 1:
        raise ValueError("Invalid measurement coverage in the mouse bench report.")
    for name in ("active_p50_per_s", "active_p95_per_s", "parser_rejections"):
        value = report.get(name)
        if name not in report or (value is not None and (type(value) not in (int, float) or not 0 <= value <= 100_000_000)):
            raise ValueError(f"Invalid mouse bench value for {name}.")
    rejections = report["parser_rejections"]
    if source == "board" and (type(rejections) is not int or rejections > report["reports"]):
        raise ValueError("Invalid board parser rejection count.")
    if source == "direct" and rejections is not None:
        raise ValueError("Direct Windows observations do not measure USB parser rejections.")
    p50, p95 = report["active_p50_per_s"], report["active_p95_per_s"]
    if report["active_windows"]:
        if p50 is None or p95 is None or not 0 < p50 <= p95:
            raise ValueError("Invalid distribution in the mouse bench report.")
    elif p50 is not None or p95 is not None:
        raise ValueError("Mouse bench report has rates without active windows.")
    conditions = diagnostics.normalize_conditions(report.get("conditions"))
    if conditions.get("topology") not in (None, "usb-direct" if source == "direct" else "usb-host"):
        raise ValueError("Mouse bench connection mode disagrees with the source.")
    if "complete" in report and type(report["complete"]) is not bool:
        raise ValueError("Mouse bench completion must be a boolean.")
    requested = report.get("requested_duration_s")
    if "requested_duration_s" in report and (type(requested) not in (int, float) or not 1 <= requested <= _MAX_SECONDS):
        raise ValueError("Mouse bench requested duration is invalid.")
    report["conditions"] = conditions
    return report


def _summary_rows(report):
    return [("Reports", str(report["reports"]), None),
            ("Measured time", f"{report['observed_s']:.1f} / {report['duration_s']:.1f} s", None),
            ("Active windows", str(report["active_windows"]), None),
            ("Interruptions", str(report["interruptions"]), None)]


def run_mouse_bench(cfg, *, source, seconds=300.0, device=None, configured_polling_hz=None):
    """Measure reports at one layer, saving aggregate values only."""
    try:
        if not math.isfinite(seconds) or not 1 <= seconds <= _MAX_SECONDS:
            raise ValueError(f"Set a mouse bench duration between 1 and {_MAX_SECONDS} seconds.")
        if source not in ("direct", "board"):
            raise ValueError("Choose direct or board mouse measurement.")
        if device is not None and source != "direct":
            raise ValueError("A device number applies only to direct Windows mouse measurement.")
        conditions = diagnostics.report_conditions("usb-direct" if source == "direct" else "usb-host",
                                                   configured_polling_hz=configured_polling_hz)
        if configured_polling_hz is not None and "configured_polling_hz" not in conditions:
            raise ValueError("Set the configured mouse polling rate between 1 and 10000 Hz.")
        print(f"Measuring {source} mouse reports for {seconds:g} seconds. Use the same movement in each measurement.",
              flush=True)
        if source == "direct":
            report, complete = _measure_direct(cfg, seconds, device)
        else:
            report, complete = _measure_board(cfg, seconds)
        report["conditions"] = {**conditions, **report.get("conditions", {})}
        report["complete"] = complete
        report["requested_duration_s"] = seconds
        path = _save_report(report)
        diagnostics.print_rows(_summary_rows(report) + diagnostics.condition_rows(report["conditions"])
                               + [("Local report", str(path), None)])
        return 0 if complete else 2
    except KeyboardInterrupt:
        print("Mouse measurement canceled.", file=sys.stderr)
        return 2
    except (OSError, ValueError, UnicodeError) as error:
        print(f"Mouse measurement unavailable. {error}", file=sys.stderr)
        return 2


def compare_mouse_bench(direct_path, board_path):
    direct, board = _read_report(direct_path, "direct"), _read_report(board_path, "board")
    rows = [("Measures", "Windows Raw Input events / USB Host input reports; rates are observed at different layers.", None)]
    for label, key in (("Duration (s)", "duration_s"), ("Measured (s)", "observed_s"), ("Reports", "reports"),
                       ("Active windows", "active_windows"), ("Interruptions", "interruptions"),
                       ("Active p50 / s", "active_p50_per_s"), ("Active p95 / s", "active_p95_per_s")):
        values = ("unavailable" if report[key] is None else f"{report[key]:g}" for report in (direct, board))
        rows.append((label, " / ".join(values), None))
    rows.append(("Parser rejections", f"Windows not measured / board {board['parser_rejections']}", None))
    direct_conditions, board_conditions = direct["conditions"], board["conditions"]
    rates = [condition.get("configured_polling_hz") for condition in (direct_conditions, board_conditions)]
    if any(value is not None for value in rates):
        values = " / ".join(f"{value} Hz" if value is not None else "unrecorded" for value in rates)
        rows.append(("Configured rates", values, None))
    for label, key in (("Board firmware", "firmware"), ("USB protocol", "protocol")):
        if key in board_conditions:
            rows.append((label, str(board_conditions[key]), None))
    rows.extend(diagnostics.condition_warnings(direct_conditions, board_conditions, compare_topology=False))
    if any(report.get("complete") is False or report["interruptions"] or report["observed_s"] < report["duration_s"] * 0.9
           for report in (direct, board)):
        rows.append(("Coverage", "At least one recording ended early or has gaps or interruptions.", "warn"))
    requested = [report.get("requested_duration_s") for report in (direct, board)]
    if all(value is not None for value in requested) and requested[0] != requested[1]:
        rows.append(("Run duration", "The requested durations differ.", "warn"))
    if min(direct["active_windows"], board["active_windows"]) < 5:
        rows.append(("Sample", "Few active windows. Repeat with physical movement on both connections.", "warn"))
    return rows


def run_mouse_bench_comparison(direct_path, board_path):
    try:
        diagnostics.print_rows(compare_mouse_bench(direct_path, board_path))
        return 0
    except (OSError, ValueError, UnicodeError) as error:
        print(f"Mouse bench comparison unavailable. {error}", file=sys.stderr)
        return 2
