"""Terminal-local pause regressions with fake capture, time and HID."""

from contextlib import redirect_stdout
from io import StringIO
from unittest.mock import Mock, patch

from core import simple, wintimer
from tests.fakes import FakeCapture, FakeLink
from tests.test_simple import Hotkeys, make_cfg, make_trigger


class PauseRig:
    def __init__(self, **options):
        self.trigger, self.link, self.capture, self.keys = make_trigger(make_cfg(**options))
        self.now = 100.0
        self.character = ""
        self.trigger.clock = lambda: self.now
        self.trigger.console_key = lambda: self.character

    def tick(self, character=""):
        self.now += 0.25
        self.character = character
        self.trigger.tick()

    def traffic(self):
        return (self.capture.grab_calls, len(self.link.trigger_states), len(self.link.noise),
                len(self.link.gate_calls), len(self.link.timing), self.link.trigger_stop_calls,
                self.link.stats_calls, self.link.connect_calls, self.link.handshake_calls)


def _pause_and_resume(h):
    rig = PauseRig()
    trigger, link = rig.trigger, rig.link
    h.check("the armed fake session starts", trigger.setup())
    startup_stops = link.trigger_stop_calls
    rig.keys.down.add("p")
    rig.tick()
    h.falsy("a globally pressed P with no terminal input does not pause", trigger.paused)
    h.eq("a global P sends no STOP", link.trigger_stop_calls, startup_stops)
    h.check("the fake capture and controller emitted ordinary active traffic",
            rig.capture.grab_calls > 0 and bool(link.trigger_states) and bool(link.noise))
    rig.tick("P")
    h.check("terminal P pauses the session", trigger.paused)
    h.eq("pausing the controller sends one STOP", link.trigger_stop_calls, startup_stops + 1)
    h.falsy("the acknowledged STOP disables the board policy", link.trigger_on)
    held = rig.traffic()
    rig.tick("p")
    rig.tick("P")
    h.check("terminal repeats cannot immediately resume", trigger.paused)
    h.eq("repeats during the pause cause no capture or controller traffic", rig.traffic(), held)
    rig.tick()
    rig.tick("p")
    h.check("a quiet poll cannot unlock repeats while the physical P stays down", trigger.paused)
    h.eq("a repeat after a quiet held poll still generates no traffic", rig.traffic(), held)
    rig.keys.down.clear()
    rig.tick()
    h.check("an empty poll after release prepares the shortcut without resuming", trigger.paused)
    h.eq("a paused session makes no capture, noise, policy, or status calls", rig.traffic(), held)

    rig.tick("p")
    h.falsy("the next terminal press resumes the session", trigger.paused)
    h.check("resuming a previously armed session enables its controller policy", trigger.armed and link.trigger_on)
    rig.tick()
    h.check("capture and state reports resume", rig.capture.grab_calls > held[0] and len(link.trigger_states) > held[1])
    trigger.stop()


def _configured_global_key(h):
    for configured in ("p", "0x50", "80"):
        rig = PauseRig(toggle_key=configured)
        trigger, link = rig.trigger, rig.link
        trigger.setup()
        startup_stops = link.trigger_stop_calls
        rig.keys.down.update(("p", "0x50", "80"))
        rig.tick()
        h.check(f"configured {configured} cannot pause or disarm from the global keyboard",
                trigger.armed and not trigger.paused)
        h.eq(f"configured {configured} sends no global STOP", link.trigger_stop_calls, startup_stops)
        rig.tick("p")
        h.check(f"terminal P is still honored when {configured} was configured", trigger.paused)
        trigger.stop()


def _preexisting_disarm(h):
    rig = PauseRig(toggle_key="f10")
    trigger, link = rig.trigger, rig.link
    trigger.setup()
    rig.keys.down.add("f10")
    rig.tick()
    rig.keys.down.clear()
    rig.tick()
    h.falsy("optional arm toggle leaves the session disarmed before pause", trigger.armed)
    policies = len(link.gate_calls)
    rig.tick("p")
    h.check("a disarmed session can still be paused", trigger.paused)
    rig.tick()
    rig.tick("p")
    h.falsy("a previously disarmed session can leave pause", trigger.paused)
    h.falsy("leaving pause does not arm a previously disarmed session", trigger.armed or link.trigger_on)
    h.eq("no arming policy is sent for a disarmed session", len(link.gate_calls), policies)
    trigger.stop()


