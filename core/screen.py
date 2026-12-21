"""DPI-aware capture of a small screen region with MSS."""

import ctypes
import threading
import time
from contextlib import contextmanager
from ctypes import wintypes


# --- screen size (DPI aware) -------------------------------------------------
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
DPI_AWARE = None          # None = unknown/unavailable, True/False = result

_get_tick_count = kernel32.GetTickCount64
_get_tick_count.argtypes = ()
_get_tick_count.restype = ctypes.c_uint64
_get_unbiased_time = kernel32.QueryUnbiasedInterruptTime
_get_unbiased_time.argtypes = (ctypes.POINTER(ctypes.c_uint64),)
_get_unbiased_time.restype = wintypes.BOOL


class _MonitorInfo(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("monitor", wintypes.RECT),
                ("work_area", wintypes.RECT), ("flags", wintypes.DWORD),
                ("name", wintypes.WCHAR * 32)]


_MonitorCallback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HMONITOR, wintypes.HDC,
                                    ctypes.POINTER(wintypes.RECT), wintypes.LPARAM)
_enum_monitors = user32.EnumDisplayMonitors
_enum_monitors.argtypes = (wintypes.HDC, ctypes.POINTER(wintypes.RECT),
                          _MonitorCallback, wintypes.LPARAM)
_enum_monitors.restype = wintypes.BOOL
_monitor_info = user32.GetMonitorInfoW
_monitor_info.argtypes = (wintypes.HMONITOR, ctypes.POINTER(_MonitorInfo))
_monitor_info.restype = wintypes.BOOL


def set_dpi_aware():
    """Make this process per-monitor DPI aware (idempotent, never raises)."""
    global DPI_AWARE
    if DPI_AWARE is not None:
        return DPI_AWARE
    try:
        user32.SetProcessDPIAware()          # Vista+ fallback
        DPI_AWARE = True
    except Exception:
        DPI_AWARE = False
    try:
        shcore = ctypes.WinDLL("shcore", use_last_error=True)
        shcore.SetProcessDpiAwareness.argtypes = [ctypes.c_int]
        shcore.SetProcessDpiAwareness.restype = ctypes.c_long
        hr = shcore.SetProcessDpiAwareness(2)     # per-monitor aware
        # S_OK (0) or E_ACCESSDENIED (already set) are both fine
        if hr in (0, -2147024891):
            DPI_AWARE = True
    except Exception:
        pass
    return DPI_AWARE


set_dpi_aware()


def _sleep_offset_ms():
    """Difference between Windows uptime and time spent in the working state."""
    awake = ctypes.c_uint64()
    if not _get_unbiased_time(ctypes.byref(awake)):
        return None
    return _get_tick_count() - awake.value / 10_000


def _display_layout():
    """Read monitor identities, desktop coordinates and the primary flag in one pass."""
    displays = []
    incomplete = False

    @_MonitorCallback
    def collect(handle, _dc, _rect, _context):
        nonlocal incomplete
        info = _MonitorInfo(size=ctypes.sizeof(_MonitorInfo))
        if not _monitor_info(handle, ctypes.byref(info)):
            incomplete = True
            return False
        rect = info.monitor
        displays.append((info.name, rect.left, rect.top, rect.right, rect.bottom, info.flags))
        return True

    if not _enum_monitors(None, None, collect, 0) or incomplete or not displays:
        return None
    return tuple(sorted(displays))


class _LayoutProbe:
    """One outstanding monitor query and at most one waiting request."""
    def __init__(self):
        self._request = threading.Event()
        self._revision = 0
        self._closing = False
        self.latest = None
        self.max_ms = 0.0
        self.slow = 0
        self.thread = threading.Thread(target=self._run, name="Pupue displays", daemon=True)

    def request(self):
        self._request.set()

    def invalidate(self):
        # A query started before sleep cannot replace the post-resume layout.
        self._revision += 1
        self.latest = None

    def _run(self):
        while self._request.wait():
            self._request.clear()
            if self._closing:
                return
            revision = self._revision
            start = time.perf_counter()
            try:
                layout = _display_layout()
            except (OSError, ctypes.ArgumentError):
                layout = None
            elapsed = (time.perf_counter() - start) * 1000
            self.max_ms = max(self.max_ms, elapsed)
            self.slow += elapsed > 100
            if layout is not None and not self._closing:
                self.latest = (revision, layout)

    def close(self):
        self._closing = True
        self._request.set()
        self.thread.join(timeout=0.1)


