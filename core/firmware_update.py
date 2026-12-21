"""Preflight, backup and explicit application updates over Caterina."""

from binascii import crc_hqx
import ctypes
from ctypes import wintypes
from dataclasses import dataclass
from datetime import datetime
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from uuid import uuid4

from . import codec, paths
from .config import Config, DEFAULT_AUTH_KEY, _replace_file
from .hidlink import RawHidLink


EXIT_OK = 0
EXIT_FAIL = 1
EXIT_CANCELLED = 2
_ASSETS = frozenset({"avrdude.exe", "avrdude.conf", "leonardo.hex",
                     "LICENSE.avrdude.txt", "THIRD-PARTY-NOTICES.txt"})
_MANIFEST_SHA256 = "7690d7e3f655b9bd74a2e8c4dc19ec8e67198cb374fcb76e5b520d236319d53c"
_BOOTLOADER_ID = re.compile(r"USB\\VID_(2341|2A03)&PID_0036(?:&MI_00)?\\[^\\]+", re.IGNORECASE)
_COM_PORT = re.compile(r"COM[1-9][0-9]{0,3}")
_BOOTLOADER_ADDRESS = 0x7000
_FLASH_SIZE = 0x8000
_EEPROM_SIZE = 1024
_BOARD_ID_ADDRESS = 64
_BOARD_ID_HEADER = b"PI\x01"
_BOARD_ID_RECORD_SIZE = len(_BOARD_ID_HEADER) + codec.BOARD_ID_SIZE + 3
_BOARD_ID_COMMIT = b"\xA5"
_DISCOVERY_TIMEOUT_S = 35.0
_UPLOAD_TIMEOUT_S = 60.0
_BUNDLED_USB = (0x1038, 0x1820)  # SteelSeries Rival 3 identity compiled into the bundle
_BACKUP_LIMIT = 65536


class FirmwareUpdateError(Exception):
    """The wizard cannot proceed safely."""


@dataclass(frozen=True)
class _Bootloader:
    instance_id: str
    port: str | None


@dataclass(frozen=True)
class _Application:
    vid: int
    pid: int
    product: str
    protocol: int | None = None
    firmware: int | None = None

    @classmethod
    def from_metadata(cls, data):
        vid, pid = data["usb_vid"], data["usb_pid"]
        product = data["usb_product"]
        protocol, firmware = data.get("protocol"), data.get("firmware")
        if (type(vid) is not int or type(pid) is not int or not 1 <= vid <= 65535
                or not 1 <= pid <= 65535 or not isinstance(product, str)
                or not 1 <= len(product) <= 80 or not product.isprintable()
                or any(version is not None and (type(version) is not int or not 1 <= version <= 255)
                       for version in (protocol, firmware))):
            raise ValueError("invalid USB or firmware metadata")
        return cls(vid, pid, product, protocol, firmware)

    def metadata(self):
        return {"usb_vid": self.vid, "usb_pid": self.pid, "usb_product": self.product,
                "protocol": self.protocol, "firmware": self.firmware}


@dataclass(frozen=True)
class _Backup:
    target: _Bootloader
    image: bytes
    application: _Application | None
    board_id: str | None = None


def _sha256(data):
    return hashlib.sha256(data).hexdigest()


def _application_bytes(image):
    """Decode Intel HEX into exactly the application region, padded with erased bytes."""
    application = bytearray(b"\xff" * _BOOTLOADER_ADDRESS)
    base = 0
    end = 0
    ended = False
    try:
        for line in image.splitlines():
            if ended or not re.fullmatch(rb":[0-9a-fA-F]+", line):
                raise ValueError("unexpected record")
            record = bytes.fromhex(line[1:].decode("ascii"))
            if len(record) < 5 or record[0] != len(record) - 5 or sum(record) & 0xFF:
                raise ValueError("invalid record")
            size, address, kind = record[0], int.from_bytes(record[1:3], "big"), record[3]
            if kind == 0 and size and address + size <= 0x10000:
                start = base + address
                if (not end and start != 0) or start < end or start + size > _BOOTLOADER_ADDRESS:
                    raise ValueError("out-of-order, overlapping, or out-of-range application record")
                end = start + size
                application[start:end] = record[4:-1]
            elif kind in (2, 4) and size == 2 and address == 0:
                base = int.from_bytes(record[4:6], "big") << (4 if kind == 2 else 16)
            elif kind == 1 and size == 0 and address == 0:
                ended = True
            else:
                raise ValueError("unsupported record")
        if not (end and ended):
            raise ValueError("incomplete image")
    except (UnicodeError, ValueError) as error:
        raise FirmwareUpdateError("The bundled Leonardo application image is invalid.") from error
    return bytes(application)


