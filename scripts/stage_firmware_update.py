"""Stage pinned AVRDUDE assets and build the Rival 3 Leonardo application."""

import configparser
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
STAGING = ROOT / "assets" / "firmware_update"
APP_LIMIT = 28672
RAM_LIMIT = 2560
MIN_FLASH_RESERVE = 512
MIN_RAM_RESERVE = 768  # headroom for the stack, heap and interrupt handlers
BUNDLED_USB = bytes.fromhex("38102018")  # USB 1038:1820, little-endian VID and PID
# Production image: CDC disabled (class 0, no COM port) so Windows sees one
# composite HID device. Pin both HID reports, not just VID and PID. A second
# mouse or a different report format must block packaging.
BUNDLED_DESCRIPTORS = {
    "USB_DeviceDescriptorIAD": bytes.fromhex(
        "12 01 00 02 00 00 00 40 38 10 20 18 00 01 01 02 03 01"),
    "_hidReportDescriptorRawHID": bytes.fromhex(
        "06 c0 ff 0a 00 0c a1 01 75 08 15 00 26 ff 00 95 40 09 01 81 02 95 40 09 02 91 02 c0"),
    "_hidMultiReportDescriptorMouse": bytes.fromhex(
        "05 01 09 02 a1 01 85 01 05 09 19 01 29 08 15 00 25 01 95 08 75 01 81 02 "
        "05 01 09 30 09 31 09 38 15 81 25 7f 75 08 95 03 81 06 c0"),
}
AVRDUDE_FILES = {
    "avrdude.exe": ("avrdude.exe", "dfa5663e4194f917a51e2d04619af914a65eae0f910fc36bcf3739d298988254"),
    "avrdude.conf": ("avrdude.conf", "9e68f685f391c1fa925767729cf9241d29e2f53a6e2ae2d5a5bc68aedf092c19"),
    "LICENSE.avrdude.txt": ("LICENSE.txt", "8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643"),
}
LIBRARY_CACHE = (
    ("USB-Host-Shield-20", "https://github.com/felis/USB_Host_Shield_2.0.git"),
    ("HID-Project", "https://github.com/NicoHood/HID.git"),
)


def _stage_build_recipe(work):
    recipe = configparser.ConfigParser(interpolation=None)
    recipe.read(ROOT / "packaging" / "firmware_update.ini", encoding="utf-8")
    # Share AVR prologues/epilogues and avoid costly expansion of tiny helpers
    # under the pinned compiler. Preserve the existing flash and RAM reserves.
    recipe["env:leonardo"]["build_flags"] += (
        "\n-Wl,--relax -mcall-prologues -fno-inline-small-functions -fno-move-loop-invariants")
    cache = ROOT / "firmware" / ".pio" / "libdeps" / "debug"
    if all((cache / folder / ".git").exists() for folder, _ in LIBRARY_CACHE):
        # Git archives read the pins without local edits or unused example submodules.
        dependencies = recipe["env:leonardo"].pop("lib_deps").split()
        pins = dict(dep.rsplit("#", 1) for dep in dependencies)
        for folder, upstream in LIBRARY_CACHE:
            archive = subprocess.check_output(["git", "-C", str(cache / folder), "archive",
                                               "--format=zip", pins[upstream]])
            with zipfile.ZipFile(io.BytesIO(archive)) as files:
                files.extractall(work / "lib" / folder)
    with (work / "platformio.ini").open("w", encoding="utf-8") as out:
        recipe.write(out)


def _check_usb_descriptors(image, symbols=None):
    for name, descriptor in BUNDLED_DESCRIPTORS.items():
        if image.count(descriptor) != 1:
            raise ValueError(f"missing, changed or duplicated USB descriptor {name}")
    if symbols is None:
        return
    found = {}
    for address, size, name in re.findall(
            r"^([0-9a-fA-F]+)\s+([0-9a-fA-F]+)\s+\w\s+"
            r"(USB_DeviceDescriptor\w*|_hid\w*ReportDescriptor\w*)\s*$", symbols, re.MULTILINE):
        begin = int(address, 16)
        if name in found:
            raise ValueError(f"duplicate compiled USB descriptor {name}")
        found[name] = image[begin:begin + int(size, 16)]
    if found != BUNDLED_DESCRIPTORS:
        raise ValueError("compiled USB/HID descriptor table differs from the production image")