def _unconfirmed_stop(h):
    rig = PauseRig()
    trigger, link = rig.trigger, rig.link
    trigger.setup()
    rig.tick()
    with patch.object(link, "trigger_stop", return_value=False) as stop:
        rig.tick("p")
        h.check("failure to confirm STOP still pauses capture", trigger.paused)
        h.check("pausing attempted a controller STOP", stop.called)
        paused_activity = rig.traffic()
        rig.tick()
        h.eq("unconfirmed STOP emits no traffic during idle pause", rig.traffic(), paused_activity)
        rig.tick("p")
    h.falsy("resume after unconfirmed STOP never arms the session", trigger.armed)
    h.eq("no new arming policy was sent after failed STOP", len(link.gate_calls), paused_activity[3])
    h.check("P resumes local capture after failed STOP without sending colour state",
            not trigger.paused and rig.traffic()[0] > paused_activity[0] and rig.traffic()[1] == paused_activity[1])
    trigger.stop()


def _gate_held(h):
    for gate in ("xbutton2", "lalt"):
        rig = PauseRig(gate_button=gate)
        trigger, link = rig.trigger, rig.link
        trigger.setup()
        rig.tick("p")
        rig.tick()
        initial = rig.traffic()
        if gate == "xbutton2":
            link.gate_held = True
        else:
            rig.keys.down.add(gate)
        rig.tick("p")
        h.check(f"holding {gate} still allows P to resume local capture",
                not trigger.paused and rig.traffic()[0] > initial[0])
        h.falsy(f"held {gate} leaves controller output disabled", link.trigger_on)
        h.eq(f"held {gate} sends no colour, noise or rearming policy", rig.traffic()[1:4], initial[1:4])
        link.gate_held = False
        rig.keys.down.clear()
        rig.tick()
        h.check(f"releasing {gate} alone leaves observations running and the controller disarmed",
                not trigger.paused and not trigger.armed and not link.trigger_on)
        trigger.stop()


def _gate_sample_missing(h):
    rig = PauseRig()
    trigger, link = rig.trigger, rig.link
    trigger.setup()
    rig.tick("p")
    rig.tick()
    activity = rig.traffic()
    with patch.object(link, "read_stats", return_value=None):
        rig.tick("p")
    h.check("missing gate statistics allow P to resume local capture",
            not trigger.paused and rig.traffic()[0] > activity[0])
    h.falsy("an unconfirmed gate state does not send an arming policy", link.trigger_on)
    h.eq("missing gate statistics prevent colour, noise and rearming policy", rig.traffic()[1:4], activity[1:4])
    rig.tick()
    h.check("returning board statistics do not enable controller output", not trigger.paused and not trigger.armed)
    trigger.stop()


def _dry_run(h):
    rig = PauseRig(dry_run=True, board_trigger=False)
    trigger = rig.trigger
    trigger.setup()
    rig.tick()
    active = rig.traffic()
    h.check("the dry-run session starts with local capture", active[0] > 0)
    rig.tick("p")
    rig.tick()
    h.check("dry-run pauses local capture", trigger.paused)
    h.eq("dry-run pause leaves capture and the injected board untouched", rig.traffic(), active)
    rig.tick("p")
    rig.tick()
    h.check("dry-run capture resumes", not trigger.paused and rig.capture.grab_calls > active[0])
    h.eq("dry-run does not contact the board after resume", rig.traffic()[1:], active[1:])
    trigger.stop()


def _ctrl_c(h):
    rig = PauseRig()
    trigger = rig.trigger
    with patch.object(trigger, "console_key", side_effect=["p", KeyboardInterrupt()]), \
            patch.object(trigger, "sleep", side_effect=lambda _: setattr(rig, "now", rig.now + 0.25)):
        h.eq("Ctrl+C can exit while paused", trigger.run(seconds=2), simple.EXIT_OK)
    h.check("Ctrl+C closes the fake capture and link", rig.capture.closed and not rig.link.connected())
    h.eq("the paused session did not capture before Ctrl+C", rig.capture.grab_calls, 0)


