"""Exercise the passive mouse checks without opening a physical HID device."""

import ctypes
import json
import tempfile
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import Mock, patch

from core import mouse_bench, mouse_check
from core.ui import ru


def _steps(h):
    h.section("mouse: board status and guided physical test")
    info = {"mouse_ready": True, "physical_recent": True, "physical_buttons": 0,
            "wheel_events": 7, "last_wheel": 0}
    steps = mouse_check.MouseSteps()
    steps.update(dict(info, physical_buttons=1))
    h.eq("a button held before testing cannot pass", steps.completed, [])
    steps.update(info)
    steps.update(dict(info, physical_recent=False))
    steps.update(dict(info, physical_buttons=1))
    h.eq("a fresh press completes the first step after a release", steps.completed, [True])
    for bit in (2, 4, 8, 16):
        steps.update(info)
        steps.update(dict(info, physical_buttons=bit))
    h.eq("each standard mouse button has an independent step", steps.completed, [True] * 5)
    steps.update(dict(info, wheel_events=8, last_wheel=-1))
    h.eq("an opposite wheel event does not complete the current step", len(steps.completed), 5)
    h.check("the opposite direction has explicit feedback", any("opposite direction" in row[1] for row in steps.rows()))
    steps.update(dict(info, wheel_events=9, last_wheel=1))
    steps.update(dict(info, wheel_events=9, last_wheel=-1))
    h.eq("an unchanged wheel counter cannot replay the previous event", len(steps.completed), 6)
    steps.update(dict(info, wheel_events=10, last_wheel=-1))
    h.eq("wheel up and down must each produce a new, matching event", steps.completed, [True] * 7)
    h.eq("a missing release cannot complete a guided test", steps.rows(confirmed=15)[-1],
         ("Physical test", "Incomplete", "warn"))
    h.eq("all steps and observed releases finish the guided test", steps.rows(confirmed=31)[-1],
         ("Physical test", "Complete", "good"))
    steps.restart()
    steps.skip()
    h.eq("a skipped step is distinguishable after restart", steps.completed, [False])
    for _ in range(6):
        steps.skip()
    h.eq("skipped tests are not presented as complete", steps.rows(confirmed=31)[-1][1], "Incomplete")

    state = {"usb_host_ready": False, "usb_host_running": False, "mouse_ready": False}
    h.check("a shield initialization error has a distinct diagnosis", "initialization failed" in mouse_check.board_state(state)[0])
    state["usb_host_ready"] = True
    h.check("an inactive bus has a distinct diagnosis", "bus is not running" in mouse_check.board_state(state)[0])
    state["usb_host_running"] = True
    h.check("a missing mouse has a distinct diagnosis", "mouse is not ready" in mouse_check.board_state(state)[0])
    h.check("a profile mismatch explains the handshake failure", "does not match" in
            mouse_check.board_handshake_issue({"key_match": False, "proto": 5}))


