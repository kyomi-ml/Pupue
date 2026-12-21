"""Recovery for sealed profiles and verified, local Windows distributions."""
from datetime import datetime
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from . import __version__, config, integrity, paths, profile_history
from .release import verify_release

_VERSION = re.compile(r"[0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5}")
_VERIFY_ERRORS = (ValueError, OSError, TypeError, AttributeError, KeyError, RecursionError, subprocess.SubprocessError)


def _protected(content):
    if not config._is_protected(content):
        return False
    data, warnings = config.validate(dict(config.DEFAULTS, **config._decode_config(content)))
    return (not warnings and str(data.get(integrity.SEAL_FIELD)).startswith(("v3:", "v4:"))
            and integrity.check(data)[0])


def remember(profile):
    """Keep the original encrypted bytes, including when .bak predates v3."""
    path = Path(profile).absolute()
    if path.resolve() != path or path.is_symlink() or not path.is_file():
        return False
    with config._save_lock(path):
        content = config._read_file(path)
        if not _protected(content):
            return False
        backup = path.with_name(path.name + ".last-good")
        if backup.is_symlink():
            return False
        if not backup.exists() or config._read_file(backup) != content:
            config._replace_file(backup, content)
            # Only advertise the copy as verified after comparing it with
            # the already authenticated bytes while still under the lock.
            if backup.is_symlink() or config._read_file(backup) != content:
                return False
        return True


def _candidates(path):
    for suffix in (".last-good", ".bak"):
        backup = path.with_name(path.name + suffix)
        try:
            if not backup.is_symlink() and backup.stat().st_size <= 1024 * 1024:
                yield config._read_file(backup)
        except OSError:
            pass
    if profile_history._folder(path).is_symlink():
        return
    for rev in profile_history.revisions(path)[:profile_history.HISTORY_LIMIT]:
        try:
            yield profile_history._selected(path, rev.id)[0]
        except config._READ_ERRORS:
            continue


def _last_good(path):
    for content in _candidates(path):
        try:
            if _protected(content):
                return content
        except config._READ_ERRORS:
            continue
    return None


def repair(profile, *, explicit=False):
    """Repair only a missing/unreadable file automatically. Never downgrade DPAPI."""
    path = Path(profile).absolute()
    if path.resolve() != path or path.is_symlink():
        return None
    with config._save_lock(path):
        try:
            old = config._read_file(path)
        except FileNotFoundError:
            old = None
        if old is not None:
            try:
                raw = config._decode_config(old, encrypted=True)
            except (ValueError, RecursionError):
                pass
            else:
                # A profile from another Windows account is not a corrupt file.
                if "auth_key_protected" in raw:
                    config._decode_config(old)
                if (not explicit or integrity.SEAL_FIELD not in raw
                        or integrity.check(config.load(path).data)[0]):
                    return None
        backup = _last_good(path)
        if backup is None:
            return None
        if old is not None:
            bad = path.with_name(f"{path.name}.damaged-{datetime.now():%Y%m%d-%H%M%S-%f}")
            with bad.open("xb") as file:
                file.write(old)
                file.flush()
                os.fsync(file.fileno())
        config._replace_file(path, backup)
        return "Restored protected profile from a verified local copy."


def _trust():
    if paths.is_frozen():
        data = json.loads((paths.bundle_dir() / "pupue.trust.json").read_text(encoding="ascii"))
        variant, signer = data["variant"], data["signer"]
    else:
        variant, signer = "pupue", os.environ.get("PUPUE_LOCAL_SIGNER")
    if variant != "pupue" or not re.fullmatch(r"[A-F0-9]{40}", str(signer)):
        raise ValueError("No pinned local signer.")
    return variant, signer


def _version(name):
    if not isinstance(name, str) or not _VERSION.fullmatch(name):
        raise ValueError("Invalid version.")
    return tuple(map(int, name.split(".")))


def _verified(folder, expected=None):
    variant, signer = _trust()
    if expected and _version(expected) < (3, 0, 0):
        variant = "full"  # Read archived 2.x packages only.
    folder = Path(folder).absolute()
    if folder.is_symlink() or folder.resolve() != folder:
        raise ValueError("Redirected distribution.")
    if (folder / "pupue.exe").stat().st_size > 256 * 1024 * 1024:
        raise ValueError("Package too large.")
    data = verify_release(folder, variant=variant, version=expected)
    _version(data["version"])
    if data.get("signature") != {"state": "self-signed", "thumbprint": signer}:
        raise ValueError("Unknown publisher or invalid package.")
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    verifier = paths.bundle_dir() / "tools/verify_local_signature.ps1"
    subprocess.run([str(ps), "-NoProfile", "-NonInteractive", "-File", str(verifier),
                    "-Path", str(folder / "pupue.exe"), "-Thumbprint", signer, "-Version", data["version"]],
                   cwd=ps.parent, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL, check=True, timeout=60, creationflags=subprocess.CREATE_NO_WINDOW)
    return data


def _updates(source=""):
    folder = Path(source).expanduser() if source else paths.app_dir() / "updates"
    if not source and not folder.exists():
        return "empty", None
    candidate = _verified(folder)
    version = candidate["version"]
    state = "new" if _version(version) > _version(__version__) else "current"
    return state, version


