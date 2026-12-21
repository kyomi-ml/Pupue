"""Gate editing tests use isolated JSON profiles and text prompts."""

import json
from pathlib import Path
import tempfile
from unittest.mock import patch

from core import config, gate_settings, integrity


def _contents(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def _write(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")


def _edit(cfg, choice):
    messages = []
    result = gate_settings.edit_gate(cfg, read=lambda _: choice, write=messages.append)
    return result, messages


def run(h):
    with tempfile.TemporaryDirectory(prefix="pupue-gate-editor-") as temp:
        folder = Path(temp)
        path = folder / "custom-profile.json"
        saved = {"gate_button": "xbutton2", "dry_run": False, "hid_vid": "0x2341",
                 "zone": "7", "colour_note": "сохранить"}
        _write(path, saved)
        cfg = config.load(path)
        cfg.data.update(dry_run=True, hid_vid="0x0123", hid_pid="0x4567", auth_key="0x12")
        runtime_before = cfg.data.copy()
        old_bytes = path.read_bytes()

        h.section("gate editor: atomic selective update")
        applied, messages = _edit(cfg, "  M4 ")
        h.check("a supported mouse alias is applied", applied)
        h.eq("mouse aliases use the canonical gate name", cfg.gate_button(), "xbutton1")
        h.eq("only gate changes in the running settings", cfg.data, dict(runtime_before, gate_button="xbutton1"))
        h.eq("only gate changes in the raw selected profile",
             _contents(path), dict(saved, gate_button="xbutton1"))
        h.eq("existing profile bytes rotate into the backup", Path(cfg.backup_path).read_bytes(), old_bytes)
        h.check("mouse examples describe both side buttons",
                any("XButton1" in line and "XButton2" in line for line in messages))
        h.check("a committed edit reports the profile save", "selected profile" in messages[-1])
        h.check("re-selecting the same valid gate succeeds", _edit(cfg, "0x05")[0])
        h.eq("a no-op leaves the previous backup intact", Path(cfg.backup_path).read_bytes(), old_bytes)

        h.section("gate editor: profile seal and a concurrent edit")
        sealed_profile = {"gate_button": "xbutton1", "hold_min_ms": 19, "color_tolerance": 13,
                          "zone": "7", "dry_run": False, "unknown": [1, "two"]}
        shape = dict(config.DEFAULTS)
        shape.update(sealed_profile)
        config.validate(shape)
        sealed_profile[integrity.SEAL_FIELD] = integrity.digest(shape)
        _write(path, sealed_profile)
        cfg = config.load(path)
        cfg.data.update(dry_run=True, auth_key="0x11111111")
        h.check("the fixture starts with a normalized valid seal", integrity.check(config.load(path).data)[0])
        later = dict(sealed_profile, zone="23", extra_note="arrived after loading")
        later_shape = dict(config.DEFAULTS, **later)
        config.validate(later_shape)
        later[integrity.SEAL_FIELD] = integrity.seal(later_shape)[integrity.SEAL_FIELD]

        def enter_after_other_writer(_prompt):
            _write(path, later)
            return "left_alt"

        h.check("keyboard aliases update the profile", gate_settings.edit_gate(
            cfg, read=enter_after_other_writer, write=lambda _: None))
        updated = _contents(path)
        h.eq("keyboard aliases use the name understood by the runtime", cfg.gate_button(), "lalt")
        h.eq("normalizing to calculate the seal does not rewrite other stored fields",
             {key: value for key, value in updated.items() if key != integrity.SEAL_FIELD},
             {key: value for key, value in dict(later, gate_button="lalt").items()
              if key != integrity.SEAL_FIELD})
        h.check("the persisted seal verifies after config.load", integrity.check(config.load(path).data)[0])
        h.eq("the backup has the other writer's most recent revision", _contents(Path(cfg.backup_path)), later)

        h.section("gate editor: validation and cancellation")
        before = cfg.data.copy()
        primary = path.read_bytes()
        backup = Path(cfg.backup_path).read_bytes()
        for entry in ("", " ", "nonsense", "none", "OFF", "disabled", "F8", "mouse6", "0x99"):
            h.falsy(f"{entry!r} does not apply", _edit(cfg, entry)[0])
        for error in (EOFError, KeyboardInterrupt):
            def interrupt(_prompt):
                raise error()

            h.raises(f"{error.__name__} propagates from console input", error,
                     lambda: gate_settings.edit_gate(cfg, read=interrupt, write=lambda _: None))
        h.eq("canceled and invalid changes do not alter the runtime", cfg.data, before)
        h.eq("canceled and invalid changes do not alter the primary", path.read_bytes(), primary)
        h.eq("canceled and invalid changes do not alter the backup", Path(cfg.backup_path).read_bytes(), backup)

        h.section("gate editor: session-only choices")
        cases = (folder / "missing.json", folder / "broken.json")
        cases[1].write_bytes(b"not valid JSON")
        for profile in cases:
            local_cfg = config.load(profile)
            ok, lines = _edit(local_cfg, "6")
            h.check("a valid choice applies even if the primary cannot be loaded", ok)
            h.eq("decimal mouse gate is canonical in the runtime", local_cfg.gate_button(), "xbutton2")
            h.check("a failed commit clearly states session-only", "session only" in lines[-1])
        h.falsy("an absent profile is not created by a partial edit", cases[0].exists())
        h.eq("a corrupt profile is preserved for recovery", cases[1].read_bytes(), b"not valid JSON")

        with patch.object(gate_settings.paths, "_writable", return_value=False):
            ok, lines = _edit(cfg, "0xA3")
        h.check("a read-only selected profile can still supply a session-only gate", ok)
        h.eq("numeric keyboard modifier maps to its canonical key", cfg.gate_button(), "rctrl")
        h.check("read-only failure is communicated", "session only" in lines[-1])
        h.eq("a read-only profile is unchanged", path.read_bytes(), primary)
        h.eq("a read-only profile does not rotate backups", Path(cfg.backup_path).read_bytes(), backup)

        replace = config._replace_file
        destinations = []

        def fail_primary(target, data):
            destinations.append(Path(target))
            if Path(target) == path:
                raise PermissionError("simulated final publication failure")
            replace(target, data)

        with patch.object(config, "_replace_file", side_effect=fail_primary):
            ok, lines = _edit(cfg, "right")
        h.check("the accepted session gate survives a final publication failure", ok)
        h.check("publication attempts the backup and history before the primary",
                len(destinations) == 3 and destinations[0] == Path(cfg.backup_path)
                and destinations[1].parent.name == f".{path.name}.history" and destinations[2] == path)
        h.eq("a failed atomic replacement keeps the current primary", path.read_bytes(), primary)
        h.eq("after a publication failure the backup contains the current good revision",
             Path(cfg.backup_path).read_bytes(), primary)
        h.eq("the session holds the accepted gate", cfg.gate_button(), "right")
        h.check("a publication failure reports session-only", "session only" in lines[-1])

        bundled = folder / "bundle"
        bundled.mkdir()
        bundled_profile = bundled / "config.json"
        _write(bundled_profile, saved)
        local_cfg = config.load(bundled_profile)
        with (patch.object(gate_settings.paths, "is_frozen", return_value=True),
              patch.object(gate_settings.paths, "bundle_dir", return_value=bundled),
              patch.object(gate_settings.paths, "app_dir", return_value=folder)):
            ok, lines = _edit(local_cfg, "middle")
        h.check("a transient bundled config permits a session-only choice", ok)
        h.check("the transient session-only outcome is reported", "session only" in lines[-1])
        h.eq("the transient bundle config is unchanged", _contents(bundled_profile), saved)
