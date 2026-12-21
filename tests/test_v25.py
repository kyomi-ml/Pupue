"""Regressions for recovery, passive hardware inspection and bounded local replay."""
import io
import json
import os
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch, Mock

import pupue
from core import config, integrity, recovery, codec, hardware_lab as lab
from core.runtime import journal
from tests.test_simple import make_trigger, make_cfg


def _profile(h, root):
    p = root / "config.json"
    cfg = make_cfg()
    cfg.path = str(p)
    raw = integrity.seal(cfg.data)
    plain = config._encode_config(raw)
    p.write_bytes(plain)
    h.falsy("no backup of unprotected secrets", recovery.remember(p))
    p.rename(root / "config.json.bak")
    h.falsy("plaintext backups never eligible", recovery.repair(p))
    if os.name != "nt":
        return
    protected = config._encode_config(raw, True)
    p.write_bytes(protected)
    h.truthy("protected bytes qualify", recovery.remember(p))
    h.falsy("healthy primary cannot be overwritten even explicitly", recovery.repair(p, explicit=True))
    p.write_bytes(b"{broken")
    with patch.object(pupue, "acquire_single_instance", return_value=True), \
         patch.object(pupue, "run_simple", return_value=0) as run, redirect_stdout(io.StringIO()):
        pupue.main(["--config", str(p), "--dry-run"])
        h.eq("passive command does not touch profile", p.read_bytes(), b"{broken")
        pupue.main(["--config", str(p)])
        h.truthy("repair launch remains restricted", run.call_args.args[0].profile_restricted)
        h.truthy("repair launch offline", run.call_args.args[0].get("dry_run"))
    h.eq("repair preserved encrypted content", p.read_bytes(), protected)
    h.eq("damaged primary retained", next(root.glob("config.json.damaged-*")).read_bytes(), b"{broken")
    broken = config._decode_config(protected, encrypted=True)
    broken["zone"] = 81
    p.write_text(json.dumps(broken))
    h.falsy("seal mismatch requires explicit restore", recovery.repair(p))
    h.truthy("explicit restore uses protected copy", recovery.repair(p, explicit=True))
    damaged = dict(broken, auth_key_protected="unknown-user")
    p.write_text(json.dumps(damaged))
    h.raises("do not replace DPAPI failure", ValueError, recovery.repair, p)
    p.unlink()
    h.truthy("missing profile restored", recovery.repair(p))
    h.eq("restore never downgrades seal", integrity.check(config.load(p).data)[0], True)


def _records(h, root):
    tr, *_ = make_trigger(make_cfg(dry_run=True))
    folder = root / "sessions"
    with patch.object(journal.Session, "_index", lambda self: None):
        try:
            with journal.Session(tr, folder) as session:
                for index in range(120):
                    tr._frames += 10
                    session.snapshot()
                tr._phase = "secret username"
                tr._errors = 1
                raise RuntimeError("sensitive exception text")
        except RuntimeError:
            pass
    data = journal.read(session.file)
    h.eq("bounded ring", len(data["samples"]), 90)
    h.eq("failure captured", data["status"], "fault")
    h.eq("coarse stage only", data["samples"][-1]["phase"], "other")
    h.eq("replay reconstructs last error", sum(row["changes"].get("errors", 0) for row in journal.replay(data)), 1)
    h.falsy("no sensitive text", any(k in session.file.read_text() for k in ("secret", "sensitive", "auth_key")))
    with patch.object(journal, "_folder", return_value=folder), patch.object(pupue, "acquire_single_instance") as mutex, \
            redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
        h.eq("replay succeeds offline", pupue.main(["--replay"]), 0)
        h.eq("history succeeds offline", pupue.main(["--history"]), 0)
        h.falsy("offline commands never take USB lock", mutex.called)
        data["samples"][-1]["phase"] = "output"
        file = folder / "session-99999999-999999-999999.json"
        file.write_text(json.dumps(data))
        h.eq("untrusted phase rejected", pupue.main(["--replay", str(file)]), 1)
        h.eq("malformed history isolated", len(journal._recent(folder)), 1)
        file.write_bytes(b"x" * 65537)
        h.raises("replay size limited", ValueError, journal.read, file)
    fail = root / "not-a-directory"
    fail.write_text("unchanged")
    with patch.object(journal.Session, "_index", lambda self: None):
        with journal.Session(tr, fail) as recorder:
            recorder.result = 0
    h.truthy("read-only storage never kills the session", recorder.error)