def _verify_application_image(image):
    _application_bytes(image)


def _encode_application(application):
    """Include erased pages so a restore verifies the entire application region."""
    lines = [_hex_record(address, application[address:address + 32])
             for address in range(0, _BOOTLOADER_ADDRESS, 32)]
    return b"\n".join((*lines, b":00000001FF", b""))


def _hex_record(address, block):
    record = bytes((len(block), address >> 8, address & 0xFF, 0)) + block
    return b":" + (record + bytes((-sum(record) & 0xFF,))).hex().upper().encode("ascii")


def _board_record(board_id):
    value = bytes.fromhex(board_id)
    if not codec.valid_board_id(value) or len(board_id) != 2 * codec.BOARD_ID_SIZE:
        raise ValueError("invalid Pupue board identifier")
    body = _BOARD_ID_HEADER + value
    return body + crc_hqx(body, 0xFFFF).to_bytes(2, "little") + _BOARD_ID_COMMIT


def _read_board_id(eeprom):
    record = eeprom[_BOARD_ID_ADDRESS:_BOARD_ID_ADDRESS + _BOARD_ID_RECORD_SIZE]
    if len(record) == _BOARD_ID_RECORD_SIZE and record.startswith(_BOARD_ID_HEADER):
        value = record[len(_BOARD_ID_HEADER):-3]
        board_id = value.hex()
        if codec.valid_board_id(value) and record == _board_record(board_id):
            return board_id
    return None


def _bundle_manifest():
    root = paths.bundle_dir()
    source = root / "firmware_update" if paths.is_frozen() else root / "build" / "firmware_update"
    try:
        manifest_bytes = (source / "manifest.json").read_bytes()
        if _sha256(manifest_bytes) != _MANIFEST_SHA256:
            raise FirmwareUpdateError("The bundled firmware manifest did not pass verification.")
        manifest = json.loads(manifest_bytes)
        files = manifest.get("files")
        if (manifest.get("schema_version") != 2 or manifest.get("board") != "arduino-leonardo"
                or not isinstance(files, dict) or files.keys() != _ASSETS):
            raise FirmwareUpdateError("The bundle does not describe the fixed Leonardo update.")
        application = _Application.from_metadata(manifest["application"])
        if ((application.vid, application.pid) != _BUNDLED_USB or application.product != "Rival 3"
                or application.protocol is None or application.firmware is None):
            raise FirmwareUpdateError("The bundle does not describe the fixed Leonardo application.")
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as error:
        raise FirmwareUpdateError("The verified Leonardo update manifest could not be read.") from error
    return source, files, application


def _asset_bytes(source, files, name):
    path = source / name
    try:
        if path.stat().st_size > 32 * 1024 * 1024:
            raise FirmwareUpdateError("A firmware bundle asset exceeds the expected size.")
        content = path.read_bytes()
    except OSError as error:
        raise FirmwareUpdateError(f"The firmware bundle asset {name} could not be read.") from error
    if _sha256(content) != files[name]:
        raise FirmwareUpdateError(f"Firmware bundle verification failed for {name}.")
    return content


def show_notices(write=print) -> int:
    """Display the bundled notices without probing Windows or opening a port."""
    try:
        source, files, _application = _bundle_manifest()
        notices = [_asset_bytes(source, files, name).decode("utf-8-sig").rstrip()
                   for name in ("THIRD-PARTY-NOTICES.txt", "LICENSE.avrdude.txt")]
    except (FirmwareUpdateError, UnicodeError) as error:
        write(f"Firmware notices unavailable. {error}")
        return EXIT_FAIL
    write("\n\n".join(notices))
    return EXIT_OK


