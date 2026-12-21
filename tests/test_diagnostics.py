"""Offline tests for local reports, board health and passive mouse observation."""

import json
import os
import sys
import tempfile
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import Mock, patch

from core import codec, config, diagnostics, mouse_bench, mouse_check, simple, wintimer
from tests.fakes import FakeHIDModule
from tests.test_simple import make_cfg, make_trigger


def _snapshot():
    return {
        "session": "Paused", "profile": "Loaded",
        "controller": "Connected", "capture": "Closed", "fps": None,
        "frames": 5, "errors": 0, "board": {
            "dropped": 7, "cmd_locked": 1, "raw_report": "RAW_MOUSE_REPORT",
            "usb_path": "PRIVATE_USB_PATH",
        },
        "target_window": "PRIVATE_WINDOW_TITLE", "auth_key": "PRIVATE_AUTH_KEY",
    }


def _rows_by_label(rows):
    return {label: value for label, value, _tone in rows}


def _reports(h):
    h.section("diagnostics: timeline bounds and aggregate reports")
    timeline = diagnostics.Timeline()
    timeline.record(9, "Expired")
    timeline.record(10, "Controller disconnected")
    timeline.record(10.5, "Controller disconnected")
    timeline.record(69, "STOP confirmed")
    timeline.record(71, "Future timestamp")
    events = timeline.recent(70)
    h.eq("records adjacent duplicates once and enforces the 60-second window",
         events, [(60, "Controller disconnected"), (1, "STOP confirmed")])

    measures = diagnostics.Measurements()
    for sample in range(1, diagnostics.SAMPLE_LIMIT + 5):
        measures.observe("capture", sample)
    measures.observe("capture", float("inf"))
    measures.observe("capture", -1)
    h.eq("invalid samples are ignored and only the latest 256 contribute",
         measures.summary()["capture"], (256, 132, 248))

    with tempfile.TemporaryDirectory(prefix="pupue-report-") as root, \
            patch.dict(os.environ, {"LOCALAPPDATA": root}):
        output = diagnostics.save_report(_snapshot(), measures.summary(), events)
        report = output.read_text(encoding="utf-8")
        h.eq("explicit report goes to the local reports folder",
             output.parent, Path(root) / "Pupue" / "reports")
        h.check("report includes measurements and recent status events",
                "p50 132.00 ms · p95 248.00 ms · n=256" in report
                and "60.0 s ago  Controller disconnected" in report
                and "1.0 s ago  STOP confirmed" in report and "Expired" not in report)
        h.check("report excludes device paths, window titles, keys and raw reports",
                "PRIVATE_" not in report and "RAW_MOUSE_REPORT" not in report)
        structured = output.with_suffix(".json")
        export = json.loads(structured.read_text(encoding="utf-8"))
        h.eq("JSON preserves scalar percentiles without including raw telemetry",
             export["measurements"]["capture"], {"samples": 256, "p50_ms": 132, "p95_ms": 248})
        h.eq("the text and JSON exports count as one saved run", diagnostics.report_files(), [structured])
        h.check("JSON excludes private fields and preserves bounded events",
                "PRIVATE_" not in json.dumps(export) and len(export["events"]) == 2)
        h.raises("recent comparison requires two reports", ValueError, diagnostics.compare_recent_reports)
        for i in range(1, 101):
            measures.observe("frame_gap", i)
        measures.observe("usb_poll", 23.6)
        data = _snapshot()
        data["board"].update(flash_bytes=3000, min_free_ram_bytes=420, static_ram_bytes=500, reset_flags=1,
                             malformed_reports=1, host_timeouts=3, usb_host_ready=True, mouse_ready=True,
                             usb_disconnects=2, mouse_disconnects=2)
        data.update(fps_history=list(range(65)), elapsed_s=63.8,
                    quality={"replies": 2, "late_replies": 1, "io_errors": 1, "reconnect_attempts": 2,
                             "consecutive_misses": 0, "timeouts": 4, "private": "PRIVATE_DETAILS"})
        data["host_mouse"] = {"mouse_ready": True, "mouse_vid": 0x1234, "mouse_pid": 0x5678,
                              "mouse_poll_ms": 1, "mouse_format": 3, "mouse_last_len": 8, "mouse_report_len": 8,
                              "serial": "PRIVATE_SERIAL"}
        modern = diagnostics.save_report(data, measures.summary(include_p99=True), events)
        exported = json.loads(modern.with_suffix(".json").read_text(encoding="utf-8"))
        h.eq("p99 and bounded FPS history round-trip through the local JSON report",
             (exported["measurements"]["frame_gap"]["p99_ms"], exported["fps_history"]),
             (99, list(range(5, 65))))
        h.eq("modern text and JSON preserve compatible comparison values",
             diagnostics._read_report(modern)[1], diagnostics._read_report(modern.with_suffix(".json"))[1])
        h.check("structured USB counters and board resources exclude private fields",
                exported["quality"]["timeouts"] == 4 and exported["board_resources"]["min_free_ram_bytes"] == 420
                and "PRIVATE_" not in json.dumps(exported) and "Board resources" in exported["status"])
        h.check("host mouse identity and polling interval describe the USB host, not the sensor",
                "1234" in exported["status"]["Host mouse"] and exported["host_mouse"]["mouse_pid"] == 0x5678
                and "USB Host Shield" in exported["status"]["Host polling"])
        h.check("new reports can still be compared with previous samples",
                "Screen capture" in _rows_by_label(diagnostics.compare_reports(output, modern)))