def _read_application(path, symbols=None):
    """Verify a checksummed application image and the official USB descriptor."""
    content = path.read_bytes()
    image = bytearray(b"\xff" * APP_LIMIT)
    end = 0
    terminated = False
    for line in content.decode("ascii").splitlines():
        record = bytes.fromhex(line[1:])
        if (terminated or not line.startswith(":") or len(record) < 5
                or len(record) != record[0] + 5 or sum(record) % 256):
            raise ValueError(f"invalid Intel HEX in {path.name}")
        count, address, kind = record[0], int.from_bytes(record[1:3], "big"), record[3]
        if kind == 1 and not (count or address):
            terminated = True
        elif kind == 0 and end <= address < address + count <= APP_LIMIT:
            end = address + count
            image[address:end] = record[4:-1]
        else:
            raise ValueError("unexpected record or data outside the Leonardo application region")
    descriptors = (image[i:i + 18] for i in range(end - 17) if image[i:i + 4] == b"\x12\x01\x00\x02")
    if not terminated or not any(d[8:12] == BUNDLED_USB for d in descriptors):
        raise ValueError("firmware does not contain the SteelSeries Rival 3 USB application descriptor")
    if b"Rival 3" not in image:
        raise ValueError("firmware does not contain the bundled product name")
    _check_usb_descriptors(image, symbols)
    return content


def _application_metadata(source_path):
    source = source_path.read_text(encoding="utf-8")
    metadata = {"usb_vid": 0x1038, "usb_pid": 0x1820, "usb_product": "Rival 3"}
    for key, name in (("protocol", "PROTO_VERSION"), ("firmware", "FIRMWARE_VERSION")):
        version = re.search(rf"^#define\s+{name}\s+(\d+)\b", source, re.MULTILINE)
        if not version or not 1 <= int(version[1]) <= 255:
            raise ValueError(f"missing or invalid {name} in the firmware source")
        metadata[key] = int(version[1])
    return metadata


def _resource_budget(output):
    """Read avr-size -A output. Initialized data occupies both SRAM and flash."""
    sections = {name: int(size) for name, size in
                re.findall(r"^([.\w]+)\s+(\d+)\s+\d+\s*$", output, re.MULTILINE)}
    if not {".text", ".data", ".bss"} <= sections.keys() or not sections[".text"]:
        raise ValueError("avr-size did not return the expected Leonardo sections")
    flash = sections[".text"] + sections[".data"]
    ram = sections[".data"] + sections[".bss"] + sections.get(".noinit", 0)
    if APP_LIMIT - flash < MIN_FLASH_RESERVE:
        raise ValueError(f"Leonardo flash budget exceeded ({flash} application bytes)")
    if RAM_LIMIT - ram < MIN_RAM_RESERVE:
        raise ValueError(f"Leonardo static RAM budget exceeded ({ram} bytes)")
    return {"flash_bytes": flash, "static_ram_bytes": ram,
            "flash_limit": APP_LIMIT, "ram_limit": RAM_LIMIT,
            "flash_reserve": APP_LIMIT - flash, "ram_reserve": RAM_LIMIT - ram,
            "min_flash_reserve": MIN_FLASH_RESERVE, "min_ram_reserve": MIN_RAM_RESERVE}


def _pinned_assets(tools):
    assets = {}
    for output, (filename, expected_digest) in AVRDUDE_FILES.items():
        data = (tools / filename).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected_digest:
            raise ValueError(f"{filename} does not match the pinned PlatformIO AVRDUDE 8.1 asset")
        assets[output] = data
    assets["THIRD-PARTY-NOTICES.txt"] = (ROOT / "packaging" / "firmware_update_notices.txt").read_bytes()
    return assets


