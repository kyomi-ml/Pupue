"""Temporarily reduce the font in a private, visible Windows console."""
import ctypes
import os
import sys
from ctypes import wintypes as wt


class _Font(ctypes.Structure):
    # CONSOLE_FONT_INFOEX, with the two SHORTs of dwFontSize written inline.
    _fields_ = [("size", wt.ULONG), ("index", wt.DWORD), ("width", wt.SHORT),
                ("height", wt.SHORT), ("family", wt.UINT), ("weight", wt.UINT),
                ("face", wt.WCHAR * 32)]

    def signature(self):
        return self.index, self.width, self.height, self.family, self.weight, self.face


def _function(fn, result, *args):
    fn.restype = result
    fn.argtypes = args
    return fn


def _own_bootloader(kernel, pid):
    """A PyInstaller one-file launch leaves an identical parent EXE attached."""
    if not getattr(sys, "frozen", False) or not hasattr(sys, "_MEIPASS") or pid != os.getppid():
        return False
    open_process = _function(kernel.OpenProcess, wt.HANDLE, wt.DWORD, wt.BOOL, wt.DWORD)
    query = _function(kernel.QueryFullProcessImageNameW, wt.BOOL, wt.HANDLE, wt.DWORD,
                      wt.LPWSTR, ctypes.POINTER(wt.DWORD))
    close = _function(kernel.CloseHandle, wt.BOOL, wt.HANDLE)
    handle = open_process(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not handle:
        return False
    try:
        name = ctypes.create_unicode_buffer(32768)
        size = wt.DWORD(len(name))
        return bool(query(handle, 0, name, ctypes.byref(size))
                    and os.path.normcase(name.value) == os.path.normcase(sys.executable))
    finally:
        close(handle)


def _private_console(kernel, user):
    window = _function(kernel.GetConsoleWindow, wt.HWND)()
    if not window or not _function(user.IsWindowVisible, wt.BOOL, wt.HWND)(window):
        return False  # A pseudoconsole has no visible local console window.
    clients = (wt.DWORD * 2)()
    count = _function(kernel.GetConsoleProcessList, wt.DWORD, ctypes.POINTER(wt.DWORD), wt.DWORD)(
        clients, len(clients))
    if count not in (1, 2) or os.getpid() not in clients[:count]:
        return False
    return all(pid == os.getpid() or _own_bootloader(kernel, pid) for pid in clients[:count])


def _access(stream):
    if (os.name != "nt" or stream is not sys.stdout or not stream.isatty()
            or any(os.environ.get(key) for key in ("WT_SESSION", "TERM_PROGRAM", "ConEmuPID"))):
        return None
    import msvcrt

    kernel = ctypes.WinDLL("kernel32", winmode=0x800)
    user = ctypes.WinDLL("user32", winmode=0x800)
    if not _private_console(kernel, user):
        return None
    handle = msvcrt.get_osfhandle(stream.fileno())
    args = wt.HANDLE, wt.BOOL, ctypes.POINTER(_Font)
    read = _function(kernel.GetCurrentConsoleFontEx, wt.BOOL, *args)
    write = _function(kernel.SetCurrentConsoleFontEx, wt.BOOL, *args)

    def current():
        font = _Font(size=ctypes.sizeof(_Font))
        if not read(handle, False, ctypes.byref(font)):
            raise OSError("Console font unavailable")
        return font

    def apply(font):
        return bool(write(handle, False, ctypes.byref(font)))

    return current, apply


def _noop():
    pass


# The application can start a second terminal session when settings change.
# Keep a user adjustment, or an uncertain restoration, for the process lifetime.
_skip = False
_ERRORS = (OSError, ValueError, AttributeError, TypeError, ctypes.ArgumentError)


def adjust(stream):
    """Acquire one temporary adjustment and return an idempotent close callback."""
    global _skip
    if _skip:
        return _noop
    try:
        access = _access(stream)
        if not access:
            return _noop
        read, write = access
        original = read()
        if original.height <= 12 or not original.family & 4:  # TMPF_TRUETYPE
            return _noop
        smaller = _Font.from_buffer_copy(original)
        smaller.height = max(12, original.height - 2)
        smaller.width = 0  # Let conhost choose the matching width for this face.
        if not write(smaller):
            return _noop
        _skip = True
        try:
            actual = read()
        except _ERRORS:
            actual = None
        if actual is None or actual.face != original.face or not 12 <= actual.height < original.height:
            _skip = not write(original)
            return _noop
        applied = actual.signature()
    except _ERRORS:
        return _noop

    closed = False

    def restore():
        nonlocal closed
        global _skip
        if closed:
            return
        closed = True
        try:
            if read().signature() == applied and write(original):
                _skip = read().signature() != original.signature()
        except _ERRORS:
            pass

    return restore
