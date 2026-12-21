"""Console-only editing and portable settings. No live input, profiles or devices."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

from core import config, profiles
from core.profiles import transfer
from core.ui import editor as editor_mod
from core.ui.editor import Editor


def _palette():
    return [entry for entry in editor_mod._COLORS if entry]


def _type(editor, keys):
    for key in keys:
        editor.handle(key)


def _rows(editor):
    return " ".join(label + " " + value for label, value, _ in editor.screen()[1])


def _visual(h, cfg):
    h.section("settings: staged appearance and capture limit")
    editor = Editor(cfg, "settings")
    h.truthy("critical trigger settings are editable in S",
             {"color_tolerance", "zone_width", "zone_height", "delay_min_ms",
              "delay_max_ms", "hold_min_ms", "hold_max_ms",
              "max_clicks_per_sec"} <= set(editor.draft))
    h.eq("new config starts at the 60 FPS default", editor.draft["capture_fps"], 60)
    _type(editor, "а")
    for expected in (75, 90, 120, 144, 240, 30, 60):
        editor.handle("+")
        h.eq(f"next frame limit {expected}", editor.draft["capture_fps"], expected)
    editor.handle("+")
    h.truthy("new FPS stays staged", editor.draft["capture_fps"] == 75 and cfg["capture_fps"] == 60)
    _type(editor, "мс12")
    editor.handle("\r")
    h.truthy("short colour is rejected", editor.page == "color" and editor.error)
    _type(editor, "фисв")
    h.eq("Russian physical keys preview the custom RGB", editor.draft["ui_color"], "#12ABCD")
    editor.handle("\x1b")
    h.eq("Escape restores the previous colour", editor.draft["ui_color"], "")
    _type(editor, "c#33e5d3\r")
    h.eq("hex colour accepted only into the draft", editor.draft["ui_color"], "#33E5D3")
    h.eq("active theme stays unchanged", cfg["ui_color"], "")
    _type(editor, "cffee00\x1b")
    h.eq("nested escape also restores a staged colour", editor.draft["ui_color"], "#33E5D3")
    for field in ("ui_stripe_width", "ui_glow", "ui_motion", "ui_density", "ui_intro"):
        editor.handle("]")
        editor.handle("+")
        h.truthy(f"{field} previews locally", editor.draft[field] != cfg[field] and editor.screen()[1])
    editor.handle("\r")
    h.truthy("review advertises immediate application",
             "60 FPS → 75 FPS" in _rows(editor) and "без перезапуска" in _rows(editor))
    changes = editor.handle("\r")
    h.eq("only changed settings can be applied", set(changes),
         {"capture_fps", "ui_color", "ui_stripe_width", "ui_glow", "ui_motion", "ui_density", "ui_intro"})

    editor = Editor(cfg, "settings")
    editor._jump("color")
    palette_colour = list(editor.draft["color"])
    editor.handle("+")
    h.truthy("the target colour cycles through the palette",
             editor.draft["color"] != palette_colour and editor.draft["color"] in
             [[int(c[1:3], 16), int(c[3:5], 16), int(c[5:7], 16)] for c in _palette()])
    editor._jump("color")
    editor.handle("c")
    h.eq("C opens exact entry for the target colour", editor.page, "color")
    _type(editor, "112233\r")
    h.eq("the target colour accepts exact RGB", editor.draft["color"], [0x11, 0x22, 0x33])
    editor._jump("zone")
    radius = editor.draft["zone"]
    editor.handle("+")
    h.eq("zone radius is editable", editor.draft["zone"], radius + 1)
    editor.handle("\r")
    h.truthy("trigger settings apply without restarting",
             "без перезапуска" in _rows(editor))
    editor = Editor(cfg, "settings")
    _type(editor, "v+[[[+")
    h.eq("changing a palette clears the custom override", editor.draft["ui_color"], "")
    h.eq("Escape discards the whole draft", editor.handle("\x1b"), {})


def _sample(h, cfg):
    h.section("settings: colour picked from the zone")
    import numpy as np

    editor = Editor(cfg, "settings")
    editor._jump("color")
    editor.handle("c")
    frame = np.zeros((10, 10, 4), dtype=np.uint8)
    frame[:, :, 0] = 30     # B
    frame[:, :, 1] = 20     # G
    frame[:, :, 2] = 10     # R
    frame[:, :, 3] = 255
    capture = Mock()
    capture.grab.return_value = frame
    with patch.object(editor.cfg, "zone_px", return_value=(10, 10)), \
            patch.object(editor.cfg, "zone_offset", return_value=(0, 0)), \
            patch("core.screen.make_capture", return_value=capture):
        editor.handle("t")
    h.eq("T fills the draft with the zone colour", editor.draft["color"], [10, 20, 30])
    h.truthy("the sample closes its capture", capture.close.called)
    with patch("core.screen.make_capture", side_effect=RuntimeError("no display")):
        editor.handle("t")
    h.truthy("a failed sample keeps the previous colour and explains it",
             editor.draft["color"] == [10, 20, 30] and "зону" in editor.error)


def _bind(h, cfg):
    h.section("settings: non-blocking local button assignment")
    editor = Editor(cfg, "settings")
    is_down = Mock(return_value=False)
    editor.poll_bind(is_down)
    editor.handle("и")
    editor.poll_bind(is_down)
    h.falsy("no key sampling outside paused assignment", is_down.called)
    h.truthy("active sessions ask for manual pause", "Нажмите P" in _rows(editor))
    editor.paused = True
    h.falsy("held buttons are not assigned on entry", editor.poll_bind(lambda k: k == "left"))
    editor.poll_bind(lambda _: False)
    h.truthy("more than one button is reported",
             editor.poll_bind(lambda k: k in ("xbutton1", "rctrl")) and editor.error)
    h.falsy("release is required for a subsequent press", editor.poll_bind(lambda k: k == "xbutton1"))
    editor.poll_bind(lambda _: False)
    h.truthy("one physical mouse button accepted", editor.poll_bind(lambda k: k == "xbutton1"))
    h.eq("detected gate staged without changing session",
         (editor.page, editor.draft["gate_button"], cfg["gate_button"]), ("settings", "xbutton1", "xbutton2"))
    _type(editor, "b]")
    editor.paused = False
    editor.handle("<f5>")
    h.eq("function keys also require pause", editor.draft["toggle_key"], "")
    editor.paused = True
    editor.handle("<f5>")
    h.eq("F5 selected for global controller toggle", editor.draft["toggle_key"], "f5")
    _type(editor, "b]")
    editor.handle("<f5>")
    h.truthy("duplicate function key is rejected", editor.error and editor.page == "bind")
    editor.poll_bind(lambda _: False)
    _type(editor, "b[\b")
    h.eq("Backspace removes only the optional toggle", editor.draft["toggle_key"], "")
    _type(editor, "b\x1b")
    h.eq("Escape only leaves the binding page", editor.page, "settings")
    editor.handle("\r")
    h.truthy("binding review explains restart", "перезапустится" in _rows(editor))
    h.eq("changes require separate confirmation", editor.handle("\r"),
         {"gate_button": "xbutton1"})


def _exchange(h, cfg, destination):
    h.section("settings: export review, rollback and import")
    editor = Editor(cfg, "profiles")
    editor.handle("ш")
    h.truthy("missing import gives the expected file name", transfer.FILENAME in editor.error)
    editor.handle("у")
    h.truthy("export first previews the exact settings",
             editor.page == "export" and not destination.exists() and "60 FPS" in _rows(editor))
    editor.handle("\x1b")
    h.falsy("cancel never writes an export", destination.exists())
    _type(editor, "e\r")
    fields = transfer.read(cfg.path)
    h.eq("all and only portable fields exported", fields, profiles.snapshot(cfg.data))
    raw = destination.read_bytes()
    h.falsy("export contains no secrets, identity, names or switches",
            any(name in raw for name in (b"secret", b"hid_", b"profile_name", b"private",
                                        b"auth_key", b"target_process", b"dry_run", b"always_enabled")))
    editor.handle("e")
    h.truthy("overwrite is clearly labelled", "Заменить" in _rows(editor))
    with patch.object(config.os, "replace", side_effect=OSError("disk")):
        editor.handle("\r")
    h.truthy("failed atomic replacement preserves the previous file",
             editor.error and destination.read_bytes() == raw and not list(destination.parent.glob("*.tmp")))
    updated = {**fields, "capture_fps": 90, "ui_color": "#ABCDEF"}
    transfer.write(cfg.path, updated, previous=fields)
    editor.handle("\r")
    h.truthy("stale overwrite cancels", editor.error and transfer.read(cfg.path) == updated)
    _type(editor, "\x1bi")
    h.truthy("import shows only changed fields",
             "60 FPS → 90 FPS" in _rows(editor) and "Монитор" not in _rows(editor))
    editor.handle("\x1b")
    h.eq("cancelled import resets draft and live preview", editor.draft, editor.original)
    editor.handle("i")
    destination.write_bytes(raw)
    h.truthy("changed import cannot be confirmed", editor.handle("\r") is None and editor.error)
    transfer.write(cfg.path, updated, previous=fields)
    _type(editor, "\x1bi")
    changes = editor.handle("\r")
    h.eq("confirmed import is a scoped diff", changes, {"capture_fps": 90, "ui_color": "#ABCDEF"})
    config.update_profile_fields(cfg.path, changes)
    disk = config.load(cfg.path)
    h.eq("unrelated device settings are preserved", (disk["hid_serial"], disk["capture_fps"]),
         ("private-device", 90))
    try:
        destination.with_name("alias.json").hardlink_to(destination)
    except OSError:
        h.skip("hard links", "filesystem does not support hard links")
    else:
        h.raises("exchange file must not share an inode", ValueError, transfer.read, cfg.path)
        destination.with_name("alias.json").unlink()


def _reject(h, cfg, destination):
    h.section("settings: untrusted exchange files")
    doc = json.loads(destination.read_bytes())
    fields = doc["settings"]
    for name, changes in (
            ("secret", {"auth_key": "anything"}), ("unknown", {"next": 0}),
            ("unsafe mode", {"always_enabled": True}), ("disable gate", {"gate_button": "none"}),
            ("out of range", {"monitor": -1}), ("unsupported rate", {"capture_fps": 61}),
            ("wrong integer type", {"capture_fps": 60.0}), ("wrong boolean", {"ui_intro": 1}),
            ("invalid RGB", {"ui_color": "#001100\x1b"}), ("hidden characters", {"gate_button": "\nRMB"}),
            ("conflicting key", {"toggle_key": "0x50"}), ("system key", {"toggle_key": "0x5B"}),
            ("nested object", {"ui_speed": {}}),
            ("conflicting display modes", {"ui_mini": True, "ui_compact": True})):
        bogus = {**fields, **changes}
        content = {**doc, "settings": bogus, "sha256": transfer._digest(bogus)}
        destination.write_text(json.dumps(content), encoding="utf-8")
        h.raises(f"reject {name} even with a recomputed hash", ValueError, transfer.read, cfg.path)
    for name, content in (
            ("oversize", b" " * 16385), ("nesting", b"[" * 1500 + b"]" * 1500),
            ("invalid text", b"\xff"),
            ("duplicate keys", json.dumps(doc).replace(
                f'"version": {transfer._VERSION}',
                f'"version": {transfer._VERSION + 1}, "version": {transfer._VERSION}').encode()),
            ("damaged digest", json.dumps({**doc, "sha256": "0" * 64}).encode()),
            ("unsupported version", json.dumps({**doc, "version": True}).encode()),
            ("extra metadata", json.dumps({**doc, "description": "extra"}).encode())):
        destination.write_bytes(content)
        h.raises(f"reject {name}", ValueError, transfer.read, cfg.path)
    editor = Editor(cfg, "profiles")
    editor.handle("e")
    h.truthy("invalid existing file is never overwritten", editor.error and destination.read_bytes() == content)
    h.raises("do not use current config as an exchange file", ValueError, transfer.read, destination)


def run(h):
    with TemporaryDirectory() as folder:
        root = Path(folder)
        cfg = config.Config(root / "config.json", {**config.DEFAULTS, "hid_serial": "private-device",
                                                  "target_process": "secret", "dry_run": True})
        cfg.save()
        old = {key: cfg[key] for key in profiles._V25_KEYS if key in profiles.FIELDS}
        old["ai_key"] = "rmb"
        old["ui_theme"] = "mint"
        path = profiles._path(cfg.path)
        path.write_text(json.dumps({"preset": old}), encoding="utf-8")
        original = path.read_bytes()
        h.eq("2.5 presets gain default settings in memory", profiles.presets(cfg.path),
             {"preset": profiles.snapshot(old)})
        h.eq("migration never rewrites older presets", path.read_bytes(), original)
        _visual(h, cfg)
        _sample(h, cfg)
        _bind(h, cfg)
        _exchange(h, cfg, root / transfer.FILENAME)
        _reject(h, cfg, root / transfer.FILENAME)
