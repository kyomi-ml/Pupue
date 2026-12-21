"""Tests for the small board-owned trigger loop (core/simple.py)."""

from contextlib import redirect_stdout
from io import StringIO
from unittest.mock import Mock, patch

import numpy as np

from core import config as config_mod
from core.detect import Detector
from core.simple import SimpleTrigger
from tests.fakes import FakeCapture, FakeLink


class Hotkeys:
    def __init__(self):
        self.down = set()
        self.combos = set()
        self.beeps = []

    def is_down(self, name):
        return str(name).lower() in self.down

    def combo_down(self, spec):
        return str(spec).lower() in self.combos

    def beep(self, freq, duration):
        self.beeps.append((freq, duration))


def make_cfg(**overrides):
    data = dict(config_mod.DEFAULTS)
    data.update({
        "color": [250, 100, 250],
        "trigger_mode": "edge",
        "board_trigger": True,
        "gate_button": "xbutton2",
        "always_enabled": False,
        "trigger_ttl_ms": 300,
        "noise_enabled": True,
        "noise_min_gap_ms": 1,
        "noise_max_gap_ms": 2,
        "poll_ms": 1,
        "toggle_key": "",
        "dry_run": False,
    })
    data.update(overrides)
    cfg = config_mod.Config("test-simple.json", data)
    cfg.normalize()
    return cfg


def make_trigger(cfg, present=True, keys=None):
    link = FakeLink(connected=True)
    capture = FakeCapture(present=present)
    keys = keys or Hotkeys()
    tr = SimpleTrigger(cfg, link=link, capture=capture,
                       detector=Detector(cfg), hotkeys_mod=keys)
    tr._say = lambda _msg: None
    tr._warn = lambda _msg: None
    return tr, link, capture, keys


def _zone_detection(h):
    h.section("simple: scan the full 5x10 region each frame")
    blank = np.zeros((10, 5, 4), dtype=np.uint8)
    edge = blank.copy()
    edge[0, 4] = FakeCapture.TARGET_BGRA
    reversed_edge = blank.copy()
    reversed_edge[9, 0] = FakeCapture.TARGET_BGRA
    capture = FakeCapture()
    capture.grab = Mock(side_effect=(edge, blank, edge, edge, reversed_edge, blank,
                                     OSError("no image"), edge))
    tr = SimpleTrigger(make_cfg(dry_run=True), capture=capture, hotkeys_mod=Hotkeys())
    tr._say = lambda _msg: None
    tr._warn = lambda _msg: None
    expected = (True, False, True, True, True, False, False, True)
    try:
        h.truthy("setup uses the configured colour", tr.setup())
        with (patch.object(tr.detector, "mask", wraps=tr.detector.mask) as scans,
              patch.object(tr, "_report_state") as signal):
            for present in expected:
                tr._capture_tick(tr.clock())
                h.eq("including at startup or with constant centre, colour follows all 50 pixels",
                     signal.call_args.args[0], present)
            h.eq("every complete frame is scanned, every tick grabs once",
                 (scans.call_count, capture.grab.call_count), (7, 8))
            h.eq("just one pixel at either edge gives a 1/50 ratio",
                 (tr.detector.ratio_present(edge),tr.detector.ratio_present(reversed_edge)),
                 ((True, 1/50), (True, 1/50)))
    finally:
        tr.stop()