def _synthetic_header(h):
    h.section("mouse: Windows measurement reads the header of one selected device")
    window = mouse_bench._RawMouseWindow.__new__(mouse_bench._RawMouseWindow)
    window.device = 33
    window.received = window.read_errors = 0
    window.removed = False
    window._header = mouse_bench._RawHeader()
    window._header_size = ctypes.sizeof(window._header)
    window._read_size = ctypes.c_uint(window._header_size)
    window._get_raw = Mock(return_value=window._header_size)
    window._def_proc = Mock(return_value=0)
    window._header.kind = 0

    window._header.device = 12
    window._on_message(11, 0xFF, 1, 21)
    h.eq("a different mouse contributes zero events", window.received, 0)
    window._header.device = 33
    window._on_message(11, 0xFF, 1, 21)
    h.eq("the selected mouse contributes one event", window.received, 1)
    h.eq("only RID_HEADER is requested from Windows", window._get_raw.call_args.args[1], 0x10000005)
    window._get_raw.return_value = 0xFFFFFFFF
    window._on_message(11, 0xFF, 1, 21)
    h.eq("failed header reads are counted without recording data", window.read_errors, 1)
    window._on_message(11, 0xFE, 2, 12)
    h.falsy("a different mouse can disconnect without interrupting the test", window.removed)
    window._on_message(11, 0xFE, 2, 33)
    h.truthy("the selected mouse removal ends the measurement", window.removed)
    h.eq("every window message still receives system cleanup", window._def_proc.call_count, 5)

    paths = {
        1: r"\\?\HID#VID_1038&PID_1820#bridge",
        2: r"\\?\HID#VID_2341&PID_8036#stock",
        3: r"\\?\HID#VID_2A03&PID_8036#stock",
        4: r"\\?\HID#VID_3333&PID_4444#configured",
        5: r"\\?\HID#VID_5555&PID_6666#mouse",
        6: r"\\?\HID#SYNTHETIC#mouse",
    }

    def device_list(entries, count, _size):
        count._obj.value = len(paths)
        if entries is None:
            return 0
        for index, handle in enumerate(paths):
            entries[index].kind, entries[index].handle = 0, handle
        return len(paths)

    def device_info(handle, _query, buffer, length):
        path = paths[handle]
        if buffer is None:
            length._obj.value = len(path) + 1
            return 0
        buffer.value = path
        return len(path)

    api = Mock(GetRawInputDeviceList=Mock(side_effect=device_list),
               GetRawInputDeviceInfoW=Mock(side_effect=device_info))
    cfg = Mock(vid=Mock(return_value=0x3333), pid=Mock(return_value=0x4444))
    with patch.object(mouse_bench, "_load_user32", return_value=api), \
            patch.object(mouse_bench, "_product_name", return_value="USB mouse"):
        devices = mouse_bench._direct_mice(cfg)
        default_devices = mouse_bench._direct_mice()
    h.eq("known and configured bridge identities are excluded from direct measurement", devices,
         [mouse_bench._DirectMouse(5, "USB mouse")])
    h.eq("stock and default bridge identities remain excluded without a profile",
         [item.handle for item in default_devices], [4, 5])


def _button_diagnostics(h):
    h.section("mouse: long holds and unseen releases in passive USB Host telemetry")
    health = mouse_check._BoardButtonHealth()
    ready = {"mouse_ready": True, "physical_recent": True, "physical_buttons": 1}
    health.update(10.0, ready)
    health.update(14.9, ready)
    h.eq("a short, deliberate hold does not warn", health.rows(14.9), [])
    health.update(15.1, ready)
    h.check("a current hold is flagged after five seconds", "Left 5.1 s" in health.rows(15.1)[0][1])
    health.update(15.2, dict(ready, physical_recent=False, physical_buttons=0))
    h.check("a stale zero mask cannot confirm release or sustain a hold warning",
            "Held in last fresh report" in health.rows(15.2, fresh=False)[0][1])
    h.check("disconnected status preserves evidence of the unseen release",
            "release not seen before board status replies stopped" in health.rows(16.3, disconnected=True)[0][1])
    health.interrupt("USB connection changed")
    health.update(17, dict(ready, physical_buttons=8))
    rows = {name: message for name, message, _ in health.rows(17)}
    h.check("a replacement mouse starts a fresh timing baseline", "Long hold" not in rows)
    h.check("the last known held button is reported across a USB change", "Left" in rows["Last release check"])

    h.section("mouse: direct button pairs, holds and interrupted observations")
    timing = mouse_check._DirectButtonTiming()
    timing.update(20.0, 0xFFFFFFFD, 1)
    timing.update(20.01, 0xFFFFFFFF, 2)
    timing.update(20.02, 10, 1)
    h.eq("wrapped Windows message timestamps give the actual press interval", timing.buttons[1].last_quick_ms, 13)
    timing.update(20.03, 20, 1)
    h.eq("a repeated down without intervening up is separate from quick pairs",
         (timing.buttons[1].presses, timing.buttons[1].quick_pairs, timing.buttons[1].repeated_down), (2, 1, 1))
    timing.update(20.04, 25, 4)
    timing.update(20.05, 29, 1 | 2)
    h.eq("ambiguous down and up in one report does not count as a press", (timing.ambiguous, timing.buttons[1].presses), (1, 2))
    rows = {name: (text, tone) for name, text, tone in timing.rows(25.24)}
    h.check("long holds are measured per button", "held 5.2 s" in rows["Right"][0] and rows["Right"][1] == "warn")
    timing.update(25.3, 32, None)
    timing.update(25.31, 33, 4)
    h.eq("input gaps cannot form quick pairs across the interruption", timing.buttons[2].quick_pairs, 0)
    h.eq("interruption retains the last seen unreleased buttons", timing.unverified, 3)


