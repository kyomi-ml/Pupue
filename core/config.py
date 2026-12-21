"""
Config: load / save / validate / hot-reload of config.json.

Supports a ConfigWatch that detects external file changes (mtime+size) so the
trigger re-reads settings live without a restart (improvement #11).

`validate()` is the single place that decides what a legal value is: every
loader path runs it, so a hand-edited config.json can never silently disable a
feature (e.g. a typo in `trigger_mode` used to fall back to a default unnoticed)
and can never crash the engine or the GUI.
"""

import hashlib
import json
import math
import os
import re
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

# Bumped whenever the meaning of a config key changes. The loader keeps older
# files working (missing keys get defaults), and `save()` records the current
# version so a future migration has a reliable starting point.
CONFIG_SCHEMA_VERSION = 1
CAPTURE_RATES = (30, 60, 75, 90, 120, 144, 240)
# 60 FPS halves the average wait between a colour appearing and a frame that
# notices it (16 ms instead of 33 ms) and is still cheap for a small zone.
DEFAULT_CAPTURE_FPS = 60
SIMPLE_CAPTURE_SIZE = (5, 10)

# USB identity defaults. These MUST match firmware/boards/leonardo_spoof.json
# (PlatformIO turns that board file into -DUSB_VID/-DUSB_PID). Windows therefore
# sees one composite SteelSeries Rival 3 HID device instead of an Arduino.
DEFAULT_VID = 0x1038
DEFAULT_PID = 0x1820

# Shared secret of the RawHID command channel (protocol v4). It MUST equal
# AUTH_KEY in firmware/platformio.ini. The client verifies the pair at connect
# time through the PING/PONG key fingerprint, so a mismatch is reported instead
# of failing silently. Change both, then reflash the board.
DEFAULT_AUTH_KEY = 0xE21D217E

# Key baked into the legacy stock-Leonardo image that earlier releases shipped.
# Kept only so --stock can still talk to boards that were never reflashed.
STOCK_AUTH_KEY = 0x5EED1234