class CaptureEnvironment:
    """Watch power and geometry independently of the capture backend's cached handles."""

    def __init__(self, clock=time.monotonic):
        self._clock = clock
        self._sleep_offset = _sleep_offset_ms()
        self._wake_offset = None
        self._layout = _display_layout()
        self._next_display_poll = 0.0
        self._probe = self._seen = None

    @contextmanager
    def monitor(self):
        """Keep normal layout checks off the foreground thread of a live session."""
        probe = _LayoutProbe()
        try:
            probe.thread.start()
        except RuntimeError:
            # Synchronous monitoring is still available under thread exhaustion.
            yield
            return
        self._probe = probe
        try:
            yield
        finally:
            self._probe = self._seen = None
            probe.close()

    def _slept(self, offset):
        # GetTickCount64 and unbiased interrupt time have clock-tick granularity.
        return (offset is not None and self._sleep_offset is not None
                and offset - self._sleep_offset >= 250)

    def resume_pending(self):
        """Observe a wake without consuming it, including from the worker thread."""
        return self._wake_offset is not None or self._slept(_sleep_offset_ms())

    def acknowledge_resume(self):
        """Clear the wake after the session has suspended controller output."""
        if self._wake_offset is not None:
            self._sleep_offset = self._wake_offset
            self._wake_offset = None

    def poll(self, now=None):
        """Return ``resume`` or ``display`` when capture handles need reopening."""
        now = self._clock() if now is None else now
        offset = _sleep_offset_ms()
        if self._sleep_offset is None:
            self._sleep_offset = offset
        if self._wake_offset is None and self._slept(offset):
            self._wake_offset = offset
        wake = self._wake_offset is not None
        changed = False
        probe = self._probe
        layout = None
        if wake or now >= self._next_display_poll:
            self._next_display_poll = now + 0.5
            if probe is None or wake or not probe.thread.is_alive():
                # Keep the original synchronous checks on power resume.
                if probe is not None:
                    probe.invalidate()
                layout = _display_layout()
            else:
                probe.request()
        if probe is not None and not wake:
            sample = probe.latest
            if sample is not None and sample is not self._seen:
                self._seen = sample
                if sample[0] == probe._revision:
                    layout = sample[1]
        if layout is not None:
            changed = self._layout is not None and layout != self._layout
            self._layout = layout
        if wake:
            return "resume"
        return "display" if changed else None


def screen_size():
    """(width, height) in physical pixels of the primary monitor."""
    w = int(user32.GetSystemMetrics(0))
    h = int(user32.GetSystemMetrics(1))
    return (max(1, w), max(1, h))


def dpi_scale():
    """System DPI scale (1.0 = 96 DPI); never raises."""
    try:
        getter = getattr(user32, "GetDpiForSystem", None)
        if getter is not None:
            getter.restype = ctypes.c_uint
            dpi = int(getter())
            if dpi > 0:
                return dpi / 96.0
    except Exception:
        pass
    try:
        gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
        hdc = user32.GetDC(0)
        if hdc:
            try:
                dpi = int(gdi32.GetDeviceCaps(hdc, 88))   # LOGPIXELSX
                if dpi > 0:
                    return dpi / 96.0
            finally:
                user32.ReleaseDC(0, hdc)
    except Exception:
        pass
    return 1.0


def _mss_displays():
    from mss import mss as mss_cls

    with mss_cls() as capture:
        return _primary_first(capture.monitors)


def _primary_first(monitors):
    displays = list(monitors[1:])
    primary = next((i for i, m in enumerate(displays) if m.get("is_primary")), None)
    if primary is None:
        primary = next((i for i, m in enumerate(displays)
                        if m["left"] == 0 and m["top"] == 0), None)
    if primary:
        displays.insert(0, displays.pop(primary))
    return displays