def update_rows():
    rows = [("Pupue", __version__, "good")]
    try:
        state, version = _updates()
    except _VERIFY_ERRORS:
        return rows + [("Пакет", "Не прошёл проверку версии, подписи или файлов", "warn")]
    status = {"empty": "Нет пакета в папке updates", "new": "Доступно обновление", "current": "Версия не новее"}
    return rows + [("Обновления", status[state], None)] + (
        [("Проверено", f"{version} · SHA-256 и подпись", "good")] if version else [])


def check_update(source):
    try:
        state, version = _updates(source)
        print(json.dumps(dict(installed=__version__, status=state, verified_version=version)))
        return 0
    except _VERIFY_ERRORS:
        print("Release verification failed. Nothing was installed.", file=sys.stderr)
        return 1


def _archives():
    app = paths.app_dir()
    if app.name in ("dist", "release"):
        return app.parent / ("build/releases" if app.name == "dist" else "releases")
    if app.name.startswith("candidate-") and app.parent.name == "build":
        return app.parent / "releases"
    return app / ("releases" if paths.is_frozen() else "build/releases")


def _versions():
    return sorted((p.name for p in _archives().glob("*") if _VERSION.fullmatch(p.name)
                   and not p.is_symlink() and (2, 0, 0) <= _version(p.name) < _version(__version__)
                   and (p / ".pupue-managed-v1").is_file()), key=_version, reverse=True)


def restore_app(version, destination):
    """Recover to a separate directory. Do not copy private profiles, start an EXE or modify a running build."""
    if version not in _versions():
        raise ValueError("Choose a local archive.")
    target = Path(destination).absolute()
    if target.exists() or target.resolve() != target:
        raise ValueError("Choose an unused directory.")
    source = _archives() / version / ("full" if _version(version) < (3, 0, 0) else _trust()[0])
    info = _verified(source, version)
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as temp:
        stage = Path(temp) / "recovered"
        stage.mkdir()
        for name in (*info["files"], "pupue.release.json"):
            (stage / name).parent.mkdir(exist_ok=True)
            shutil.copyfile(source / name, stage / name)
        if _verified(stage, version) != info:
            raise ValueError("Archive changed during restore.")
        stage.rename(target)


def summary_rows(cfg, *, saved=False):
    """Use a successful remember() only for this pass of the startup index."""
    from . import firmware_update as fw
    bundled = ((cfg.vid(), cfg.pid()) == fw._BUNDLED_USB and cfg.auth_key_is_default()
               and not cfg.expected_build() and not cfg.get("hid_serial"))
    copies = sum(1 for _ in fw._backup_folder().glob("*.pupue-fw.json"))
    return [("Резерв профиля", "Проверен" if saved or _last_good(Path(cfg.path)) else "Нет защищённой копии", None),
            ("Версии", ", ".join(_versions()) or "Нет предыдущих сборок", None),
            ("Копии прошивки", str(copies), None),
            ("Leonardo", "Стандартный профиль" if bundled else "Параметры отличаются от встроенной прошивки",
             None if bundled else "warn"),
            ("Проверить", "pupue.exe --recovery", "muted")]


def inventory(profile, rollback=None):
    from . import firmware_update as fw, image_info
    try:
        if rollback:
            restore_app(*rollback)
            print("Verified application restored to a new folder. Profile unchanged.")
            return 0
        cfg = config.load(profile)
        source, files, app = fw._bundle_manifest()
        for name in files:
            fw._asset_bytes(source, files, name)
        image = image_info.bundled()
        backups = []
        for candidate in sorted(fw._backup_folder().glob("*.pupue-fw.json"), reverse=True)[:50]:
            try:
                record = fw._load_backup(candidate)
                digest = fw._sha256(record.image)
                backups.append({"file": str(candidate), "board_bound": bool(record.board_id),
                                "application_sha256": digest, "short_id": digest[:12],
                                "matches_bundle": digest == image["application_sha256"]})
            except fw.FirmwareUpdateError:
                continue
        result = dict(version=__version__, profile_verified=cfg.source_ok and integrity.check(cfg.data)[0],
                      protected_copy=_last_good(Path(profile)) is not None, bundled_image=image,
                      firmware_bundle=app.firmware, stock_profile=(cfg.vid(), cfg.pid()) == fw._BUNDLED_USB
                      and cfg.auth_key_is_default() and not cfg.get("hid_serial") and not cfg.expected_build(),
                      firmware_backups=backups, app_archives=_versions(), commands=[
                          "--repair-profile", "--profile-history", "--restore-profile REVISION",
                          "--rollback-app VERSION NEW_FOLDER", "--rollback-firmware BACKUP"])
        if paths.is_frozen():
            verified = _verified(paths.app_dir(), __version__)
            if verified["build_inputs"]["firmware-manifest.json"] != fw._MANIFEST_SHA256:
                raise ValueError("Firmware bundle and release manifest differ.")
            result.update(installed=verified["variant"], local_signature_verified=True)
        print(json.dumps(result, indent=2))
        return 0
    except (*_VERIFY_ERRORS, fw.FirmwareUpdateError):
        if paths.is_frozen() and not rollback:
            try:
                _trust()
            except _VERIFY_ERRORS:
                print("Local signing identity unavailable. Use a Pupue build with a verified local signature. "
                      "No active files changed.", file=sys.stderr)
                return 1
        print("Recovery verification failed. No active files changed.", file=sys.stderr)
        return 1