DEFAULTS = {
    # file format / lifecycle
    "schema_version": CONFIG_SCHEMA_VERSION,
    "ui_compact": False,
    "ui_mini": False,
    "ui_eco": False,
    "ui_resources": False,
    "ui_theme": "silver",
    "ui_speed": "normal",
    "ui_order": "status",
    "ui_intro": True,
    "ui_color": "",
    "ui_density": "normal",
    "ui_glow": "soft",
    "ui_stripe_width": "normal",
    "ui_motion": "soft",
    "capture_fps": DEFAULT_CAPTURE_FPS,
    "profile_name": "",
    "watchdog_enabled": True,       # stop the board if the main loop stalls
    "watchdog_timeout_ms": 5000,
    "log_json": False,              # structured JSON log lines
    "ui_shimmer": True,             # animated colour gradient in the console title

    # RGB values for target matching in the fixed terminal capture region.
    "color": [250, 100, 250],       # target RGB
    "color_tolerance": 60,          # per-channel +/- (strict, both bounds)
    "zone": 5,                      # square half-size fallback: the box is
                                    # 2*zone px a side (5 -> 10x10, exactly like
                                    # the reference). Superseded by the two keys
                                    # below whenever they are non-zero.
    "zone_width": 0,                # box width in px (0 = 2*zone)
    "zone_height": 0,               # box height in px (0 = 2*zone). Set both to
                                    # get a non-square zone, e.g. 3 x 10 - a
                                    # narrow strip that only sees what is really
                                    # under the crosshair vertically while
                                    # ignoring the left/right surroundings.
    "monitor": 1,                   # 1 = primary, 2+ = mss display index
    "zone_offset_x": 0,             # move the box from the monitor centre
    "zone_offset_y": 0,

    # trigger behavior
    "trigger_mode": "edge",         # "edge" | "hold"
    "hold_click_interval_ms": 150,  # only used in "hold" mode
    "always_enabled": False,        # ignore the XButton2 gate (see README: the
                                    # spec is "XButton2 held AND colour present")
    # Arm/disarm toggle. EMPTY BY DEFAULT on purpose: the trigger is simply
    # active and XButton2 is the only gate, so a stray key press cannot silently
    # disarm it. Set e.g. "F10" to get the toggle back.
    "toggle_key": "",
    "max_clicks_per_sec": 12,       # software cap, 0 = no cap; board tops out at 40/s

    # natural click interval distribution
    # hold-mode interval = base + gauss(0, jitter); with `click_pause_chance`
    # probability an extra `click_pause_extra_ms` is added.
    "interval_jitter_ms": 20,       # gaussian sigma around the base interval
    "click_pause_chance": 0.06,     # 0..1 chance of an extra pause
    "click_pause_extra_ms": 90,     # extra ms added when a pause triggers

    # Which report length of the mouse interface the board forwards. 0 = let the
    # firmware decide, 1..15 = force it (sent on every connect).
    "mouse_report_len": 0,

    # Board-side trigger: the BOARD owns the gate, the mode and the press
    # timing; the PC only reports "colour present / gone". The gate is the
    # physical button bit seen on the wire (immune to remapping and key capture),
    # and the state expires after `trigger_ttl_ms`, so a stalled PC stops the
    # clicking by itself. False = the PC sends the clicks (previous behaviour).
    "board_trigger": False,
    "gate_button": "xbutton2",      # left/right/middle/xbutton1/xbutton2/none
    "trigger_ttl_ms": 400,

    # --- privacy / safety -----------------------------------------------------
    # Nothing is written to disk unless asked for: no log file, no zone.png.
    "log_to_file": False,
    # Legacy key retained for sealed profiles.
    "disarm_on_focus_loss": False,
    # Capture may need to reopen after a display mode change.
    "disarm_on_resolution_change": True,
    # Window titles / tray text (keep it neutral if you want).
    "app_name": "Pupue",
    # Expected firmware build fingerprint (0/"" = accept any). Fill it from
    # `--list-hid` to make sure the board runs exactly the image you flashed.
    "expected_build": "",

    # RawHID noise packets: PC -> board CMD_NOISE that the firmware accepts and
    # then ignores. Gaps are uniform in [min, max].
    "noise_enabled": True,
    "noise_min_gap_ms": 120,        # random gap between noise packets
    "noise_max_gap_ms": 600,

    # hardware link
    "hid_vid": f"0x{DEFAULT_VID:04X}",
    "hid_pid": f"0x{DEFAULT_PID:04X}",
    "hid_serial": "",                # optional: select one board by serial
    "auth_key": f"0x{DEFAULT_AUTH_KEY:08X}",   # must equal firmware AUTH_KEY
    "delay_min_ms": 1,              # firmware: delay before press (1..2)
    "delay_max_ms": 3,              # exclusive -> 1..2, matches the board
    "hold_min_ms": 16,              # firmware: hold duration (16..24)
    "hold_max_ms": 25,              # exclusive -> 16..24, matches the board

    # capture
    "capture_backend": "mss",       # compatibility field in saved profiles
    "poll_ms": 2,                   # main loop period
    # Legacy frame-age limit. It no longer filters anything, but it stays in
    # DEFAULTS because it is part of the v4 seal: dropping it from the loaded
    # data would invalidate every profile sealed before 3.1.9.
    "max_frame_age_ms": 0,

    # safety
    "dry_run": False,               # log intended clicks, never send them

    # logging
    "log_file": "pupue.log",
    "log_level": "INFO",
}

# legal enum values (lower-cased on load)
ENUMS = {
    "ui_theme": ("aqua", "ice", "mint", "violet", "mono", "silver"),
    "ui_speed": ("slow", "normal", "fast"),
    "ui_order": ("status", "capture", "controller"),
    "ui_density": ("normal", "air", "tight"),
    "ui_glow": ("off", "soft", "bright"),
    "ui_stripe_width": ("narrow", "normal", "wide"),
    "ui_motion": ("off", "soft", "strong"),
    "trigger_mode": ("edge", "hold"),
}

LOG_LEVELS = ("DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL")

# One-click "everything on the board, nothing left behind" profile.
#
# What each entry buys:
#   board_trigger            the BOARD owns the gate, mode, rate limit and press
#                            timing; the PC only reports "colour present/gone"
#   gate_button xbutton2     the gate is the physical button bit on the wire, so
#                            it is immune to remapping and to key capture
#   trigger_ttl_ms 300       the colour state expires: a stalled or killed client
#                            stops the clicking by itself
#   log_to_file off          no file is written anywhere
#   noise off                fewer packets on the wire (it is only our own bus)
#   disarm_on_resolution..   a display-mode switch disarms instead of hanging
#   always_enabled off       XButton2 stays the one and only gate
STEALTH_PROFILE = {
    "board_trigger": True,
    "trigger_ttl_ms": 300,
    "always_enabled": False,
    "dry_run": False,
    "max_clicks_per_sec": 20,
    "log_to_file": False,
    "noise_enabled": False,
    "disarm_on_resolution_change": True,
}


