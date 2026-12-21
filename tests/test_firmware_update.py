"""Firmware update checks with fake USB snapshots and uploader process."""

import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import Mock, patch

from core import firmware_update as update


_APPLICATION = b":020000000000FE\n:00000001FF\n"
_BOOTLOADER_PAGE = b":0270000000008E\n:00000001FF\n"
_FIRST = update._Bootloader(r"USB\VID_2341&PID_0036\FIRST", "COM9")
_SECOND = update._Bootloader(r"USB\VID_2A03&PID_0036&MI_00\SECOND", "COM17")
_STOCK = update._Application(0x1038, 0x1820, "Rival 3", 5, 6)
_RAW_APPLICATION = (b"\x0c\x94\x21\x01" + bytes.fromhex("120100020000004038102018000101020301")).ljust(
    update._BOOTLOADER_ADDRESS, b"\xff")
_BACKUP = update._Backup(_FIRST, _RAW_APPLICATION, _STOCK)
_BOARD_ID = "7bdb5de57dfe48a18337f7a037dc0cc3"


def _assets(folder):
    root = folder / "firmware_update"
    root.mkdir()
    files = {name: b"test fixture" for name in sorted(update._ASSETS)}
    files["leonardo.hex"] = _APPLICATION
    files["THIRD-PARTY-NOTICES.txt"] = b"third-party test notice"
    files["LICENSE.avrdude.txt"] = b"AVRDUDE test license"
    for name, payload in files.items():
        (root / name).write_bytes(payload)
    manifest = json.dumps({"schema_version": 2, "board": "arduino-leonardo", "application": _STOCK.metadata(),
                           "files": {name: hashlib.sha256(payload).hexdigest() for name, payload in files.items()}})
    (root / "manifest.json").write_text(manifest, encoding="ascii")
    return root, hashlib.sha256(manifest.encode("ascii")).hexdigest()


def _wizard(answers, snapshots, writer_error=None, *, rollback=False, read_error=None, calls=None,
            live_id=None, observed_id=None, saved_id=None, previous=_RAW_APPLICATION):
    elapsed = 0.0

    def sleep(seconds):
        nonlocal elapsed
        elapsed += seconds

    wait_clock = SimpleNamespace(monotonic=lambda: elapsed, sleep=sleep)
    readings = iter(snapshots)
    capture = Mock(side_effect=lambda: next(readings, []))
    uploader = Mock(side_effect=writer_error)
    reader = Mock(side_effect=answers)
    lines = []

    def stage(folder):
        (folder / "leonardo.hex").write_bytes(_APPLICATION)
        return _STOCK

    def read_previous(*_args):
        if calls is not None:
            calls.append("read")
        if read_error:
            raise read_error
        return previous, observed_id

    def write_firmware(folder, _port, _board_id):
        if calls is not None:
            calls.append(update._application_bytes((folder / "leonardo.hex").read_bytes()))
        if writer_error:
            raise writer_error

    uploader.side_effect = write_firmware
    with tempfile.TemporaryDirectory(prefix="pupue-firmware-backup-test-") as temp:
        with (patch.object(update.sys, "platform", "win32"),
              patch.object(update, "_backup_folder", return_value=Path(temp)),
              patch.object(update, "_stage_bundle", side_effect=stage),
              patch.object(update, "_probe_current", return_value=(None, live_id)),
              patch.object(update, "_scan_bootloaders", capture),
              patch.object(update, "_run_avrdude", uploader),
              patch.object(update, "_verify_restart"),
              patch.object(update, "_read_previous", side_effect=read_previous),
              patch.object(update, "time", wait_clock),
              patch.object(update, "_DISCOVERY_TIMEOUT_S", 0.25)):
            backup = update._Backup(_BACKUP.target, _BACKUP.image, _BACKUP.application, saved_id)
            rollback_path = update._save_backup(backup) if rollback else None
            result = update.run_wizard(write=lines.append, read=reader, rollback=rollback_path)
            if calls is not None:
                calls.extend(update._load_backup(path) for path in Path(temp).glob("*.pupue-fw.json")
                             if path != rollback_path)
    return result, lines, capture, uploader, reader


