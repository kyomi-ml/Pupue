"""Console launcher for Pupue's Simple mode."""

import argparse
import ctypes
import csv
import json
import math
import os
import sys
from ctypes import wintypes
from pathlib import Path

from core import __version__, config, integrity, paths


_instance_handle = None


def run_simple(cfg, *args, **kwargs):
    """Keep the live runtime and its dependencies off offline CLI paths."""
    # Avoid allocating the worker stacks and workspaces of a parallel BLAS
    # pool for the normal panel. Respect explicit settings.
    limit = ("numpy" not in sys.modules and
             not any(k in os.environ for k in ("OPENBLAS_NUM_THREADS", "GOTO_NUM_THREADS", "OMP_NUM_THREADS")))
    if limit:
        os.environ["OPENBLAS_NUM_THREADS"] = "1"
    try:
        from core.simple import run_simple as start
        return start(cfg, *args, **kwargs)
    finally:
        if limit:
            os.environ.pop("OPENBLAS_NUM_THREADS", None)


def acquire_single_instance(name="Global\\pupue-trigger"):
    """Keep the Windows mutex alive for the lifetime of the process."""
    global _instance_handle
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    create = kernel.CreateMutexW
    close = kernel.CloseHandle
    create.argtypes = (wintypes.LPVOID, wintypes.BOOL, wintypes.LPCWSTR)
    create.restype = wintypes.HANDLE
    close.argtypes = (wintypes.HANDLE,)
    close.restype = wintypes.BOOL
    ctypes.set_last_error(0)
    handle = create(None, False, name)
    error = ctypes.get_last_error()
    if not handle:
        raise ctypes.WinError(error)
    if error == 183:  # ERROR_ALREADY_EXISTS
        close(handle)
        return False
    _instance_handle = handle
    return True


def _seconds(value):
    duration = float(value)
    if not math.isfinite(duration) or duration < 0:
        raise argparse.ArgumentTypeError("use a finite nonnegative duration")
    return duration


def selftest(cfg, warnings=()):
    """Exercise the config, codec and detector on local synthetic data."""
    import numpy as np

    from core import codec, detect

    key = config.DEFAULT_AUTH_KEY
    protocol = codec.Codec(key)
    report = protocol.timing(*cfg.timing())
    valid_report = (len(report) == codec.PACKET_SIZE and
                    codec.verify(report, key, nonce=protocol.nonce)[3])

    detector = detect.Detector(cfg)
    red, green, blue = detector.color
    frame = np.array([[[blue, green, red, 255]]], dtype=np.uint8)
    valid_pixel = detector.ratio_present(frame) == (True, 1.0)
    width, height = cfg.zone_px(simple=True)
    print(f"Config: {cfg.path}")
    print(f"Capture zone: {width}x{height} | Protocol: v{codec.PROTO_VERSION}")
    valid_source = cfg.source_ok and not warnings
    has_seal = integrity.SEAL_FIELD in cfg.data
    valid_seal = not has_seal or integrity.check(cfg.data)[0]
    print("Primary profile:", "OK" if valid_source else "FAILED (missing, fallback or invalid values)")
    print("Seal:", ("OK" if valid_seal else "FAILED") if has_seal else "unsealed")
    print("Codec:", "OK" if valid_report else "FAILED")
    print("Detector:", "OK" if valid_pixel else "FAILED")
    valid_bundle = True
    if paths.is_frozen():
        from core import firmware_update
        from core.release import verify_release
        try:
            root, assets, _ = firmware_update._bundle_manifest()
            for name in assets:
                firmware_update._asset_bytes(root, assets, name)
            print("Firmware bundle: OK")
            if (paths.app_dir() / "pupue.release.json").is_file():
                verify_release(paths.app_dir(), version=__version__)
                print("Release hashes: OK")
            else:
                print("Release hashes: unavailable (standalone EXE)")
        except (OSError, ValueError, firmware_update.FirmwareUpdateError):
            valid_bundle = False
            print("Package integrity: FAILED")
    ok = valid_report and valid_pixel and valid_source and valid_seal and valid_bundle
    print("selftest: OK" if ok else "selftest: FAILED")
    return 0 if ok else 1