def apply_profile(data, name="stealth"):
    """Return (new_data, changed) with a named profile applied."""
    if name != "stealth":
        raise ValueError(f"unknown profile {name!r}")
    out = dict(data)
    changed = []
    for key, val in STEALTH_PROFILE.items():
        if out.get(key) != val:
            changed.append((key, out.get(key), val))
        out[key] = val
    return out, changed


# (key, low, high) integer/float ranges — clamped, not rejected
RANGES = {
    "color_tolerance": (0, 255),
    "zone": (1, 4096),
    "zone_width": (0, 4096),
    "zone_height": (0, 4096),
    "monitor": (1, 16),
    "zone_offset_x": (-10000, 10000),
    "zone_offset_y": (-10000, 10000),
    "hold_click_interval_ms": (0, 60000),
    "interval_jitter_ms": (0, 60000),
    "click_pause_chance": (0.0, 1.0),
    "click_pause_extra_ms": (0, 60000),
    "mouse_report_len": (0, 15),
    "trigger_ttl_ms": (50, 5000),
    "max_clicks_per_sec": (0, 40),   # firmware cooldown caps real output at 40/s
    "noise_min_gap_ms": (1, 600000),
    "noise_max_gap_ms": (1, 600000),
    "delay_min_ms": (1, 254),       # firmware clamps to 1..254 as well
    "delay_max_ms": (1, 254),
    "hold_min_ms": (1, 254),
    "hold_max_ms": (1, 254),
    "max_frame_age_ms": (0, 1000),
    "poll_ms": (1, 1000),
    "watchdog_timeout_ms": (500, 60000),
}

BOOL_KEYS = ("always_enabled", "noise_enabled",
             "dry_run", "board_trigger", "log_to_file",
             "log_json", "ui_shimmer", "watchdog_enabled", "ui_compact",
             "ui_mini", "ui_eco", "ui_resources", "ui_intro",
             "disarm_on_focus_loss", "disarm_on_resolution_change")
STR_KEYS = ("log_file", "gate_button", "app_name")
# keys whose empty value is meaningful (here: "no toggle key" = the trigger is
# always active, "0" accepted build = any build)
OPTIONAL_STR_KEYS = ("toggle_key", "expected_build", "profile_name", "hid_serial")
# written by the app itself, not a user-facing setting
INTERNAL_KEYS = ("config_seal", "schema_version")
TIMING_PAIRS = (("delay_min_ms", "delay_max_ms"), ("hold_min_ms", "hold_max_ms"))
# Settings of the removed AI assistant and the retired overlay/tray options.
# They are still accepted while an old profile or its v3 seal is being read,
# and dropped on the next save.
RETIRED_KEYS = ("target_process", "show_zone_marker", "overlay_enabled",
                "overlay_opacity", "tray_enabled") + tuple(
    "ai_" + name for name in (
        "enabled", "key", "model", "model_sha256", "input_size", "region",
        "confidence", "iou", "max_detections", "classes", "yolo", "fov",
        "head_priority", "aim_point", "sensitivity", "speed", "smoothing",
        "max_step_px", "deadzone_px", "prediction_ms", "max_fps",
        "max_frame_age_ms", "cpu_affinity", "show_preview", "gpu", "backend",
        "fp16", "benchmark_cache"))


def _hexint(v, default):
    """Accept 0x1038, "0x1038", 4152, "4152" — anything else -> default."""
    try:
        if isinstance(v, str):
            s = v.strip().lower()
            return int(s, 16) if s.startswith("0x") else int(s, 10)
        return int(v)
    except (TypeError, ValueError, OverflowError):
        return default


def _as_bool(v, default=False):
    if isinstance(v, bool):
        return v
    if isinstance(v, float) and not math.isfinite(v):
        return default
    if isinstance(v, (int, float)):
        return bool(v)
    if isinstance(v, str):
        s = v.strip().lower()
        if s in ("1", "true", "yes", "on", "y"):
            return True
        if s in ("0", "false", "no", "off", "n", ""):
            return False
    return default


def _num(v, default, cast):
    try:
        value = cast(v)
    except (TypeError, ValueError, OverflowError):
        return default
    if isinstance(value, float) and not math.isfinite(value):
        return default
    return value