def run(h):
    h.section("simple: terminal status and logs")
    panel = Mock()
    panel.closed = False
    capture = FakeCapture(present=True)
    trigger = SimpleTrigger(make_cfg(dry_run=True), capture=capture,
                            hotkeys_mod=Hotkeys(), panel=panel)
    h.eq("offline terminal session finishes", trigger.run(seconds=0), 0)
    frames = [call.args[0] for call in panel.render.call_args_list]
    h.eq("gate stays in the first status row", frames[0][0][:2], ("Gate", "xbutton2"))
    h.eq("panel starts before the capture is opened", frames[0][1][:2],
         ("Session", "Starting"))
    h.eq("dry-run panel does not claim a controller connection", frames[1][2][:2],
         ("Controller", "Offline by request"))
    h.eq("shutdown displays the final state", frames[-1][1][:2], ("Session", "Stopped"))
    h.check("existing colour logs are routed into the panel",
            any("colour present" in call.args[0] for call in panel.write_log.call_args_list))
    h.eq("gate is not repeated in the footer and retired keys are absent",
         panel.render.call_args.args[1], [])

    h.section("simple: dry-run without a board")
    tr, link, capture, _keys = make_trigger(make_cfg(dry_run=True, board_trigger=False))
    h.truthy("dry-run starts with fake capture", tr.setup())
    tr._next_noise = 0.0
    tr.tick()
    tr.stop()
    h.eq("dry-run captures a frame", capture.grab_calls, 1)
    h.eq("dry-run does not contact the board", (link.connect_calls, link.handshake_calls), (0, 0))
    h.eq("dry-run writes no board policy", link.gate_calls, [])
    h.eq("dry-run emits no noise", link.noise, [])
    h.eq("dry-run emits no stop packet", link.trigger_stop_calls, 0)
    h.truthy("dry-run leaves the injected link alone", link.connected())

    h.section("simple: capture size")
    cases = (({}, (5, 10)), ({"zone_width": 8}, (8, 10)),
             ({"zone_width": 3, "zone_height": 5}, (3, 5)))
    for dimensions, expected in cases:
        cfg = make_cfg(dry_run=True, monitor=2, zone_offset_x=3, zone_offset_y=-4, **dimensions)
        tr = SimpleTrigger(cfg, hotkeys_mod=Hotkeys())
        tr._say = lambda _msg: None
        with patch("core.simple.RawHidLink") as link_class, patch(
                "core.simple.screen.make_capture", return_value=FakeCapture()) as make:
            h.truthy("capture setup succeeds", tr.setup())
            tr.stop()
        h.eq(f"{expected[0]}x{expected[1]} box honours the profile and keeps monitor/offset",
             make.call_args.args, (expected, 2, 3, -4))
        h.falsy("dry-run does not construct a board link", link_class.called)

    _zone_detection(h)

    h.section("simple: board gate and colour state")
    tr, link, capture, keys = make_trigger(make_cfg())
    h.check("setup succeeds", tr.setup())
    h.eq("policy uses XButton2", link.gate_calls[-1]["gate_button"],
         "xbutton2")
    h.check("board enforces the gate", link.gate_calls[-1]["gate_required"])
    h.check("board trigger is armed", link.gate_calls[-1]["arm"])
    h.falsy("edge mode sends no repeat pause to the board",
            "pause_pct" in link.gate_calls[-1])
    tr._next_noise = 0.0
    tr.tick()
    h.check("target colour is reported present",
            link.trigger_states and link.trigger_states[-1][0])
    h.check("noise is sent", bool(link.noise))
    h.check("noise does not click", link.clicked == 0)
    h.check("no noise tail exceeds the cap", all(
        len(tail) <= 8 for _param, tail in link.noise))

    capture.present = False
    tr.tick()
    h.falsy("colour gone clears the board state",
            link.trigger_states[-1][0])
    h.check("clearing state is sent once", link.trigger_states[-1][0] is False)

    h.section("simple: PC keyboard gate")
    cfg = make_cfg(gate_button="lalt")
    tr, link, _capture, keys = make_trigger(cfg)
    h.check("setup succeeds with a keyboard gate", tr.setup())
    h.falsy("board gate is disabled for a keyboard gate",
            link.gate_calls[-1]["gate_required"])
    tr.tick()
    h.falsy("no colour state while Alt is up",
            link.trigger_states[-1][0] if link.trigger_states else False)
    keys.down.add("lalt")
    tr.tick()
    h.check("colour state while Alt is held",
            link.trigger_states and link.trigger_states[-1][0])

    h.section("simple: archived hold-mode contract")
    tr, link, capture, _ = make_trigger(make_cfg(trigger_mode="hold", gate_button="xbutton2",
                                                monitor=1, zone=5, poll_ms=2, color_tolerance=60,
                                                click_pause_chance=0.37))
    link.trigger_on = True
    link.trigger_color = True
    h.truthy("archived hold-mode configuration starts with a fake board", tr.setup())
    h.check("arming clears a previous board observation before the first frame",
            link.trigger_stop_calls == 1 and not link.trigger_color)
    h.check("hold and the physical gate are still delegated to the board",
            link.gate_calls[-1]["hold_mode"] and link.gate_calls[-1]["gate_required"]
            and link.gate_calls[-1]["gate_button"] == "xbutton2")
    h.eq("hold repeats carry the humanised pause to the board",
         link.gate_calls[-1]["pause_pct"], 37)
    tr.tick()
    capture.present = False
    tr.tick()
    h.eq("the first matching frame and its loss still produce immediate edges",
         [state[0] for state in link.trigger_states], [True, False])
    tr.stop()

    h.section("simple: retired shortcuts and optional toggle")
    tr, link, _capture, keys = make_trigger(make_cfg())
    tr.setup()
    startup_stops = link.trigger_stop_calls
    tr.tick()
    keys.combos.update(("ctrl+shift+x", "ctrl+alt+backspace", "ctrl+alt+q"))
    tr.tick()
    h.truthy("retired shortcuts leave Simple running and armed", tr.running and tr.armed)
    h.eq("retired shortcuts send no additional STOP", link.trigger_stop_calls, startup_stops)
    tr.stop()

    cfg = make_cfg(toggle_key="f10")
    tr, link, _capture, keys = make_trigger(cfg)
    tr.setup()
    keys.down.add("f10")
    tr.tick()
    h.check("toggle disarms", not tr.armed)
    writes = len(link.trigger_states)
    keys.down.clear()
    tr.tick()
    h.eq("disarmed loop sends no state update", len(link.trigger_states), writes)
    keys.down.add("f10")
    tr.tick()
    h.check("toggle re-arms", tr.armed)

    h.section("simple: failed state write")
    tr, link, capture, keys = make_trigger(make_cfg(toggle_key="f10"))
    tr.setup()
    tr.tick()
    with patch.object(link, "trigger_state", return_value=False):
        capture.present = False
        tr.tick()
    h.falsy("a failed state write closes the handle", link.connected())
    h.falsy("a failed state write disarms locally", tr.armed)
    h.falsy("the attempted STOP disarms the reachable board", link.trigger_on)
    with patch.object(link, "try_connect", link.connect, create=True):
        tr.tick()
    h.truthy("the connection can recover", link.connected())
    h.truthy("a link loss resumes the armed session", tr.armed)
    h.truthy("the board is armed again", link.trigger_on)
    h.eq("reconnect pushes a fresh policy", len(link.gate_calls), 2)
    keys.down.add("f10")
    tr.tick()
    h.falsy("the explicit toggle still disarms", tr.armed)
    keys.down.clear()
    tr.tick()
    keys.down.add("f10")
    tr.tick()
    h.truthy("the explicit toggle re-arms after recovery", tr.armed)
    tr.stop()

    h.section("simple: manual disarm survives a reconnect")
    tr, link, _capture, keys = make_trigger(make_cfg(toggle_key="f10"))
    tr.setup()
    keys.down.add("f10")
    tr.tick()
    keys.down.clear()
    tr.tick()
    gates = len(link.gate_calls)
    link.set_connected(False)
    tr.tick()
    link.set_connected(True)
    tr._next_reconnect = 0.0
    with patch.object(link, "try_connect", link.connect, create=True):
        tr.tick()
    h.truthy("the link is back", link.connected())
    h.falsy("a deliberate disarm is not undone", tr.armed)
    h.falsy("the board stays disarmed", link.trigger_on)
    h.eq("no arming policy is pushed", len(link.gate_calls), gates)
    tr.stop()

    h.section("simple: cable loss while armed")
    tr, link, _capture, _keys = make_trigger(make_cfg())
    tr.setup()
    gates = len(link.gate_calls)
    link.set_connected(False)
    tr.tick()
    h.falsy("the lost link disarms at once", tr.armed)
    link.set_connected(True)
    tr._next_reconnect = 0.0
    with patch.object(link, "try_connect", link.connect, create=True):
        tr.tick()
    h.truthy("a cable loss is resumed after reconnect", tr.armed)
    h.truthy("the board is armed again", link.trigger_on)
    h.eq("the policy is pushed again", len(link.gate_calls), gates + 1)
    tr.stop()

    h.section("simple: noise switch")
    cfg = make_cfg(noise_enabled=False)
    tr, link, _capture, _keys = make_trigger(cfg)
    tr.setup()
    tr._next_noise = 0.0
    tr.tick()
    h.falsy("noise is off when disabled", bool(link.noise))

    h.section("simple: colour present -> the board is told at once")
    clock = [1000.0]
    cfg = make_cfg()
    link = FakeLink(connected=True)
    tr = SimpleTrigger(cfg, link=link, capture=FakeCapture(present=True),
                       detector=Detector(cfg), hotkeys_mod=Hotkeys(),
                       clock=lambda: clock[0])
    tr._say = lambda _msg: None
    tr._warn = lambda _msg: None
    tr.setup()
    tr.tick()
    h.check("the very first frame with colour reports present",
            link.trigger_states and link.trigger_states[-1][0] is True,
            str(link.trigger_states[-1:]))
    tr.capture.present = False
    clock[0] += 0.005
    tr.tick()
    h.check("the colour disappearing clears the board immediately",
            link.trigger_states[-1][0] is False)
    tr.capture.present = True
    clock[0] += 0.005
    tr.tick()
    h.check("colour back -> present again on the very next frame",
            link.trigger_states[-1][0] is True)
    tr.capture.present = False
    clock[0] += 0.050
    tr.tick()
    tr.capture.present = True
    clock[0] += 0.005
    tr.tick()
    h.check("no waiting period after a real loss either",
            link.trigger_states[-1][0] is True)

    # the gate is still a hard stop: no colour is reported while it is up
    tr._pc_gate = "lalt"
    tr.capture.present = True
    tr.hotkeys.down.clear()
    clock[0] += 0.005
    tr.tick()
    h.falsy("the gate being up forces 'gone' to the board", 
            link.trigger_states[-1][0] is True)
    tr.hotkeys.down.add("lalt")
    clock[0] += 0.005
    tr.tick()
    h.check("and pressing it again reports the colour at once",
            link.trigger_states[-1][0] is True)

    h.section("simple: short run")
    tr, link, _capture, _keys = make_trigger(make_cfg())
    h.eq("run exits cleanly", tr.run(seconds=0), 0)
    h.check("run leaves the board stopped", link.trigger_stop_calls >= 1)

    h.section("simple: the local flash key stops capture before handing off")
    tr, link, capture, _ = make_trigger(make_cfg())
    tr.console_key = lambda: "F"
    h.eq("the local F key exits Simple normally", tr.run(seconds=0), 0)
    h.truthy("F requests a separate firmware session", tr.flash_requested)
    h.eq("no frame is captured after the request", capture.grab_calls, 0)
    h.eq("no active report is sent", link.trigger_states, [])
    h.truthy("the connected controller receives STOP", link.trigger_stop_calls >= 1)
    h.check("capture and HID are closed before handoff", capture.closed and not link.connected())

    missing = SimpleTrigger(make_cfg(), link=FakeLink(connected=False),
                            hotkeys_mod=Hotkeys(), console_key=lambda: "f")
    missing._say = lambda _message: None
    with redirect_stdout(StringIO()):
        h.eq("F is available even when no controller was open at startup", missing.run(), 0)
    h.truthy("startup failure can enter the flasher", missing.flash_requested)

    from core import simple

    tr, link, capture, _ = make_trigger(make_cfg())
    tr.console_key = lambda: "f"
    panel = Mock()
    observations = []

    def wizard(*, cfg):
        observations.append((capture.closed, link.connected(), panel.close.called, cfg is tr.cfg))
        return 2

    with (patch("core.terminal_panel.TerminalPanel.open", return_value=panel),
          patch.object(simple, "SimpleTrigger", return_value=tr),
          patch("core.firmware_update.run_wizard", side_effect=wizard)):
        h.eq("cancellation returns the wizard result", simple.run_simple(tr.cfg, seconds=0), 2)
    h.eq("the updater opens after all live resources and terminal buffer are released",
         observations, [(True, False, True, True)])

    h.section("simple: gate editor handoff")
    tr, link, capture, _ = make_trigger(make_cfg())
    tr.console_key = lambda: "G"
    h.eq("G leaves the active capture loop", tr.run(seconds=0), 0)
    h.truthy("G requests the gate editor", tr.gate_edit_requested)
    h.eq("no trigger state is sent after G", link.trigger_states, [])
    h.check("capture and HID are closed before entering the editor",
            capture.closed and not link.connected())

    cfg = make_cfg(dry_run=True)
    panel = Mock()
    panel.closed = False
    reads = iter(("g", ""))
    sessions = []

    def session_factory(*args, **kwargs):
        session = SimpleTrigger(*args, **kwargs, capture=FakeCapture(), hotkeys_mod=Hotkeys())
        sessions.append(session)
        if len(sessions) > 1:
            run = session.run
            session.run = lambda seconds=None: run(seconds=0)
        return session

    def choose_gate(active_cfg):
        active_cfg.data["gate_button"] = "xbutton1"
        return True

    with (patch("core.terminal_panel.TerminalPanel.open", return_value=panel),
          patch.object(simple, "_console_key_reader", return_value=lambda: next(reads, "")),
          patch.object(simple, "SimpleTrigger", side_effect=session_factory),
          patch("core.gate_settings.edit_gate", side_effect=choose_gate),
          redirect_stdout(StringIO())):
        h.eq("a completed edit returns to Simple", simple.run_simple(cfg, allow_flash=False), 0)
    h.eq("G starts a second session in the same process", len(sessions), 2)
    h.eq("the new gate replaces the header immediately",
         panel.render.call_args.args[0][0][:2], ("Gate [G]", "xbutton1"))