def _stage_bundle(stage):
    source, files, application = _bundle_manifest()
    for name in sorted(_ASSETS):
        content = _asset_bytes(source, files, name)
        if name == "leonardo.hex":
            _verify_application_image(content)
        (stage / name).write_bytes(content)
    return application


def _present_usb_instances():
    device_api = ctypes.WinDLL("Cfgmgr32", winmode=0x00000800)
    size_proc = device_api.CM_Get_Device_ID_List_SizeW
    size_proc.argtypes = [ctypes.POINTER(wintypes.ULONG), wintypes.LPCWSTR, wintypes.ULONG]
    size_proc.restype = wintypes.ULONG
    list_proc = device_api.CM_Get_Device_ID_ListW
    list_proc.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.ULONG, wintypes.ULONG]
    list_proc.restype = wintypes.ULONG
    flags = 0x00000001 | 0x00000100  # CM_GETIDLIST_FILTER_ENUMERATOR and FILTER_PRESENT
    for _ in range(3):
        size = wintypes.ULONG()
        if size_proc(ctypes.byref(size), "USB", flags) != 0 or not 1 <= size.value <= 1024 * 1024:
            break
        buffer = ctypes.create_unicode_buffer(size.value)
        result = list_proc("USB", buffer, size.value, flags)
        if result == 0:
            return [identifier for identifier in buffer[:].split("\0") if identifier]
        if result != 0x1A:  # CR_BUFFER_SMALL can occur while devices enumerate.
            break
    raise FirmwareUpdateError("Windows could not enumerate the present USB devices.")


def _scan_bootloaders():
    if sys.platform != "win32":
        raise FirmwareUpdateError("The Leonardo firmware wizard requires Windows.")
    import winreg

    kernel = ctypes.WinDLL("Kernel32", use_last_error=True, winmode=0x00000800)
    query_port = kernel.QueryDosDeviceW
    query_port.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.DWORD]
    query_port.restype = wintypes.DWORD
    port_target = ctypes.create_unicode_buffer(1024)
    found = []
    for identifier in sorted(set(_present_usb_instances())):
        if not _BOOTLOADER_ID.fullmatch(identifier):
            continue
        port = None
        key_path = fr"SYSTEM\CurrentControlSet\Enum\{identifier}\Device Parameters"
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key_path) as key:
                name, kind = winreg.QueryValueEx(key, "PortName")
            if kind == winreg.REG_SZ and isinstance(name, str) and _COM_PORT.fullmatch(name.upper()):
                if query_port(name.upper(), port_target, len(port_target)):
                    port = name.upper()
        except FileNotFoundError:
            pass  # The device can appear before its serial driver creates the port.
        found.append(_Bootloader(identifier.upper(), port))
    return found


def _single_bootloader(found, expected=None):
    if len(found) > 1:
        raise FirmwareUpdateError("Multiple Leonardo bootloaders appeared. Start with one board.")
    if not found:
        return None
    candidate = found[0]
    if expected is not None and (candidate.instance_id != expected.instance_id
                                 or candidate.port not in (None, expected.port)):
        raise FirmwareUpdateError("A different bootloader or COM port appeared. Restart the wizard.")
    return candidate


def _wait_for_bootloader(expected=None):
    deadline = time.monotonic() + _DISCOVERY_TIMEOUT_S
    while time.monotonic() < deadline:
        candidate = _single_bootloader(_scan_bootloaders(), expected)
        if candidate is not None and candidate.port is not None:
            return candidate
        time.sleep(0.1)
    raise FirmwareUpdateError("No fresh Leonardo bootloader port appeared before the timeout.")


def _programmer(stage, port, options):
    if not _COM_PORT.fullmatch(port):
        raise FirmwareUpdateError("The selected COM port is invalid.")
    command = [str(stage / "avrdude.exe"), "-N", "-C", "avrdude.conf", "-p", "m32u4",
               "-c", "avr109", "-P", port, "-b", "57600", *options]
    completed = subprocess.run(command, cwd=stage, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, timeout=_UPLOAD_TIMEOUT_S,
                               creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
                               check=False, shell=False)
    return completed.returncode


