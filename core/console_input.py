"""Read local Windows console keys and track focus for dashboard rendering."""

import ctypes
import os
import sys
from ctypes import wintypes


class _KeyEvent(ctypes.Structure):
    _fields_ = [("down", ctypes.c_int32), ("repeat", ctypes.c_uint16),
                ("virtual_key", ctypes.c_uint16), ("scan", ctypes.c_uint16),
                ("character", ctypes.c_uint16), ("modifiers", ctypes.c_uint32)]


class _Events(ctypes.Union):
    _fields_ = [("key", _KeyEvent), ("focus", ctypes.c_int32)]


class _InputRecord(ctypes.Structure):
    _fields_ = [("kind", ctypes.c_uint16), ("event", _Events)]


_KEY_EVENT = 0x0001
_FOCUS_EVENT = 0x0010
_GA_ROOT = 2
_TERMINAL_WINDOW_CLASSES = {"CASCADIA_HOSTING_WINDOW_CLASS", "CASCADIA_ROOT_WINDOW"}
_FUNCTIONS = {0x6F + i: f"<f{i}>" for i in range(1, 13)}
_EXTENDED = {0x4B: "-", 0x48: "[", 0x4D: "+", 0x50: "]",
             **{0x3A + i: f"<f{i}>" for i in range(1, 11)}, 0x85: "<f11>", 0x86: "<f12>"}


class _WindowsConsole:
    edge_events = True
    _arrows = {0x25: "-", 0x26: "[", 0x27: "+", 0x28: "]"}

    def __init__(self, handle, kernel, user):
        self._handle = handle
        self._pressed = set()
        self._ready = getattr(kernel, "WaitForSingleObject", None)
        if self._ready is not None:
            self._ready.argtypes = [wintypes.HANDLE, wintypes.DWORD]
            self._ready.restype = wintypes.DWORD
        self._record, self._count = _InputRecord(), wintypes.DWORD()
        self._terminal = bool(os.environ.get("WT_SESSION"))
        self._reported_focus = None
        self._peek, self._read = kernel.PeekConsoleInputW, kernel.ReadConsoleInputW
        for operation in (self._peek, self._read):
            operation.argtypes = [wintypes.HANDLE, ctypes.POINTER(_InputRecord),
                                  wintypes.DWORD, ctypes.POINTER(wintypes.DWORD)]
            operation.restype = wintypes.BOOL
        kernel.GetConsoleWindow.restype = wintypes.HWND
        self._window = kernel.GetConsoleWindow()
        self._foreground = user.GetForegroundWindow
        self._foreground.restype = wintypes.HWND
        self._ancestor = user.GetAncestor
        self._ancestor.argtypes = [wintypes.HWND, wintypes.UINT]
        self._ancestor.restype = wintypes.HWND
        self._visible = user.IsWindowVisible
        self._visible.argtypes = [wintypes.HWND]
        self._visible.restype = wintypes.BOOL
        self._class_name = user.GetClassNameW
        self._class_name.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
        self._class_name.restype = ctypes.c_int

    def __call__(self):
        # No console-host request when the input buffer is known to be empty.
        # Signalled/unsupported handles follow the original non-consuming peek.
        if self._ready is not None and self._ready(self._handle, 0) == 258:  # WAIT_TIMEOUT
            return ""
        record, count = self._record, self._count
        for _ in range(16):
            if not self._peek(self._handle, ctypes.byref(record), 1, ctypes.byref(count)) or not count.value:
                break
            if not self._read(self._handle, ctypes.byref(record), 1, ctypes.byref(count)) or not count.value:
                break
            if record.kind == _FOCUS_EVENT:
                self._reported_focus = bool(record.event.focus)
                if not self._reported_focus:
                    self._pressed.clear()  # Key-up may have been delivered elsewhere.
            elif record.kind == _KEY_EVENT:
                event = record.event.key
                code = event.virtual_key or event.scan or event.character
                if not event.down:
                    self._pressed.discard(code)
                    continue
                character = (self._arrows.get(event.virtual_key) or _FUNCTIONS.get(event.virtual_key)
                             or (chr(event.character) if event.character else ""))
                if not character or code in self._pressed:
                    continue
                self._pressed.add(code)
                self._reported_focus = True
                return character
        return ""

    def focused(self):
        foreground = self._foreground()
        if self._window and self._visible(self._window):
            return foreground == self._window or bool(foreground and self._ancestor(foreground, _GA_ROOT) == self._window)
        if self._terminal and foreground:
            name = ctypes.create_unicode_buffer(128)
            top = self._ancestor(foreground, _GA_ROOT) or foreground
            if self._class_name(top, name, len(name)) and name.value not in _TERMINAL_WINDOW_CLASSES:
                return False
        # ConPTY relays focus events from terminal hosts that implement them.
        return self._reported_focus is not False


def open_console_input(stream=None):
    stream = sys.stdin if stream is None else stream
    if os.name != "nt" or stream is None or not stream.isatty():
        return None
    import msvcrt

    try:
        handle = msvcrt.get_osfhandle(stream.fileno())
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        mode = wintypes.DWORD()
        kernel.GetConsoleMode.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
        kernel.GetConsoleMode.restype = wintypes.BOOL
        if kernel.GetConsoleMode(handle, ctypes.byref(mode)):
            return _WindowsConsole(handle, kernel, ctypes.WinDLL("user32", use_last_error=True))
    except (AttributeError, OSError, ValueError):
        pass

    def read_key():
        if not msvcrt.kbhit():
            return ""
        key = msvcrt.getwch()
        if key in ("\x00", "\xe0"):
            return _EXTENDED.get(ord(msvcrt.getwch()), "")
        return key

    return read_key
