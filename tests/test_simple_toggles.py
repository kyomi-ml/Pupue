"""Terminal-local T toggle: colour trigger on/off."""

import os
import tempfile
from pathlib import Path
from unittest.mock import Mock, patch

from tests.test_simple import make_cfg, make_trigger


class ToggleRig:
    def __init__(self, **options):
        self.trigger, self.link, self.capture, self.keys = make_trigger(
            make_cfg(**options))
        self.now = 100.0
        self.character = ""
        self.trigger.clock = lambda: self.now
        self.trigger.console_key = lambda: self.character

    def tick(self, character=""):
        self.now += 0.25
        self.character = character
        self.trigger.tick()


def _trigger_toggle(h):
    rig = ToggleRig()
    trigger, link, capture = rig.trigger, rig.link, rig.capture
    h.check("the armed fake session starts", trigger.setup())
    h.check("the colour trigger starts on", trigger.trigger_on)

    rig.tick("T")
    h.falsy("terminal T turns the colour trigger off", trigger.trigger_on)
    h.check("the board is told there is no colour",
            link.trigger_states and link.trigger_states[-1][0] is False)
    grabs = capture.grab_calls
    rig.tick()
    rig.tick()
    h.eq("a disabled trigger stops grabbing the screen", capture.grab_calls, grabs)

    # A held key sends typematic repeats; only the first one may act.
    rig.keys.down.add("t")
    rig.tick("t")
    h.check("a new press turns the trigger back on", trigger.trigger_on)
    rig.tick("t")
    rig.tick("t")
    h.check("repeats while the key is held do not oscillate the trigger",
            trigger.trigger_on)
    h.check("capture resumes", capture.grab_calls > grabs)

    rig.keys.down.clear()
    rig.tick()
    rig.tick("t")
    h.falsy("after a release the next press toggles again", trigger.trigger_on)
    trigger.stop()


def _hotkeys_are_terminal_only(h):
    rig = ToggleRig()
    trigger = rig.trigger
    trigger.setup()
    # The physical keyboard alone must not touch the trigger.
    rig.keys.down.add("t")
    rig.tick()
    h.check("globally held T changes nothing", trigger.trigger_on)


def _diag_toggle(h):
    rig = ToggleRig()
    trigger = rig.trigger
    trigger.setup()
    h.falsy("diagnostics start off", trigger._diag_on)

    rig.keys.down.add("d")
    rig.tick("D")
    h.check("terminal D turns diagnostics on", trigger._diag_on)
    h.check("the first snapshot is collected", bool(trigger._diag_rows))
    h.eq("the diagnostic screen starts with session state", trigger._diag_rows[0][0], "Session")
    h.check("the snapshot includes the board line",
            any(row[0] == "Board" for row in trigger._diag_rows))

    rig.tick("d")
    rig.tick("d")
    h.check("held D does not flip diagnostics repeatedly", trigger._diag_on)
    rig.keys.down.clear()
    rig.tick()
    rig.tick("d")
    h.falsy("the next D press turns diagnostics off", trigger._diag_on)
    h.eq("rows are cleared when diagnostics are off", trigger._diag_rows, [])


def _diagnostic_report(h):
    from core import diagnostics

    rig = ToggleRig(dry_run=True)
    trigger = rig.trigger
    trigger.panel = Mock(closed=False)
    trigger.setup()
    for i in range(diagnostics.SAMPLE_LIMIT + 10):
        trigger._measurements.observe("capture", i)
    summary = trigger._measurements.summary()["capture"]
    h.eq("latency uses the last 256 samples and nearest-rank percentiles", summary, (256, 137, 253))
    with tempfile.TemporaryDirectory(prefix="pupue-report-test-") as temp, patch.dict(os.environ, LOCALAPPDATA=temp):
        folder = Path(temp) / "Pupue" / "reports"
        rig.tick("r")
        h.falsy("R outside the Diagnostics screen creates no report", folder.exists())
        rig.tick("d")
        h.eq("D uses a separate screen heading", trigger.panel.render.call_args.kwargs["heading"], "Diagnostics")
        rig.tick("p")
        rig.tick("r")
        report = next(folder.glob("pupue-*.txt"))
        text = report.read_text(encoding="utf-8")
        h.check("the local report includes the paused status and stage distributions",
                "Paused" in text and "Screen capture" in text and "p95" in text)
        h.falsy("the report excludes configured paths and auth fields",
                "secret-model-file" in text or "auth_key" in text)
        h.eq("diagnostics and reporting in dry-run did not open the controller", rig.link.connect_calls, 0)
        rig.tick("\x1b")
        h.falsy("Escape returns to the Dashboard", trigger._diag_on)


def run(h):
    from contextlib import redirect_stdout
    from io import StringIO

    h.section("simple: T toggle")
    _trigger_toggle(h)
    _hotkeys_are_terminal_only(h)
    with redirect_stdout(StringIO()):
        _diag_toggle(h)
        _diagnostic_report(h)
