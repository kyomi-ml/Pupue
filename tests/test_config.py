"""Config: loading, validation, clamping, save/reload, hot-reload watch."""

import json
import os
import random
import tempfile
from pathlib import Path
from unittest.mock import patch

from core import config as config_mod


def _tmp_config(data=None, raw=None):
    d = tempfile.mkdtemp(prefix="pupue-cfg-")
    path = os.path.join(d, "config.json")
    if raw is not None:
        with open(path, "w", encoding="utf-8") as f:
            f.write(raw)
    elif data is not None:
        with open(path, "w", encoding="utf-8") as f:
            json.dump(data, f)
    return path


def run(h):
    h.section("config: loading")
    cfg = config_mod.load(_tmp_config())          # file does not exist
    missing = [k for k in config_mod.DEFAULTS if k not in cfg.data]
    h.eq("missing file -> all defaults present", missing, [])
    h.eq("default trigger_mode", cfg.get("trigger_mode"), "edge")
    h.eq("default values are not shared/mutated",
         config_mod.DEFAULTS["color"], [250, 100, 250])

    path = _tmp_config({"zone": 9, "click_pause_chance": 0.5, "custom_key": "x"})
    warns = []
    cfg = config_mod.load(path, warn_cb=warns.append)
    h.eq("override applied", cfg.get("zone"), 9)
    h.eq("float override applied", cfg.get("click_pause_chance"), 0.5)
    h.eq("unknown key kept", cfg.get("custom_key"), "x")
    h.check("unknown key reported", any("custom_key" in w for w in warns))

    warns = []
    cfg = config_mod.load(_tmp_config(raw="{ not json"), warn_cb=warns.append)
    h.eq("corrupt json -> defaults", cfg.get("zone"), config_mod.DEFAULTS["zone"])
    h.check("corrupt json warned", bool(warns))

    warns = []
    cfg = config_mod.load(_tmp_config(raw="[1, 2, 3]"), warn_cb=warns.append)
    h.check("non-object json warned", bool(warns))

    h.section("config: recover invalid input")
    path = Path(_tmp_config())
    backup = path.with_suffix(".json.bak")
    backup.write_text('{"zone": 23, "dry_run": true}', encoding="utf-8")
    h.eq("missing main file recovers from backup", config_mod.load(path).get("zone"), 23)
    if os.name == "nt":
        path.write_text('{"zone": 13}', encoding="utf-8")
        original_read = Path.read_bytes
        denied = False

        def transient_read(current):
            nonlocal denied
            if current == path and not denied:
                denied = True
                raise PermissionError("transient file sharing error")
            return original_read(current)

        warnings = []
        with patch.object(Path, "read_bytes", transient_read):
            loaded = config_mod.load(path, warn_cb=warnings.append)
        h.eq("a sharing conflict does not load a stale backup", loaded.zone(), 13)
        h.eq("successful read retry raises no warning", warnings, [])
    for label, content in (
        ("invalid UTF-8", b'{"value": "\xff"}'),
        ("non-object JSON", b'[]'),
        ("NaN literal", b'{"click_pause_chance": NaN}'),
        ("overflowing exponent", b'{"zone": 1e309}'),
    ):
        path.write_bytes(content)
        recovered = config_mod.load(path)
        h.eq(f"{label} recovers from backup without a warning callback",
             (recovered.get("zone"), recovered.get("dry_run")), (23, True))
    backup.write_bytes(b'\xff')
    warns = []
    h.eq("invalid main and backup fall back to defaults",
         config_mod.load(path, warn_cb=warns.append).get("zone"),
         config_mod.DEFAULTS["zone"])
    h.check("warning explains the failed backup", any("backup also failed" in w for w in warns))

    h.section("config: validation / clamping")
    data, warn = config_mod.validate({
        "trigger_mode": "HOLD", "capture_backend": "DXGI",
        "zone": 0, "poll_ms": 0,
        "auth_key": "0xDEADBEEF", "xor_key": 300,
        "max_clicks_per_sec": 9999,
        "click_pause_chance": 2.0, "color_tolerance": -5,
        "log_level": "nope", "hid_vid": 4152, "hid_pid": "bogus",
        "delay_min_ms": 30, "delay_max_ms": 10, "hold_min_ms": 0, "hold_max_ms": 0,
        "noise_min_gap_ms": 900, "noise_max_gap_ms": 100,
        "toggle_key": "   ", "always_enabled": "yes", "noise_enabled": "no",
        "dry_run": 1,
        "color": "250, 100, 250",
    })
    h.eq("enum case-normalised (trigger_mode)", data["trigger_mode"], "hold")
    h.eq("old DXGI profiles use MSS", data["capture_backend"], "mss")
    h.eq("zone clamped to >= 1", data["zone"], 1)
    h.eq("max_clicks_per_sec clamped to the board's 40/s ceiling",
         data["max_clicks_per_sec"], 40)
    h.check("auth_key kept (32-bit)", data["auth_key"] == "0xDEADBEEF",
            data["auth_key"])
    h.falsy("the obsolete xor_key is dropped", "xor_key" in data)
    h.check("the obsolete xor_key is reported",
            any("xor_key" in w for w in warn))
    h.eq("poll_ms clamped to >= 1", data["poll_ms"], 1)
    h.eq("click_pause_chance clamped to 1.0", data["click_pause_chance"], 1.0)
    h.eq("color_tolerance clamped to 0", data["color_tolerance"], 0)
    h.eq("bad log_level -> INFO", data["log_level"], "INFO")
    h.eq("numeric VID normalised", data["hid_vid"], "0x1038")
    h.eq("bad PID -> default", data["hid_pid"],
         f"0x{config_mod.DEFAULT_PID:04X}")
    h.eq("delay_max bumped above delay_min", data["delay_max_ms"], 31)
    h.eq("hold_min clamped to >= 1", data["hold_min_ms"], 1)
    h.eq("hold_max bumped above hold_min", data["hold_max_ms"], 2)
    h.eq("noise gaps swapped into order",
         (data["noise_min_gap_ms"], data["noise_max_gap_ms"]), (100, 900))
    # toggle_key is optional: a blank value means "no arm/disarm key, the
    # trigger is always active" and must NOT be replaced by a default
    h.eq("a blank toggle_key stays blank (always active)", data["toggle_key"], "")
    retired, _ = config_mod.validate(dict(kill_key="ctrl+shift+x",
                                          panic_key="ctrl+alt+backspace",
                                          exit_key="ctrl+alt+q"))
    h.falsy("retired shortcuts are ignored",
            {"kill_key", "panic_key", "exit_key"}.intersection(retired))
    h.eq("'yes' -> True", data["always_enabled"], True)
    h.eq("'no' -> False", data["noise_enabled"], False)
    h.eq("int 1 -> True (dry_run)", data["dry_run"], True)
    h.eq("color parsed from 'r,g,b'", data["color"], [250, 100, 250])
    h.check("validation produced warnings", len(warn) >= 10)
    data, _ = config_mod.validate({
        "color": "inf,0,0", "click_pause_chance": "nan", "zone": float("inf"),
        "log_to_file": float("nan"),
    })
    for key in ("color", "click_pause_chance", "zone", "log_to_file"):
        h.eq(f"non-finite {key} uses its default", data[key], config_mod.DEFAULTS[key])

    h.section("config: no warnings on a clean default file")
    data, warn = config_mod.validate(dict(config_mod.DEFAULTS))
    h.eq("a fresh default config validates silently", warn, [])
    data, warn = config_mod.validate({"config_seal": "deadbeef"})
    h.falsy("the internal config_seal key is not 'unknown'",
            any("config_seal" in w for w in warn))

    h.section("config: a v4 seal survives loading")
    from core import integrity
    sealed = integrity.seal(dict(config_mod.DEFAULTS, zone=9, max_frame_age_ms=12))
    sealed_path = _tmp_config(sealed)
    loaded = config_mod.load(sealed_path)
    h.check("a profile sealed before 3.1.9 still verifies after loading",
            integrity.check(loaded.data)[0])

    h.section("config: gate codes are canonicalised, not dropped")
    h.eq('"1" means LMB, not XButton2',
         config_mod.Config("x", {"gate_button": "1"}).gate_button(), "0x01")
    h.eq('"6" means XButton2',
         config_mod.Config("x", {"gate_button": "6"}).gate_button(), "0x06")
    h.eq('"off" disables the gate',
         config_mod.Config("x", {"gate_button": "off"}).gate_button(), "none")
    h.eq('"disabled" disables the gate',
         config_mod.Config("x", {"gate_button": "disabled"}).gate_button(),
         "none")
    h.eq('"0x06" stays canonical',
         config_mod.Config("x", {"gate_button": "0x06"}).gate_button(), "0x06")
    h.eq("expected_build accepts hex",
         config_mod.Config("x", {"expected_build": "0x1234"})
         .expected_build(), 0x1234)
    h.eq("a blank expected_build means any build",
         config_mod.Config("x", {"expected_build": ""}).expected_build(), 0)
    h.eq("monitor defaults to the primary display",
         config_mod.Config("x", {}).monitor(), 1)
    h.eq("monitor accepts a numeric string",
         config_mod.Config("x", {"monitor": "2"}).monitor(), 2)
    h.eq("zone offsets are read as a pair",
         config_mod.Config("x", {"zone_offset_x": "12",
                                 "zone_offset_y": "-4"}).zone_offset(),
         (12, -4))

    h.section("config: auth key handling")
    data, warn = config_mod.validate({"auth_key": ""})
    h.eq("an empty auth_key falls back to the default",
         data["auth_key"], f"0x{config_mod.DEFAULT_AUTH_KEY:08X}")
    h.check("the fallback is reported", any("auth_key" in w for w in warn))
    data, warn = config_mod.validate({"auth_key": 0x1FFFFFFFF})
    h.eq("an oversized auth_key falls back to the default",
         data["auth_key"], f"0x{config_mod.DEFAULT_AUTH_KEY:08X}")
    data, _ = config_mod.validate({"auth_key": 4660})
    h.eq("a decimal auth_key is normalised to hex",
         data["auth_key"], "0x00001234")
    cfgk = config_mod.Config("x", {"auth_key": "0x00001234"})
    h.eq("Config.auth_key() reads it", cfgk.auth_key(), 0x1234)
    h.eq("Config.auth_key() survives garbage",
         config_mod.Config("x", {"auth_key": "nope"}).auth_key(),
         config_mod.DEFAULT_AUTH_KEY)
    h.eq("Config.max_clicks_per_sec() default",
         config_mod.Config("x", {}).max_clicks_per_sec(), 12)

    h.section("config: colour parsing")
    h.eq("#rrggbb", config_mod.parse_color("#ff0080", [0, 0, 0]), [255, 0, 128])
    h.eq("#rgb shorthand", config_mod.parse_color("#f0a", [0, 0, 0]), [255, 0, 170])
    h.eq("list", config_mod.parse_color([1, 2, 3], [0, 0, 0]), [1, 2, 3])
    h.eq("floats rounded down", config_mod.parse_color(["4.9", "5.1", "6.0"],
                                                       [0, 0, 0]), [4, 5, 6])
    h.eq("clamped to 0..255", config_mod.parse_color([-5, 300, 7], [0, 0, 0]),
         [0, 255, 7])
    h.eq("garbage -> default", config_mod.parse_color("nope", [9, 9, 9]), [9, 9, 9])
    h.eq("too-short list -> default", config_mod.parse_color([1, 2], [9, 9, 9]),
         [9, 9, 9])

    h.section("config: save / reload")
    path = _tmp_config({"zone": 7})
    cfg = config_mod.load(path)
    cfg.data["zone"] = 11
    cfg.data["click_pause_chance"] = 0.75
    cfg.save()
    h.falsy("no .tmp file left behind", os.path.exists(path + ".tmp"))
    again = config_mod.load(path)
    h.eq("save/reload keeps zone", again.get("zone"), 11)
    h.eq("save/reload keeps a float", again.get("click_pause_chance"), 0.75)
    h.check("saved file is valid json",
            isinstance(json.load(open(path, encoding="utf-8")), dict))

    legacy = config_mod.load(_tmp_config({"zone": 7, "ai_key": "lctrl",
                                          "ai_enabled": True,
                                          "target_process": "game.exe",
                                          "overlay_enabled": True, "tray_enabled": True,
                                          "show_zone_marker": True,
                                          "max_frame_age_ms": 12}))
    h.eq("retired keys still load from an old profile", legacy.get("ai_key"), "lctrl")
    legacy.save()
    saved = json.load(open(legacy.path, encoding="utf-8"))
    h.eq("the legacy frame-age value is kept for the seal",
         saved.get("max_frame_age_ms"), 12)
    h.falsy("retired keys are dropped on save",
            config_mod.RETIRED_KEYS and any(k in saved for k in config_mod.RETIRED_KEYS))

    h.section("config: keep a usable backup during repair")
    repair = Path(_tmp_config(raw="{broken"))
    backup = repair.with_suffix(".json.bak")
    good = b'{"zone": 23}'
    backup.write_bytes(good)
    repaired = config_mod.load(repair)
    repaired.data["zone"] = 24
    with patch.object(config_mod.os, "replace", side_effect=OSError("test replace failure")):
        h.raises("replacement failure reaches the caller", OSError, repaired.save)
    h.eq("failed replacement preserves the main file", repair.read_text(encoding="utf-8"),
         "{broken")
    h.eq("failed replacement preserves the backup", backup.read_bytes(), good)
    h.eq("unique temporary file is cleaned up on failure", list(repair.parent.glob("*.tmp")), [])
    repaired.save()
    h.eq("successful repair keeps the last good backup", backup.read_bytes(), good)
    h.eq("successful repair writes the updated settings", config_mod.load(repair).get("zone"), 24)
    repaired.data["zone"] = 25
    repaired.save()
    h.eq("a later save rotates the corrected configuration into the backup",
         config_mod.load(backup).get("zone"), 24)

    cfg2 = config_mod.Config(path, dict(cfg.data))
    h.eq("Config.zone()", cfg2.zone(), 11)
    h.eq("zone_px falls back to the square 2*zone",
         cfg2.zone_px(), (22, 22))
    h.eq("Config.vid()", cfg2.vid(), cfg2.vid())
    h.eq("Config.timing() length", len(cfg2.timing()), 4)
    bad = config_mod.Config(path, {"zone": "x", "hold_click_interval_ms": "x"})
    h.eq("Config.zone() survives garbage", bad.zone(), 5)
    h.eq("zone_px survives garbage", bad.zone_px(), (10, 10))
    h.eq("zone_px honours an explicit non-square box",
         config_mod.Config("x", {"zone": 5, "zone_width": 3,
                                 "zone_height": 10}).zone_px(), (3, 10))
    h.eq("zone_px falls back per axis when only one is set",
         config_mod.Config("x", {"zone": 5, "zone_height": 10}).zone_px(),
         (10, 10))
    h.eq("zone_px never goes below 1 px",
         config_mod.Config("x", {"zone": 5, "zone_width": -4,
                                 "zone_height": "-9"}).zone_px(), (10, 10))
    h.check("Config.interval_s() survives garbage", bad.interval_s() >= 0.0)

    h.section("config: natural interval / noise gap")
    cfg = config_mod.load(_tmp_config({
        "hold_click_interval_ms": 150, "interval_jitter_ms": 0,
        "click_pause_chance": 0.0, "click_pause_extra_ms": 90,
        "noise_min_gap_ms": 120, "noise_max_gap_ms": 600}))
    vals = [cfg.natural_interval_s() for _ in range(50)]
    h.eq("no jitter -> constant interval", len(set(vals)), 1)
    h.near("interval equals base", vals[0], 0.150, 1e-9)

    cfg = config_mod.load(_tmp_config({
        "hold_click_interval_ms": 100, "interval_jitter_ms": 25,
        "click_pause_chance": 0.0}))
    vals = [cfg.natural_interval_s() for _ in range(400)]
    h.check("jitter varies the interval", len(set(vals)) > 50)
    h.check("interval never negative", min(vals) >= 0.0)
    h.near("interval mean ~ base", sum(vals) / len(vals), 0.100, 0.010)

    cfg = config_mod.load(_tmp_config({
        "hold_click_interval_ms": 10, "interval_jitter_ms": 0,
        "click_pause_chance": 1.0, "click_pause_extra_ms": 90}))
    h.near("pause chance 1.0 always adds the extra pause",
           cfg.natural_interval_s(), 0.100, 1e-9)

    cfg = config_mod.load(_tmp_config({"noise_min_gap_ms": 50,
                                       "noise_max_gap_ms": 60}))
    gaps = [cfg.noise_gap_s() for _ in range(200)]
    h.check("noise gaps inside [min,max]",
            all(0.050 <= g <= 0.060 for g in gaps))
    h.check("noise gaps vary", len(set(gaps)) > 1)

    cfg = config_mod.load(_tmp_config({"noise_min_gap_ms": 500,
                                       "noise_max_gap_ms": 100}))
    gaps = [cfg.noise_gap_s() for _ in range(50)]
    h.check("swapped noise bounds are order-insensitive",
            all(0.100 <= g <= 0.500 for g in gaps))

    h.section("config: hot-reload watch")
    path = _tmp_config({"zone": 3})
    watch = config_mod.ConfigWatch(path)
    h.falsy("unchanged right after construction", watch.changed())
    cfg = config_mod.load(path)
    cfg.data["zone"] = 13
    cfg.save()
    h.check("change detected after save", watch.changed())
    watch.ack()
    h.falsy("ack() clears the change flag", watch.changed())

    h.section("config: defaults sanity")
    h.eq("default VID/PID match the firmware board json",
         (config_mod.DEFAULTS["hid_vid"], config_mod.DEFAULTS["hid_pid"]),
         (f"0x{config_mod.DEFAULT_VID:04X}", f"0x{config_mod.DEFAULT_PID:04X}"))
    h.eq("default PID is not the real Rival 3 PID (INF collision)",
         config_mod.DEFAULT_PID == 0x1824, False)
    h.eq("default delay range is a valid exclusive range",
         config_mod.DEFAULTS["delay_max_ms"] > config_mod.DEFAULTS["delay_min_ms"],
         True)
    h.eq("default hold range is a valid exclusive range",
         config_mod.DEFAULTS["hold_max_ms"] > config_mod.DEFAULTS["hold_min_ms"],
         True)
    random.seed(7)
    h.check("DEFAULTS has no mutable-shared color list",
            config_mod.validate(dict(config_mod.DEFAULTS))[0]["color"]
            is not config_mod.DEFAULTS["color"])
