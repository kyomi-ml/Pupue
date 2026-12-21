"""Cross-component tests for the unified console release."""
import io
import json
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

import pupue
from core import codec, config, doctor, firmware_update as fw, hardware_lab, integrity, recovery, restore_point as rp
from core.runtime import journal
from core.runtime.pacing import FramePacer
from tests.test_simple import make_cfg, make_trigger


def _switch_rates(h):
    """Reconfigure the running acquisition loop. Use a virtual clock and no hardware."""
    from tests.test_v251_timing import Clock, FakeCapture, Hotkeys, SimpleTrigger
    clock = Clock()
    camera = FakeCapture()
    before = camera.grab
    starts = []
    rates = (60, 30, 120, 75, 90, 60)
    accepted = [clock()]
    polls = []

    def key():
        polls.append(clock())
        slot = min(len(rates) - 1, int(clock() - 100))
        if tr._capture_hz != rates[slot]:
            accepted.append(clock())
            tr._apply_edits({"capture_fps": rates[slot]})
        return ""

    def grab():
        starts.append((clock(), tr._capture_hz))
        return before()

    camera.grab = grab
    key.edge_events = True
    tr = SimpleTrigger(make_cfg(dry_run=True, poll_ms=2),
                       clock=clock, sleeper=clock.wait, capture=camera, hotkeys_mod=Hotkeys(),
                       console_key=key, environment=SimpleNamespace(poll=lambda now: None))
    with patch("core.simple.RawHidLink") as hid, patch("core.simple.wintimer.begin", return_value=False), \
            patch("core.runtime.capture.threading"), redirect_stdout(io.StringIO()):
        h.eq("live frequency changes in one session", tr.run(seconds=len(rates)), 0)
    h.falsy("offline rate test never touches USB", hid.called)
    h.eq("all changes accepted", len(accepted), len(rates))
    h.truthy("native console polls once every 100 ms within one scheduler tick",
             58 <= len(polls) <= 60 and all(0.1 - 1e-9 <= b - a <= 0.102001
                                          for a, b in zip(polls, polls[1:])))
    h.truthy("each change accepted within one console poll",
             all(0 <= t - (100 + i) <= 0.102001 for i, t in enumerate(accepted)))
    accepted.append(clock())
    for i, rate in enumerate(rates):
        samples = [hz for t, hz in starts if accepted[i] <= t < accepted[i + 1]]
        h.truthy("new limit applies within a frame", samples and set(samples) == {rate})
        duration = accepted[i + 1] - accepted[i]
        h.truthy("frame count across change", abs(len(samples) - duration * rate) <= 3)
    h.truthy("no catch-up bursts even at switches",
             all(b - a >= 1 / hz - 1e-9 for (a, _), (b, hz) in zip(starts, starts[1:])))
    h.eq("camera remains open throughout changes", camera.close_calls, 1)


def _telemetry(h):
    frame = bytearray(64)
    frame[0], frame[29], frame[51], frame[52] = codec.CMD_SELFTEST_DATA, 1, 1, 3
    frame[53:] = bytes([4, 0xFE, 1, 3, 0, 4, 0, 5, 0, 1, 2])
    lines = []
    fw.show_usb(lines.append)
    h.truthy("bundled USB identity truthful", "Rival 3" in lines[0] and "1038:1820" in lines[0])
    h.truthy("working mode states no COM port", "без COM-порта" in lines[1])
    h.truthy("Caterina recovery port disclosed", "COM" in lines[2])
    post = codec.parse_selftest_frame(frame)
    for n in (51, 52, 63):
        h.falsy("partial extension ignored", "poll_errors" in codec.parse_selftest_frame(frame[:n]))
    h.eq("16-bit host error counter", post["poll_errors"], 510)
    h.truthy("manual mode", post["manual_mouse_only"])
    h.truthy("recognized layout", post["descriptor_known"])
    h.eq("wheel and movement overflow", post["movement_overflows"], 2)
    h.truthy("readable health", any("Shield" in key for key, *_ in hardware_lab.controller_rows(post)))
    lab = hardware_lab.Lab(make_cfg())
    lab.before, lab.post = dict(post, poll_errors=509), post
    report = lab.report(2)
    h.eq("lab uses counter deltas", report["bridge_deltas"]["poll_errors"], 1)
    h.falsy("historical overflow does not create an alert", "movement_overflows" in report["alerts"])
    lab.before["movement_overflows"] = 1
    h.falsy("early flush is not movement loss", "movement_overflows" in lab.report(2)["alerts"])
    h.falsy("buffer protection is not a fault", any(row[2] == "warn" for row in doctor.advice({}, post=post | {"policy_reports": 0, "poll_errors": 0})))
    post["poll_errors"] = 65535
    h.truthy("saturated counters are unknown", "poll_errors-unreliable" in lab.report(2)["alerts"])
    frame[51] = 2
    h.falsy("unknown health layout ignored", "poll_errors" in codec.parse_selftest_frame(frame))


