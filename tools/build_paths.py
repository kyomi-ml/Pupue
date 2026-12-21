"""Resolve the local build store once, retaining strict checks on its children."""
from pathlib import Path
import os
import stat

_STORE = Path("S:/Pupue/build")
# IO_REPARSE_TAG_MOUNT_POINT marks a directory junction; symlinks use
# IO_REPARSE_TAG_SYMLINK. `os.path.isjunction` only exists from Python 3.12,
# and the release tools also run on 3.10, so fall back to the reparse tag.
_MOUNT_POINT = 0xA0000003


def _isjunction(path):
    checker = getattr(os.path, "isjunction", None)
    if checker is not None:
        return checker(path)
    try:
        info = os.lstat(path)
    except OSError:
        return False
    return (getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            and getattr(info, "st_reparse_tag", 0) == _MOUNT_POINT)


def build_directory(project):
    logical = project / "build"
    real = logical.resolve()
    junction = _isjunction(logical)
    if logical == real and not logical.is_symlink() and not junction:
        return logical
    if (os.name == "nt" and junction and not logical.is_symlink()
            and real == _STORE and _STORE.resolve(strict=True) == _STORE):
        marker = real.parent / ".pupue-project"
        if (marker.is_file() and marker.resolve() == marker
                and marker.read_text(encoding="utf-8").strip() == str(project)):
            return real
    raise ValueError("Unexpected build directory redirection")