def _display_scale_pct(left, top, width, height):
    """Windows display scaling percentage for this desktop rectangle, if known."""
    try:
        find_monitor = user32.MonitorFromRect
        find_monitor.argtypes = [ctypes.POINTER(wintypes.RECT), wintypes.DWORD]
        find_monitor.restype = wintypes.HMONITOR
        rect = wintypes.RECT(left, top, left + width, top + height)
        handle = find_monitor(ctypes.byref(rect), 0)  # MONITOR_DEFAULTTONULL
        if not handle:
            return None

        get_scale = ctypes.WinDLL("shcore").GetScaleFactorForMonitor
        get_scale.argtypes = [wintypes.HMONITOR, ctypes.POINTER(ctypes.c_int)]
        get_scale.restype = ctypes.c_long  # HRESULT
        scale = ctypes.c_int()
        if get_scale(handle, ctypes.byref(scale)) == 0 and scale.value > 0:
            return scale.value
    except (AttributeError, OSError):
        pass
    return None


def monitor_rect(monitor=1):
    """(left, top, width, height) of monitor N (1 = primary).

    Index 1 is the primary; the other displays follow the order from mss.
    An unavailable index falls back to the primary geometry from GetSystemMetrics.
    """
    index = max(1, int(monitor or 1))
    if index <= 1:
        w, h = screen_size()
        return (0, 0, w, h)
    try:
        displays = _mss_displays()
        if index <= len(displays):
            m = displays[index - 1]
            return (int(m["left"]), int(m["top"]),
                    max(1, int(m["width"])), max(1, int(m["height"])))
    except Exception:
        pass
    w, h = screen_size()
    return (0, 0, w, h)


def monitor_size(monitor=1):
    """(width, height) of the selected monitor, in physical pixels."""
    _left, _top, w, h = monitor_rect(monitor)
    return (w, h)


def list_monitors():
    """Monitor geometry and effective UI scaling, indexed like monitor_rect()."""
    try:
        displays = _mss_displays()
    except Exception:
        displays = []
    if not displays:
        w, h = screen_size()
        displays = [{"left": 0, "top": 0, "width": w, "height": h}]
    monitors = []
    for index, display in enumerate(displays, start=1):
        left, top, width, height = (int(display[key])
                                    for key in ("left", "top", "width", "height"))
        scale = _display_scale_pct(left, top, width, height)
        if scale is None and index == 1:
            scale = round(dpi_scale() * 100)
        monitors.append({
            "index": index, "primary": index == 1,
            "left": left, "top": top, "width": width, "height": height,
            "dpi": round(96 * scale / 100) if scale is not None else None,
            "scale_pct": scale,
        })
    return monitors


def dims(size, height=None):
    """Normalise a zone size to ``(width, height)`` in pixels.

    Accepts a scalar (square), a ``(w, h)`` pair, or a width plus a separate
    height argument. Clamped to at least 1 px per axis - a 0-wide grab is
    useless, and a negative one would throw inside every backend.
    """
    if height is None:
        if isinstance(size, (tuple, list)):
            width, height = (int(size[0]), int(size[1]))
        else:
            width = height = int(size)
    else:
        width, height = int(size), int(height)
    return (max(1, width), max(1, height))


def zone_box(size, monitor=1, offset_x=0, offset_y=0, height=None):
    """(left, top, width, height) of the centre zone on the chosen monitor.

    ``size`` is the box size in pixels: a scalar gives a square, a ``(w, h)``
    pair (or ``size`` plus ``height``) gives an independent width and height -
    a tall narrow strip like ``(3, 10)`` works exactly like a square one.

    The box is centred on the monitor and shrunk to fit it when the request is
    larger than the display. ``offset_x``/``offset_y`` move it away from the
    centre (clamped so the whole box stays on that monitor).
    """
    return _zone_in_rect(size, monitor_rect(monitor), offset_x, offset_y, height)


def _zone_in_rect(size, rect, offset_x, offset_y, height):
    mx, my, w, h = rect
    bw, bh = dims(size, height)
    bw = min(bw, w)
    bh = min(bh, h)
    left = mx + w // 2 - bw // 2 + int(offset_x or 0)
    top = my + h // 2 - bh // 2 + int(offset_y or 0)
    left = max(mx, min(mx + w - bw, left))
    top = max(my, min(my + h - bh, top))
    return (left, top, bw, bh)