def _run_avrdude(stage, port, board_id=None):
    if not _COM_PORT.fullmatch(port):
        raise FirmwareUpdateError("The selected COM port is invalid.")
    image = (stage / "leonardo.hex").read_bytes()
    _verify_application_image(image)
    options = ["-D", "-A"]
    if board_id:
        record = _hex_record(_BOARD_ID_ADDRESS, _board_record(board_id))
        (stage / "board-id.hex").write_bytes(record + b"\n:00000001FF\n")
        # AVRDUDE 8.1 aborts this ordered list on a verification mismatch.
        # This checks the ID in the same open programmer session as the write.
        options.extend(["-U", "eeprom:v:board-id.hex:i"])
    code = _programmer(stage, port, [*options, "-U", "flash:w:leonardo.hex:i"])
    if code != 0:
        raise FirmwareUpdateError(f"AVRDUDE ended with code {code}. "
                                  "The firmware write or verification may be incomplete.")


def _read_previous(stage, port):
    path = stage / "previous.bin"
    tag_path = stage / "previous-eeprom.bin"
    try:
        # Both regions are read on the same connection. The raw EEPROM dump is
        # discarded after extracting the optional installation identifier.
        code = _programmer(stage, port, ["-A", "-U", "flash:r:previous.bin:r",
                                         "-U", "eeprom:r:previous-eeprom.bin:r"])
        if code != 0:
            raise FirmwareUpdateError(f"AVRDUDE could not read the application and board identifier (code {code}).")
        with path.open("rb") as file:
            data = file.read(_FLASH_SIZE + 1)
        with tag_path.open("rb") as file:
            eeprom = file.read(_EEPROM_SIZE + 1)
    finally:
        path.unlink(missing_ok=True)
        tag_path.unlink(missing_ok=True)
    if len(data) not in (_FLASH_SIZE, _BOOTLOADER_ADDRESS):
        raise FirmwareUpdateError("The previous application readback was incomplete.")
    image = data[:_BOOTLOADER_ADDRESS]
    if image == b"\x00" * _BOOTLOADER_ADDRESS:
        raise FirmwareUpdateError("The previous application readback contained no verifiable data.")
    if len(eeprom) != _EEPROM_SIZE:
        raise FirmwareUpdateError("The EEPROM readback was incomplete. No PC-side write was started.")
    return image, _read_board_id(eeprom)


def _backup_folder():
    return paths._profile_path("firmware-backups") or paths.app_dir() / "firmware-backups"


def _usb_ids_from_image(image):
    ids = set()
    for desc in re.finditer(rb"\x12\x01\x00\x02.{3}[\x08\x10\x20\x40](.{4}).{5}\x01", image, re.DOTALL):
        field = desc[1]
        ids.add((int.from_bytes(field[:2], "little"), int.from_bytes(field[2:], "little")))
    return ids


def _identify_backup(image, current):
    identities = _usb_ids_from_image(image)
    if current is not None:
        if (current.vid, current.pid) not in identities:
            raise FirmwareUpdateError("The readback USB identity differs from the running board seen during preflight.")
        return current
    if len(identities) == 1:
        vid, pid = next(iter(identities))
        if vid and pid:
            return _Application(vid, pid, "Previous application")
    return None


def _save_backup(backup):
    folder = _backup_folder()
    folder.mkdir(parents=True, exist_ok=True)
    timestamp = datetime.now().astimezone().strftime("%Y%m%d-%H%M%S")
    file = folder / f"leonardo-{timestamp}-{uuid4().hex[:8]}.pupue-fw.json"
    package = {"schema_version": 2, "board": "arduino-leonardo", "instance_id": backup.target.instance_id,
               "port": backup.target.port, "image": backup.image.hex(),
               "application": backup.application.metadata() if backup.application is not None else None,
               "board_id": backup.board_id}
    package["sha256"] = _sha256(json.dumps(package, sort_keys=True).encode("utf-8"))
    _replace_file(file, (json.dumps(package, sort_keys=True) + "\n").encode("utf-8"))
    return file