def parse_color(v, default):
    """[r,g,b] | "r,g,b" | "#rrggbb" -> [r,g,b] ints 0..255."""
    out = None
    if isinstance(v, (list, tuple)) and len(v) >= 3:
        try:
            out = [int(float(x)) for x in v[:3]]
        except (TypeError, ValueError, OverflowError):
            out = None
    elif isinstance(v, str):
        s = v.strip()
        try:
            if s.startswith("#") and len(s) in (7, 4):
                if len(s) == 4:                     # #f0a shorthand
                    s = "#" + "".join(c * 2 for c in s[1:])
                out = [int(s[1:3], 16), int(s[3:5], 16), int(s[5:7], 16)]
            elif "," in s:
                out = [int(float(x)) for x in s.split(",")[:3]]
        except (TypeError, ValueError, OverflowError):
            out = None
    if not out or len(out) != 3:
        return list(default)
    return [max(0, min(255, c)) for c in out]


def validate(data):
    """Normalize `data` in place. Returns (data, warnings)."""
    warn = []
    for key in ("kill_key", "panic_key", "exit_key"):
        data.pop(key, None)  # retired shortcuts in existing profiles

    version = _num(data.get("schema_version"), CONFIG_SCHEMA_VERSION, int)
    if version > CONFIG_SCHEMA_VERSION:
        warn.append(f"config schema_version={version} is newer than this build "
                    f"({CONFIG_SCHEMA_VERSION}); unknown keys are preserved")
    data["schema_version"] = max(1, min(version, CONFIG_SCHEMA_VERSION))
    data["capture_backend"] = "mss"

    for key, allowed in ENUMS.items():
        raw = str(data.get(key, DEFAULTS[key])).strip().lower()
        if raw not in allowed:
            warn.append(f"{key}={data.get(key)!r} is not one of {allowed} "
                        f"-> using {DEFAULTS[key]!r}")
            raw = DEFAULTS[key]
        data[key] = raw

    data["color"] = parse_color(data.get("color"), DEFAULTS["color"])
    color = data.get("ui_color", "")
    if not isinstance(color, str) or (color and not re.fullmatch(r"#[a-fA-F0-9]{6}", color)):
        warn.append("ui_color should be #RRGGBB or empty. Using theme color.")
        data["ui_color"] = ""
    rate = data.get("capture_fps", DEFAULTS["capture_fps"])
    if type(rate) is not int or rate not in CAPTURE_RATES:
        warn.append(f"capture_fps must be one of {', '.join(map(str, CAPTURE_RATES))}. Using {DEFAULT_CAPTURE_FPS}.")
        rate = DEFAULTS["capture_fps"]
    data["capture_fps"] = rate

    for key, (lo, hi) in RANGES.items():
        default = DEFAULTS[key]
        cast = float if isinstance(default, float) else int
        raw = _num(data.get(key, default), default, cast)
        fixed = max(lo, min(hi, raw))
        if fixed != raw:
            warn.append(f"{key}={raw!r} out of range {lo}..{hi} -> {fixed}")
        data[key] = int(fixed) if cast is int else float(fixed)

    if data["mouse_report_len"] in (1, 2):
        warn.append("mouse_report_len expects 0 or 3..15. Automatic detection selected.")
        data["mouse_report_len"] = 0
    for key in BOOL_KEYS:
        value = _as_bool(data.get(key), None)
        if key == "dry_run" and value is None and key in data:
            warn.append("invalid dry_run value; controller output is disabled")
            value = True
        data[key] = bool(DEFAULTS[key]) if value is None else value

    for key in STR_KEYS:
        val = data.get(key, DEFAULTS[key])
        if isinstance(val, (int, float)) and not isinstance(val, bool):
            val = str(int(val)) if isinstance(val, float) and val.is_integer() else str(val)
        if not isinstance(val, str) or not val.strip():
            warn.append(f"{key}={val!r} is not a usable string -> "
                        f"using {DEFAULTS[key]!r}")
            val = DEFAULTS[key]
        data[key] = val.strip()

    for key in OPTIONAL_STR_KEYS:
        val = data.get(key, DEFAULTS[key])
        if isinstance(val, (int, float)) and not isinstance(val, bool):
            val = str(int(val)) if isinstance(val, float) and val.is_integer() else str(val)
        data[key] = val.strip() if isinstance(val, str) else DEFAULTS[key]

    # VID/PID are stored in the canonical "0xABCD" form the GUI shows
    vid = _hexint(data.get("hid_vid"), DEFAULT_VID)
    pid = _hexint(data.get("hid_pid"), DEFAULT_PID)
    if not (0 <= vid <= 0xFFFF):
        warn.append(f"hid_vid={data.get('hid_vid')!r} out of range -> "
                    f"0x{DEFAULT_VID:04X}")
        vid = DEFAULT_VID
    if not (0 <= pid <= 0xFFFF):
        warn.append(f"hid_pid={data.get('hid_pid')!r} out of range -> "
                    f"0x{DEFAULT_PID:04X}")
        pid = DEFAULT_PID
    data["hid_vid"] = f"0x{vid:04X}"
    data["hid_pid"] = f"0x{pid:04X}"

    # protocol v4 shared secret
    if "auth_key" not in data or data.get("auth_key") in (None, ""):
        warn.append("auth_key missing -> using the default; it must match "
                    "AUTH_KEY in firmware/platformio.ini (reflash if you "
                    "change it)")
        data["auth_key"] = f"0x{DEFAULT_AUTH_KEY:08X}"
    else:
        key = _hexint(data.get("auth_key"), DEFAULT_AUTH_KEY)
        if not (0 <= key <= 0xFFFFFFFF):
            warn.append("auth_key out of range -> "
                        f"default")
            key = DEFAULT_AUTH_KEY
        data["auth_key"] = f"0x{key:08X}"
    if "xor_key" in data:
        warn.append("xor_key is obsolete (protocol v2 uses auth_key) - the "
                    "board must be reflashed with the v2 firmware")
        data.pop("xor_key", None)

    # noise gap window must be ordered
    if data["noise_max_gap_ms"] < data["noise_min_gap_ms"]:
        warn.append("noise_max_gap_ms < noise_min_gap_ms -> swapped")
        data["noise_min_gap_ms"], data["noise_max_gap_ms"] = (
            data["noise_max_gap_ms"], data["noise_min_gap_ms"])

    # the firmware needs an exclusive range: max must stay above min.
    for lo_key, hi_key in TIMING_PAIRS:
        if data[hi_key] <= data[lo_key]:
            warn.append(f"{hi_key}={data[hi_key]} <= {lo_key}={data[lo_key]} "
                        f"-> {data[lo_key] + 1}")
            data[hi_key] = data[lo_key] + 1

    level = str(data.get("log_level", DEFAULTS["log_level"])).strip().upper()
    if level not in LOG_LEVELS:
        warn.append(f"log_level={data.get('log_level')!r} -> INFO")
        level = "INFO"
    data["log_level"] = level

    # unknown keys are kept (forward compatibility) but reported once; retired
    # settings of removed features are recognised and dropped on the next save,
    # so an old profile does not look corrupted.
    for key in data:
        if key not in DEFAULTS and key not in INTERNAL_KEYS and key not in RETIRED_KEYS:
            warn.append(f"unknown config key {key!r} (ignored)")
    return data, warn