def _paused_gate_edit(h):
    cfg = make_cfg()
    sessions = []
    clocks = [100.0]
    keys = iter(("t", "d", "p", "g"))
    editor_observations = []
    build_trigger = simple.SimpleTrigger

    def more_time(_seconds):
        clocks[0] += 0.25

    def factory(*args, **kwargs):
        trigger = build_trigger(*args, **kwargs, link=FakeLink(), capture=FakeCapture(),
                                hotkeys_mod=Hotkeys(), clock=lambda: clocks[0], sleeper=more_time)
        sessions.append(trigger)
        return trigger

    def edit_gate(active_cfg):
        first = sessions[0]
        editor_observations.append((first.capture.closed, first.link.connected()))
        active_cfg.data["gate_button"] = "xbutton1"
        return True

    with (patch("core.terminal_panel.TerminalPanel.open", return_value=None),
          patch.object(simple, "_console_key_reader", return_value=lambda: next(keys, "")),
          patch.object(simple, "SimpleTrigger", side_effect=factory),
          patch("core.gate_settings.edit_gate", side_effect=edit_gate),
          redirect_stdout(StringIO())):
        h.eq("the paused gate edit finishes the fake session", simple.run_simple(cfg, seconds=1.25), 0)
    h.eq("gate edit opens only after capture and HID close", editor_observations, [(True, False)])
    h.eq("a completed gate edit starts a new session", len(sessions), 2)
    if len(sessions) == 2:
        resumed = sessions[1]
        h.check("the new gate is loaded and the session still paused",
                resumed.cfg.gate_button() == "xbutton1" and resumed.paused)
        h.eq("the reopened paused session neither captures nor sends an arming policy",
             (resumed.capture.grab_calls, resumed.link.gate_calls), (0, []))
        h.eq("the colour and diagnostics choices survive the new session",
             (resumed.trigger_on, resumed._diag_on), (False, True))


def _gate_edit_with_button_held(h):
    cfg = make_cfg()
    first, *_ = make_trigger(cfg)
    second, *_ = make_trigger(cfg)
    first.gate_edit_requested = True
    first.resume_armed_after_edit = True
    first._stop_confirmed = True
    with (patch.object(simple, "_console_session", side_effect=[(first, 0, False), (second, 0, False)]) as run,
          patch.object(simple, "_console_key_reader", return_value=None),
          patch.object(simple.hotkeys, "is_down", return_value=True),
          patch("core.gate_settings.edit_gate", return_value=True),
          redirect_stdout(StringIO())):
        h.eq("a held gate does not block the console from reopening", simple.run_simple(cfg, seconds=1), 0)
    restarted = run.call_args.args
    h.check("the held gate resumes monitoring with controller output disarmed",
            restarted[6:8] == (False, False) and "Monitoring resumed" in restarted[8])
    h.eq("the formerly armed session schedules a re-arm after this held button is released",
         run.call_args.kwargs.get("resume_on_gate_release"), True)



def _deferred_arm(h):
    h.section("simple pause: deferred activation uses the physical gate")
    cfg = make_cfg()
    clock = [100.0]
    link = FakeLink(connected=True)
    capture = FakeCapture(present=True)
    trigger = simple.SimpleTrigger(cfg, link=link, capture=capture, hotkeys_mod=Hotkeys(),
                                   clock=lambda: clock[0], start_armed=False,
                                   resume_on_gate_release=True)
    trigger._say = lambda _: None
    h.truthy("monitoring setup succeeds", trigger.setup())
    try:
        link.gate_held = True
        trigger.tick()
        h.eq("no colour gets sent before the physical button is released",
             (trigger.armed, link.trigger_states), (False, []))
        link.gate_held = False
        clock[0] += simple.RECONNECT_S + .1
        trigger.tick()
        h.eq("release allows the normal controller policy and a fresh colour report",
             (trigger.armed, link.trigger_on, link.trigger_states[-1][0]), (True, True, True))
        h.falsy("a successful activation clears the pending release", trigger._auto_resume_after_reconnect)
    finally:
        trigger.stop()



