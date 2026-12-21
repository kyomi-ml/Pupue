"""Compile and run the actual firmware with inert stubs and a desktop C++ compiler.

Run `python tests/run_firmware_safety.py` with cl, clang++, or g++ on PATH.
For MSVC use the Developer Command Prompt. No hardware access is used.
"""

import argparse
import math
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--duration", type=float, default=0,
                        help="pace a continuous, single-instance offline soak for up to 600 seconds")
    args = parser.parse_args()
    if not math.isfinite(args.duration) or not 0 <= args.duration <= 600:
        parser.error("--duration must be between 0 and 600 seconds")
    source = Path(__file__).with_name("firmware_safety.cpp").resolve()
    msvc = shutil.which("cl")
    compiler = msvc or shutil.which("clang++") or shutil.which("g++")
    if compiler is None:
        raise SystemExit("Put cl, clang++, or g++ on PATH to run the firmware safety test.")

    with tempfile.TemporaryDirectory(prefix="pupue-firmware-test-") as temp:
        temp = Path(temp)
        executable = temp / "firmware-safety.exe"
        # The test translation unit declares the platform stubs before it imports
        # the source. Empty platform headers keep the production include path intact.
        for name in ("Arduino.h", "EEPROM.h", "HID-Project.h", "SPI.h", "Usb.h",
                     "hiduniversal.h", "usbhid.h"):
            (temp / name).touch()
        if msvc:
            command = [compiler, "/nologo", "/std:c++14", "/EHsc", "/I" + str(temp),
                       str(source), "/Fe:" + str(executable)]
        else:
            command = [compiler, "-std=c++11", "-pthread", "-I", str(temp), str(source),
                       "-o", str(executable)]
        subprocess.run(command, cwd=temp, check=True)
        subprocess.run([executable, str(args.duration)], cwd=temp, check=True,
                       timeout=args.duration + 30)


if __name__ == "__main__":
    main()