def _button_coverage(h):
    h.section("mouse: physical button coverage and incomplete events")
    all_names = "Left, Right, Middle, Back, Forward"
    timing = mouse_check._DirectButtonTiming()
    h.eq("a quiet device still needs all five checks", timing.rows(0)[0],
         ("Press and release", all_names, "muted"))
    timing.update(1.0, 1000, 2)
    h.eq("a leading release has no preceding press in this sample", timing.rows(1.0)[1],
         ("Initial release", "Left · press not observed", "muted"))
    h.eq("leading up is not proof of a fault or a completed cycle",
         (timing.completed, timing.buttons[1].unmatched_up), (0, 0))
    timing.update(1.01, 1010, 1)
    timing.update(1.02, 1020, 2)
    timing.update(1.03, 1030, 0x40 | 0x100)
    timing.update(1.04, 1040, 0x80 | 0x200)
    h.eq("left and both side buttons leave exactly right and middle to check",
         timing.rows(1.04)[0][1], "Right, Middle")
    timing.update(1.05, 1050, 2)
    h.eq("another unmatched release is distinguished from the window boundary",
         timing.buttons[1].unmatched_up, 1)
    timing.update(1.06, 1060, 4)
    timing.interrupt()
    timing.update(1.07, 1070, 8)
    timing.update(1.08, 1080, 0x10 | 0x20)
    h.eq("interrupted and ambiguous pairs cannot complete coverage", timing.completed, 25)
    timing.update(1.09, 1090, 4 | 0x10)
    timing.update(1.1, 1100, 8 | 0x20)
    h.eq("all five observed cycles have an explicit result", timing.rows(1.1)[0],
         ("Button cycles", "All five observed", "good"))

    view = mouse_check.MouseObservation()
    def sample(now, mask, *, fresh=True, disconnects=0):
        board = dict(physical_buttons=mask, physical_recent=fresh, buttons_seen=31,
                     mouse_ready=True, mouse_disconnects=disconnects, mouse_len=8,
                     last_wheel=0, wheel_events=0, reports=10, dropped=0)
        view.update(now, board)
        return {key: value for key, value, _ in view.rows(now)}

    sample(1, 31)
    rows = sample(1.1, 0)
    h.eq("boot totals and initially held buttons never certify the current session",
         (rows["Buttons seen"], rows["Press and release"]), (all_names, all_names))
    sample(1.2, 25)
    rows = sample(1.3, 0, fresh=False)
    h.eq("stale button mask cannot finish a cycle", rows["Press and release"], all_names)
    rows = sample(1.4, 0)
    h.eq("current USB Host sample shows remaining buttons only", rows["Press and release"], "Right, Middle")
    sample(1.5, 6)
    h.eq("USB status interruption resets the baseline", sample(3, 0)["Press and release"], all_names)
    sample(3.1, 31)
    h.eq("fresh, complete cycles count", sample(3.2, 0)["Button cycles"], "All five observed")
    h.eq("a replacement mouse starts its own test", sample(3.3, 0, disconnects=1)["Press and release"], all_names)
    h.eq("boot history is distinct from remaining steps in Russian", ru.title("Buttons seen"), "С запуска платы")
    h.eq("button hints use existing Russian names", ru.value("Right, Middle"), "ПКМ, Колесо")
    h.eq("boundary explanation is readable in Russian", ru.value("Left · press not observed"),
         "ЛКМ · нажатие не попало в замер")