def _availability(h):
    h.section("diagnostics: independently observed component availability")
    health = diagnostics.Availability()
    h.eq("unseen components never claim a recent sample", health.snapshot(0), {
        "frame_age_s": None, "board_age_s": None, "mouse_age_s": None,
        "board_connected": None, "mouse_connected": None})
    health.frame(1)
    health.board_reply(2, {"reports": 65534, "dropped": 65535, "mouse_ready": True})
    health.board_reply(2.4, {"reports": 0, "dropped": 1, "mouse_ready": True})
    h.eq("rejected USB traffic alone is not evidence of physical input", health.snapshot(2.4)["mouse_age_s"], None)
    health.board_reply(2.8, {"reports": 3, "dropped": 2, "mouse_ready": True})
    h.eq("legacy accepted physical report deltas work through a counter wrap", health.snapshot(3.0), {
        "frame_age_s": 2.0, "board_age_s": 0.2, "mouse_age_s": 0.2,
        "board_connected": True, "mouse_connected": True})
    health.board_lost()
    rows = _rows_by_label(diagnostics.availability_rows(health.snapshot(7)))
    h.check("disconnect keeps last-seen times visible for diagnosis",
            rows["Last board reply"].startswith("Disconnected") and rows["Last mouse report"].endswith("s ago"))
    health.board_reply(8, {"reports": 13, "dropped": 2, "mouse_ready": True})
    h.eq("reconnect takes a new baseline instead of guessing at lost input", health.snapshot(8)["mouse_age_s"], 5.2)
    health.board_reply(9, {"reports": 14, "dropped": 2, "mouse_ready": True, "physical_recent": True})
    h.eq("new packet freshness identifies actual physical activity", health.snapshot(9)["mouse_age_s"], 0)
    health.board_reply(10, {"reports": 16, "dropped": 2, "mouse_ready": False, "physical_recent": True})
    h.eq("a reported disconnect wins over a stale physical mask", health.snapshot(10)["mouse_age_s"], 1)