def _environment_recovery(h):
    rig = PauseRig()
    trigger, link = rig.trigger, rig.link
    watcher = Mock()
    watcher.poll.side_effect = ["resume", None]
    watcher.resume_pending.return_value = True
    trigger._environment = watcher
    trigger.setup()
    trigger._report_state(True)
    h.eq("unacknowledged wake blocks even a queued positive controller state", link.trigger_states, [])
    restored = FakeCapture(present=True)
    with patch.object(simple.screen, "make_capture", return_value=restored) as open_capture, \
            patch.object(link, "try_connect", link.connect, create=True):
        rig.tick()
        rig.tick()
    h.check("a wake closes the old handle and reopens screen capture once",
            rig.capture.closed and trigger.capture is restored and open_capture.call_count == 1)
    h.check("a wake reconnects in observation mode without rearming the controller",
            link.connected() and restored.grab_calls == 2 and not trigger.armed and not link.trigger_on
            and len(link.gate_calls) == 1 and not any(state[0] for state in link.trigger_states))
    h.eq("the wake gate is acknowledged after the recovery handoff", watcher.acknowledge_resume.call_count, 1)

    rig = PauseRig(dry_run=True, monitor=2, zone=5)
    trigger = rig.trigger
    watcher = Mock()
    watcher.poll.side_effect = [None, "display", None, None, None]
    watcher.resume_pending.return_value = False
    trigger._environment = watcher
    trigger.setup()
    restored = FakeCapture()
    with patch.object(simple.screen, "make_capture", side_effect=[OSError("display waking"), restored]) as reopen:
        rig.tick("p")
        rig.tick()
        h.check("display recovery releases the old capture while paused without grabbing again",
                trigger.paused and rig.capture.closed and not reopen.called)
        rig.tick("p")
        h.check("one capture error schedules a retry and keeps monitoring resumed",
                not trigger.paused and trigger.capture is None and reopen.call_count == 1)
        rig.tick()
        h.eq("capture is retried at a bounded interval", reopen.call_count, 1)
        rig.now += 1.0
        rig.tick()
    h.check("the reopened backend uses the fixed zone on the selected monitor",
            reopen.call_args.args == ((5, 10), 2, 0, 0) and restored.grab_calls == 1)


def _display_change_disarms(h):
    rig = PauseRig()
    trigger, link = rig.trigger, rig.link
    watcher = Mock()
    watcher.poll.return_value = None
    watcher.resume_pending.return_value = False
    trigger._environment = watcher
    restored = FakeCapture(present=True)
    with patch.object(simple.screen, "make_capture", return_value=restored):
        trigger.setup()
        rig.tick()
        stops = link.trigger_stop_calls
        policies = len(link.gate_calls)
        states = len(link.trigger_states)
        watcher.poll.return_value = "display"
        rig.tick()
        watcher.poll.return_value = None
        rig.tick()
        h.check("display recovery still disarms the controller and reopens capture",
                rig.capture.closed and restored.grab_calls == 2 and not trigger.paused
                and not trigger.armed and not link.trigger_on and link.trigger_stop_calls == stops + 1)
        h.check("display recovery emits no new policy or positive colour",
                len(link.gate_calls) == policies and not any(state[0] for state in link.trigger_states[states:]))
    trigger.stop()


def _shortcut_hints(h):
    rig = PauseRig(dry_run=True, toggle_key="t")
    trigger = rig.trigger
    trigger.setup()
    h.check("pause and diagnostics lead the footer, with controller actions hidden offline",
            trigger._main_shortcuts()[:2] == ["[P] Pause", "[D] Diagnostics"]
            and not any(key.startswith(("[A]", "[C]")) for key in trigger._main_shortcuts()))
    h.eq("reserved keyboard keys cannot also be controller toggles", trigger._toggle_key, "")
    rig.tick("з")
    h.check("Russian-layout P reveals the same resume hint on both screens",
            trigger.paused and trigger._main_shortcuts()[0] == "[P] Resume"
            and "[P] Resume" in trigger._diagnostics_shortcuts())
    trigger._comparison_rows = [("Capture", "Example", None)]
    h.eq("report comparison only advertises its available actions", trigger._diagnostics_shortcuts(),
         ["[D/Esc] Back", "[P] Resume"])