def _selected_button_payload(h):
    h.section("mouse: explicit direct test reads only the selected mouse button flags")
    window = mouse_bench._RawMouseWindow.__new__(mouse_bench._RawMouseWindow)
    window.device = 33
    window.received = window.read_errors = 0
    window._header = mouse_bench._RawHeader()
    window._header_size = ctypes.sizeof(window._header)
    window._read_size = ctypes.c_uint(window._header_size)
    window._header.kind = 0
    window._message_time = 4100
    window._button_events = Mock()
    window._button_buffer = (ctypes.c_ubyte * (window._header_size + 24))()
    window._buttons_offset = window._header_size + 4
    window._def_proc = Mock(return_value=0)
    raw_calls = []

    def get_raw(_handle, command, buffer, _length, header_size):
        raw_calls.append(command)
        if command == 0x10000005:
            return header_size
        ctypes.memset(buffer, 0xA7, len(buffer))
        ctypes.c_uint16.from_buffer(buffer, window._buttons_offset).value = 0x0810
        return len(buffer)

    window._get_raw = get_raw
    window._header.device = 12
    window._on_message(11, 0xFF, 1, 21)
    h.eq("a foreign mouse's payload is never requested", raw_calls, [0x10000005])
    h.falsy("no event is handed to the test for another mouse", window._button_events.called)
    window._header.device = 33
    window._on_message(11, 0xFF, 1, 21)
    h.eq("only selected-device button flags and queued time reach the test",
         window._button_events.call_args.args, (4100, 0x10))
    h.check("temporary raw input data is cleared immediately", not any(window._button_buffer))

    with patch.object(mouse_bench, "_direct_mice", return_value=[mouse_bench._DirectMouse(33, "New device")]), \
            patch.object(mouse_bench, "_RawMouseWindow") as open_window:
        h.raises("a changed direct mouse selection is rejected before opening", ValueError,
                 lambda: mouse_check.DirectButtonTest(Mock(), 1, expected_name="Old device"))
        h.falsy("a stale device selection opens no input window", open_window.called)

        clock = Mock(return_value=10.0)
        open_window.return_value.removed = False
        with patch.object(mouse_check.time, "monotonic", clock):
            test = mouse_check.DirectButtonTest(Mock(), 1, expected_name="New device")
            handler = open_window.call_args.kwargs["button_events"]
            handler(100, 1)
            clock.return_value = 15.0
            h.truthy("mouse observation resumes after a polling interruption", test.poll())
            handler(130, 1)
            h.eq("a sleep-like poll gap invalidates the first press before accepting a new sample",
                 (test._timing.buttons[1].presses, test._timing.buttons[1].quick_pairs, test._timing.unverified), (2, 0, 1))
            test.finish()
            h.check("ending the mode closes any open hold without inventing a release",
                    test._timing.buttons[1].pressed_at is None and test._timing.unverified == 1)
            test.close()
        h.check("the passive direct window is closed", open_window.return_value.close.called)


