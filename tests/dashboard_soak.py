"""Time the animated terminal renderer with fake inputs, no desktop/HID access."""
import argparse
import json
import os
import time
from unittest.mock import patch

from core.terminal_panel import TerminalPanel
from core.ui.async_panel import AsyncPanel
from core.runtime.pacing import FramePacer
from core.runtime.journal import Session
from tests.test_simple import make_cfg, make_trigger


class TerminalSink:
    encoding = "utf-8"
    writes = characters = 0

    def write(self, text):
        self.characters += len(text)
        self.writes += 1
        return len(text)

    def flush(self):
        pass


def main(seconds):
    sink = TerminalSink()
    controller, link, _, _ = make_trigger(make_cfg(dry_run=True))
    start = time.perf_counter()
    layout = [122, 32]
    focused = [True]
    panel = AsyncPanel(TerminalPanel(sink, lambda: None, lambda: os.terminal_size(layout),
                                     animate=True, focus=lambda: focused[0]))
    controller.panel = panel
    # Sample in memory only. Do not start the real session file or recovery index.
    controller._recorder = Session(controller)
    performance = controller._recorder.performance
    next_sample = start + 1
    inputs = []
    controller.console_key = lambda: inputs.pop(0) if inputs else ""
    controller.console_key.edge_events = True
    actions = ("h", "\x1b", "s", "]", "\x1b", "u", "\x1b", "k", "d", "]",
               "[", "d", "p", "", "p", "k", "/", "г", "р", "\r", "", "", "\x1b", "\x1b",
               "/", "l", "o", "\r", "", "", "\x1b", "\x1b")
    seen = set()
    iterations = 0
    next_action = start
    action_index = 0
    max_draw = 0
    try:
        with (patch("core.simple._foreground_process", side_effect=AssertionError("unexpected process read")),
              patch.object(panel, "cpu_history", return_value=(14, 22, 38, 21, 12))):
            assert controller.setup()
            controller._frame_pacer = FramePacer()
            while time.perf_counter() - start < seconds:
                now = time.perf_counter()
                if now >= next_action:
                    inputs.append(actions[action_index % len(actions)])
                    action_index += 1
                    next_action += 0.5
                    layout[:] = ((122, 32), (57, 18), (80, 25))[action_index // 5 % 3]
                    focused[0] = action_index % 5 != 0
                controller.tick()
                if now >= next_sample:
                    next_sample += 1
                    performance.sample(controller, now)
                draw = time.perf_counter()
                controller._draw()
                max_draw = max(max_draw, time.perf_counter() - draw)
                iterations += 1
                menu = controller._palette_menu
                seen.add((menu.detail or "commands") if menu else
                         "help" if controller._help_open else controller._editor.page if controller._editor
                         else "diagnostics" if controller._diag_on else "paused" if controller.paused else "main")
                if panel.closed or controller._exit:
                    raise RuntimeError("panel exited before deadline")
                time.sleep(0.005)
    finally:
        controller.stop()
        panel.close()
    if panel.error:
        raise RuntimeError(f"terminal worker failed: {panel.error}")
    renders = sink.writes - 1  # Ignore the final restore sequence.
    result = dict(elapsed_s=round(time.perf_counter() - start, 3), renders=renders, ticks=iterations,
                  max_draw_ms=round(max_draw * 1000, 3), commands=action_index,
                  screens=sorted(seen), process=performance.latest,
                  frames=controller._frames, errors=controller._errors)
    print(json.dumps(result, indent=2))
    if seconds >= 10 and not {"diagnostics", "paused", "help", "main"} <= seen:
        raise RuntimeError("missing views")
    if seconds >= 12 and "performance" not in seen:
        raise RuntimeError("missing graphs")
    if seconds >= 16 and ("load" not in seen or not performance.latest["cpu"]):
        raise RuntimeError("missing process view or counters")
    if controller._errors or not controller._frames or renders < seconds or link.trigger_states:
        raise RuntimeError("invalid terminal run")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=int, default=300, choices=range(1, 601), metavar="N")
    main(parser.parse_args().seconds)