def _passive_cadence(h):
    rig = PauseRig(toggle_key="f10")
    trigger = rig.trigger
    trigger.setup()
    rig.keys.down.add("f10")
    rig.tick()
    rig.keys.down.clear()
    h.falsy("a manually disarmed monitor remains passive", trigger.armed)
    start = rig.now
    initial_frames = rig.capture.grab_calls
    for tick in range(120):
        rig.now = start + (tick + 1) / 120
        trigger.tick()
    count = rig.capture.grab_calls
    rig.now += 2.0
    trigger.tick()
    trigger.tick()
    h.check("passive observations use the 30 Hz deadline without accumulating drift", 29 <= count - initial_frames <= 31)
    h.eq("a long gap does not replay passive frames", rig.capture.grab_calls - count, 1)
    h.falsy("a faster passive monitor never makes a positive controller state",
            any(state[0] for state in rig.link.trigger_states))
    rig.tick("м")
    h.check("the retired visual shortcut is inert", not trigger._exit and not trigger.paused)


def _inline_mouse_and_disconnect(h):
    rig = PauseRig()
    trigger, link = rig.trigger, rig.link
    trigger.setup()
    with redirect_stdout(StringIO()):
        rig.tick("d")
        rig.tick("m")
        h.check("mouse observations open within diagnostics on the same live session",
                trigger._diag_on and trigger._mouse_observation is not None and trigger.running and not trigger._exit)
        h.check("opening mouse observations disarms output without setting a pause",
                not trigger.paused and not trigger.armed and not link.trigger_on)
        writes = len(link.trigger_states)
        rig.tick("\x1b")
        h.check("Escape returns to diagnostics without changing the pause state",
                trigger._diag_on and trigger._mouse_observation is None and not trigger.paused)
        frames = rig.capture.grab_calls
        link.set_connected(False)
        with patch.object(link, "try_connect", link.connect, create=True):
            rig.tick()
            h.check("a disconnected controller leaves local capture running",
                    not trigger.paused and rig.capture.grab_calls > frames)
            rig.tick("p")
            rig.tick()
            paused_frames = rig.capture.grab_calls
            link.set_connected(True)
            rig.now += 3.0
            rig.tick()
            h.check("reconnection does not clear a manual pause",
                    trigger.paused and rig.capture.grab_calls == paused_frames)
            rig.tick("p")
        h.check("capture and the status link resume after the explicit key with output disarmed",
                not trigger.paused and link.connected() and not link.trigger_on
                and len(link.trigger_states) == writes and rig.capture.grab_calls > paused_frames)


def run(h):
    with patch.object(wintimer, "begin", return_value=True), patch.object(wintimer, "end"):
        h.section("simple pause: local key, repeat and idle traffic")
        _pause_and_resume(h)
        _configured_global_key(h)
        h.section("simple pause: disarm and unconfirmed STOP")
        _preexisting_disarm(h)
        _unconfirmed_stop(h)
        h.section("simple pause: held keyboard and controller gates")
        _gate_held(h)
        _gate_sample_missing(h)
        h.section("simple pause: dry-run and Ctrl+C exit")
        _dry_run(h)
        _ctrl_c(h)
        h.section("simple pause: gate edit handoff")
        _paused_gate_edit(h)
        _gate_edit_with_button_held(h)
        _deferred_arm(h)
        h.section("simple pause: display and resume recovery")
        _environment_recovery(h)
        _display_change_disarms(h)
        h.section("simple pause: context-aware shortcut hints")
        _shortcut_hints(h)
        h.section("simple pause: passive visual sampling cadence")
        _passive_cadence(h)
        h.section("simple pause: inline mouse observation and link recovery")
        _inline_mouse_and_disconnect(h)
