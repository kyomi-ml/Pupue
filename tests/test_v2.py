"""V2 regression tests. No physical input or firmware writes."""
import io
import json
import os
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

import pupue
from core import codec, config, firmware_update as update, integrity, profile_history
from tests.fakes import FakeCapture
from tests.test_simple import make_cfg, make_trigger
from tests.test_simple_pause import PauseRig


def _capture(h):
    with redirect_stdout(io.StringIO()) as output:
        trigger, _, cap, _ = make_trigger(make_cfg(dry_run=True))
        cap.grab = Mock(side_effect=OSError("test capture"))
        h.eq("zero frames in a bounded capture is an error", trigger.run(seconds=0), 1)
        h.check("bounded failure has a machine readable result", '"ok": false' in output.getvalue())

    rig = PauseRig(dry_run=True)
    tr = rig.trigger
    tr.setup()
    rig.tick()
    rig.capture.grab = Mock(side_effect=OSError("fault"))
    for _ in range(3):
        rig.tick()
    h.check("three grab errors close the broken resource", tr.capture is None and tr._capture_retry_at)
    new = FakeCapture(present=False)
    with patch.object(tr, "_new_capture", side_effect=[OSError("still offline"), new]) as reopen:
        rig.tick()
        rig.tick()
        h.eq("retry wait does not hammer the display", reopen.call_count, 1)
        rig.now += 1
        rig.tick()
        h.eq("capture resumes with a new object", (tr.capture, tr._frames, tr._capture_error), (new, 2, False))
        h.check("capture gaps are counted", tr._gap_count > 0 and tr._longest_gap_ms > 1000)
    rig.tick("p")
    old = tr._gap_count
    rig.now += 20
    rig.tick()
    rig.tick("p")
    h.eq("paused time does not become a frame gap", tr._gap_count, old)
    tr.stop()
    rig = PauseRig(dry_run=True)
    rig.trigger.setup()
    rig.capture.grab = Mock(return_value=None)
    for _ in range(5):
        rig.tick()
    h.check("repeated empty reads reopen capture", rig.trigger.capture is None)
    rig.trigger.stop()


def _controls(h):
    rig = PauseRig(toggle_key="f10")
    tr = rig.trigger
    tr.setup()
    rig.tick("p")
    rig.keys.down.add("f10")
    rig.link.gate_held = True
    rig.tick()
    rig.tick("p")
    h.falsy("held toggle cannot bypass resume while gate held", tr.armed)
    rig.link.gate_held = False
    rig.tick()
    h.falsy("toggle held during pause must first be released", tr.armed)
    rig.keys.down.clear()
    rig.tick()
    rig.keys.down.add("f10")
    with patch.object(rig.link, "read_stats", return_value=None):
        rig.tick()
    h.falsy("unknown gate also blocks manual toggle reactivation", tr.armed)
    tr.stop()

    for length in (1, 2, 16, -1):
        h.raises(f"reject invalid report length {length}", ValueError,
                 codec.Codec(config.DEFAULT_AUTH_KEY).frame_policy, length)


