"""Temporary Windows process priority for an armed trigger session.

The colour path and terminal draw are latency sensitive while the trigger is
armed.  Windows scheduling class is raised for that period and restored to
its previous value on disarm or shutdown.  Failures are silent: priority is
an optimisation, never a prerequisite for clicking or stopping.
"""

import os


HIGH_PRIORITY_CLASS = 0x00000080
_REALTIME = 0x00000100


class ProcessPriority:
    def __init__(self):
        self._previous = None

    @property
    def raised(self):
        return self._previous is not None

    def _api(self):
        if os.name != "nt":
            return None
        try:
            import ctypes
            from ctypes import wintypes
            kernel = ctypes.WinDLL("kernel32", winmode=0x800)
            process = kernel.GetCurrentProcess
            process.argtypes, process.restype = (), wintypes.HANDLE
            get = kernel.GetPriorityClass
            get.argtypes, get.restype = (wintypes.HANDLE,), wintypes.DWORD
            put = kernel.SetPriorityClass
            put.argtypes = (wintypes.HANDLE, wintypes.DWORD)
            put.restype = wintypes.BOOL
            return process(), get, put
        except (AttributeError, OSError, ValueError):
            return None

    def raise_for_trigger(self):
        if self._previous is not None:
            return True
        api = self._api()
        if api is None:
            return False
        handle, get, put = api
        current = int(get(handle))
        # Never lower a deliberately higher priority, and do not take
        # REALTIME from the system unless it was already configured.
        if not current or current >= _REALTIME:
            return False
        if put(handle, HIGH_PRIORITY_CLASS):
            self._previous = current
            return True
        return False

    def restore(self):
        previous, self._previous = self._previous, None
        if previous is None:
            return False
        api = self._api()
        if api is None:
            return False
        handle, _get, put = api
        return bool(put(handle, previous))
