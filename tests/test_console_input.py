"""Verify native console key and focus events with fake Win32 calls."""

from types import SimpleNamespace
from unittest.mock import Mock

from core import console_input


def run(h):
    h.section("console input: native focus and local characters")
    messages = [
        (console_input._FOCUS_EVENT, False),
        (console_input._KEY_EVENT, (True, "в")),
        (console_input._FOCUS_EVENT, False),
        (console_input._FOCUS_EVENT, True),
    ]

    def peek(_handle, _record, _limit, count):
        count._obj.value = bool(messages)
        return True

    def read(_handle, record, _limit, count):
        kind, payload = messages.pop(0)
        record._obj.kind = kind
        if kind == console_input._KEY_EVENT:
            record._obj.event.key.down = payload[0]
            record._obj.event.key.character = ord(payload[1])
            record._obj.event.key.virtual_key = payload[2] if len(payload) > 2 else 0
        else:
            record._obj.event.focus = payload
        count._obj.value = 1
        return True

    kernel = SimpleNamespace(PeekConsoleInputW=Mock(side_effect=peek), ReadConsoleInputW=Mock(side_effect=read),
                             GetConsoleWindow=Mock(return_value=4))
    user = SimpleNamespace(GetForegroundWindow=Mock(return_value=12), GetAncestor=Mock(return_value=4),
                           IsWindowVisible=Mock(return_value=True), GetClassNameW=Mock(return_value=0))
    reader = console_input._WindowsConsole(1, kernel, user)
    h.truthy("the visible classic console and its foreground child are matched", reader.focused())
    user.GetAncestor.return_value = 10
    h.falsy("the visible classic console detects another foreground window", reader.focused())
    user.IsWindowVisible.return_value = False
    h.eq("focus events are consumed without interfering with a local Unicode key", reader(), "в")
    messages.pop()
    h.eq("focus records never turn into dashboard key commands", reader(), "")
    h.falsy("a ConPTY focus-out event is preserved across subsequent reads", reader.focused())
    messages.append((console_input._FOCUS_EVENT, True))
    reader()
    h.truthy("a ConPTY focus-in event restores foreground animation", reader.focused())
    messages.extend((console_input._KEY_EVENT, record) for record in
                    [(True, "p", 80), (True, "P", 80), (True, "з", 80), (False, "\0", 80),
                     (True, "з", 80), (True, "\0", 0x26)])
    h.eq("typematic presses wait for physical release even with layout change",
         [reader(), reader(), reader(), reader()], ["p", "з", "[", ""])
    messages.extend((console_input._KEY_EVENT, record) for record in
                    [(True, "\0", 0x70), (True, "\0", 0x70), (False, "\0", 0x70),
                     (True, "\0", 0x70), (True, "\0", 0x7B), (True, "\0", 0x7C)])
    h.eq("function keys use non-text tokens, debounce repeats and stop at F12",
         [reader(), reader(), reader(), reader()], ["<f1>", "<f1>", "<f12>", ""])
    h.eq("fallback input uses the same keys for navigation and binding",
         [console_input._EXTENDED[code] for code in (0x4B, 0x48, 0x4D, 0x50, 0x3B, 0x44, 0x85, 0x86)],
         ["-", "[", "+", "]", "<f1>", "<f10>", "<f11>", "<f12>"])