_READ_ERRORS = (OSError, ValueError, RecursionError)


def _read_file(path):
    # Windows can briefly deny a concurrent open during atomic replacement.
    for delay in (0.01, 0.02, 0.03, 0.04, 0.05):
        try:
            return path.read_bytes()
        except PermissionError:
            if os.name != "nt":
                raise
            time.sleep(delay)
    return path.read_bytes()


def _finite_json_float(token):
    value = float(token)
    if not math.isfinite(value):
        raise ValueError(f"non-finite JSON number: {token}")
    return value


def _decode_config(content, *, encrypted=False):
    data = json.loads(content.decode("utf-8-sig"), parse_float=_finite_json_float,
                      parse_constant=_finite_json_float)
    if not isinstance(data, dict):
        raise ValueError("top level is not an object")
    if not encrypted and "auth_key_protected" in data:
        from .profile_secrets import FIELD, unprotect
        if "auth_key" in data:
            raise ValueError("Conflicting controller keys.")
        data["auth_key"] = unprotect(data.pop(FIELD))
    return data


def _is_protected(content):
    return content is not None and "auth_key_protected" in _decode_config(content, encrypted=True)


def _encode_config(data, protected=False):
    data = dict(data)
    if protected:
        from .profile_secrets import FIELD, protect
        data[FIELD] = protect(data.pop("auth_key"))
    return (json.dumps(data, indent=4, ensure_ascii=False, allow_nan=False) + "\n").encode("utf-8")


