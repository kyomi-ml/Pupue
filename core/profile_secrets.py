"""Protect the controller key for the current Windows user, without UI."""
import base64
import ctypes
import os
import re
from ctypes import wintypes

FIELD = "auth_key_protected"


class _Blob(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("data", ctypes.c_void_p)]


def _transform(source, *, protect):
    if os.name != "nt":
        raise ValueError("This profile requires Windows DPAPI.")
    if not 0 < len(source) <= 8192:
        raise ValueError("Invalid controller key data.")
    crypt = ctypes.WinDLL("crypt32", use_last_error=True)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    operation = crypt.CryptProtectData if protect else crypt.CryptUnprotectData
    operation.argtypes = [ctypes.POINTER(_Blob), ctypes.c_void_p, ctypes.c_void_p,
                          ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(_Blob)]
    operation.restype = wintypes.BOOL
    kernel.LocalFree.argtypes = [ctypes.c_void_p]
    kernel.LocalFree.restype = ctypes.c_void_p
    buf = ctypes.create_string_buffer(source)
    raw = _Blob(len(source), ctypes.addressof(buf))
    out = _Blob()
    try:
        if not operation(ctypes.byref(raw), None, None, None, None, 1, ctypes.byref(out)):
            raise ValueError("Windows could not process the protected controller key.")
        return ctypes.string_at(out.data, out.size)
    finally:
        ctypes.memset(ctypes.addressof(buf), 0, len(buf))
        if out.data:
            ctypes.memset(out.data, 0, out.size)
            kernel.LocalFree(out.data)


def protect(key):
    if not re.fullmatch(r"0x[0-9A-Fa-f]{8}", key):
        raise ValueError("Invalid controller key.")
    return base64.b64encode(_transform(key.encode("ascii"), protect=True)).decode("ascii")


def unprotect(token):
    if not isinstance(token, str) or not 1 <= len(token) <= 12000:
        raise ValueError("Invalid protected profile.")
    raw = _transform(base64.b64decode(token, validate=True), protect=False)
    if not re.fullmatch(rb"0x[0-9A-Fa-f]{8}", raw):
        raise ValueError("Invalid protected controller key.")
    return raw.decode("ascii")