def _panel(h, root):
    tr, link, camera, keys = make_trigger(make_cfg(dry_run=True, toggle_key="f8"))
    tr._frame_pacer = FramePacer()
    tr.cfg.data.pop("capture_fps", None)
    tr._apply_capture_limit()
    h.eq("profiles without a saved limit start at the 60 FPS default", tr._frame_pacer.rate, 60)
    h.eq("summary matches the default capture pace", tr.capture_result()["fps_limit"], 60)
    for fps in (*config.CAPTURE_RATES, 0, 1, True, 60.0, "120", None):
        tr._frame_pacer.take(0)
        tr._apply_edits({"capture_fps": fps})
        intended = fps if type(fps) is int and fps in config.CAPTURE_RATES else 60
        h.near("interactive limit without burst", tr._frame_pacer.remaining(0), 1 / intended, 1e-10)
        h.falsy("live change without exit", tr._exit)
        h.eq("display and scheduler agree", tr._capture_hz, intended)
    tr._editor = SimpleNamespace(page="bind")
    tr._toggle_key = "f8"
    keys.down.add("f8")
    tr._check_hotkeys()
    tr._editor = None
    tr._check_hotkeys()
    h.falsy("held key consumed in recording", tr._toggle_edge)
    keys.down.clear()
    tr._check_hotkeys()
    h.truthy("released key re-enabled", tr._toggle_edge)
    rec = tr._recorder = journal.Session(tr, root)
    rec.snapshot()
    h.truthy("startup page offline", any("без подключения" in row[1] for row in tr._dashboard_extension("startup")))
    h.truthy("doctor opens", tr._dashboard_extension("doctor"))
    h.truthy("backup opens", tr._dashboard_extension("restorepoint"))
    h.truthy("USB errors actionable", "USB" in doctor.advice(dict(io=4))[0][0])
    h.eq("no evidence is not success", doctor.advice({})[0][2], "muted")
    h.eq("healthy samples", doctor.advice(dict(frames=10))[0][2], "good")
    h.eq("interrupted session", doctor.advice(dict(frames=10), "open")[0][2], "warn")
    with patch.object(rp, "available", return_value=["test"]), patch.object(rp, "create", return_value="test"):
        tr._request_backup()
        rec.copy_task.join(2)
        h.eq("asynchronous backup", rec.copy_status[1:], ("test", "good"))
    with patch.object(pupue, "acquire_single_instance") as mutex, patch.object(journal, "last_lab", return_value={}), \
            patch.object(journal, "_folder", return_value=root), redirect_stdout(io.StringIO()):
        h.eq("read-only USB identity", pupue.main(["--usb-info"]), 0)
        h.eq("invalid profile reported offline", pupue.main(["--doctor", "--config", str(root / "absent")]), 1)
        sealed = integrity.seal(dict(config.DEFAULTS, zone=9))
        sealed_path = root / "sealed.json"
        sealed_path.write_text(json.dumps(sealed), encoding="utf-8")
        h.eq("a non-blocking warning still exits cleanly",
             pupue.main(["--doctor", "--config", str(sealed_path)]), 0)
        h.falsy("no access to board", mutex.called)