def _conditions(h):
    h.section("diagnostics: comparable run conditions and backward compatibility")
    h.eq("condition tags accept only enumerated modes and bounded integer values",
         diagnostics.normalize_conditions({"topology": "/private/device", "configured_polling_hz": True,
                                           "protocol": 0, "firmware": 7, "secret": "hidden"}), {"firmware": 7})
    with tempfile.TemporaryDirectory(prefix="pupue-report-conditions-") as root, \
            patch.dict(os.environ, {"LOCALAPPDATA": root}):
        previous = diagnostics.report_conditions("usb-host", firmware=6, protocol=4, configured_polling_hz=1000)
        next_conditions = diagnostics.report_conditions("usb-host", firmware=7, protocol=4, configured_polling_hz=8000)
        health = diagnostics.Availability()
        health.frame(1.0)
        snapshot = dict(_snapshot(), conditions=previous, availability=health.snapshot(1.0))
        first = diagnostics.save_report(snapshot, {"capture": (40, 1, 2)})
        second = diagnostics.save_report(dict(snapshot, conditions=next_conditions), {"capture": (40, 2, 4)})
        h.eq("both formats preserve valid condition labels",
             diagnostics.report_condition_rows(first), diagnostics.report_condition_rows(first.with_suffix(".json")))
        contents = json.loads(first.with_suffix(".json").read_bytes())
        h.eq("JSON persists actual condition tags and last-seen ages",
             (contents["conditions"], contents["availability"]["frame_age_s"]), (previous, 0))
        warnings = diagnostics.compare_reports(first, second)
        h.check("comparing differently configured runs keeps the metrics and flags mismatches",
                any(label == "Board firmware" and tone == "warn" for label, _, tone in warnings)
                and any(label == "Mouse poll set" and tone == "warn" for label, _, tone in warnings)
                and any(label == "Screen capture" for label, _, _ in warnings))

        measured = mouse_bench._RateSummary()
        measured.add(0.5, 400)
        measured.add(0.5, 200)
        direct = measured.report("direct", 1)
        board = dict(measured.report("board", 1), conditions=next_conditions)
        with patch.object(mouse_bench, "_measure_direct", return_value=(direct, True)), \
                patch.object(mouse_bench, "_measure_board", return_value=(board, True)), \
                redirect_stdout(StringIO()):
            h.eq("direct capture can label an explicitly configured polling rate",
                 mouse_bench.run_mouse_bench(object(), source="direct", seconds=1, configured_polling_hz=500), 0)
            h.eq("board capture persists the firmware-reported protocol and version",
                 mouse_bench.run_mouse_bench(object(), source="board", seconds=1), 0)
        folder = diagnostics.report_folder() / "mouse-bench"
        direct_file, = folder.glob("mouse-direct-*.json")
        board_file, = folder.glob("mouse-board-*.json")
        compared = _rows_by_label(mouse_bench.compare_mouse_bench(direct_file, board_file))
        h.eq("comparison separates configured Hz from measured event rate",
             (compared["Configured rates"], compared["Active p50 / s"], compared["Board firmware"]),
             ("500 Hz / 8000 Hz", "600 / 600", "7"))
        interrupted = json.loads(board_file.read_bytes())
        interrupted.update(complete=False, requested_duration_s=3)
        board_file.write_text(json.dumps(interrupted), encoding="utf-8")
        compared = _rows_by_label(mouse_bench.compare_mouse_bench(direct_file, board_file))
        h.check("comparisons expose a saved run that ended before completing",
                "ended early" in compared["Coverage"] and "durations differ" in compared["Run duration"])