def protect_profile(path):
    """Validate before migration. Never archive a new cleartext backup."""
    from . import integrity
    path = Path(path)
    with _save_lock(path):
        previous = _read_file(path)
        raw = _decode_config(previous)
        data, warnings = validate(dict(DEFAULTS, **raw))
        if warnings or (integrity.SEAL_FIELD in raw and not integrity.check(data)[0]):
            raise ValueError("Review and validate the primary profile before migration.")
        sealed = integrity.seal(data)
        content = _encode_config(sealed, True)
        if _decode_config(content) != sealed:
            raise ValueError("Profile encryption round trip failed.")
        prior = _encode_config(dict(raw, auth_key=data["auth_key"]), True)
        _write_profile(path, content, prior)


@contextmanager
def _save_lock(path):
    """Keep the old primary, backup and replacement in one writer transaction."""
    path_key = os.path.normcase(os.path.realpath(path))
    if os.name != "nt":
        import fcntl

        # Keep the inode stable for waiters on this path until they all release it.
        with open(path_key + ".lock", "ab") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            yield
        return

    import ctypes
    from ctypes import wintypes

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateMutexW.argtypes = (wintypes.LPVOID, wintypes.BOOL, wintypes.LPCWSTR)
    kernel.CreateMutexW.restype = wintypes.HANDLE
    kernel.WaitForSingleObject.argtypes = (wintypes.HANDLE, wintypes.DWORD)
    kernel.WaitForSingleObject.restype = wintypes.DWORD
    kernel.ReleaseMutex.argtypes = kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
    kernel.ReleaseMutex.restype = kernel.CloseHandle.restype = wintypes.BOOL
    name = "Global\\pupue-config-" + hashlib.sha256(os.fsencode(path_key)).hexdigest()
    handle = kernel.CreateMutexW(None, False, name)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        result = kernel.WaitForSingleObject(handle, 10000)
        if result == 0x102:  # WAIT_TIMEOUT
            raise TimeoutError(f"another writer still holds {path}")
        if result not in (0, 0x80):  # WAIT_OBJECT_0 / WAIT_ABANDONED
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            yield
        finally:
            kernel.ReleaseMutex(handle)
    finally:
        kernel.CloseHandle(handle)


def _replace_file(path, content):
    path = Path(path)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent, prefix=path.name + ".",
                                         suffix=".tmp", delete=False) as f:
            temporary = Path(f.name)
            f.write(content)
            f.flush()
            os.fsync(f.fileno())
        # Windows readers may briefly open the old file without delete sharing.
        for attempt in range(6):
            try:
                os.replace(temporary, path)
                break
            except OSError as error:
                if attempt == 5 or getattr(error, "winerror", None) not in (5, 32, 33):
                    raise
                time.sleep(0.01 * (attempt + 1))
    finally:
        if temporary is not None:
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                pass


def _write_profile(path, content, previous):
    path = Path(path)
    if previous is not None:
        _replace_file(path.with_name(path.name + ".bak"), previous)
        if previous != content:
            from .profile_history import archive

            try:
                archive(path, previous)
            except _READ_ERRORS:
                pass  # The existing one-revision backup still covers this write.
    _replace_file(path, content)


def update_profile_field(path, key, value):
    """Change one setting while preserving the newest valid revision."""
    return update_profile_fields(path, {key: value})


def update_profile_fields(path, fields):
    """Merge a partial edit with the current revision under a single writer lock."""
    from . import integrity

    if not set(fields) <= set(DEFAULTS) - {"schema_version"}:
        raise ValueError("Unsupported profile setting.")
    path = Path(path)
    with _save_lock(path):
        previous = _read_file(path)
        stored = _decode_config(previous)
        updated = dict(stored, **fields)
        if integrity.SEAL_FIELD in stored:
            normalized, _ = validate(dict(DEFAULTS, **stored))
            if not integrity.check(normalized)[0]:
                raise ValueError("profile seal did not match")
            normalized, _ = validate(dict(normalized, **fields))
            updated[integrity.SEAL_FIELD] = integrity.seal(normalized)[integrity.SEAL_FIELD]
        if all(stored.get(k) == v for k, v in fields.items()):
            return
        _write_profile(path, _encode_config(updated, _is_protected(previous)), previous)