def _reports(h):
    h.section("mouse: aggregate local evidence and fair comparison")
    burst = mouse_bench._RateSummary()
    burst.add(0, 3)
    burst.add(0.016, 2)
    h.eq("identical timestamps preserve reports without extra time",
         (burst.reports, burst.covered), (5, 0.016))
    burst.add(0.984, 995)
    h.eq("same-tick events contribute to active rates", burst.report("direct", 1)["active_p50_per_s"], 1000)
    direct_window = Mock(removed=False, read_errors=0)
    direct_window.poll.side_effect = (3, 2, 995)
    clock = Mock()
    clock.perf_counter.side_effect = (1.0, 1.0, 1.016, 2.0)
    clock.monotonic.side_effect = AssertionError("coarse clock used for direct HID counting")
    with patch.object(mouse_bench, "time", clock), patch.object(mouse_bench, "_direct_mice", return_value=[Mock()]), \
            patch.object(mouse_bench, "_RawMouseWindow", return_value=direct_window):
        measurement, complete = mouse_bench._measure_direct(Mock(), 1, 1)
    h.eq("direct measurement retains a high-rate burst in a single clock tick",
         (measurement["reports"], measurement["observed_s"], measurement["interruptions"], complete),
         (1000, 1.0, 0, True))
    h.truthy("passive window is closed at the end of the run", direct_window.close.called)
    direct, board = mouse_bench._RateSummary(), mouse_bench._RateSummary()
    for _ in range(5):
        direct.add(0.5, 400)
        direct.add(0.5, 450)
        board.add(0.5, 200, 1)
        board.add(0.5, 220, 1)
    direct.add(1.0, 0)
    board.interrupt()
    result = direct.report("direct", 6)
    h.eq("idle time affects coverage without changing active percentiles", result["active_p50_per_s"], 850.)
    h.eq("direct mode does not estimate USB parser rejections", result["parser_rejections"], None)
    with tempfile.TemporaryDirectory() as root:
        with patch.object(mouse_bench.diagnostics, "report_folder", return_value=Path(root)):
            direct_path = mouse_bench._save_report(result)
            board_path = mouse_bench._save_report(board.report("board", 6))
        h.eq("bench reports are stored in the dedicated local subfolder", direct_path.parent.name, "mouse-bench")
        payload = json.loads(direct_path.read_bytes())
        h.eq("only documented aggregate values are persisted", set(payload), {
            "schema", "source", "duration_s", "observed_s", "reports", "parser_rejections", "interruptions",
            "active_windows", "active_p50_per_s", "active_p95_per_s"})
        rows = {label: message for label, message, _ in mouse_bench.compare_mouse_bench(direct_path, board_path)}
        h.eq("reports preserve distinct measurement layers", rows["Active p95 / s"], "850 / 420")
        h.eq("only the board reports parser rejections", rows["Parser rejections"], "Windows not measured / board 10")
        h.raises("inverting reports is rejected", ValueError, mouse_bench.compare_mouse_bench, board_path, direct_path)
        direct_path.write_bytes(b"x" * (mouse_bench._MAX_BYTES + 1))
        h.raises("an oversized comparison file is rejected", ValueError,
                 mouse_bench.compare_mouse_bench, direct_path, board_path)


def _board_bench(h):
    h.section("mouse: board benchmark stops safely and cannot change input policy")
    cfg = Mock()
    ready = {"reports": 65530, "dropped": 65535, "state": 0, "trigger_on": False}
    link = Mock(stats_timeout_count=0)
    link.handshake.return_value = {"ok": True}
    link.poll_stats.side_effect = (ready, dict(ready, reports=4, dropped=1), dict(ready, trigger_on=True))
    fake_clock = Mock()
    fake_clock.monotonic.side_effect = (10.0, 10.25, 10.5)
    with patch.object(mouse_bench, "RawHidLink", return_value=link), patch.object(mouse_bench, "time", fake_clock), \
            redirect_stderr(StringIO()):
        result, complete = mouse_bench._measure_board(cfg, 30)
    h.falsy("an armed board ends the measurement without a success result", complete)
    h.eq("counter wraps are included", (result["reports"], result["parser_rejections"]), (10, 2))
    methods = [call[0] for call in link.method_calls]
    h.eq("the only link operations are connect, handshake, poll and close", methods,
         ["connect", "handshake", "poll_stats", "poll_stats", "poll_stats", "close"])

    stdout, stderr = StringIO(), StringIO()
    with redirect_stdout(stdout), redirect_stderr(stderr), patch.object(mouse_bench, "_direct_mice") as enumeration:
        result = mouse_bench.run_mouse_bench(cfg, source="direct", seconds=901)
    h.eq("duration above the limit exits before interacting with the system", (result, enumeration.called), (2, False))


def run(h):
    _steps(h)
    _synthetic_header(h)
    _button_diagnostics(h)
    _button_coverage(h)
    _selected_button_payload(h)
    _reports(h)
    _board_bench(h)