def _load_backup(backup):
    try:
        file = Path(backup).expanduser().resolve(strict=True)
        if file.parent != _backup_folder().resolve() or not file.name.endswith(".pupue-fw.json"):
            raise ValueError("a local Pupue backup is required")
        with file.open("rb") as stream:
            content = stream.read(_BACKUP_LIMIT + 1)
        if len(content) > _BACKUP_LIMIT:
            raise ValueError("backup file is too large")
        package = json.loads(content)
        digest = package.pop("sha256")
        if _sha256(json.dumps(package, sort_keys=True).encode("utf-8")) != digest:
            raise ValueError("saved backup checksum did not match")
        schema = package["schema_version"]
        if type(schema) is not int or schema not in (1, 2) or package["board"] != "arduino-leonardo":
            raise ValueError("backup schema or board did not match")
        target = _Bootloader(package["instance_id"], package["port"])
        if not _BOOTLOADER_ID.fullmatch(target.instance_id) or not _COM_PORT.fullmatch(target.port):
            raise ValueError("invalid saved bootloader identity")
        image = bytes.fromhex(package["image"])
        if len(image) != _BOOTLOADER_ADDRESS:
            raise ValueError("saved image length failed verification")
        if image in (b"\xff" * _BOOTLOADER_ADDRESS, b"\x00" * _BOOTLOADER_ADDRESS):
            raise ValueError("saved image does not contain a previous application")
        metadata = package["application"]
        application = _Application.from_metadata(metadata) if metadata is not None else None
        if application is not None:
            _identify_backup(image, application)
        board_id = package["board_id"] if schema == 2 else None
        if board_id is not None:
            _board_record(board_id)
        return _Backup(target, image, application, board_id)
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RuntimeError) as error:
        raise FirmwareUpdateError("Restore requires a valid application-only backup from the local Pupue backup folder.") from error


def _bundled_profile():
    return Config("", {"hid_vid": f"0x{_BUNDLED_USB[0]:04X}", "hid_pid": f"0x{_BUNDLED_USB[1]:04X}",
                       "auth_key": f"0x{DEFAULT_AUTH_KEY:08X}"})


def register_board(write=print, read=input) -> int:
    """Assign a stable, project-owned identifier to a supported Pupue board."""
    link = RawHidLink(_bundled_profile())
    try:
        if not link.connect():
            raise FirmwareUpdateError("Connect exactly one board running the bundled Pupue application.")
        report = link.handshake()
        if not report.get("ok") or not (report.get("capabilities", 0) & codec.CAP_BOARD_ID):
            raise FirmwareUpdateError("This application does not support Pupue board identification.")
        existing = report.get("board_id")
        if existing:
            write(f"Pupue board identifier: {existing}")
            return EXIT_OK
        stats = link.read_stats(timeout_ms=400)
        if not stats or stats.get("trigger_on") is not False or stats.get("state") != 0:
            raise FirmwareUpdateError("The board must report that it is disarmed and idle before registration.")
        write("Registration writes an installation identifier to EEPROM. It leaves the USB identity and settings intact.")
        if read("Type REGISTER to finish, or press Enter to cancel: ").strip() != "REGISTER":
            write("Board registration canceled.")
            return EXIT_CANCELLED
        value = uuid4().bytes
        if not link.register_board(value) or link.handshake().get("board_id") != value.hex():
            raise FirmwareUpdateError("Registration could not be verified. Reopen this command to check the stored identifier.")
        write(f"Pupue board identifier saved and verified: {value.hex()}")
        return EXIT_OK
    except (EOFError, KeyboardInterrupt):
        write("Board registration interrupted.")
        return EXIT_CANCELLED
    except FirmwareUpdateError as error:
        write(str(error))
        return EXIT_FAIL
    finally:
        link.close()


def _probe_current(cfg):
    if cfg is None:
        return None, None
    bundled = _bundled_profile()
    configs = (cfg,) if (cfg.vid(), cfg.pid()) == _BUNDLED_USB else (cfg, bundled)
    for profile in configs:
        link = RawHidLink(profile)
        try:
            if not link.connect():
                continue
            report = link.handshake()
            product = "".join(char for char in str(link.identity.get("product") or "")[:80] if char.isprintable())
            application = _Application(profile.vid(), profile.pid(), product or "Leonardo application",
                                       report.get("proto") or None, report.get("firmware") or None)
            return application, report.get("board_id") if report.get("ok") else None
        finally:
            link.close()
    return None, None