def _comparison(h):
    h.section("diagnostics: comparing current and legacy reports")
    with tempfile.TemporaryDirectory(prefix="pupue-compare-") as root, \
            patch.dict(os.environ, {"LOCALAPPDATA": root}):
        folder = diagnostics.report_folder()
        folder.mkdir(parents=True)
        before = folder / "pupue-20200101-000000-000000.txt"
        before.write_text(
            "Pupue 1.9.0 · Diagnostics\n"
            "Screen capture    p50 2.00 ms · p95 3.00 ms · n=256\n"
            "Colour detection  p50 0.02 ms · p95 0.05 ms · n=256\n"
            "USB status RTT    p50 5.00 ms · p95 7.00 ms · n=256\n",
            encoding="utf-8-sig",
        )
        after = diagnostics.save_report(_snapshot(), {
            "capture": (256, 2.10, 4.00), "detect": (256, 0.05, 0.06),
            "usb": (200, 6.00, 7.00),
        })
        comparison = diagnostics.compare_reports(before, after)
        rows = _rows_by_label(comparison)
        h.check("the legacy format and current export compare in chronological order",
                rows["Screen capture"] == "Tail slower · p50 2.00 → 2.10 ms"
                and _rows_by_label(diagnostics.compare_recent_reports())["Screen capture"]
                == rows["Screen capture"])
        h.check("sub-threshold changes are stable",
                rows["Colour detection"].startswith("Stable"))
        h.check("typical slowdowns are identified",
                rows["USB status RTT"].startswith("Typical slower"))
        sparse = diagnostics.save_report(_snapshot(), {"capture": (256, 2.10, 4.00)})
        h.eq("a stage absent from one report is named",
             _rows_by_label(diagnostics.compare_reports(sparse, after))["Colour detection"],
             "Missing in one report")
        h.check("tail latency and both sample counts are displayed",
                ("", "p95 3.00 → 4.00 ms · n 256 → 256", None) in comparison)
        points = diagnostics.report_trends([after.with_suffix(".json"), after, before])["capture"]
        h.eq("trends combine legacy files with JSON and count both formats for the same run once",
             [(point.samples, point.p50, point.p95) for point in points], [(256, 2.0, 3.0), (256, 2.1, 4.0)])
        invalid_json = Path(root) / "invalid.json"
        broken = json.loads(after.with_suffix(".json").read_text(encoding="utf-8"))
        broken["measurements"]["capture"]["p95_ms"] = float("inf")
        invalid_json.write_text(json.dumps(broken), encoding="utf-8")
        h.raises("invalid JSON percentiles are rejected", ValueError, diagnostics.compare_reports, after, invalid_json)
        invalid = Path(root) / "invalid.txt"
        invalid.write_text("Another application\n", encoding="utf-8")
        h.raises("an unrelated report is rejected", ValueError, diagnostics.compare_reports, invalid, after)
        invalid.write_bytes(b"x" * 65537)
        h.raises("reading user-provided reports is bounded", ValueError, diagnostics.compare_reports, after, invalid)


def _observation(h):
    h.section("diagnostics: passive mouse telemetry")
    view = mouse_check.MouseObservation()
    first = {"reports": 65530, "dropped": 65535, "mouse_len": 8}
    view.update(10.0, first)
    h.check("older firmware shows aggregate data and explains missing button details",
            "Update board firmware" in _rows_by_label(view.rows(10.0))["Details"])
    second = {
        "reports": 4, "dropped": 1, "mouse_len": 8, "physical_buttons": 9,
        "physical_recent": True, "buttons_seen": 25, "last_wheel": -1, "wheel_events": 3,
        "reset_flags": 12, "usb_host_ready": True, "usb_host_running": True,
        "mouse_ready": True, "usb_disconnects": 2, "mouse_disconnects": 3,
        "eeprom_source": 3, "eeprom_generation": 17,
    }
    view.update(10.25, second)
    rows = _rows_by_label(view.rows(10.25))
    h.check("16-bit report and drop counters wrap correctly",
            rows["Reports"].startswith("40/s") and rows["Dropped"].startswith("2 during this check"))
    h.check("buttons, wheel direction and board health have readable labels",
            rows["Buttons held"] == "Left, Back" and rows["Buttons seen"] == "Left, Back, Forward"
            and rows["Wheel"].startswith("last -1") and rows["Last reset"] == "Brownout, Watchdog"
            and rows["USB Host"].endswith("losses 2/3") and rows["Board settings"] == "Slot B · generation 17")
    h.eq("stale telemetry is hidden", _rows_by_label(view.rows(11.5))["Status"], "Waiting for board data")
    view.update(11.6, {**second, "reports": 5, "reset_flags": 0})
    rows = _rows_by_label(view.rows(11.6))
    h.check("a fresh baseline after a gap drops the old rate and does not invent a reset cause",
            rows["Reports"].startswith("—") and rows["Last reset"] == "Unavailable through the bootloader")