def _profiles(h, root):
    profile = root / "config.json"
    def selftest():
        with redirect_stdout(io.StringIO()):
            return pupue.main(["--selftest", "--config", str(profile)])
    h.eq("offline selftest rejects a missing profile", selftest(), 1)
    profile.write_text("{", encoding="utf-8")
    Path(str(profile) + ".bak").write_text("{}", encoding="utf-8")
    h.eq("offline selftest rejects fallback despite valid backup", selftest(), 1)
    profile.write_text('{"dry_run":true,"config_seal":"broken"}', encoding="utf-8")
    h.eq("offline selftest rejects an invalid seal", selftest(), 1)
    h.raises("atomic editor refuses damaged seal", ValueError, config.update_profile_fields,
             profile, {"ui_compact": True})
    if os.name != "nt":
        return
    profile.write_text('{"dry_run":true,"auth_key":"0x1234ABCD","zone":5}', encoding="utf-8")
    config.update_profile_field(profile, "zone", 7)
    unprotected = profile_history.revisions(profile)[0]
    config.protect_profile(profile)
    h.eq("DPAPI roundtrip retains original key", config.load(profile).auth_key(), 0x1234ABCD)
    h.check("new primary and immediate backup do not contain the plaintext key",
            all(b"1234ABCD" not in p.read_bytes() for p in (profile, Path(str(profile) + ".bak"))))
    h.eq("sealed encrypted selftest succeeds", selftest(), 0)
    config.update_profile_fields(profile, {"zone": 9, "ui_compact": True})
    cfg = config.load(profile)
    h.check("editing keeps a protected seal valid", cfg.get("ui_compact") and integrity.check(cfg.data)[0])
    cfg.save()
    h.check("saving retains DPAPI", config._is_protected(profile.read_bytes()))
    profile_history.restore(profile, unprotected.id)
    h.check("restoring plaintext history retains DPAPI", config._is_protected(profile.read_bytes())
            and config.load(profile).get("zone") == 5)
    damaged = json.loads(profile.read_bytes())
    damaged["auth_key_protected"] = "broken"
    profile.write_text(json.dumps(damaged), encoding="utf-8")
    h.falsy("damaged protected key prevents verified launch", config.load(profile).source_ok)


def _post_flash(h):
    profile = update._bundled_profile()
    app = update._Application(profile.vid(), profile.pid(), "Leonardo", codec.PROTO_VERSION, codec.FIRMWARE_VERSION)
    link = Mock()
    good = dict(ok=True, board_id="fixture", proto=app.protocol, firmware=app.firmware)
    link.handshake.return_value = good
    link.read_selftest.return_value = dict(good, rawhid=True, usb_ready=True)
    with patch.object(update, "RawHidLink", return_value=link), patch.object(update, "_run_avrdude") as program:
        update._verify_restart(profile, "fixture", app)
        h.eq("post-flash identity and self-test close the handle", link.close.call_count, 1)
        h.raises("mismatched running board is rejected", update.FirmwareUpdateError,
                 update._verify_restart, profile, "other", app)
        h.raises("expired post-flash wait reports failure", update.FirmwareUpdateError,
                 update._verify_restart, profile, "fixture", app, timeout=0)
        h.falsy("verification failures never trigger a second flash", program.called)


def _archives(h, root):
    from tools import manage_releases as manager
    import hashlib
    fake = root / "candidates"
    home = root / "releases"
    home.mkdir()
    full, lite = fake / "full", fake / "lite"
    for folder in (full, lite):
        folder.mkdir(parents=True)
    for i in range(5):
        version = f"1.{i}.0"
        for folder in (full, lite):
            data = version.encode()
            fingerprint = hashlib.sha256(data).hexdigest()
            sidecar = (fingerprint + "  pupue.exe\n").encode()
            (folder / "pupue.exe").write_bytes(data)
            (folder / "pupue.exe.sha256").write_bytes(sidecar)
            (folder / manager.MANIFEST).write_text(json.dumps(dict(
                schema_version=1, product="Pupue", version=version, platform="windows-x64",
                build_inputs={}, variant=folder.name,
                files={"pupue.exe": fingerprint, "pupue.exe.sha256": hashlib.sha256(sidecar).hexdigest()})))
            (folder / "config.json").write_text("private")
        manager._record(home, {"full": full, "lite": lite}, version)
    h.falsy("release archives never copy adjacent personal data", list(home.rglob("config.json")))
    (home / "1.0.0" / "personal").write_text("preserve")
    manager._prune(home.resolve(), "1.4.0", "1.2.0")
    h.eq("three stable versions retained and unrelated data preserved",
         {item.name for item in home.iterdir()}, {"1.4.0", "1.3.0", "1.2.0", "1.0.0"})
    (home / "1.3.0" / "full" / "pupue.exe").write_bytes(b"invalid")
    h.raises("archive tampering blocks activation", ValueError, manager._verify_pair, home / "1.3.0", "1.3.0")


def run(h):
    h.section("2.0: capture health, controls, profile security and post-flash verification")
    _capture(h)
    _controls(h)
    with TemporaryDirectory() as temp:
        _profiles(h, Path(temp))
        _archives(h, Path(temp))
    _post_flash(h)