def _points(h, root):
    folder, source = root / "points", root / "source"
    source.mkdir()
    source.joinpath("config.json").write_bytes(b"protected")
    source.joinpath("pupue.exe").write_bytes(b"example")
    source.joinpath(rp._MANIFEST).write_text("{}")
    image = fw._encode_application(bytes(fw._BOOTLOADER_ADDRESS))
    source.joinpath("leonardo.hex").write_bytes(image)
    manifest = json.dumps(dict(board="arduino-leonardo", files={"leonardo.hex": fw._sha256(image)},
                               application={"firmware": 6})).encode()
    source.joinpath("manifest.json").write_bytes(manifest)
    info = dict(version="3.0.0", files={"pupue.exe": "test"},
                build_inputs={"firmware-manifest.json": fw._sha256(manifest)})
    with patch.object(rp, "home", return_value=folder), patch.object(recovery, "_verified", return_value=info), \
            patch.object(recovery, "_protected", return_value=True), \
            patch.object(rp.profile_secrets, "_transform", side_effect=lambda blob, **kw: blob):
        token = rp.create(source / "config.json", source=source, bundle=source)
        h.eq("point enumerated", rp.available(), [token])
        h.raises("untrusted identifier", ValueError, rp.inspect, "../" + token)
        h.raises("no overwriting current version", ValueError, rp.inspect, token, None, source)
        restored = root / "restored"
        with patch.object(fw, "_run_avrdude") as program:
            h.falsy("separate restore", rp.inspect(token, None, restored)["board_written"])
            h.falsy("no device programming", program.called)
        h.eq("profile restored", (restored / "config.json").read_bytes(), b"protected")
        profile = folder / token / "app" / "config.json"
        profile.write_bytes(b"changed")
        h.raises("changed profile detected", ValueError, rp.inspect, token)
        profile.write_bytes(b"protected")
        (folder / token / "leonardo.hex").write_bytes(b"tamper")
        h.raises("nonmatching HEX refused", ValueError, rp.inspect, token)


def _migration(h, root):
    """Simulate a locked personal copy during the change to a single release."""
    from tools import manage_releases as manager
    root = root.resolve() / "workspace"
    build, dist = root / "build", root / "dist"
    home = build / "releases"
    home.mkdir(parents=True)

    def package(path, version, variant):
        path.mkdir()
        payload = (version + " " + variant).encode()
        sidecar = (fw._sha256(payload) + "  pupue.exe\n").encode()
        (path / "pupue.exe").write_bytes(payload)
        (path / "pupue.exe.sha256").write_bytes(sidecar)
        info = dict(schema_version=1, product="Pupue", platform="windows-x64",
                    build_inputs={}, version=version, variant=variant, signature={"state": "unsigned"},
                    files={"pupue.exe": fw._sha256(payload), "pupue.exe.sha256": fw._sha256(sidecar)})
        (path / manager.MANIFEST).write_text(json.dumps(info))
        return path

    current = package(build / "release", "2.5.1", "full")
    package(dist, "2.5.1", "full")
    profile = dist / "config.json"
    profile.write_bytes(b"personal")
    args = ["promote", "3.0.0", "--signer", "test", "--keep-archives"]
    publish = manager._publish

    def locked(source, output, records):
        if output == dist and records["version"] == "3.0.0":
            raise PermissionError("locked fixture")
        return publish(source, output, records)

    with patch.object(manager, "ROOT", root), \
            patch.object(manager, "_release_signatures"):
        manager._record(home, {"full": current, "lite": package(build / "legacy", "2.5.1", "lite")}, "2.5.1")
        package(build / "candidate-3.0.0", "3.0.0", "pupue")
        with patch.object(manager, "_publish", side_effect=locked):
            h.raises("locked EXE triggers rollback", PermissionError, manager.main, args)
        h.eq("clean release restored", manager.verify_release(current)["version"], "2.5.1")
        h.eq("personal release restored", manager.verify_release(dist), manager.verify_release(current))
        h.eq("profile unchanged on failure", profile.read_bytes(), b"personal")
        with redirect_stdout(io.StringIO()):
            manager.main(args)
        h.eq("one release on success", list(manager._verify_pair(home / "3.0.0", "3.0.0")), ["pupue"])
        h.eq("personal copy matches", manager.verify_release(dist), manager.verify_release(current))
        h.eq("profile unchanged after success", profile.read_bytes(), b"personal")
        h.falsy("no personal data in archive", list(home.rglob("config.json")))
        h.raises("no second variant in v3", ValueError, manager.verify_release,
                 package(build / "legacy-format", "3.0.0", "lite"))


def run(h):
    h.section("3.0 unified console, pacing, Doctor, bridge and recovery")
    _switch_rates(h)
    _telemetry(h)
    with TemporaryDirectory() as temp:
        _panel(h, Path(temp))
        _points(h, Path(temp))
        _migration(h, Path(temp))
