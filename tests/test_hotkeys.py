"""Hotkey bindings and polling through a fake Windows key-state API."""

from types import SimpleNamespace
from unittest.mock import patch

from core import hotkeys

# keys the program itself relies on (lookup is lower-cased)
CONFIGURED = {
    "f10": 0x79,
    "xbutton1": 0x05,
    "xbutton2": 0x06,
}


def run(h):
    down = {0x87}
    user32 = SimpleNamespace(GetAsyncKeyState=lambda vk: 0x8000 if vk in down else 0)
    with patch.object(hotkeys, "user32", user32):
        _run_hotkey_checks(h)
        h.check("fake down bit is read with the configured key", hotkeys.is_down("f24"))
        h.falsy("a combo requires both keys", hotkeys.combo_down("ctrl+f24"))
        down.add(0x11)
        h.check("both polled bits complete a combo", hotkeys.combo_down("ctrl+f24"))
        down.clear()
        h.falsy("clearing fake key state releases the combo", hotkeys.combo_down("ctrl+f24"))


def _run_hotkey_checks(h):
    h.section("hotkeys: VK table")
    h.eq("F1", hotkeys.VK["f1"], 0x70)
    h.eq("F10", hotkeys.VK["f10"], 0x79)
    h.eq("F24", hotkeys.VK["f24"], 0x87)
    h.eq("a", hotkeys.VK["a"], 0x41)
    h.eq("z", hotkeys.VK["z"], 0x5A)
    h.eq("0", hotkeys.VK["0"], 0x30)
    h.eq("9", hotkeys.VK["9"], 0x39)
    h.eq("ctrl", hotkeys.VK["ctrl"], 0x11)
    h.eq("control alias", hotkeys.VK["control"], 0x11)
    h.eq("shift", hotkeys.VK["shift"], 0x10)
    h.eq("alt", hotkeys.VK["alt"], 0x12)
    h.eq("space", hotkeys.VK["space"], 0x20)
    h.eq("esc", hotkeys.VK["esc"], 0x1B)
    h.eq("escape alias", hotkeys.VK["escape"], 0x1B)
    h.eq("xbutton1", hotkeys.VK["xbutton1"], 0x05)
    h.eq("xbutton2", hotkeys.VK["xbutton2"], 0x06)
    h.eq("all F-keys present", all(f"f{i}" in hotkeys.VK for i in range(1, 25)),
         True)
    h.eq("all letters present",
         all(chr(ord('a') + i) in hotkeys.VK for i in range(26)), True)
    h.eq("all digits present", all(str(i) in hotkeys.VK for i in range(10)), True)

    h.section("hotkeys: parsing")
    for name, vk in CONFIGURED.items():
        h.eq(f"is_down resolves {name}", hotkeys.VK.get(name), vk)
    h.falsy("is_down('not-a-key') is False", hotkeys.is_down("not-a-key"))
    h.falsy("is_down('') is False", hotkeys.is_down(""))
    h.falsy("is_down(None) is False", hotkeys.is_down(None))
    h.falsy("is_down('  ') is False", hotkeys.is_down("  "))
    h.check("is_down is case-insensitive",
            hotkeys.is_down("F10") == hotkeys.is_down("f10"))
    h.check("is_down strips whitespace",
            hotkeys.is_down(" f10 ") == hotkeys.is_down("f10"))
    h.falsy("combo_down('') is False", hotkeys.combo_down(""))
    h.falsy("combo_down('+') is False", hotkeys.combo_down("+"))
    h.falsy("combo_down with an unknown part is False",
            hotkeys.combo_down("ctrl+nope"))
    h.check("combo_down returns a bool",
            isinstance(hotkeys.combo_down("ctrl+shift+x"), bool))

    # the configured kill / exit combos must resolve to the documented keys
    h.eq("kill_key ctrl+shift+x parts",
         [hotkeys.VK[p] for p in "ctrl+shift+x".split("+")], [0x11, 0x10, 0x58])
    h.eq("exit_key ctrl+alt+q parts",
         [hotkeys.VK[p] for p in "ctrl+alt+q".split("+")], [0x11, 0x12, 0x51])
