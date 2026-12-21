"""Startup and background verification on isolated files, with no live devices."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

from core import config, doctor, firmware_update, integrity, recovery, release


def _entry(h):
    probe = """
import sys
import pupue
try:
    pupue.main(['--version'])
except SystemExit as exc:
    assert exc.code == 0
else:
    raise AssertionError('missing version')
assert not {'core.simple', 'core.screen', 'core.logger', 'core.detect', 'numpy'} & sys.modules.keys()
"""
    run = subprocess.run([sys.executable, "-B", "-c", probe],
                         cwd=Path(__file__).resolve().parents[1], capture_output=True, timeout=15)
    h.eq("offline version check avoids runtime imports", run.returncode, 0)
    h.truthy("version still printed", b"Pupue " in run.stdout)


def _scheduling(h):
    restore = Mock()
    with patch.object(release, "_begin_background", return_value=restore):
        with release.background_checks():
            h.falsy("priority restored only on exit", restore.called)
        h.eq("worker priority restored", restore.call_count, 1)
        try:
            with release.background_checks():
                raise ValueError("invalid signature")
        except ValueError:
            h.eq("failed verification still restores priority", restore.call_count, 2)
        else:
            h.truthy("verification failure propagates", False)
    ran = False
    with patch.object(release, "_begin_background", side_effect=OSError("unsupported")):
        with release.background_checks():
            ran = True
    h.truthy("unavailable scheduling does not skip checks", ran)


def _package(h, root):
    exe = root / "pupue.exe"
    side = root / "pupue.exe.sha256"
    manifest = root / "pupue.release.json"
    body = bytes(range(256)) * 1024 + b"tail"
    digest = hashlib.sha256(body).hexdigest()
    exe.write_bytes(body)
    side.write_text(digest + "  pupue.exe\n", encoding="ascii")
    info = dict(schema_version=1, product="Pupue", platform="windows-x64",
                variant="lite", version="2.5.1", files={
                    exe.name: digest, side.name: hashlib.sha256(side.read_bytes()).hexdigest()})
    manifest.write_text(json.dumps(info), encoding="utf-8")
    opened = []
    original = Path.open

    def trace(file, *args, **kwargs):
        opened.append(file.name)
        return original(file, *args, **kwargs)

    with patch.object(Path, "open", trace):
        h.eq("multi-block and short tail hash verified", release.verify_release(root), info)
    h.eq("single read of sidecar", opened.count(side.name), 1)
    exe.write_bytes(body[:-1] + b"!")
    h.raises("same-size tampering after successful verification", ValueError, release.verify_release, root)
    exe.write_bytes(body)
    side.write_text("0" * 64 + "  pupue.exe\n", encoding="ascii")
    info["files"][side.name] = hashlib.sha256(side.read_bytes()).hexdigest()
    manifest.write_text(json.dumps(info), encoding="utf-8")
    h.raises("sidecar must match the EXE even when its own hash is correct",
             ValueError, release.verify_release, root)


def _profile(h, root):
    profile = root / "cfg.json"
    profile.write_bytes(config._encode_config(integrity.seal(dict(config.DEFAULTS))))
    cfg = config.load(profile)
    with (patch.object(doctor.config, "_read_file", wraps=config._read_file) as read,
          patch.object(doctor.image_info, "bundled", return_value=dict(short_id="test", firmware=6, protocol=5))):
        rows = doctor.startup(profile)
        h.eq("diagnostic report reads one primary revision", read.call_count, 1)
        h.truthy("unprotected seal not misreported as protected", rows[0][2] == "warn")
    with (patch.object(recovery, "_protected", return_value=True),
          patch.object(recovery, "_versions", return_value=[]),
          patch.object(firmware_update, "_backup_folder", return_value=root)):
        saved = recovery.remember(profile)
        h.truthy("backup readback succeeds", saved)
        with patch.object(recovery, "_last_good", return_value=None) as verify:
            recovery.summary_rows(cfg, saved=saved)
            h.falsy("no repeated verification in same pass", verify.called)
            recovery.summary_rows(cfg)
            h.eq("independent pass re-checks copies", verify.call_count, 1)
        profile.write_bytes(b"fresh")
        with patch.object(config, "_replace_file"):
            h.falsy("failed readback not reused", recovery.remember(profile))


def run(h):
    h.section("3.1 startup, priority scope and fresh integrity checks")
    _entry(h)
    _scheduling(h)
    with TemporaryDirectory() as folder:
        root = Path(folder)
        _package(h, root)
        _profile(h, root)