def center_pixel(monitor=1):
    """(x, y) of the single center pixel of the selected monitor."""
    mx, my, w, h = monitor_rect(monitor)
    return (mx + w // 2, my + h // 2)


# --- mss backend (zone-only) -------------------------------------------------
class MssCapture:
    name = "mss"

    def __init__(self, size, monitor=1, offset_x=0, offset_y=0, height=None):
        from mss import mss as mss_cls
        from numpy import ndarray, uint8

        def array_frame(data, region, *, size=None):
            width, height = (region["width"], region["height"]) if size is None else size
            # MSS owns the GDI buffer and provides a new bytearray on every grab.
            # The array keeps that snapshot alive without another pixel copy.
            return ndarray((height, width, 4), dtype=uint8, buffer=data)

        self._mss = mss_cls()
        self._mss.cls_image = array_frame
        self._grab = self._mss.grab
        self.monitor = max(1, int(monitor or 1))
        self.offset_x = int(offset_x or 0)
        self.offset_y = int(offset_y or 0)
        self.zone_size = None
        self._height = height
        self.frames = 0
        self.errors = 0
        self.dropped = 0
        self.last_grab_ms = 0.0
        self.last_frame_age_ms = 0.0
        self.last_frame_ts = 0.0
        try:
            self._display_rect = None
            if self.monitor > 1:
                displays = _primary_first(self._mss.monitors)
                if self.monitor <= len(displays):
                    display = displays[self.monitor - 1]
                    self._display_rect = (int(display["left"]), int(display["top"]),
                                          max(1, int(display["width"])), max(1, int(display["height"])))
                else:
                    self.monitor = 1
            self.set_zone(size, height)
        except Exception:
            self.close()
            raise

    def telemetry(self):
        return {
            "frames": self.frames,
            "errors": self.errors,
            "dropped": self.dropped,
            "last_grab_ms": round(self.last_grab_ms, 3),
            "last_frame_age_ms": round(self.last_frame_age_ms, 1),
        }

    def set_zone(self, size, height=None):
        rect = self._display_rect if self._display_rect is not None else monitor_rect(1)
        left, top, width, height = _zone_in_rect(
            size, rect, self.offset_x, self.offset_y, height)
        self.zone_size = (width, height)
        self._mon = {"left": left, "top": top,
                     "width": width, "height": height}

    @property
    def box(self):
        return (self._mon["left"], self._mon["top"],
                self._mon["width"], self._mon["height"])

    def grab(self):
        t0 = time.monotonic()
        try:
            frame = self._grab(self._mon)
        except Exception:
            self.errors += 1
            raise
        self.frames += 1
        self.last_frame_ts = time.monotonic()
        self.last_grab_ms = (self.last_frame_ts - t0) * 1000.0
        return frame

    def close(self):
        try:
            self._mss.close()
        except Exception:
            pass


def make_capture(size, monitor=1, offset_x=0, offset_y=0, height=None):
    """Open the configured capture rectangle using MSS."""
    try:
        return MssCapture(size, monitor, offset_x, offset_y, height)
    except Exception as error:
        raise RuntimeError(f"MSS capture unavailable: {error}") from error


def _interactive_desktop():
    """Only permit a new duplication session on the normal Windows desktop."""
    open_input = user32.OpenInputDesktop
    open_input.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
    open_input.restype = wintypes.HANDLE
    close = user32.CloseDesktop
    close.argtypes = (wintypes.HANDLE,)
    close.restype = wintypes.BOOL
    query = user32.GetUserObjectInformationW
    query.argtypes = (wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD,
                      ctypes.POINTER(wintypes.DWORD))
    query.restype = wintypes.BOOL
    desktop = open_input(0, False, 1)  # DESKTOP_READOBJECTS
    if not desktop:
        return False
    try:
        name, length = ctypes.create_unicode_buffer(256), wintypes.DWORD()
        return bool(query(desktop, 2, name, ctypes.sizeof(name), ctypes.byref(length))
                    and name.value.casefold() == "default")  # UOI_NAME
    finally:
        close(desktop)
