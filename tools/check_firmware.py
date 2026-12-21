"""Compile the shipping firmware and report the ATmega32U4 headroom.

The Leonardo image has no room to spare, so an innocent feature can push it
past 28 672 bytes without any test noticing. This script builds the `spoof`
environment (the exact image that is flashed), parses `avr-size` output from
PlatformIO and fails when the free flash drops under a small safety floor.
"""
import argparse
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENV = "spoof"
FLASH_FLOOR = 64        # fail below this many free bytes
FLASH_WARN = 512        # warn below this many free bytes

_SIZE = re.compile(
    r"^(Flash|RAM):[^\n]*?([\d.]+)%\s*\(used (\d+) bytes from (\d+) bytes\)",
    re.MULTILINE,
)


def tool():
    """Path to PlatformIO, or None when it is not installed."""
    return shutil.which("pio") or shutil.which("platformio")


def build(env=ENV):
    """Return {'flash': {...}, 'ram': {...}, 'output': str} for a clean build."""
    executable = tool()
    if not executable:
        raise FileNotFoundError("PlatformIO (pio) is not installed")
    result = subprocess.run(
        [executable, "run", "--project-dir", str(ROOT / "firmware"), "-e", env],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
        timeout=900,
    )
    output = (result.stdout or "") + (result.stderr or "")
    sizes = {}
    for name, percent, used, total in _SIZE.findall(output):
        sizes[name.lower()] = {"percent": float(percent), "used": int(used),
                               "total": int(total)}
    if result.returncode != 0 or "flash" not in sizes or "ram" not in sizes:
        raise RuntimeError(f"firmware build failed (exit {result.returncode})")
    sizes["output"] = output
    return sizes


def check(sizes):
    """(ok, warning, free_flash_bytes) for parsed `build()` sizes."""
    flash = sizes["flash"]
    free = flash["total"] - flash["used"]
    ok = free >= FLASH_FLOOR
    return ok, ok and free < FLASH_WARN, free


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--env", default=ENV, help="PlatformIO environment")
    args = parser.parse_args(argv)
    if not tool():
        print("firmware: PlatformIO is not installed - build skipped")
        return 2
    try:
        sizes = build(args.env)
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        print(f"firmware: {error}")
        return 1
    ok, warning, free = check(sizes)
    flash, ram = sizes["flash"], sizes["ram"]
    print(f"flash: {flash['used']} / {flash['total']} bytes "
          f"({flash['percent']:.1f}%, {free} free)")
    print(f"RAM:   {ram['used']} / {ram['total']} bytes ({ram['percent']:.1f}%)")
    if not ok:
        print(f"firmware: only {free} flash bytes left, "
              f"the floor is {FLASH_FLOOR}")
        return 1
    if warning:
        print(f"firmware: warning - {free} flash bytes left, "
              f"keep at least {FLASH_WARN}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