def show_usb(write=print):
    _, _, candidate = _bundle_manifest()
    write(f"Windows · {candidate.product} · USB {candidate.vid:04X}:{candidate.pid:04X}")
    write("Рабочий режим · одно USB-устройство, одна HID-мышь и служебный HID Pupue, без COM-порта.")
    write("RESET · загрузчик Caterina временно открывает отдельный COM-порт.")
    write("Без Pupue мышь работает самостоятельно.")
    return 0


def _write_preflight(write, cfg, current, candidate, restoring):
    if not restoring and candidate and (candidate.vid, candidate.pid) == _BUNDLED_USB:
        write("Windows: one SteelSeries Rival 3 USB device with one HID mouse and the Pupue control HID.")
        write("During RESET the Caterina bootloader exposes a temporary COM port.")
    for label, application in (("Current application", current), ("Candidate application", candidate)):
        if application is None:
            write(f"{label}: USB identity and versions unavailable.")
        else:
            write(f"{label}: {application.product} ({application.vid:04X}:{application.pid:04X}), "
                  f"protocol {application.protocol or 'unknown'}, firmware {application.firmware or 'unknown'}.")
    if cfg is not None:
        write(f"Profile expects USB {cfg.vid():04X}:{cfg.pid():04X}, "
              f"protocol {codec.PROTO_VERSION}, firmware {codec.FIRMWARE_VERSION}.")
    if candidate is None or cfg is None:
        write("Candidate compatibility with the current profile could not be verified.")
    elif ((cfg.vid(), cfg.pid()) != (candidate.vid, candidate.pid)
          or candidate.protocol != codec.PROTO_VERSION or candidate.firmware != codec.FIRMWARE_VERSION
          or (not restoring and cfg.auth_key() != DEFAULT_AUTH_KEY)):
        write("The candidate may require different client profile settings.")
    elif restoring:
        write("The candidate USB identity and versions match the profile. The saved controller key was not checked.")
    else:
        write("The bundled USB identity, versions and controller key match the profile.")


def _wait_for_restart(target):
    deadline = time.monotonic() + _DISCOVERY_TIMEOUT_S
    offline = False
    while time.monotonic() < deadline:
        present = _single_bootloader(_scan_bootloaders(), target)
        if present is None or present.port is None:
            offline = True
        elif offline:
            return present
        time.sleep(0.1)
    raise FirmwareUpdateError("The confirmed bootloader did not reopen after reset. No PC-side write was started.")


