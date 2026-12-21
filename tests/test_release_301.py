"""Exercise migration from a locally rebuilt EXE without touching a real user profile."""
import hashlib
import io
import json
import os
from argparse import Namespace
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from tools import build_exe, build_paths, manage_releases as mgr

_SIGNER = '1' * 40


def _package(root, version, contents, signed):
    root.mkdir(exist_ok=True, parents=True)
    checksum = hashlib.sha256(contents).hexdigest()
    files = {"pupue.exe": contents, "pupue.exe.sha256": (checksum + "  pupue.exe\n").encode()}
    for name, data in files.items():
        (root / name).write_bytes(data)
    signature = dict(state="self-signed", thumbprint=_SIGNER) if signed else dict(state="unsigned")
    info = dict(schema_version=1, product="Pupue", platform="windows-x64", version=version,
                build_inputs={}, variant="pupue", signature=signature,
                files={n: hashlib.sha256(v).hexdigest() for n, v in files.items()})
    (root / mgr.MANIFEST).write_text(json.dumps(info), encoding="utf-8")
    return info


def _migration(h, root):
    build = root / 'build'
    dist = root / 'dist'
    current, home = build / 'release', build / 'releases'
    archive = home / "3.0.0"
    canonical = _package(archive / "pupue", "3.0.0", b"official previous", True)
    (archive / mgr.MARKER).write_text("3.0.0")
    previous = _package(current, "3.0.0", b"rebuilt", False)
    _package(dist, "3.0.0", b"rebuilt", False)
    profile = dist / "config.json"
    profile.write_bytes(b'private')
    candidate = build / "candidate-3.0.1"
    _package(candidate, "3.0.1", b"unsigned", False)
    args = ["promote", "3.0.1", "--signer", _SIGNER, "--keep-archives"]
    real_publish = mgr._publish

    def locked(source, output, records):
        if output == dist and records["version"] == "3.0.1":
            raise PermissionError("locked fixture")
        real_publish(source, output, records)

    with patch.object(mgr, "ROOT", root):
        h.raises("reject unsigned candidate", ValueError, mgr.main, args)
        h.falsy("failed validation does not consume release number", (home / "3.0.1").exists())
        target = _package(candidate, "3.0.1", b"new signed", True)
        with patch.object(mgr.subprocess, "run") as verify:
            with patch.object(mgr, "_publish", side_effect=locked):
                h.raises("locked replacement aborts", PermissionError, mgr.main, args)
            h.truthy("candidate and staged copy checked", verify.call_count >= 2)
            h.eq("rebuilt clean copy restored", mgr.verify_release(current), previous)
            h.eq("rebuilt personal EXE restored", mgr.verify_release(dist), previous)
            h.eq("signed archive preserved", mgr.verify_release(archive / 'pupue'), canonical)
            with redirect_stdout(io.StringIO()):
                mgr.main(args)
        local = build / "local-snapshots" / previous["files"]["pupue.exe"] / "3.0.0" / "pupue"
        h.eq("local replacement available under its hash", mgr.verify_release(local), previous)
        h.falsy("no config in static snapshot", (local / "config.json").exists())
        h.eq("published signed candidate", mgr.verify_release(dist), target)
        h.eq("protected previous version still present", mgr.verify_release(archive / 'pupue'), canonical)
        h.eq("local profile unchanged", profile.read_bytes(), b'private')


def _candidate(h, root):
    seed = root / "initial.json"
    for bad in ({"dry_run": False}, {"auth_key": ""}, {"auth_key_protected": "private"}, {"config_seal": "private"}):
        seed.write_text(json.dumps({"dry_run": True, **bad}))
        h.raises("reject credential or unsafe seed", ValueError, build_exe._check_seed, seed)
    build_exe._check_seed(build_exe.ROOT / 'packaging/config.json')
    def settings(sign_with=None, local_signature=False, output=None, unsigned=False):
        args = Namespace(sign_with=sign_with, local_signature=local_signature, output=output, unsigned=unsigned)
        name = build_exe._settings(args, root, "3.0.1")
        return name, args.local_signature
    with patch.dict(os.environ, {"PUPUE_LOCAL_SIGNER": ""}):
        h.raises("no accidental unsigned release", ValueError, settings)
        h.raises("bad certificate rejected early", ValueError, settings, "test")
        h.raises("signing conflict rejected", ValueError, settings, _SIGNER, False, None, True)
        h.eq("test build isolated", settings(unsigned=True)[0].name, "unsigned-test")
        for path in ("dist", "build", "build/releases/3.0.0", "build/release", "build/firmware_update", "firmware/src"):
            h.raises("cannot overwrite a protected location", ValueError, settings, _SIGNER, True, root / path)
    with patch.dict(os.environ, {"PUPUE_LOCAL_SIGNER": _SIGNER}):
        h.eq("local candidate signed", settings(), (root / "build" / "candidate-3.0.1", True))


def _build_store(h, root):
    local = root / "build"
    h.eq("ordinary build path", build_paths.build_directory(root), local)
    if os.name != "nt" or not hasattr(os.path, "isjunction"):
        return
    remote = root / "scratch" / "build"
    remote.mkdir(parents=True)
    marker = remote.parent / ".pupue-project"
    resolve = Path.resolve
    def resolved(p, *args, **kwargs):
        return remote if p == local else resolve(p, *args, **kwargs)
    with patch.object(Path, "resolve", resolved), patch.object(os.path, "isjunction", return_value=True):
        h.raises("foreign junction rejected", ValueError, build_paths.build_directory, root)
        with patch.object(build_paths, "_STORE", remote):
            h.raises("unidentified store rejected", ValueError, build_paths.build_directory, root)
            marker.write_text(str(root / "another"), encoding="utf-8")
            h.raises("other project refused", ValueError, build_paths.build_directory, root)
            marker.write_text(str(root), encoding="utf-8")
            h.eq("authorized local store", build_paths.build_directory(root), remote)
            h.raises("blocked physical archive root", ValueError, build_exe._settings,
                     Namespace(unsigned=True, local_signature=False, sign_with=None, output=remote), root, "3.0.1")


def run(h):
    h.section("3.0.1: signed desktop release and independent rollback")
    with TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        _build_store(h, root)
        _candidate(h, root)
        _migration(h, root)