def _hardware(h):
    frame = bytearray(64)
    frame[0] = codec.CMD_SELFTEST_DATA
    h.falsy("legacy has no fictitious counters", "safe_boot" in codec.parse_selftest_frame(frame))
    frame[29:41] = bytes([1, 7, 3, 5, 0, 1, 1, 3, 0, 2, 6, 3])
    frame[47:51] = bytes([255, 1, 1, 2])
    post = codec.parse_selftest_frame(frame)
    h.eq("extended counters LE", (post["journal_seq"], post["quick_edges"], post["long_holds"]), (257, 511, 513))
    h.eq("journal newest first", post["fault_history"], [6, 3])
    h.truthy("safe mode flagged", post["safe_boot"] and post["eeprom_fault"] and post["host_recovery_pending"])
    frame[38] = 9
    h.falsy("corrupt event list not trusted", "safe_boot" in codec.parse_selftest_frame(frame))
    item = lab.Lab(make_cfg())
    device = Mock()
    device.read_selftest.return_value = post
    h.raises("incompatible version", ValueError, item.start, dict(proto=1, firmware=1), device)
    item.start(dict(proto=codec.PROTO_VERSION, firmware=codec.FIRMWARE_VERSION), device)
    base = dict(trigger_on=False, state=0, mouse_len=8, reports=65530, dropped=0, mouse_disconnects=2)
    item.observe(0, base)
    item.observe(0.25, dict(base, reports=200))
    item.finish(device)
    result = item.report(0.25)
    h.eq("report count wraps correctly", result["counters"]["reports"], 206)
    h.truthy("safe boot in lab warning", "safe_boot" in result["alerts"])
    h.eq("legacy length-only", lab.layout({}, base, 0)["status"], "length-only")
    h.eq("mismatched profile pin", lab.layout(post, base, 7)["status"], "profile-mismatch")
    h.eq("mouse layout conflict", lab.layout(dict(mouse_format=1), base, 0)["status"], "check-format")
    item.observe(.5, dict(base, reports=201, mouse_disconnects=1))
    h.eq("saturating counter reversal not treated as 65535 events", item.resets, 1)
    h.raises("live board stops observation", ValueError, item.observe, 1, dict(base, trigger_on=True))
    h.falsy("passive only", device.click.called or device.move.called)
    h.truthy("information safe on idle older hardware", result["observed_button_count"] is None)


def _packages(h, root):
    h.raises("rollback cannot escape archive", ValueError, recovery.restore_app, "../xx", root)
    h.raises("existing folder cannot be overwritten", ValueError, recovery.restore_app, "2.0.1", root)
    h.raises("version component limited", ValueError, recovery._version, "200000.1.1")
    with patch.object(recovery, "__version__", "2.9.9"), patch.object(recovery, "_verified", return_value={"version": "2.10.0"}):
        h.eq("numeric update comparison", recovery._updates("updates"), ("new", "2.10.0"))
    with patch.object(recovery, "_verified", side_effect=ValueError), redirect_stderr(io.StringIO()):
        h.eq("unsigned release not accepted", recovery.check_update(str(root)), 1)


def _standalone(h):
    from tools import check_standalone_mouse as tool
    if os.name != "nt":
        return
    def listing(buffer, size, stride):
        size._obj.value = 2
        if buffer is None:
            return 0
        buffer[0].kind, buffer[0].handle = 0, 27
        buffer[1].kind, buffer[1].handle = 0, 42
        return 2
    names = {27: r"\\?\HID#VID_1038&PID_18200#not-matched",
             42: r"\\?\HID#VID_1038&PID_1820&MI_00&Col01#1"}
    def name(handle, _, target, length):
        target.value = names[handle]
        return len(target.value)
    with patch.object(tool.bench, "_bind", side_effect=[listing, name] * 3):
        h.eq("bundled mouse is matched exactly", tool.bundled_mouse().handle, 42)
        names[27] = names[42]
        h.raises("ambiguous device rejected", OSError, tool.bundled_mouse)
        names[27] = names[42] = r"\\?\HID#VID_0000&PID_0000#2"
        h.raises("another mouse cannot count as Rival 3", OSError, tool.bundled_mouse)
    window = Mock(removed=False, read_errors=0)
    window.poll.return_value = 240
    with patch.object(tool, "acquire_single_instance", return_value=True), \
            patch.object(tool, "bundled_mouse", return_value=42), \
            patch.object(tool.bench, "_RawMouseWindow", return_value=window) as listen, \
            patch.object(tool.time, "perf_counter", side_effect=[0, 0, 1, 1]), redirect_stdout(io.StringIO()):
        h.eq("window event observation", tool.run(1), 0)
        h.eq("only header requested", listen.call_args.kwargs, {})
        h.truthy("passive window is closed", window.close.called)


def run(h):
    h.section("2.5: protected restore, hardware lab, session diagnostics and package verification")
    with TemporaryDirectory() as temp:
        root = Path(temp)
        _profile(h, root)
        _records(h, root)
        _hardware(h)
        _packages(h, root)
        _standalone(h)