class Config:
    def __init__(self, path, data):
        self.path = str(path)
        self.data = data
        self.source_ok = True

    def __getitem__(self, k):
        return self.data[k]

    def get(self, k, default=None):
        return self.data.get(k, default)

    # --- typed accessors -----------------------------------------------------
    def vid(self):
        return _hexint(self.data.get("hid_vid"), DEFAULT_VID)

    def pid(self):
        return _hexint(self.data.get("hid_pid"), DEFAULT_PID)

    def auth_key(self):
        return _hexint(self.data.get("auth_key"), DEFAULT_AUTH_KEY)

    def auth_key_is_default(self):
        """True when the shared channel key was never changed."""
        return self.auth_key() == DEFAULT_AUTH_KEY

    def max_clicks_per_sec(self):
        return _num(self.data.get("max_clicks_per_sec", 12), 12, int)

    def zone(self):
        try:
            return max(1, int(self.data.get("zone", 5)))
        except (TypeError, ValueError):
            return 5

    def zone_px(self, *, simple=False):
        """(width, height) of the scan box in pixels.

        The terminal uses its fixed region. Other callers can still read
        saved dimensions, with twice the zone setting as the fallback.
        """
        if simple:
            # The terminal has a conservative 5x10 default, but an explicit
            # box from the editor (S -> Ширина/Высота зоны) must win: a tighter
            # box is the main way to stop firing while the outline is still
            # outside the crosshair.
            w = max(0, min(4096, _num(self.data.get("zone_width", 0), 0, int)))
            h = max(0, min(4096, _num(self.data.get("zone_height", 0), 0, int)))
            return (w if w > 0 else SIMPLE_CAPTURE_SIZE[0],
                    h if h > 0 else SIMPLE_CAPTURE_SIZE[1])
        side = 2 * self.zone()
        try:
            w = int(self.data.get("zone_width", 0) or 0)
        except (TypeError, ValueError):
            w = 0
        try:
            h = int(self.data.get("zone_height", 0) or 0)
        except (TypeError, ValueError):
            h = 0
        return (max(1, min(4096, w if w > 0 else side)),
                max(1, min(4096, h if h > 0 else side)))

    def monitor(self):
        """1 = primary, 2+ = mss monitor index."""
        try:
            return max(1, int(self.data.get("monitor", 1) or 1))
        except (TypeError, ValueError):
            return 1

    def zone_offset(self):
        """(x, y) offset of the scan box from the monitor centre."""
        def _num(key):
            try:
                return int(self.data.get(key, 0) or 0)
            except (TypeError, ValueError):
                return 0
        return (_num("zone_offset_x"), _num("zone_offset_y"))

    def interval_s(self):
        try:
            return max(0.0, int(self.data.get("hold_click_interval_ms", 150)) / 1000.0)
        except (TypeError, ValueError):
            return 0.15

    def natural_interval_s(self) -> float:
        """Human-like click interval (improvement #6).

        base + gauss(0, jitter_ms), plus (with `click_pause_chance` probability)
        an extra `click_pause_extra_ms`. Result is clamped to be >= 0.
        """
        import random
        base = _num(self.data.get("hold_click_interval_ms", 150), 150.0, float)
        jitter = max(0.0, _num(self.data.get("interval_jitter_ms", 0), 0.0, float))
        val = base + random.gauss(0.0, jitter)
        chance = min(1.0, max(0.0, _num(self.data.get("click_pause_chance", 0.0),
                                       0.0, float)))
        if chance > 0 and random.random() < chance:
            val += max(0.0, _num(self.data.get("click_pause_extra_ms", 0), 0.0, float))
        return max(0.0, val) / 1000.0

    def mouse_report_len(self) -> int:
        """Pinned mouse report length (0 = let the firmware learn it)."""
        try:
            length = int(self.data.get("mouse_report_len", 0) or 0)
            return length if 3 <= length <= 15 else 0
        except (TypeError, ValueError):
            return 0

    def gate_button(self) -> str:
        """Button or key that gates the trigger.

        A MOUSE button ("xbutton2", "0x06") is enforced by the board itself,
        straight off the wire. A KEYBOARD key ("lalt") cannot be seen by the
        board, so the PC reads it and only reports the colour while it is held.
        Numeric codes from other tools are accepted too.
        """
        name = str(self.data.get("gate_button", "xbutton2")
                   or "xbutton2").strip().lower()
        from . import codec as _codec
        kind, val = _codec.gate_kind(name)
        if kind == "key":
            return val
        if kind == "none":
            return "none"
        if name in _codec.GATE_BUTTONS:
            return name
        # Bare decimal codes ("1", "6") are accepted by gate_kind(), but they
        # still have to be mapped back to the canonical 0xNN form here.
        if name.isdigit() or name.startswith("0x"):
            return _codec.GATE_VK.get(val, "xbutton2")
        return "xbutton2"

    def trigger_ttl_ms(self) -> int:
        """How long the board trusts a "colour present" report (ms)."""
        try:
            return max(50, min(5000, int(self.data.get("trigger_ttl_ms", 400) or 400)))
        except (TypeError, ValueError):
            return 400

    def app_name(self) -> str:
        """Neutral name used for window titles and the tray tooltip."""
        name = str(self.data.get("app_name", "Pupue") or "Pupue").strip()
        return name[:40] or "Pupue"

    def expected_build(self) -> int:
        """Expected firmware build fingerprint (0 = accept any)."""
        return _hexint(self.data.get("expected_build", 0), 0) & 0xFFFF

    def noise_gap_s(self) -> float:
        """Random uniform gap (s) until the next CMD_NOISE packet (#2/#3)."""
        import random
        lo = _num(self.data.get("noise_min_gap_ms", 120), 120, int)
        hi = _num(self.data.get("noise_max_gap_ms", 600), 600, int)
        if hi < lo:
            lo, hi = hi, lo
        return random.randint(lo, hi) / 1000.0

    def timing(self):
        """(dmin, dmax, hmin, hmax) as pushed to the board with CMD_SET_TIMING."""
        return (
            _num(self.data.get("delay_min_ms", DEFAULTS["delay_min_ms"]),
                 DEFAULTS["delay_min_ms"], int),
            _num(self.data.get("delay_max_ms", DEFAULTS["delay_max_ms"]),
                 DEFAULTS["delay_max_ms"], int),
            _num(self.data.get("hold_min_ms", DEFAULTS["hold_min_ms"]),
                 DEFAULTS["hold_min_ms"], int),
            _num(self.data.get("hold_max_ms", DEFAULTS["hold_max_ms"]),
                 DEFAULTS["hold_max_ms"], int),
        )

    def normalize(self):
        """Validate in place; returns the list of warnings."""
        self.data, warn = validate(self.data)
        return warn

    def save(self):
        # keep the integrity seal consistent with what we are about to write
        # (only if the file was sealed in the first place)
        from . import integrity
        self.data["schema_version"] = CONFIG_SCHEMA_VERSION
        for key in RETIRED_KEYS:
            self.data.pop(key, None)
        if integrity.SEAL_FIELD in self.data:
            self.data = integrity.seal(self.data)
        with _save_lock(self.path):
            try:
                previous = _read_file(Path(self.path))
                _decode_config(previous)
            except (FileNotFoundError, ValueError, RecursionError):
                previous = None
            # Publish the backup first so a crash cannot advance the primary
            # past the last good revision. Invalid primaries never replace it.
            content = _encode_config(self.data, _is_protected(previous))
            _write_profile(self.path, content, previous)
        return self.backup_path if previous is not None else None

    @property
    def backup_path(self):
        return self.path + ".bak"