def _wire_session(h):
    h.section("diagnostics: observation commands and fail-closed exit")
    cfg = config.Config("test-diagnostics.json", dict(config.DEFAULTS))
    for armed in (False, True):
        fake = FakeHIDModule(key=cfg.auth_key())
        handle_write = fake.state.handle_write

        def respond(payload):
            handle_write(payload)
            command, _, _, valid = codec.verify(payload, cfg.auth_key(), nonce=fake.state.nonce)
            if valid and command == codec.CMD_STATS:
                status = bytearray(64)
                status[0] = codec.CMD_STATS_DATA
                status[1] = codec.PROTO_VERSION
                status[2] = codec.FIRMWARE_VERSION
                status[4:7] = codec.PUBLIC_TAG.to_bytes(3, "little")
                status[12] = 8
                status[23] = int(armed)
                status[36:40] = bytes((1, 1, 8, 7))
                status[44] = 16
                status[46] = 0xff
                status[47] = 3
                status[49] = 17
                fake.state.replies.append(status)

        fake.state.handle_write = respond
        clock = Mock()
        clock.monotonic.side_effect = (10.0, 10.0, 10.1, 10.26, 10.28, 10.55)
        panel, stderr = Mock(refresh_interval=0.05), StringIO()
        with patch.dict(sys.modules, {"hid": fake}), patch.object(mouse_check, "time", clock), \
                patch.object(mouse_check.TerminalPanel, "open", return_value=panel), \
                patch.object(simple, "_console_key_reader", return_value=None), \
                redirect_stderr(stderr):
            result = mouse_check.run_mouse_check(cfg, seconds=0.5)
        device = fake.devices[0]
        ping, *requests = device.payloads()
        commands = [ping[0]] + [
            command if valid else None
            for command, _, _, valid in
            (codec.verify(payload, cfg.auth_key(), nonce=fake.state.nonce) for payload in requests)
        ]
        h.eq(f"observation sends only PING and STATS with armed={armed}",
             commands, [codec.CMD_PING, codec.CMD_STATS] + ([] if armed else [codec.CMD_STATS]))
        h.check(f"the HID handle closes with armed={armed}", device.closed)
        h.eq(f"the exit code reflects board policy with armed={armed}", result, 2 if armed else 0)
        h.eq(f"the board policy is reported without modifying it with armed={armed}",
             "armed or busy" in stderr.getvalue(), armed)
        h.eq(f"the observation closes the terminal panel with armed={armed}", panel.close.call_count, 1)
        if not armed:
            displayed = _rows_by_label(panel.render.call_args.args[0])
            h.check("board status bytes reach the terminal with correct buttons and signed wheel",
                    displayed["Buttons held"] == "Forward" and displayed["Buttons seen"] == "Left, Forward"
                    and displayed["Wheel"] == "last -1 · 3 events since boot"
                    and displayed["Last reset"] == "Watchdog")


