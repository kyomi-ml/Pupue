"""Build a Windows release candidate and its SHA-256 checksum."""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from tools.build_paths import build_directory
from tools.filehash import sha256_file


def _digest(path):
    return sha256_file(path)


def check_environment():
    for line in (ROOT / "requirements-build.txt").read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        name, expected = line.split("==")
        try:
            actual = version(name)
        except PackageNotFoundError:
            actual = "missing"
        if actual != expected:
            raise SystemExit(f"Build requires {name}=={expected} (found {actual})")


def _check_seed(path):
    seed = json.loads(path.read_text(encoding="utf-8-sig"))
    if (not isinstance(seed, dict) or seed.get("dry_run") is not True
            or {"auth_key", "auth_key_protected", "config_seal"} & seed.keys()):
        raise ValueError("The initial profile must be capture-only and contain no controller keys or user seal.")


def _settings(args, root, release_version):
    """Keep candidate builds away from installed copies and immutable archives."""
    if args.unsigned:
        if args.local_signature or args.sign_with:
            raise ValueError("--unsigned cannot be combined with a signing option.")
    elif not args.sign_with:
        args.sign_with = os.environ.get("PUPUE_LOCAL_SIGNER")
        args.local_signature = True
    if not args.unsigned:
        if not re.fullmatch(r"[a-fA-F0-9]{40}", args.sign_with or ""):
            raise ValueError("Provide a local signing certificate with -LocalSignature -SignWith THUMBPRINT, "
                             "or set PUPUE_LOCAL_SIGNER. For an isolated test build use --unsigned.")
        args.sign_with = args.sign_with.upper()
    build = build_directory(root)
    default = "unsigned-test" if args.unsigned else f"candidate-{release_version}"
    output = args.output.resolve() if args.output else (build / default).resolve()
    if not args.output and output != build / default:
        raise ValueError("Unexpected candidate directory redirection")
    reserved = (root / "dist", build / "release", build / "releases", build / "local-snapshots",
                build / "firmware_update", root / "firmware")
    if (output in (root, build) or any(output.is_relative_to(path.resolve()) for path in reserved)
            or (output / "config.json").exists()):
        raise ValueError("Build into a separate candidate directory. Use manage_releases.py to install.")
    if args.unsigned and (output.name.startswith("candidate-") or (output / "pupue.exe").exists()
                          and output != build / "unsigned-test"):
        raise ValueError("Use a new test directory for an unsigned build.")
    return output


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, help="candidate output directory")
    parser.add_argument("--sign-with", metavar="THUMBPRINT", help="sign with this certificate from a Windows My store")
    parser.add_argument("--local-signature", action="store_true", help="self-signed CurrentUser certificate, no timestamp")
    parser.add_argument("--unsigned", action="store_true", help="isolated test only, without signed recovery")
    parser.add_argument("--timestamp-url", default="https://timestamp.digicert.com", help="RFC 3161 timestamp service")
    args = parser.parse_args(argv)
    if sys.platform != "win32":
        parser.error("the portable executable is built on Windows")
    if sys.version_info[:3] != (3, 12, 16) or sys.maxsize <= 2**32:
        parser.error("use the pinned Windows x64 CPython 3.12.16 environment")
    if os.environ.get("PYTHONHASHSEED") != "0":
        env = dict(os.environ, PYTHONHASHSEED="0")
        return subprocess.call([sys.executable, "-B", str(Path(__file__).resolve()), *argv], env=env)

    from core import __version__
    try:
        output = _settings(args, ROOT, __version__)
        _check_seed(ROOT / "packaging" / "config.json")
    except ValueError as exc:
        parser.error(str(exc))
    os.chdir(ROOT)
    check_environment()
    os.environ["SOURCE_DATE_EPOCH"] = "946684800"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="package-", dir=output.parent) as temp:
        staging = Path(temp)
        trust = staging / "pupue.trust.json"
        trust.write_text(json.dumps({"variant": "pupue",
                                     "signer": args.sign_with.upper() if args.local_signature else None}),
                         encoding="ascii")
        os.environ["PUPUE_LOCAL_TRUST"] = str(trust)
        os.environ["PYINSTALLER_CONFIG_DIR"] = str(staging / "cache")
        import PyInstaller.__main__ as pyi
        pyi.run([str(ROOT / "pupue.spec"), "--noconfirm",
                 "--workpath", str(staging / "work"), "--distpath", str(staging / "dist")])
        exe = staging / "dist" / "pupue.exe"
        if not exe.is_file() or exe.stat().st_size == 0:
            print("[build] FAILED: the current build did not produce pupue.exe")
            return 1
        if args.sign_with:
            subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-File",
                            str(ROOT / "tools" / "sign_release.ps1"), "-Path", str(exe),
                            "-Thumbprint", args.sign_with, "-TimestampUrl", args.timestamp_url,
                            *(["-LocalOnly"] if args.local_signature else [])],
                           check=True, timeout=180)
        digest = _digest(exe)
        sidecar = exe.with_suffix(".exe.sha256")
        sidecar.write_text(f"{digest}  {exe.name}\n", encoding="ascii", newline="\n")
        files = {exe.name: digest, sidecar.name: _digest(sidecar)}

        metadata = {
            "schema_version": 1, "product": "Pupue", "version": __version__,
            "variant": "pupue", "platform": "windows-x64",
            "signature": {"state": "self-signed" if args.local_signature else "signed",
                          "thumbprint": args.sign_with.upper()} if args.sign_with
            else {"state": "unsigned"},
            "files": files,
            "build_inputs": {
                "requirements-build.txt": _digest(ROOT / "requirements-build.txt"),
                "firmware-manifest.json": _digest(ROOT / "build" / "firmware_update" / "manifest.json"),
                "pupue.ico": _digest(ROOT / "packaging" / "pupue.ico"),
            },
        }
        manifest = staging / "pupue.release.json"
        manifest.write_text(json.dumps(metadata, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
        exe.replace(output / exe.name)
        sidecar.replace(output / sidecar.name)
        manifest.replace(output / manifest.name)
    print(f"[build] OK: {output / exe.name}")
    print(f"[build] SHA-256: {digest}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