def load(path, warn_cb=None):
    """Read + validate config.json; never raises (defaults on a broken file).

    If the main file is missing or corrupt and ``config.json.bak`` exists, the backup is
    used for this run and a warning explains how to restore it.  The file on
    disk is not overwritten automatically: a user may want to inspect it.
    """
    data = dict(DEFAULTS)
    source_ok = not path
    if path:
        path = Path(path)
        try:
            data.update(_decode_config(_read_file(path)))
            source_ok = True
        except _READ_ERRORS as error:
            backup = Path(str(path) + ".bak")
            try:
                data.update(_decode_config(_read_file(backup)))
            except FileNotFoundError:
                if warn_cb and not isinstance(error, FileNotFoundError):
                    warn_cb(f"{path}: {error} -> defaults used")
            except _READ_ERRORS as backup_error:
                if warn_cb:
                    warn_cb(f"{path}: {error}; backup also failed: {backup_error} "
                            "-> defaults used")
            else:
                if warn_cb:
                    warn_cb(f"{path}: {error} -> loaded last-good backup")
    cfg = Config(path, data)
    cfg.source_ok = source_ok
    warn = cfg.normalize()
    if warn_cb:
        for w in warn:
            warn_cb(w)
    return cfg


class ConfigWatch:
    """Detect external modifications to config.json (mtime + size)."""

    def __init__(self, path):
        self.path = path
        self._stamp = self._read_stamp()

    def _read_stamp(self):
        try:
            st = os.stat(self.path)
            return (st.st_mtime_ns, st.st_size)
        except OSError:
            return (0, 0)

    def changed(self):
        return self._read_stamp() != self._stamp

    def ack(self):
        self._stamp = self._read_stamp()