def _verify_restart(profile, expected_id, candidate, *, timeout=10.0):
    """Wait for one verified application. Never repeat the programming step."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        link = RawHidLink(profile)
        try:
            if link.connect():
                info = link.handshake()
                if info.get("ok"):
                    if expected_id and info.get("board_id") != expected_id:
                        raise FirmwareUpdateError("A different board replied after programming.")
                    if (info.get("firmware"), info.get("proto")) != (candidate.firmware, candidate.protocol):
                        raise FirmwareUpdateError("Unexpected running firmware after programming.")
                    test = link.read_selftest(timeout_ms=500)
                    if (test and test.get("rawhid") and test.get("usb_ready")
                            and (test.get("firmware"), test.get("proto")) == (candidate.firmware, candidate.protocol)):
                        return test
        except OSError:
            pass
        finally:
            link.close()
        time.sleep(0.25)
    raise FirmwareUpdateError("Flash contents verified, but the running board could not be verified. "
                              "Check the USB connection and Host Shield. No second write attempted.")


def run_wizard(write=print, read=input, *, cfg=None, rollback=None) -> int:
    """Update or restore a user-confirmed board after runtime has stopped."""
    programming = False
    try:
        if sys.platform != "win32":
            raise FirmwareUpdateError("The Leonardo firmware wizard requires Windows.")
        with tempfile.TemporaryDirectory(prefix="pupue-leonardo-update-") as temp:
            stage = Path(temp)
            bundled = _stage_bundle(stage)
            backup = _load_backup(rollback) if rollback is not None else None
            current, current_id = _probe_current(cfg)
            _write_preflight(write, cfg, current, backup.application if backup else bundled, backup is not None)
            write("The wizard saves the previous application before writing. Caterina and EEPROM stay on the board.")
            if current_id:
                write(f"Current Pupue board identifier: {current_id}")
            if backup and backup.board_id:
                write(f"Required Pupue board identifier for this backup: {backup.board_id}")
                if current_id and current_id != backup.board_id:
                    raise FirmwareUpdateError("The running board identifier does not match the saved backup.")
            elif backup is not None:
                write("This legacy backup uses Windows USB and COM identity. Keep the original board in the same USB port.")
            elif not current_id:
                write("The running board identifier is unavailable. The wizard will check EEPROM when Caterina opens.")
            confirmation = "RESTORE" if backup else "LEONARDO"
            if read(f"Type {confirmation} to continue, or press Enter to cancel: ").strip() != confirmation:
                write("Firmware update canceled.")
                return EXIT_CANCELLED
            if _scan_bootloaders():
                raise FirmwareUpdateError("A Leonardo bootloader is already present. Let it exit "
                                          "before starting the wizard again.")
            write(f"Press RESET on the Leonardo now. Waiting up to {_DISCOVERY_TIMEOUT_S:.0f} seconds.")
            target = _wait_for_bootloader(backup.target if backup else None)
            if read(f"Detected {target.port}. Type {target.port} to program this port: ").strip() != target.port:
                write("Firmware update canceled.")
                return EXIT_CANCELLED
            if _single_bootloader(_scan_bootloaders(), target) != target:
                write(f"The bootloader closed. Press RESET on the same board to reopen {target.port}.")
                _wait_for_bootloader(target)
                if _single_bootloader(_scan_bootloaders(), target) != target:
                    raise FirmwareUpdateError("The confirmed bootloader expired again. Restart the wizard.")
            previous, observed_id = _read_previous(stage, target.port)
            if any(expected and expected != observed_id for expected in (current_id, backup.board_id if backup else None)):
                raise FirmwareUpdateError("The bootloader board identifier does not match. No PC-side write was started.")
            if observed_id:
                write(f"Pupue board identifier verified through Caterina: {observed_id}")
            if previous == b"\xff" * _BOOTLOADER_ADDRESS:
                write("The application region is empty. There is no previous application to save.")
            else:
                original = _Backup(target, previous, _identify_backup(previous, current), observed_id)
                saved = _save_backup(original)
                verified = _load_backup(saved)
                if verified != original:
                    raise FirmwareUpdateError("The saved backup could not be verified. No PC-side write was started.")
                write(f"Verified backup saved to {saved}")
            image = stage / "leonardo.hex"
            application = backup.image if backup else _application_bytes(image.read_bytes())
            image.write_bytes(_encode_application(application))
            write(f"Press RESET on the same board to reopen {target.port} for writing.")
            _wait_for_restart(target)
            programming = True
            _run_avrdude(stage, target.port, observed_id)
            candidate = backup.application if backup else bundled
            profile = cfg if backup else _bundled_profile()
            if (candidate and profile and (profile.vid(), profile.pid()) == (candidate.vid, candidate.pid)
                    and (candidate.firmware, candidate.protocol) == (codec.FIRMWARE_VERSION, codec.PROTO_VERSION)):
                test = _verify_restart(profile, observed_id, candidate)
                write("Running firmware and USB Host Shield verified.")
                write("Board identity verified." if observed_id else "Board identity unavailable.")
                write("EEPROM policy verified." if test.get("eeprom_ok") else
                      "EEPROM policy absent or invalid. A fresh board may have no saved policy.")
            else:
                write("Only flash contents could be verified for this rollback. Runtime check unavailable.")
        if backup:
            write(f"The saved application was restored and verified on {target.port}.")
        else:
            write(f"Firmware written and verified on {target.port}. Launch Pupue normally on the next run.")
        return EXIT_OK
    except (EOFError, KeyboardInterrupt):
        write("Firmware update interrupted. Programming may be incomplete." if programming
              else "Firmware update canceled.")
        return EXIT_CANCELLED
    except FirmwareUpdateError as error:
        write(str(error))
        return EXIT_FAIL
    except subprocess.TimeoutExpired:
        write("Programming did not finish in time. The board may have an incomplete sketch." if programming
              else "Application readback did not finish in time. No PC-side write was started.")
        return EXIT_FAIL
    except OSError:
        write("Windows could not complete the firmware update. Check the USB connection.")
        return EXIT_FAIL
