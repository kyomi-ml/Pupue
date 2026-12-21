"""Verify only the static distribution files. Local profiles are never packaged."""
from contextlib import contextmanager
import hashlib
import json
import os
import re
from pathlib import Path


def _begin_background():
    """Lower scheduling and I/O priority only for the current Windows worker."""
    if os.name != "nt":
        return None
    import ctypes
    from ctypes import wintypes

    kernel = ctypes.WinDLL("kernel32", winmode=0x800)
    thread = kernel.GetCurrentThread
    thread.argtypes, thread.restype = (), wintypes.HANDLE
    priority = kernel.SetThreadPriority
    priority.argtypes, priority.restype = (wintypes.HANDLE, ctypes.c_int), wintypes.BOOL
    handle = thread()
    if priority(handle, 0x00010000):  # THREAD_MODE_BACKGROUND_BEGIN
        return lambda: priority(handle, 0x00020000)  # THREAD_MODE_BACKGROUND_END
    return None


@contextmanager
def background_checks():
    """The checks must run even if scheduling hints are unavailable."""
    try:
        restore = _begin_background()
    except (OSError, AttributeError):
        restore = None
    try:
        yield
    finally:
        if restore:
            restore()


def verify_release(root, *, version=None, variant=None):
    root = Path(root).resolve()
    manifest = root / "pupue.release.json"
    if manifest.is_symlink() or manifest.stat().st_size > 65536:
        raise ValueError("Invalid manifest")
    data = json.loads(manifest.read_text(encoding="utf-8"))
    if (not isinstance(data, dict) or data.get("schema_version") != 1
            or data.get("product") != "Pupue" or data.get("platform") != "windows-x64"
            or not re.fullmatch(r"\d+\.\d+\.\d+", str(data.get("version")))
            or version and data["version"] != version
            or variant and variant != data.get("variant")):
        raise ValueError("Unexpected release metadata")
    allowed = ("pupue",) if int(data["version"].split(".")[0]) >= 3 else ("lite", "full")
    if data.get("variant") not in allowed:
        raise ValueError("Unexpected release metadata")
    files = data.get("files")
    if not isinstance(files, dict) or len(files) > 64 or not {"pupue.exe", "pupue.exe.sha256"} <= files.keys():
        raise ValueError("Incomplete package")
    if not all(isinstance(value, str) and re.fullmatch(r"[a-f0-9]{64}", value) for value in files.values()):
        raise ValueError("Invalid checksum")
    # One scratch buffer for the entire manifest. Always rehash every file.
    block = memoryview(bytearray(128 * 1024))
    for name, expected in files.items():
        if not re.fullmatch(r"pupue\.exe(?:\.sha256)?", name):
            raise ValueError("Unexpected package entry")
        path = root / name
        if (path.is_symlink() or not path.resolve().is_relative_to(root) or not path.is_file()
                or path.stat().st_size > (512 if name.endswith(".sha256") else 256 * 1024 * 1024)):
            raise ValueError("External package entry")
        with path.open("rb") as stream:
            if name == "pupue.exe.sha256":
                # Check both the hash and the contents of the same sidecar.
                raw = stream.read(513)
                if len(raw) > 512 or raw.decode("ascii").strip() != files["pupue.exe"] + "  pupue.exe":
                    raise ValueError("Incorrect checksum sidecar")
                digest = hashlib.sha256(raw)
            else:
                digest = hashlib.sha256()
                while count := stream.readinto(block):
                    digest.update(block[:count])
            if digest.hexdigest() != expected:
                raise ValueError("Package checksum mismatch: " + name)
    return data
