"""Versioned settings exchange. No paths, hardware identity or runtime flags."""

import hashlib
import json
import re
import stat
from pathlib import Path

from .. import codec, config, hotkeys
from . import _check


FILENAME = "Pupue.settings.json"
_LIMIT = 16 * 1024
_FORMAT = "pupue.settings"
_VERSION = 2
# Adding a local setting must never silently expand the data shared with others.
_KEYS = (
    "ui_compact", "ui_mini", "ui_shimmer", "ui_resources", "ui_eco", "ui_theme",
    "ui_speed", "ui_order", "ui_color", "ui_stripe_width", "ui_glow", "ui_motion",
    "ui_density", "ui_intro", "monitor", "capture_fps", "zone", "zone_width",
    "zone_height", "zone_offset_x", "zone_offset_y", "gate_button", "toggle_key",
)
# Version 1 also carried the removed ai_key.
_V1_KEYS = frozenset(_KEYS) | {"ai_key"}


def _validate(fields):
    if not isinstance(fields, dict) or fields.keys() != set(_KEYS):
        raise ValueError("Unexpected portable settings")
    _check(fields)
    if fields["ui_mini"] and fields["ui_compact"]:
        raise ValueError("Ambiguous display mode")
    for key in ("gate_button", "toggle_key"):
        if not re.fullmatch(r"[a-zA-Z0-9_]*", fields[key]):
            raise ValueError("Invalid binding")
        if key != "gate_button" and fields[key] and hotkeys._vk(fields[key]) not in hotkeys.VK.values():
            raise ValueError("Unsupported virtual key")
    if codec.gate_kind(fields["gate_button"])[0] == "none":
        raise ValueError("Disabled gate cannot be shared")


def portable(data):
    fields = {key: data.get(key, config.DEFAULTS[key]) for key in _KEYS}
    _validate(fields)
    return fields


def _file(path):
    primary = Path(path).resolve()
    file = primary.with_name(FILENAME)
    if primary == file:
        raise ValueError("Settings exchange file conflicts with the active profile")
    return file


def _digest(fields):
    # Detect accidental edits. This checksum does not authenticate the sender.
    raw = json.dumps(fields, allow_nan=False, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(raw.encode("ascii")).hexdigest()


def _unique(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("Duplicate key in portable settings")
    return result


def read(path):
    file = _file(path)
    info = file.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise ValueError("Expected a regular local settings file")
    with file.open("rb") as source:
        raw = source.read(_LIMIT + 1)
    if len(raw) > _LIMIT:
        raise ValueError("Oversize settings file")
    try:
        doc = json.loads(raw.decode("utf-8-sig"), object_pairs_hook=_unique)
    except RecursionError as exc:
        raise ValueError("Excessive nesting in settings file") from exc
    if (not isinstance(doc, dict) or doc.keys() != {"format", "version", "settings", "sha256"}
            or doc["format"] != _FORMAT or type(doc["version"]) is not int
            or doc["version"] not in (1, _VERSION)):
        raise ValueError("Unexpected settings format")
    fields = doc["settings"]
    if doc["version"] == 1:
        if not isinstance(fields, dict) or fields.keys() != _V1_KEYS:
            raise ValueError("Unexpected settings format")
        if _digest(fields) != doc["sha256"]:
            raise ValueError("Settings checksum mismatch")
        fields = {key: value for key, value in fields.items() if key in _KEYS}
    elif _digest(fields) != doc["sha256"]:
        raise ValueError("Settings checksum mismatch")
    _validate(fields)
    return fields


def existing(path):
    try:
        return read(path)
    except FileNotFoundError:
        return None


def write(path, fields, *, previous):
    """Commit only the payload and destination version shown in the preview."""
    _validate(fields)
    doc = {"format": _FORMAT, "version": _VERSION, "settings": fields, "sha256": _digest(fields)}
    raw = (json.dumps(doc, allow_nan=False, indent=2) + "\n").encode("utf-8")
    file = _file(path)
    with config._save_lock(file):
        if existing(path) != previous:
            raise ValueError("Export destination changed")
        config._replace_file(file, raw)
