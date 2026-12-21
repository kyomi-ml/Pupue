"""Run offline Simple and terminal tests, with opt-in Windows integration checks."""

import argparse
import importlib
import os
import sys
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

from tests.harness import Harness            # noqa: E402

OFFLINE = [
    "tests.test_codec",
    "tests.test_config",
    "tests.test_profile_history",
    "tests.test_detect",
    "tests.test_passive_cadence",
    "tests.test_screen",
    "tests.test_hotkeys",
    "tests.test_logger",
    "tests.test_paths",
    "tests.test_concurrency",
    "tests.test_ops",
    "tests.test_fuzz",
    "tests.test_integrity",
    "tests.test_privacy",
    "tests.test_diagnostics",
    "tests.test_console_input",
    "tests.test_mouse_bench",
    "tests.test_power_diagnostics",
    "tests.test_hidlink",
    "tests.test_firmware_model",
    "tests.test_firmware_update",
    "tests.test_firmware_budget",
    "tests.test_gate_settings",
    "tests.test_simple",
    "tests.test_simple_cli",
    "tests.test_simple_pause",
    "tests.test_simple_toggles",
    "tests.test_terminal_panel",
    "tests.test_async_panel",
    "tests.test_startup31",
    "tests.test_vt_delta",
    "tests.test_performance31",
    "tests.test_session_trend",
    "tests.test_report_worker",
    "tests.test_terminal_cost",
    "tests.test_idle312",
    "tests.test_journal_pressure",
    "tests.test_console_font",
    "tests.test_dashboard",
    "tests.test_v2",
    "tests.test_v25",
    "tests.test_v251",
    "tests.test_v251_timing",
    "tests.test_capture313",
    "tests.test_jitter314",
    "tests.test_v251_ru",
    "tests.test_v3settings",
    "tests.test_v3",
    "tests.test_image_info",
    "tests.test_release_301",
    "tests.test_polish311",
]
INTEGRATION = ["tests.test_winusb", "tests.test_firmware_contract"]


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--quiet", action="store_true", help="show failures and totals")
    parser.add_argument("--list", action="store_true", help="list the selected modules")
    parser.add_argument("--integration", action="store_true",
                        help="include Windows USB metadata and firmware artifact checks")
    parser.add_argument("modules", nargs="*", metavar="tests.MODULE")
    args = parser.parse_args(argv)

    enabled = OFFLINE.copy()
    if args.integration:
        enabled.extend(INTEGRATION)
    modules = args.modules or enabled
    for name in modules:
        if name in INTEGRATION and not args.integration:
            parser.error(f"{name} requires --integration")
        if name not in enabled:
            parser.error(f"unknown test module: {name}")

    if args.list:
        for name in modules:
            print(name)
        return 0

    h = Harness(verbose=not args.quiet)
    print("pupue test suite")
    print(f"python {sys.version.split()[0]} on {sys.platform}")
    print(f"root: {ROOT}")

    for name in modules:
        try:
            mod = importlib.import_module(name)
        except Exception as e:
            h.section(name)
            h.check(f"import {name}", False, f"{type(e).__name__}: {e}")
            continue
        h.section(name.replace("tests.", "").replace("_", " "))
        try:
            mod.run(h)
        except Exception as e:
            detail = f"{type(e).__name__}: {e}\n{traceback.format_exc()}"
            h.check(f"{name} completed without an exception", False, detail)

    return h.report()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
