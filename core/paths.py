"""Configuration and log locations for source and one-file Windows builds."""

import os
import sys
from pathlib import Path

from . import config as config_mod

CONFIG_NAME = "config.json"
LOG_NAME = "pupue.log"


def is_frozen() -> bool:
    """True when running from a PyInstaller/Nuitka one-file executable."""
    return bool(getattr(sys, "frozen", False))


def app_dir() -> Path:
    """Folder the application treats as its own (where settings live)."""
    if is_frozen():
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parent.parent


def bundle_dir() -> Path:
    """Folder that holds read-only resources shipped with the app."""
    if is_frozen():
        meipass = getattr(sys, "_MEIPASS", None)
        if meipass:
            return Path(meipass)
        # Nuitka one-file: resources sit next to the executable
        return Path(sys.executable).resolve().parent
    return app_dir()


def _writable(target: Path) -> bool:
    """Best-effort check that `target` can be created/overwritten."""
    if target.exists():
        return os.access(str(target), os.W_OK)
    parent = target.parent
    return parent.is_dir() and os.access(str(parent), os.W_OK)


def _profile_path(name):
    base = os.environ.get("LOCALAPPDATA")
    if base and Path(base).is_absolute():
        return Path(base) / "Pupue" / name
    return None


def _config_files(path):
    return path, path.with_name(path.name + ".bak")


def _has_config(path):
    try:
        return (any(file.is_file() for file in _config_files(path)) or
                path.with_name(path.name + ".last-good").is_file())
    except OSError:
        return False


def _seed_content(path):
    for file in _config_files(path):
        try:
            content = config_mod._read_file(file)
            config_mod._decode_config(content)
        except config_mod._READ_ERRORS:
            continue
        return content
    return None


def _seed_profile(profile, content):
    try:
        profile.parent.mkdir(parents=True, exist_ok=True)
        with config_mod._save_lock(profile):
            if not _has_config(profile):
                config_mod._replace_file(profile, content)
        return True
    except OSError:
        return False


def config_path(name: str = CONFIG_NAME) -> Path:
    """Prefer the adjacent config, then a durable profile for this Windows user."""
    directory = app_dir()
    sidecar = directory / name
    if not is_frozen():
        return sidecar

    profile = _profile_path(name)
    have_profile = profile is not None and _has_config(profile)
    bundled = bundle_dir() / name
    if _has_config(sidecar):
        if profile is not None and not have_profile:
            content = _seed_content(sidecar)
            if content is not None:
                _seed_profile(profile, content)
        return sidecar
    if have_profile:
        return profile

    content = _seed_content(bundled)
    if content is not None:
        if profile is not None and _seed_profile(profile, content):
            return profile
        return bundled
    return profile if profile is not None else sidecar


def update_profile_field(profile, key, value):
    path = Path(profile).resolve()
    if is_frozen():
        bundle = bundle_dir().resolve()
        if bundle != app_dir().resolve() and path.is_relative_to(bundle):
            raise PermissionError("profile is bundled")
    if not path.is_file() or not _writable(path):
        raise PermissionError("profile is unavailable for editing")
    config_mod.update_profile_field(path, key, value)


def log_path(name: str = LOG_NAME) -> Path:
    """Writable log path. An absolute setting in the config wins."""
    if os.path.isabs(name):
        return Path(name)
    target = app_dir() / name
    if _writable(target):
        return target
    return bundle_dir() / name


def settings_path(value: str, default: str = LOG_NAME) -> Path:
    """Resolve a path-looking config value (absolute stays absolute)."""
    name = value or default
    if os.path.isabs(str(name)):
        return Path(name)
    return log_path(str(name))


def describe() -> str:
    """Short human-readable description used by --version / the banner."""
    mode = "frozen" if is_frozen() else "source"
    return f"{mode}, app={app_dir()}, bundle={bundle_dir()}"
