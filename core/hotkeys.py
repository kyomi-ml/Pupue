"""
Hotkeys via ctypes GetAsyncKeyState (no external deps).

Supports:
  * physical mouse buttons: XButton1 / XButton2
  * named keys: F10, etc.
  * combos: "ctrl+shift+x", "ctrl+alt+q"

Improvement #10: a dedicated kill key (disarm without exiting) separate from
the exit key.
"""

import ctypes
import os
import threading
from ctypes import wintypes
from functools import lru_cache

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

GET_KEY_DOWN = 0x8000

VK = {
    "lmb": 0x01, "left": 0x01,
    "rmb": 0x02, "right": 0x02,
    "mmb": 0x04, "middle": 0x04,
    "xbutton1": 0x05,
    "xbutton2": 0x06,
    "ctrl": 0x11, "control": 0x11,
    "shift": 0x10,
    "alt": 0x12,
    # left/right specific modifiers (a game may bind them differently)
    "lctrl": 0xA2, "rctrl": 0xA3,
    "lshift": 0xA0, "rshift": 0xA1,
    "lalt": 0xA4, "ralt": 0xA5,
    "leftalt": 0xA4, "rightalt": 0xA5,
    "space": 0x20,
    "esc": 0x1B, "escape": 0x1B,
}
# F1..F24
for _i in range(1, 25):
    VK["f%d" % _i] = 0x6F + _i
# a-z, 0-9
for _i in range(26):
    VK[chr(ord("a") + _i)] = 0x41 + _i
for _i in range(10):
    VK[str(_i)] = 0x30 + _i


def _vk(name) -> int:
    """Name ("xbutton2", "f10", "k") or raw code ("0x06", "6") -> VK, else None.

    Accepting the numeric form means hotkey lists written for other tools
    (`"trigger_hotkey": "0x06"`) can be pasted straight in.
    """
    s = str(name).strip().lower()
    if s in VK:
        return VK[s]
    try:
        vk = int(s, 16) if s.startswith("0x") else int(s, 10)
    except (TypeError, ValueError):
        return None
    return vk if 0 < vk < 0x100 else None


def is_down(name: str) -> bool:
    vk = _vk(name)
    if vk is None:
        return False
    return bool(user32.GetAsyncKeyState(vk) & GET_KEY_DOWN)


def combo_down(spec: str) -> bool:
    """All parts of 'ctrl+shift+x' held simultaneously."""
    parts = [p for p in str(spec).lower().split("+") if p]
    if not parts:
        return False
    return all(is_down(p) for p in parts)


@lru_cache(maxsize=1)
def _foreground_api():
    user32.GetForegroundWindow.restype = wintypes.HWND
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD,
                                                    wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    kernel32.QueryFullProcessImageNameW.restype = wintypes.BOOL
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]


def foreground_process():
    """Return the foreground executable name, or an empty string on failure."""
    try:
        _foreground_api()
        window = user32.GetForegroundWindow()
        if not window:
            return ""
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(window, ctypes.byref(pid))
        process = kernel32.OpenProcess(0x1000, False, pid.value) if pid.value else None
        if not process:
            return ""
        try:
            buffer = ctypes.create_unicode_buffer(1024)
            size = wintypes.DWORD(len(buffer))
            if (kernel32.QueryFullProcessImageNameW(process, 0, buffer, ctypes.byref(size))
                    and user32.GetForegroundWindow() == window):
                return os.path.basename(buffer.value).lower()
        finally:
            kernel32.CloseHandle(process)
    except (OSError, ValueError):
        pass
    return ""


def beep(freq: int, duration_ms: int) -> None:
    """Beep without blocking the trigger loop (Beep() sleeps for the duration)."""
    def _run():
        try:
            kernel32.Beep(int(freq), int(duration_ms))
        except Exception:
            pass

    threading.Thread(target=_run, name="pupue-beep", daemon=True).start()
