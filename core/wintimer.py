"""
Windows timer resolution helper.

By default Windows only guarantees a ~15.6 ms timer tick, so `time.sleep(0.001)`
in the capture loop really sleeps ~15 ms and `poll_ms: 2` cannot be honoured —
the loop silently runs at ~60 Hz instead of ~500 Hz. `timeBeginPeriod(1)` asks
the scheduler for 1 ms granularity for the lifetime of the process.

The period is restored in `end()`, so the machine is left as it was found.
"""

import ctypes

_winmm = None
_active = False


class TIMECAPS(ctypes.Structure):
    _fields_ = [("wPeriodMin", ctypes.c_uint), ("wPeriodMax", ctypes.c_uint)]


def _lib():
    global _winmm
    if _winmm is None:
        try:
            _winmm = ctypes.WinDLL("winmm", use_last_error=True)
        except OSError:
            _winmm = False
    return _winmm or None


def begin(period_ms=1) -> bool:
    """Ask for `period_ms` timer granularity. Returns True on success."""
    global _active
    lib = _lib()
    if lib is None:
        return False
    try:
        _active = (lib.timeBeginPeriod(int(period_ms)) == 0)
    except Exception:
        _active = False
    return _active


def end():
    """Release the request (safe to call even when begin() failed)."""
    global _active
    lib = _lib()
    if lib is None or not _active:
        return
    try:
        lib.timeEndPeriod(1)
    except Exception:
        pass
    _active = False


def active() -> bool:
    return _active


def min_resolution_ms():
    """Smallest period the system can provide, in ms (None when unavailable)."""
    lib = _lib()
    if lib is None:
        return None
    try:
        caps = TIMECAPS()
        if lib.timeGetDevCaps(ctypes.byref(caps), ctypes.sizeof(caps)) == 0:
            return float(caps.wPeriodMin)
    except Exception:
        pass
    return None