def _health_monitor(h):
    h.section("diagnostics: controller and console status reconciliation")
    for fields, reason in (({}, "board disarmed"), ({"mouse_ready": False}, "mouse disconnected"),
                           ({"usb_host_ready": False, "mouse_ready": False}, "USB Host unavailable")):
        trigger, link, *_ = make_trigger(make_cfg())
        trigger.clock = lambda: 10.0
        trigger.setup()
        observed = dict(link.read_stats(), trigger_on=False, **fields)
        with patch.object(link, "poll_stats", return_value=observed):
            trigger._collect_diag(10.0)
        snapshot = trigger._diagnostic_snapshot(10.0)
        h.check(f"fresh controller status disarms once and reports {reason}",
                not trigger.armed and not link.trigger_on and not trigger.paused and reason in snapshot["session"]
                and snapshot["session"] == trigger._session_status(10.0)[0])
        h.check("status and diagnostics share a verified STOP",
                "STOP confirmed" in snapshot["controller"] and snapshot["controller"] == trigger._controller_status(10)[0])
        before = link.trigger_stop_calls
        link.trigger_on = True
        trigger._collect_diag(11.0)
        h.eq("an unexpectedly armed controller receives STOP and never auto-arms the session",
             (link.trigger_stop_calls, trigger.armed, link.trigger_on), (before + 1, False, False))
        trigger.stop()

    trigger, link, *_ = make_trigger(make_cfg())
    trigger.clock = lambda: 0.0
    trigger.setup()
    trigger._collect_diag(0)
    for step in range(1, 66):
        trigger._frames += step
        trigger._collect_diag(step)
    h.eq("the diagnostic graph retains the newest 60 one-second observations",
         tuple(trigger._fps_history), tuple(range(6, 66)))
    with patch.object(link, "poll_stats", return_value=None):
        link.stats_timeout_count = 1
        trigger._collect_diag(66.0)
        h.check("a single missed response warns without treating the handle as lost",
                trigger.armed and link.connected() and trigger._controller_status(66)[0].startswith("Unstable"))
        trigger._collect_diag(66.1)
        h.eq("the same timeout is counted once", trigger._health.misses, 1)
    trigger._collect_diag(67.0)
    h.eq("a fresh reply resets only the consecutive miss count",
         (trigger._health.misses, trigger._diagnostic_snapshot(67)["quality"]["timeouts"]), (0, 1))
    with patch.object(link, "poll_stats", return_value=None):
        for i in range(2, 5):
            link.stats_timeout_count = i
            trigger._collect_diag(66 + i)
    h.eq("repeated status loss disarms and retires the silent handle",
         (trigger.armed, link.connected(), trigger._disarmed_reason), (False, False, "board status timeout"))
    trigger._health.lost()
    trigger._health.reconnecting()
    h.check("reconnect attempts preserve the age of the last successful observation",
            trigger._controller_status(73)[0].startswith("Reconnecting")
            and trigger._diagnostic_snapshot(73)["quality"]["last_reply_age_s"] == 6)
    trigger._health.failed_verification()
    h.check("failed verification does not display as connected",
            trigger._controller_status(73)[0].startswith("Verification failed"))
    trigger.stop()


def _latency(h):
    h.section("diagnostics: end-to-end click estimate")
    snapshot = _snapshot()
    snapshot["board"] = {"last_delay_ms": 5, "last_hold_ms": 14}
    summary = {"capture": (9, 2.0, 3.0), "detect": (9, 0.5, 0.8),
               "frame_gap": (9, 16.0, 18.0), "notify": (9, 0.9, 1.2)}
    rows = _rows_by_label(diagnostics.rows(snapshot, summary))
    h.check("the estimate adds frame wait, reading, analysis, notify and board delay",
            rows["Expected click"].startswith("~16 ms")
            and "detect 0.5" in rows["Expected click"]
            and "notify 0.9" in rows["Expected click"]
            and "board delay 5" in rows["Expected click"])
    h.eq("the board's own last click is visible",
         rows["Last click"], "delay 5 ms · hold 14 ms")
    h.check("no estimate without a completed frame breakdown",
            "Expected click" not in _rows_by_label(diagnostics.rows(_snapshot(), {"usb": (2, 1.0, 2.0)})))
    frame = {"diagnosis": "healthy", "slow_stage": "capture", "slow_ms": 30.0,
             "slow_counts": {"capture": 3, "detector": 0, "before_capture": 1, "between_ticks": 0}}
    h.eq("frames delayed by each stage are counted",
         _rows_by_label(diagnostics.capture_rows(frame))["Задержки по причинам"],
         "захват 3 · до захвата 1")


def run(h):
    _reports(h)
    _availability(h)
    _conditions(h)
    _comparison(h)
    _latency(h)
    _observation(h)
    _wire_session(h)
    with patch.object(wintimer, "begin", return_value=True), patch.object(wintimer, "end"):
        _health_monitor(h)
