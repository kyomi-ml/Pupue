"""Verify, archive and install local Pupue distributions with reversible promotion."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools.build_paths import build_directory
from tools.filehash import sha256_file
from core import config, integrity
from core.release import verify_release

MANIFEST = "pupue.release.json"
MARKER = ".pupue-managed-v1"
VERSIONS = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
KEEP = 3


def version_tuple(version):
    if not VERSIONS.fullmatch(version):
        raise ValueError("Invalid version")
    return tuple(map(int, version.split(".")))


def _names(data):
    return (*sorted(data["files"], key=lambda name: name == "pupue.exe"), MANIFEST)


def _verify_pair(folder, version):
    if version_tuple(version) >= (3, 0, 0):
        return {"pupue": verify_release(folder / "pupue", version=version, variant="pupue")}
    records = {variant: verify_release(folder / variant, version=version, variant=variant)
               for variant in ("full", "lite")}
    if records["full"]["build_inputs"] != records["lite"]["build_inputs"]:
        raise ValueError("Variants have different build inputs")
    return records


def _publish(source, target, records):
    target.mkdir(parents=True, exist_ok=True)
    if target.is_symlink() or target.resolve() != target.absolute():
        raise ValueError("Unexpected release directory redirection")
    for name in _names(records):
        dst = target / name
        if dst.is_symlink() or not dst.resolve().is_relative_to(target.resolve()):
            raise ValueError("File outside release directory")
        dst.parent.mkdir(exist_ok=True)
        if dst.exists() and name != MANIFEST:
            if sha256_file(dst) == records["files"][name]:
                continue
        with tempfile.TemporaryDirectory(dir=target, prefix=".promote-") as work:
            tmp = Path(work) / "candidate"
            shutil.copyfile(source / name, tmp)
            if name != MANIFEST and sha256_file(tmp) != records["files"][name]:
                raise ValueError("Source changed during copy")
            os.replace(tmp, dst)
    verify_release(target, version=records["version"], variant=records["variant"])


def _record(home, inputs, version):
    version_tuple(version)
    dest = home / version
    sources = {v: verify_release(p, version=version, variant=v) for v, p in inputs.items()}
    if dest.exists():
        if not (dest / MARKER).is_file() or _verify_pair(dest, version) != sources:
            raise ValueError("Refusing to overwrite an existing version with different bytes")
        return dest
    with tempfile.TemporaryDirectory(dir=home, prefix=".archive-") as work:
        staged = Path(work) / version
        for variant, path in inputs.items():
            _publish(path, staged / variant, sources[variant])
        _verify_pair(staged, version)
        (staged / MARKER).write_text(version, encoding="ascii")
        staged.rename(dest)
    return dest


def _prune(home, active, previous):
    """Keep the current and previous versions plus the newest remaining one."""
    versions = sorted((p.name for p in home.iterdir() if VERSIONS.fullmatch(p.name)
                       and (p / MARKER).is_file()), key=version_tuple, reverse=True)
    retain = {active, previous}
    for version in versions:
        if len(retain) < KEEP:
            retain.add(version)
        if version in retain:
            continue
        root = home / version
        if root.resolve() != home.resolve() / version or (root / MARKER).read_text() != version:
            continue
        records = _verify_pair(root, version)
        expected = {root / variant / name for variant, data in records.items() for name in _names(data)}
        expected.add(root / MARKER)
        entries = list(root.rglob("*"))
        if (any(p.is_symlink() or not p.resolve().is_relative_to(root) for p in entries)
                or {p for p in entries if p.is_file()} != expected):
            continue  # Preserve archives with any unowned files.
        for path in expected:
            path.unlink()
        for folder in sorted((p for p in entries if p.is_dir()), key=lambda p: len(p.parts), reverse=True):
            folder.rmdir()
        root.rmdir()


def _release_signatures(folder, records, trusted_local, *, candidate=False):
    for variant, record in records.items():
        info = record["signature"]
        if info.get("state") != "self-signed" or info.get("thumbprint") != trusted_local:
            raise ValueError("Local signer does not match the selected certificate")
        executable = (folder if candidate else folder / variant) / "pupue.exe"
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-File",
                        str(ROOT / "tools/verify_local_signature.ps1"), "-Path",
                        str(executable), "-Thumbprint", trusted_local, "-Version", record["version"]],
                       check=True, timeout=60)


def _previous(home, current, previous, *, promoting=None):
    """Keep local unsigned replacements out of the signed version namespace."""
    version = previous["version"]
    if (promoting and version_tuple(promoting) > version_tuple(version)
            and previous["signature"].get("state") == "unsigned"):
        local = home.parent / "local-snapshots" / previous["files"]["pupue.exe"]
        if local.resolve() != local.absolute():
            raise ValueError("Unexpected local snapshot directory")
        local.mkdir(parents=True, exist_ok=True)
        return _record(local, {"pupue": current}, version)
    return _record(home, {"pupue": current}, version)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("archive", "promote", "restore", "list"))
    parser.add_argument("version", nargs="?")
    parser.add_argument("--signer", help="expected local signing certificate thumbprint")
    parser.add_argument("--keep-archives", action="store_true", help="retain all prior releases on this operation")
    parser.add_argument("--legacy-profile", action="store_true",
                        help="explicitly convert the personal profile to plaintext for restoring 1.x")
    args = parser.parse_args(argv)
    build = build_directory(ROOT)
    home = build / "releases"
    if home.resolve() != home:
        raise ValueError("External archive directory")
    home.mkdir(exist_ok=True)
    if args.action == "list":
        for marker in home.glob("*/" + MARKER):
            print(marker.parent.name)
        return
    current, dist = build / "release", ROOT / "dist"
    old = verify_release(current)
    if verify_release(dist) != old:
        raise ValueError("Personal EXE and current release differ. No changes made.")
    if args.action == "promote":
        if not args.version or not args.signer:
            parser.error("Choose a candidate version and provide --signer")
        version_tuple(args.version)
        candidate = build / f"candidate-{args.version}"
        if candidate.resolve() != candidate.absolute():
            raise ValueError("Unexpected candidate directory redirection")
        info = verify_release(candidate, version=args.version, variant="pupue")
        # A failed signature check must not occupy an immutable release number.
        _release_signatures(candidate, {"pupue": info}, args.signer.upper(), candidate=True)
    previous = old["version"]
    if old["variant"] == "pupue":
        backup = _previous(home, current, old, promoting=args.version if args.action == "promote" else None)
    else:
        backup = home / previous
        if not (backup / MARKER).is_file() or _verify_pair(backup, previous)["full"] != old:
            raise ValueError("The previous managed archive is missing or different.")
    if args.action == "archive":
        print(backup)
        return
    if not args.version:
        parser.error("Choose an archived release or candidate version")
    target = args.version
    version_tuple(target)
    if args.action == "promote":
        source = _record(home, {"pupue": candidate}, target)
    else:
        source = home / target
    if not (source / MARKER).is_file() or (source / MARKER).read_text() != target:
        raise ValueError("Not a managed release")
    records = _verify_pair(source, target)
    if args.signer:
        _release_signatures(source, records, args.signer.upper())
    elif "pupue" in records or any(data["signature"]["state"] != "unsigned" for data in records.values()):
        raise ValueError("Supply the local release thumbprint")
    profile = dist / "config.json"
    with config._save_lock(profile):
        before = config._read_file(profile)
        old_profile = None
        if version_tuple(target) < (2, 0, 0):
            data = config._decode_config(before)
            if config._is_protected(before) or str(data.get("config_seal", "")).startswith(("v3:", "v4:")):
                if args.action != "restore" or not args.legacy_profile:
                    raise ValueError("Protected profile requires 2.0+. A 1.x restore needs explicit --legacy-profile.")
                normalized, warnings = config.validate(dict(config.DEFAULTS, **data))
                if warnings or not integrity.check(normalized)[0]:
                    raise ValueError("Refusing to convert an unverified profile")
                normalized["config_seal"] = integrity._signature(normalized, "v2:")
                old_profile = config._encode_config(normalized)
        pending = []
        prior = _verify_pair(backup, previous)
        if (prior.get(old["variant"]) != old or verify_release(current) != old or verify_release(dist) != old):
            raise ValueError("The installed release changed during verification.")
        try:
            variant = "pupue" if "pupue" in records else "full"
            for output in (current, dist):
                pending.append((old["variant"], output))
                _publish(source / variant, output, records[variant])
            if config._read_file(profile) != before:
                raise ValueError("Profile changed during activation")
            if old_profile is not None:
                config._write_profile(profile, old_profile, before)
        except Exception:
            for variant, output in reversed(pending):
                _publish(backup / variant, output, prior[variant])
            raise
    message = "Converted personal profile to 1.x (plaintext key)." if old_profile else "Personal profile unchanged."
    print(f"Verified {target}, previous {previous}. {message}")
    if not args.keep_archives:
        _prune(home, target, previous)


if __name__ == "__main__":
    main()
