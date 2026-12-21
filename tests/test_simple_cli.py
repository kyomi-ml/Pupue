"""Verify the console-only public entry without touching screen or device."""

import io
import json
import sys
import tempfile
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pupue


def run(h):
    h.section("entry point: only Simple is exposed")
    with tempfile.TemporaryDirectory(prefix="pupue-entry-") as directory:
        profile = Path(directory) / "config.json"
        profile.write_text(json.dumps({"zone": 5, "dry_run": False, "board_trigger": True}),
                           encoding="utf-8")
        out, err = io.StringIO(), io.StringIO()
        with (patch.object(pupue.paths, "config_path", return_value=profile),
              patch.object(pupue, "acquire_single_instance", return_value=True) as mutex,
              patch.object(pupue, "run_simple", return_value=0) as execute,
              redirect_stdout(out), redirect_stderr(err)):
            h.eq("no-argument launch succeeds", pupue.main([]), 0)
            cfg = execute.call_args.args[0]
            h.eq("terminal uses fixed 5x10 geometry", cfg.zone_px(simple=True), (5, 10))
            h.falsy("ordinary launch respects profile dry-run", cfg.get("dry_run"))
            h.eq("dry-run launch succeeds", pupue.main(["--dry-run", "--seconds", "0.5"]), 0)
            h.truthy("the safety flag reaches the Simple runtime",
                     execute.call_args.args[0].get("dry_run"))
            h.eq("the bounded duration reaches the Simple runtime",
                 execute.call_args.kwargs["seconds"], 0.5)
            h.falsy("explicit dry-run disables the flash shortcut",
                    execute.call_args.kwargs["allow_flash"])
            h.eq("selftest succeeds with the real detector and codec",
                 pupue.main(["--selftest", "--config", str(profile)]), 0)
            h.check("selftest prints its result", "selftest: OK" in out.getvalue())
            for flag in ("--gui", "--full", "--overlay", "--dry-rnu", "--diagnostics-window", "--live-monitor"):
                h.raises(f"{flag} is rejected before entering Simple", SystemExit, pupue.main, [flag])
            h.eq("only real runtime launches acquire the session", mutex.call_count, 2)
            h.eq("no removed command falls through to Simple", execute.call_count, 2)
            h.eq("stock mode dispatch succeeds", pupue.main(["--stock", "--config", str(profile)]), 0)
            stock = execute.call_args.args[0]
            h.eq("stock runtime uses the ordinary Leonardo USB identity",
                 (stock.vid(), stock.pid()), (0x2341, 0x8036))
            h.eq("stock runtime keeps the legacy image key", stock.auth_key(),
                 pupue.config.STOCK_AUTH_KEY)
            h.check("selecting a stock board does not edit the existing profile",
                    "hid_vid" not in json.loads(profile.read_text(encoding="utf-8")))
            h.raises("flash cannot run under the explicit dry-run flag", SystemExit,
                     pupue.main, ["--flash", "--dry-run"])
            run_wizard = Mock(return_value=0)
            with patch.dict(sys.modules, {"core.firmware_update": SimpleNamespace(run_wizard=run_wizard)}):
                h.eq("direct flashing dispatches independently of Simple", pupue.main(["--flash"]), 0)
                h.truthy("firmware preflight receives the loaded profile", run_wizard.call_args.kwargs["cfg"].source_ok)
                backup = Path(directory) / "board.pupue-fw.json"
                h.eq("rollback dispatches independently of Simple", pupue.main(["--rollback-firmware", str(backup)]), 0)
                h.eq("rollback forwards the selected backup", run_wizard.call_args.kwargs["rollback"], backup)
            h.eq("flashing does not start capture", execute.call_count, 3)
            with patch("core.mouse_check.run_mouse_check", return_value=0) as observe:
                h.eq("physical mouse observation dispatches independently of Simple",
                     pupue.main(["--mouse-check", "--seconds", "0.5"]), 0)
                h.eq("the observation is time-limited", observe.call_args.kwargs["seconds"], 0.5)
                h.eq("mouse observation does not start capture", execute.call_count, 3)
            calls_before = mutex.call_count
            with patch("core.mouse_bench.run_mouse_bench", return_value=0) as measure:
                h.eq("direct mouse reporting runs without a board session",
                     pupue.main(["--mouse-bench", "direct", "--mouse-device", "2", "--seconds", "0"]), 0)
                h.eq("direct bench gets the selected device and explicit zero for duration validation",
                     measure.call_args.kwargs, {"source": "direct", "device": 2, "seconds": 0.0})
            h.eq("offline tools leave the session mutex free", mutex.call_count, calls_before)
            before, after = (Path(directory) / name for name in ("before.txt", "after.txt"))
            for file, value in ((before, 0.50), (after, 0.80)):
                file.write_text(f"Pupue 1.10.0 · Diagnostics\nScreen capture    p50 {value:.2f} ms · p95 1.00 ms · n=30\n",
                                encoding="utf-8")
            redirected = io.BytesIO()
            with redirect_stdout(io.TextIOWrapper(redirected, encoding="cp1251", write_through=True)):
                h.eq("comparison can write through the Windows code page",
                     pupue.main(["--compare-reports", str(before), str(after)]), 0)
                h.check("the comparison prints both figures and keeps arrow readable",
                        b"p50 0.50 -> 0.80 ms" in redirected.getvalue())

            h.eq("CLI seals an existing profile", pupue.main(["--seal-config", "--config", str(profile)]), 0)
            persisted = json.loads(profile.read_text(encoding="utf-8"))
            h.truthy("written seal validates", pupue.integrity.check(pupue.config.load(profile).data)[0])
            profile.write_text(json.dumps(dict(persisted, color=[1, 2, 3])), encoding="utf-8")
            pupue.main(["--config", str(profile)])
            h.truthy("a changed sealed profile forces capture-only mode",
                     execute.call_args.args[0].get("dry_run"))
            h.falsy("a changed sealed profile also suppresses the flasher shortcut",
                    execute.call_args.kwargs["allow_flash"])