def main(argv=None):
    parser = argparse.ArgumentParser(description="Pupue Simple terminal panel",
                                     allow_abbrev=False)
    parser.add_argument("--version", action="version", version=f"Pupue {__version__}")
    parser.add_argument("--config", type=Path, help="use a specific configuration file")
    parser.add_argument("--dry-run", "--safe-mode", action="store_true",
                        help="observe the screen without opening a controller")
    parser.add_argument("--seconds", type=_seconds, help="stop after the specified duration")
    parser.add_argument("--stock", action="store_true",
                        help="connect to a board still running the legacy stock Leonardo image")
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--selftest", action="store_true", help="run an offline self-test")
    action.add_argument("--hardware-lab", action="store_true", help="inspect idle controller and physical mouse for 30 s")
    parser.add_argument("--voltage", type=Path, help="external seconds,volts CSV for Hardware Lab")
    action.add_argument("--history", action="store_true", help="list recorded sessions")
    action.add_argument("--replay", nargs="?", const="latest", help="reconstruct a recorded session offline")
    action.add_argument("--usb-info", action="store_true", help="show the bundled USB identity without opening a device")
    action.add_argument("--doctor", action="store_true", help="explain the last session and verify local files offline")
    action.add_argument("--create-point", action="store_true", help="save a verified release, profile and firmware set")
    action.add_argument("--list-points", action="store_true", help="list saved local restore points")
    action.add_argument("--inspect-point", metavar="ID", help="verify the point and compare profile field names")
    action.add_argument("--restore-point", nargs=2, metavar=("ID", "NEW_FOLDER"), help="recover to an unused directory")
    action.add_argument("--recovery", action="store_true", help="verify local recovery options")
    action.add_argument("--rollback-app", nargs=2, metavar=("VERSION", "NEW_FOLDER"),
                        help="restore a signed local application in a new folder")
    action.add_argument("--repair-profile", action="store_true", help="restore a broken profile from a sealed protected backup")
    action.add_argument("--check-update", nargs="?", const="", help="check the local updates folder or one release directory")
    action.add_argument("--flash", action="store_true", help="open the built-in Leonardo flasher")
    action.add_argument("--rollback-firmware", type=Path, metavar="BACKUP",
                        help="restore an application backup on its original Leonardo")
    action.add_argument("--register-board", action="store_true", help="register a standard Pupue Leonardo for recovery")
    action.add_argument("--mouse-check", action="store_true",
                        help="observe the board's physical mouse reports with output disabled")
    action.add_argument("--mouse-test", action="store_true", help="check physical buttons and both wheel directions")
    action.add_argument("--mouse-buttons-direct", action="store_true",
                        help="measure physical button holds and quick pairs on a direct USB mouse")
    action.add_argument("--mouse-bench", choices=("direct", "board"), help="record aggregate mouse report rates")
    action.add_argument("--list-mice", action="store_true", help="list direct Windows mouse inputs for a bench run")
    action.add_argument("--compare-mouse-bench", nargs=2, type=Path, metavar=("DIRECT", "BOARD"),
                        help="compare passive direct and USB Host Shield measurement reports")
    action.add_argument("--record-board-health", type=Path, metavar="CSV", help="record idle board counters (stock or explicit verified --config)")
    action.add_argument("--power-compare", nargs=2, type=Path, metavar=("VOLTAGE_CSV", "HEALTH_CSV"),
                        help="compare external voltage measurements with board disconnects")
    action.add_argument("--compare-reports", nargs=2, type=Path, metavar=("BEFORE", "AFTER"),
                        help="compare latency in two local Pupue diagnostics reports")
    action.add_argument("--report-trends", nargs="*", type=Path, metavar="REPORT",
                        help="list latency trends in named reports or the last 20 saved runs")
    action.add_argument("--profile-history", action="store_true", help="list previous revisions of the selected profile")
    action.add_argument("--profile-diff", metavar="REVISION", help="preview changes from restoring a profile revision")
    action.add_argument("--restore-profile", metavar="REVISION", help="restore a verified revision of the selected profile")
    action.add_argument("--licenses", action="store_true", help="show bundled firmware tool notices")
    action.add_argument("--seal-config", action="store_true", help="seal the current profile against accidental changes")
    action.add_argument("--protect-profile", action="store_true",
                        help="seal and protect the controller key for this Windows account using DPAPI")
    parser.add_argument("--simple", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--mouse-device", type=int, metavar="DEVICE", help="direct input number from --list-mice")
    parser.add_argument("--configured-polling-hz", type=int, metavar="HZ",
                        help="record the configured mouse polling rate with --mouse-bench")
    args = parser.parse_args(argv)
    recovery = args.flash or args.rollback_firmware is not None
    board_read = args.hardware_lab or args.mouse_check or args.mouse_test or args.mouse_bench == "board"
    if args.voltage and not args.hardware_lab:
        parser.error("--voltage requires --hardware-lab")
    if args.history or args.replay is not None:
        from core.runtime.journal import show
        return show(args.replay)
    if args.check_update is not None:
        from core.recovery import check_update
        return check_update(args.check_update)
    if args.dry_run and (recovery or args.register_board or board_read or args.record_board_health):
        parser.error("commands that use the controller cannot be combined with --dry-run")
    if args.mouse_device is not None and args.mouse_bench != "direct" and not args.mouse_buttons_direct:
        parser.error("--mouse-device requires --mouse-bench direct or --mouse-buttons-direct")
    bench_options = {}
    if args.configured_polling_hz is not None:
        if args.mouse_bench is None or not 1 <= args.configured_polling_hz <= 10_000:
            parser.error("--configured-polling-hz requires --mouse-bench and a value between 1 and 10000")
        bench_options["configured_polling_hz"] = args.configured_polling_hz
    if args.licenses:
        from core.firmware_update import show_notices

        return show_notices()
    if args.power_compare:
        from core.power_diagnostics import compare_power

        try:
            print(json.dumps(compare_power(*args.power_compare), indent=2, allow_nan=False))
        except (OSError, ValueError, csv.Error) as error:
            print(f"Cannot compare power measurements: {error}", file=sys.stderr)
            return 1
        return 0
    if args.compare_reports:
        from core.diagnostics import compare_reports, print_rows

        try:
            comparison = compare_reports(*args.compare_reports)
        except (OSError, ValueError) as error:
            print(f"Cannot compare reports: {error}", file=sys.stderr)
            return 1
        print_rows(comparison)
        return 0
    if args.report_trends is not None:
        from core.diagnostics import STAGES, print_rows, report_files, report_trends

        try:
            trends = report_trends(args.report_trends or report_files()[:20])
        except (OSError, ValueError) as error:
            print(f"Cannot load report history: {error}", file=sys.stderr)
            return 1
        print_rows([(STAGES[stage], f"{point.saved_at.isoformat(timespec='seconds')} | "
                     f"p50 {point.p50:.2f} ms | p95 {point.p95:.2f} ms | n={point.samples}", None)
                    for stage, points in trends.items() for point in points]
                   or [("History", "No measurements in the selected reports", None)])
        return 0
    if args.list_mice or args.compare_mouse_bench or args.mouse_bench == "direct" or args.mouse_buttons_direct:
        from core import mouse_bench

        if args.compare_mouse_bench:
            return mouse_bench.run_mouse_bench_comparison(*args.compare_mouse_bench)
        direct_cfg = config.load(args.config.expanduser() if args.config else paths.config_path())
        if args.list_mice:
            return mouse_bench.list_direct_mice(direct_cfg)
        if args.mouse_buttons_direct:
            from core.mouse_check import run_direct_button_test

            return run_direct_button_test(direct_cfg, seconds=args.seconds, device=args.mouse_device)
        return mouse_bench.run_mouse_bench(direct_cfg, source="direct",
                                           seconds=300.0 if args.seconds is None else args.seconds,
                                           device=args.mouse_device, **bench_options)
    profile = args.config.expanduser() if args.config else paths.config_path()
    if args.usb_info:
        from core import firmware_update, image_info
        try:
            image = image_info.bundled()
            print(f"Встроенный образ · {image['short_id']} · SHA-256 {image['application_sha256']}")
            return firmware_update.show_usb()
        except firmware_update.FirmwareUpdateError as error:
            print(str(error), file=sys.stderr)
            return 1
    if args.doctor:
        from core.doctor import run
        return run(profile)
    if args.create_point or args.list_points or args.inspect_point is not None or args.restore_point:
        from core import restore_point
        return restore_point.command(args, profile)
    if args.recovery or args.rollback_app:
        from core.recovery import inventory
        return inventory(profile, args.rollback_app)
    if args.profile_history or args.profile_diff or args.restore_profile:
        from core import profile_history
        from core.diagnostics import print_rows

        try:
            if args.profile_history:
                print_rows([(revision.saved_at.astimezone().isoformat(timespec="seconds"), revision.id, None)
                            for revision in profile_history.revisions(profile)]
                           or [("History", "No previous profile revisions", None)])
            elif args.profile_diff:
                print_rows(profile_history.changed_settings(profile, args.profile_diff)
                           or [("Profile", "Settings match this revision", None)])
            else:
                profile_history.restore(profile, args.restore_profile)
                print("Profile restored. It will be loaded on the next launch.")
        except (OSError, ValueError) as error:
            print(f"Cannot access profile history: {error}", file=sys.stderr)
            return 1
        return 0
    warnings = []
    blocked_profile = False
    cfg = config.load(profile, warn_cb=warnings.append)
    if not recovery:
        if args.selftest:
            return selftest(cfg, warnings)
        if args.protect_profile:
            try:
                config.protect_profile(profile)
            except (OSError, ValueError) as error:
                print(f"Cannot protect profile: {error}", file=sys.stderr)
                return 1
            print("Profile sealed. Windows user protection enabled.")
            return 0
        if args.seal_config:
            if not cfg.source_ok:
                print("Restore a readable primary profile before sealing it.", file=sys.stderr)
                return 1
            try:
                cfg.data = integrity.seal(cfg.data)
                cfg.save()
            except (OSError, ValueError) as error:
                print(f"Cannot seal profile: {error}", file=sys.stderr)
                return 1
            print(f"Profile sealed: {cfg.path}")
            return 0
        ok, reason = integrity.check(cfg.data)
        blocked_profile = not cfg.source_ok or (integrity.SEAL_FIELD in cfg.data and not ok)
        cfg.profile_restricted = blocked_profile
        if not ok and (blocked_profile or not cfg.get("dry_run")):
            warnings.append(reason)
        if blocked_profile:
            warnings.append("Profile could not be verified. Capture-only mode is active.")
            cfg.data["log_to_file"] = False
        if args.dry_run or blocked_profile:
            cfg.data["dry_run"] = True
    if args.stock:
        cfg.data.update(hid_vid="0x2341", hid_pid="0x8036",
                        auth_key=f"0x{config.STOCK_AUTH_KEY:08X}",
                        board_trigger=True, hid_serial="", expected_build="")
    try:
        available = acquire_single_instance()
    except OSError as error:
        print(f"Cannot reserve the controller session: {error}", file=sys.stderr)
        return 1
    if not available:
        print("Another Pupue instance is already running.", file=sys.stderr)
        return 3
    if recovery:
        from core.firmware_update import run_wizard

        return run_wizard(cfg=cfg, rollback=args.rollback_firmware)
    if args.register_board:
        from core.firmware_update import register_board

        return register_board()
    if args.record_board_health:
        from core.power_diagnostics import record_health
        from core.hidlink import RawHidLink

        try:
            if args.config and (blocked_profile or not integrity.check(cfg.data)[0]) and not args.stock:
                raise ValueError("A valid sealed profile is required for a custom board.")
            link = RawHidLink(cfg) if args.config and not args.stock else None
            count = record_health(args.record_board_health, 360.0 if args.seconds is None else args.seconds, link=link)
        except (OSError, ValueError, csv.Error) as error:
            print(f"Cannot record board health: {error}", file=sys.stderr)
            return 1
        print(f"Recorded {count} board health samples to {args.record_board_health}")
        return 0
    if board_read:
        from core.mouse_check import run_mouse_check

        if blocked_profile:
            print("A verified controller profile is needed for observation.", file=sys.stderr)
            return 1
        if args.hardware_lab:
            from core.hardware_lab import run
            try:
                if not args.stock and not integrity.check(cfg.data)[0]:
                    raise ValueError("Hardware Lab requires a sealed profile or --stock.")
                return run(cfg, 30 if args.seconds is None else args.seconds, args.voltage)
            except (OSError, ValueError, csv.Error) as error:
                print(f"Hardware Lab failed: {error}", file=sys.stderr)
                return 1
        if args.mouse_bench == "board":
            from core.mouse_bench import run_mouse_bench

            return run_mouse_bench(cfg, source="board", seconds=300.0 if args.seconds is None else args.seconds,
                                   **bench_options)
        if args.mouse_test:
            return run_mouse_check(cfg, seconds=args.seconds, guided=True)
        return run_mouse_check(cfg, seconds=args.seconds)
    if args.repair_profile or (blocked_profile and not args.dry_run and not args.stock):
        from core.recovery import repair
        try:
            message = repair(profile, explicit=args.repair_profile)
        except (OSError, ValueError, RecursionError):
            message = None
        if args.repair_profile:
            print(message or "No eligible recovery source. Original profile preserved.")
            return 0 if message else 1
        if message:
            warnings.append(message + " Restart to load the restored settings.")
    from core.logger import get_logger
    cfg.runtime_services = True
    log = get_logger(paths.settings_path(cfg.get("log_file")), cfg.get("log_level", "INFO"),
                     to_file=bool(cfg.get("log_to_file", False)),
                     json_mode=bool(cfg.get("log_json", False)))
    from core.profiles import binding_conflicts
    warnings.extend(binding_conflicts(cfg.data))
    return run_simple(cfg, log, seconds=args.seconds, startup_warnings=warnings,
                      allow_flash=not (args.dry_run or blocked_profile))


if __name__ == "__main__":
    sys.exit(main())