def run(h):
    h.section("firmware updater: known board and application bounds")
    h.check("standard Leonardo Caterina device IDs are recognized",
            all(update._BOOTLOADER_ID.fullmatch(item.instance_id) for item in (_FIRST, _SECOND)))
    h.falsy("a running Leonardo sketch is not a Caterina bootloader",
            update._BOOTLOADER_ID.fullmatch(r"USB\VID_2341&PID_8036\RUNNING"))
    h.falsy("a different board does not match Leonardo Caterina",
            update._BOOTLOADER_ID.fullmatch(r"USB\VID_2341&PID_0037\OTHER"))
    h.no_raise("a complete application-only Intel HEX is accepted", update._verify_application_image, _APPLICATION)
    h.raises("an address in Caterina flash is rejected", update.FirmwareUpdateError,
             update._verify_application_image, _BOOTLOADER_PAGE)
    h.raises("an incomplete image is rejected", update.FirmwareUpdateError,
             update._verify_application_image, _APPLICATION.splitlines()[0])
    h.raises("a corrupted Intel HEX checksum is rejected", update.FirmwareUpdateError,
             update._verify_application_image, _APPLICATION.replace(b"FE", b"FF"))
    h.eq("complete prior reads are re-encoded as application pages only",
         update._application_bytes(update._encode_application(_RAW_APPLICATION)), _RAW_APPLICATION)
    h.eq("the application's USB descriptor agrees with the live profile",
         update._identify_backup(_RAW_APPLICATION, _STOCK), _STOCK)
    h.raises("a readback from a different USB identity is rejected", update.FirmwareUpdateError,
             update._identify_backup, _RAW_APPLICATION, update._Application(0x2341, 0x8036, "Other"))

    h.section("firmware updater: Windows enumeration through fake libraries")
    devices = "\0".join((_FIRST.instance_id, _SECOND.instance_id,
                          r"USB\VID_2341&PID_8036\RUNNING")) + "\0\0"

    def list_size(pointer, _name, _flags):
        pointer._obj.value = len(devices)
        return 0

    def list_devices(_name, buffer, _length, _flags):
        buffer[:] = devices
        return 0

    cfgmgr = SimpleNamespace(CM_Get_Device_ID_List_SizeW=Mock(side_effect=list_size),
                            CM_Get_Device_ID_ListW=Mock(side_effect=list_devices))
    kernel = SimpleNamespace(QueryDosDeviceW=Mock(side_effect=lambda name, *_: name == "COM9"))
    handle = Mock()
    handle.__enter__ = Mock(side_effect=lambda: handle)
    handle.__exit__ = Mock()
    registry = SimpleNamespace(HKEY_LOCAL_MACHINE=1, REG_SZ=1,
                               OpenKey=Mock(return_value=handle),
                               QueryValueEx=Mock(side_effect=[("COM9", 1), ("COM17", 1)]))
    with (patch.object(update.sys, "platform", "win32"),
          patch.dict(sys.modules, {"winreg": registry}),
          patch.object(update.ctypes, "WinDLL", create=True,
                       side_effect=lambda name, **_: cfgmgr if name == "Cfgmgr32" else kernel)):
        h.eq("only present bootloader USB IDs qualify, and an unopened alias stays pending",
             update._scan_bootloaders(), [_FIRST, update._Bootloader(_SECOND.instance_id, None)])
    h.eq("Windows scan requests only present USB instances",
         cfgmgr.CM_Get_Device_ID_List_SizeW.call_args.args[1:], ("USB", 0x101))
    h.eq("the application USB ID never causes a COM registry lookup", registry.OpenKey.call_count, 2)

    h.section("firmware updater: independently pinned bundle")
    with tempfile.TemporaryDirectory(prefix="pupue-update-test-") as temp:
        folder = Path(temp)
        asset_root, digest = _assets(folder)
        stage = folder / "stage"
        stage.mkdir()
        with (patch.object(update.paths, "bundle_dir", return_value=folder),
              patch.object(update.paths, "is_frozen", return_value=True),
              patch.object(update, "_MANIFEST_SHA256", digest)):
            h.no_raise("fixed assets are staged after verification", update._stage_bundle, stage)
            h.eq("only manifest-approved asset names reach staging", {file.name for file in stage.iterdir()}, update._ASSETS)
            h.eq("the verified application image reaches staging intact",
                 (stage / "leonardo.hex").read_bytes(), _APPLICATION)
            (asset_root / "avrdude.exe").write_bytes(b"modified fixture")
            h.raises("an altered executable is rejected", update.FirmwareUpdateError,
                     update._stage_bundle, stage)
            lines = []
            with patch.object(update, "_scan_bootloaders") as scan:
                h.eq("notice lookup succeeds independently of the executable", update.show_notices(lines.append),
                     update.EXIT_OK)
                h.falsy("notice lookup does not use devices", scan.called)
            h.eq("verified notices and license are printed together", lines,
                 ["third-party test notice\n\nAVRDUDE test license"])
            (asset_root / "LICENSE.avrdude.txt").write_bytes(b"modified license")
            lines.clear()
            h.eq("tampered notice files are rejected", update.show_notices(lines.append), update.EXIT_FAIL)
            h.falsy("a partial notice is not printed after verification fails",
                    any("third-party test notice" in line for line in lines))
            (asset_root / "manifest.json").write_bytes(b"{}")
            h.raises("an altered manifest cannot authorize another tool", update.FirmwareUpdateError,
                     update._stage_bundle, stage)

    h.section("firmware updater: explicit consent and fresh port")
    calls = []
    status, messages, scanned, tool, prompts = _wizard(
        ["LEONARDO", "COM9"], [[], [], [update._Bootloader(_FIRST.instance_id, None)], [_FIRST], [_FIRST],
                              [_FIRST], [], [_FIRST]], calls=calls)
    h.eq("exact confirmation and matching present instance proceed", status, update.EXIT_OK)
    h.eq("there are two separate confirmation prompts", prompts.call_count, 2)
    h.eq("the verified upload gets only the confirmed port", tool.call_args.args[1], "COM9")
    h.check("a successful fake process reports verification", any("verified on COM9" in item for item in messages))
    h.eq("a handle with the same device but no COM alias is allowed to finish enumerating", scanned.call_count, 8)
    h.eq("readback precedes writing", calls[:2], ["read", update._application_bytes(_APPLICATION)])
    h.eq("the retained file verifies as the previous application", calls[2],
         update._Backup(_FIRST, _RAW_APPLICATION, update._Application(0x1038, 0x1820, "Previous application")))
    h.check("the wizard explains how to locate the saved copy", any("Verified backup saved" in item for item in messages))

    for answers, readings, expected, description in (
        ([""], [], update.EXIT_CANCELLED, "initial consent is required before any scan"),
        ([EOFError()], [], update.EXIT_CANCELLED, "terminal EOF cancels"),
        ([KeyboardInterrupt()], [], update.EXIT_CANCELLED, "Ctrl+C cancels"),
        (["LEONARDO"], [[_FIRST]], update.EXIT_FAIL, "a bootloader present before reset is rejected"),
        (["LEONARDO"], [[], [_FIRST, _SECOND]], update.EXIT_FAIL, "ambiguous devices are rejected"),
        (["LEONARDO"], [[], [], [], []], update.EXIT_FAIL, "discovery wait is bounded"),
        (["LEONARDO", "COM17"], [[], [_FIRST]], update.EXIT_CANCELLED, "another port cannot be substituted"),
        (["LEONARDO", "COM9"], [[], [_FIRST], []], update.EXIT_FAIL, "an expired port is rejected"),
        (["LEONARDO", "COM9"], [[], [_FIRST], [update._Bootloader(_SECOND.instance_id, "COM9")]],
         update.EXIT_FAIL, "the same COM name on a different board is rejected"),
    ):
        status, _messages, scanner, tool, _prompts = _wizard(answers, readings)
        h.eq(description, status, expected)
        h.falsy(f"upload absent when {description}", tool.called)
        if not readings:
            h.falsy(f"no device scan when {description}", scanner.called)

    status, messages, _scans, tool, prompts = _wizard(
        ["LEONARDO", "COM9"], [[], [_FIRST], [], [], [_FIRST], [_FIRST], [], [_FIRST]])
    h.eq("reopening the same verified bootloader can recover an expired port", status, update.EXIT_OK)
    h.check("the wizard asks for a reset of only the same port",
            any("RESET on the same board" in item and "COM9" in item for item in messages))
    h.eq("reopening does not ask the user to confirm a new target", prompts.call_count, 2)
    h.eq("only one upload is attempted after reopening", tool.call_count, 1)
    h.check("the wizard tells the operator to launch normally after confirmation",
            any("Launch Pupue normally" in item for item in messages))

    for other in (_SECOND, update._Bootloader(_FIRST.instance_id, "COM17")):
        status, _messages, _scans, tool, _prompts = _wizard(
            ["LEONARDO", "COM9"], [[], [_FIRST], [], [other]])
        h.eq("a different port or board during the second wait is rejected", status, update.EXIT_FAIL)
        h.falsy("the wizard never writes to a substituted target after reset", tool.called)

    status, messages, _scans, tool, _prompts = _wizard(
        ["LEONARDO", "COM9"], [[], [_FIRST], [_FIRST], [], [_FIRST]], subprocess.TimeoutExpired("fake", 60))
    h.eq("programmer timeout returns failure", status, update.EXIT_FAIL)
    h.eq("the wizard never retries a potentially partial write", tool.call_count, 1)
    h.check("partial write status is communicated", any("incomplete" in item for item in messages))

    status, messages, _scans, tool, _prompts = _wizard(
        ["LEONARDO", "COM9"], [[], [_FIRST], [_FIRST]], read_error=subprocess.TimeoutExpired("fake", 60))
    h.eq("readback timeout returns failure", status, update.EXIT_FAIL)
    h.falsy("readback failure prevents any write", tool.called)
    h.check("readback failure reports no attempted write", any("No PC-side write" in line for line in messages))

    status, _messages, _scans, tool, _prompts = _wizard(
        ["LEONARDO", "COM9"], [[], [_FIRST], [_FIRST], [_FIRST], [_FIRST], [_FIRST]])
    h.eq("the wizard requires a fresh reset after backup", status, update.EXIT_FAIL)
    h.falsy("no erase or write occurs on the existing bootloader session", tool.called)

    h.section("firmware updater: authenticated bounds and explicit rollback")
    calls = []
    status, messages, _scans, tool, prompts = _wizard(
        ["RESTORE", "COM9"], [[], [_FIRST], [_FIRST], [], [_FIRST]], rollback=True, calls=calls)
    h.eq("the same board can restore its retained image", status, update.EXIT_OK)
    h.check("restore is explicitly confirmed before selecting a port", "RESTORE" in prompts.call_args_list[0].args[0])
    h.eq("restore writes the saved application instead of the bundled image", calls[:2], ["read", _RAW_APPLICATION])
    h.check("restore confirms successful verification", any("restored and verified" in line for line in messages))
    status, _messages, _scans, tool, _prompts = _wizard(["RESTORE"], [[], [_SECOND]], rollback=True)
    h.eq("a backup cannot be restored to a different bootloader instance", status, update.EXIT_FAIL)
    h.falsy("a different board does not receive a write", tool.called)
    status, messages, _scans, tool, _prompts = _wizard(
        ["RESTORE", "COM9"], [[], [_FIRST], [_FIRST], [], [_FIRST]], rollback=True,
        saved_id=_BOARD_ID, observed_id=None)
    h.eq("a tagged backup refuses a board with no matching installation identifier", status, update.EXIT_FAIL)
    h.falsy("there is no write after losing a known identity", tool.called)
    h.check("the operator sees the required ID before a write", any(_BOARD_ID in line for line in messages))
    status, _messages, _scans, tool, _prompts = _wizard(
        ["LEONARDO", "COM9"], [[], [_FIRST], [_FIRST]], live_id=_BOARD_ID, observed_id=None)
    h.eq("a replacement in the same COM port fails the running-to-bootloader identity check", status, update.EXIT_FAIL)
    h.falsy("the replacement board is untouched", tool.called)
    calls = []
    interrupted_image = _RAW_APPLICATION[:20] + b"\x00" * (update._BOOTLOADER_ADDRESS - 20)
    status, messages, _scans, tool, _prompts = _wizard(
        ["RESTORE", "COM9"], [[], [_FIRST], [_FIRST], [], [_FIRST]], rollback=True,
        saved_id=_BOARD_ID, observed_id=_BOARD_ID, previous=interrupted_image, calls=calls)
    h.eq("the saved application can recover from a partially written application with EEPROM intact",
         status, update.EXIT_OK)
    h.eq("the programmer re-verifies the ID with its final write", tool.call_args.args[2], _BOARD_ID)
    h.eq("recovery replaces all app pages using the saved image", calls[:2], ["read", _RAW_APPLICATION])
    h.eq("the retained copy records the restoration target's identifier", calls[2].board_id, _BOARD_ID)
    with tempfile.TemporaryDirectory(prefix="pupue-validated-backup-") as temp:
        with patch.object(update, "_backup_folder", return_value=Path(temp)):
            backup = update._save_backup(_BACKUP)
            h.eq("retained metadata and application round-trip together", update._load_backup(backup), _BACKUP)
            data = json.loads(backup.read_bytes())
            backup.write_text(json.dumps(dict(data, port="COM17")), encoding="utf-8")
            h.raises("edited target metadata fails the backup checksum", update.FirmwareUpdateError,
                     update._load_backup, backup)
            backup.write_text(json.dumps(dict(data, image=data["image"][:-2] + "00")), encoding="utf-8")
            h.raises("edited application bytes fail the backup checksum", update.FirmwareUpdateError,
                     update._load_backup, backup)
            data.pop("sha256")
            data.pop("board_id")
            data["schema_version"] = 1
            data["sha256"] = hashlib.sha256(json.dumps(data, sort_keys=True).encode("utf-8")).hexdigest()
            backup.write_text(json.dumps(data), encoding="utf-8")
            h.eq("the wizard supports an existing version 1 backup", update._load_backup(backup), _BACKUP)

    h.section("firmware updater: native subprocess contract")
    with (tempfile.TemporaryDirectory(prefix="pupue-programmer-test-") as temp,
          patch.object(update.subprocess, "run", return_value=SimpleNamespace(returncode=0)) as run_tool):
        stage = Path(temp)
        (stage / "leonardo.hex").write_bytes(_APPLICATION)
        update._run_avrdude(stage, "COM9")
        args, kwargs = run_tool.call_args
        h.eq("programmer uses only the fixed local AVR109 flash write", args[0],
             [str(stage / "avrdude.exe"), "-N", "-C", "avrdude.conf", "-p", "m32u4",
              "-c", "avr109", "-P", "COM9", "-b", "57600", "-D", "-A", "-U", "flash:w:leonardo.hex:i"])
        h.falsy("programmer does not use a shell", kwargs["shell"])
        h.eq("programmer launch uses the platform's no-window flag", kwargs["creationflags"],
             getattr(subprocess, "CREATE_NO_WINDOW", 0))
        h.eq("programmer timeout stays bounded", kwargs["timeout"], update._UPLOAD_TIMEOUT_S)
        h.raises("malformed port is rejected before a process call", update.FirmwareUpdateError,
                 update._run_avrdude, stage, "COM9 -F")
        h.eq("malformed port launches no additional process", run_tool.call_count, 1)
        update._run_avrdude(stage, "COM9", _BOARD_ID)
        h.eq("the tagged download verifies only the EEPROM ID before verified flash on the same connection",
             run_tool.call_args.args[0][-6:],
             ["-D", "-A", "-U", "eeprom:v:board-id.hex:i", "-U", "flash:w:leonardo.hex:i"])
        eeprom = bytearray(b"\xff" * update._EEPROM_SIZE)
        record = update._board_record(_BOARD_ID)
        address = update._BOARD_ID_ADDRESS
        eeprom[address:address + len(record)] = record
        (stage / "previous.bin").write_bytes(_RAW_APPLICATION + b"\x6b" * (update._FLASH_SIZE - update._BOOTLOADER_ADDRESS))
        tag_path = stage / "previous-eeprom.bin"
        tag_path.write_bytes(eeprom)
        h.eq("the backup excludes Caterina bytes from the full-flash readback", update._read_previous(stage, "COM9"),
             (_RAW_APPLICATION, _BOARD_ID))
        h.eq("both readbacks use padding and no write operations", run_tool.call_args.args[0][-5:],
             ["-A", "-U", "flash:r:previous.bin:r", "-U", "eeprom:r:previous-eeprom.bin:r"])
        h.falsy("the raw flash dump is removed from the temporary stage", (stage / "previous.bin").exists())
        h.falsy("the raw EEPROM dump is removed from the temporary stage", tag_path.exists())
        eeprom[address + 3] ^= 0x10
        h.eq("a changed installation ID fails the stored checksum", update._read_board_id(eeprom), None)
        (stage / "previous.bin").write_bytes(b"\xff")
        tag_path.write_bytes(eeprom)
        h.raises("a truncated raw readback never becomes a backup", update.FirmwareUpdateError,
                 update._read_previous, stage, "COM9")

    h.section("firmware updater: explicit registration of one bundled board")
    link = Mock()
    link.handshake.side_effect = [{"ok": True, "capabilities": update.codec.CAP_BOARD_ID},
                                  {"ok": True, "board_id": _BOARD_ID}]
    link.read_stats.return_value = {"trigger_on": False, "state": 0}
    messages = []
    with (patch.object(update, "RawHidLink", return_value=link) as factory,
          patch.object(update, "uuid4", return_value=SimpleNamespace(bytes=bytes.fromhex(_BOARD_ID)))):
        h.eq("registration verifies the newly stored identifier", update.register_board(messages.append, lambda _: "REGISTER"),
             update.EXIT_OK)
        h.eq("it opens only the bundled Rival 3 identity", (factory.call_args.args[0].vid(), factory.call_args.args[0].pid()),
             (0x1038, 0x1820))
        h.eq("random identifier bytes are the sole enrollment payload", link.register_board.call_args.args[0],
             bytes.fromhex(_BOARD_ID))
    link = Mock()
    link.handshake.return_value = {"ok": True, "capabilities": update.codec.CAP_BOARD_ID}
    link.read_stats.return_value = {"trigger_on": False, "state": 0}
    with patch.object(update, "RawHidLink", return_value=link):
        h.eq("canceling enrollment closes the HID handle", update.register_board(messages.append, lambda _: ""),
             update.EXIT_CANCELLED)
        h.falsy("canceling enrollment sends no write command", link.register_board.called)
        h.truthy("the handle was closed after cancellation", link.close.called)
