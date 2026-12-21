"""Passively count Windows mouse messages from the bundled Rival 3 image, with no controller traffic."""
import argparse
import ctypes
from ctypes import wintypes
import json
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from core import config, mouse_bench as bench
from pupue import acquire_single_instance


def bundled_mouse():
    user32 = bench._load_user32()
    get_list = bench._bind(user32, "GetRawInputDeviceList", wintypes.UINT,
                           ctypes.POINTER(bench._RawDeviceItem), ctypes.POINTER(wintypes.UINT), wintypes.UINT)
    get_name = bench._bind(user32, "GetRawInputDeviceInfoW", wintypes.UINT, wintypes.HANDLE, wintypes.UINT,
                           ctypes.c_void_p, ctypes.POINTER(wintypes.UINT))
    size, count = ctypes.sizeof(bench._RawDeviceItem), wintypes.UINT()
    if get_list(None, ctypes.byref(count), size) == bench._RAW_FAILURE or not 1 <= count.value <= 4096:
        raise OSError("No Raw Input devices.")
    devices = (bench._RawDeviceItem * count.value)()
    found = get_list(devices, ctypes.byref(count), size)
    if found == bench._RAW_FAILURE:
        raise OSError("Device list changed. Retry once enumeration completes.")
    prefix = f"\\\\?\\HID#VID_{config.DEFAULT_VID:04X}&PID_{config.DEFAULT_PID:04X}"
    selected = []
    for device in devices[:found]:
        if device.kind != 0 or not device.handle:
            continue
        name = ctypes.create_unicode_buffer(4096)
        length = wintypes.UINT(len(name))
        if get_name(device.handle, 0x20000007, name, ctypes.byref(length)) == bench._RAW_FAILURE:
            continue
        if name.value.upper().startswith((prefix + "&", prefix + "#")):
            selected.append(bench._DirectMouse(device.handle, "Rival 3"))
    if len(selected) != 1:
        raise OSError(f"Expected one bundled Rival 3 mouse, found {len(selected)}.")
    return selected[0]


def run(seconds):
    if not acquire_single_instance():
        raise OSError("Close Pupue first.")
    # Only RID_HEADER is requested. No coordinates or button payloads.
    window = bench._RawMouseWindow(bundled_mouse())
    started = time.perf_counter()
    events = 0
    try:
        while not window.removed:
            left = seconds - (time.perf_counter() - started)
            if left <= 0:
                break
            events += window.poll(left)
        result = dict(elapsed_s=round(time.perf_counter() - started, 3), windows_mouse_messages=events,
                      disconnected=bool(window.removed), read_errors=window.read_errors)
    finally:
        window.close()
    print(json.dumps(result))
    return 0 if events and not result["disconnected"] and not result["read_errors"] else 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seconds", type=int, default=300)
    args = parser.parse_args()
    if not 1 <= args.seconds <= 600:
        parser.error("Choose 1 to 600 seconds.")
    try:
        sys.exit(run(args.seconds))
    except OSError as exc:
        sys.exit(str(exc))