def main():
    platformio_dir = Path(os.environ.get("PLATFORMIO_CORE_DIR", Path.home() / ".platformio"))
    tools = platformio_dir / "packages" / "tool-avrdude"
    with tempfile.TemporaryDirectory(prefix="pupue-rival3-leonardo-") as temp:
        work = Path(temp)
        if not tools.exists():
            # A compile-only PlatformIO setup may omit the uploader. Fetch
            # it into the temporary build and verify all hashes before use.
            storage = work / "packages"
            storage.mkdir()
            subprocess.run([sys.executable, "-m", "platformio", "pkg", "install",
                            "--global", "--storage-dir", str(storage), "--tool",
                            "platformio/tool-avrdude@1.80100.0"], check=True, timeout=180)
            tools = storage / "tool-avrdude"
        assets = _pinned_assets(tools)
        shutil.copytree(ROOT / "firmware" / "src", work / "src")
        shutil.copytree(ROOT / "firmware" / "variants", work / "variants")
        shutil.copytree(ROOT / "firmware" / "boards", work / "boards")
        shutil.copyfile(ROOT / "firmware" / "leonardo_variant.py", work / "leonardo_variant.py")
        _stage_build_recipe(work)
        env = dict(os.environ, SOURCE_DATE_EPOCH="946684800")
        subprocess.run([sys.executable, "-m", "platformio", "run", "--project-dir", str(work),
                        "--environment", "leonardo"], env=env, check=True, timeout=180)
        out = work / ".pio" / "build" / "leonardo"
        avr_size = platformio_dir / "packages" / "toolchain-atmelavr" / "bin" / (
            "avr-size.exe" if os.name == "nt" else "avr-size")
        measured = subprocess.check_output([str(avr_size), "-A", str(out / "firmware.elf")],
                                           text=True, timeout=10)
        resources = _resource_budget(measured)
        avr_nm = avr_size.with_name("avr-nm" + avr_size.suffix)
        symbols = subprocess.check_output([str(avr_nm), "-C", "-S", str(out / "firmware.elf")],
                                          text=True, timeout=10)
        assets["leonardo.hex"] = _read_application(out / "firmware.hex", symbols)
        application = _application_metadata(work / "src" / "main.cpp")

    manifest = {
        "schema_version": 2,
        "board": "arduino-leonardo",
        "application": application,
        "files": {name: hashlib.sha256(data).hexdigest() for name, data in assets.items()},
    }
    assets["manifest.json"] = (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode("utf-8")
    # `build` can be a junction to another volume; Path.mkdir(parents=True)
    # on CPython 3.10 tries to create the junction itself and fails with
    # "already exists", so only create the missing level.
    if not STAGING.parent.exists():
        STAGING.parent.mkdir(parents=True, exist_ok=True)
    STAGING.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="firmware-stage-", dir=STAGING.parent) as temp:
        for name, data in assets.items():
            staged = Path(temp) / name
            staged.write_bytes(data)
            staged.replace(STAGING / name)
    digest = hashlib.sha256(assets["manifest.json"]).hexdigest()
    resources["manifest_sha256"] = digest
    resources["application_sha256"] = manifest["files"]["leonardo.hex"]
    # Keep build metrics outside the authenticated upload bundle.
    metrics_dir = ROOT / "build"
    metrics_dir.mkdir(exist_ok=True)
    metrics_path = metrics_dir / "firmware-resources.json"
    metrics_path.write_text(json.dumps(resources, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    # Keep the pinned constant in sync so a rebuilt embedded bundle verifies.
    source_file = ROOT / "src" / "firmware_update.rs"
    source_text = source_file.read_text(encoding="utf-8")
    updated, count = re.subn(
        r'(MANIFEST_SHA256: &str =\s*")[0-9a-f]{64}(")',
        lambda match: match.group(1) + digest + match.group(2),
        source_text,
        count=1,
    )
    if count != 1:
        raise ValueError("MANIFEST_SHA256 constant not found in src/firmware_update.rs")
    if updated != source_text:
        source_file.write_text(updated, encoding="utf-8")
    print(f"Rival 3 Leonardo resources embedded at: {STAGING}")
    print(f"Resource budgets passed: {resources['flash_reserve']} B flash, "
          f"{resources['ram_reserve']} B SRAM free before heap/stack")
    print(f"Manifest SHA-256: {digest}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
