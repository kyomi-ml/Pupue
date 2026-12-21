"""Path resolution for source runs and frozen (PyInstaller/Nuitka) builds."""

import os
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from core import paths

_MISSING = object()


class _frozen:
    """Pretend to run as a one-file executable deployed in `exe_dir`."""

    def __init__(self, exe_dir, bundle_dir):
        self.exe_dir = exe_dir
        self.bundle_dir = bundle_dir
        self.exe = os.path.join(exe_dir, "pupue.exe")

    def __enter__(self):
        self.saved = (getattr(sys, "frozen", _MISSING),
                      getattr(sys, "_MEIPASS", _MISSING), sys.executable)
        sys.frozen = True
        sys._MEIPASS = self.bundle_dir
        sys.executable = self.exe
        return self

    def __exit__(self, *exc):
        frozen, meipass, exe = self.saved
        if frozen is _MISSING:
            del sys.frozen
        else:
            sys.frozen = frozen
        if meipass is _MISSING:
            del sys._MEIPASS
        else:
            sys._MEIPASS = meipass
        sys.executable = exe
        return False


def run(h):
    h.section("paths: source run")
    h.falsy("not frozen", paths.is_frozen())
    root = os.path.dirname(os.path.dirname(os.path.abspath(paths.__file__)))
    h.eq("app_dir is the project root", str(paths.app_dir()), root)
    h.eq("bundle_dir equals app_dir in a source run",
         str(paths.bundle_dir()), root)
    h.check("describe() mentions the source mode",
            "source" in paths.describe(), paths.describe())
    h.eq("config_path points at the project config.json",
         str(paths.config_path()), os.path.join(root, "config.json"))
    h.check("config_path exists", paths.config_path().exists())
    abs_log = str(paths.settings_path(os.path.join(root, "abs.log")))
    h.eq("absolute log path is kept", abs_log, os.path.join(root, "abs.log"))
    h.eq("relative log path resolves next to the app",
         str(paths.settings_path("other.log")), os.path.join(root, "other.log"))
    h.eq("empty value falls back to the default name",
         paths.settings_path("").name, paths.LOG_NAME)

    with tempfile.TemporaryDirectory(prefix="pupue-paths-") as directory:
        scratch = Path(directory)
        old, moved, bundle, local = (scratch / subdir for subdir in
                                     ("original", "moved", "bundle", "local"))
        for folder in (old, moved, bundle, local):
            folder.mkdir()
        clean = bundle / "config.json"
        clean.write_bytes(b'{"zone":21}')

        h.section("paths: frozen run migrates the adjacent config once")
        adjacent = old / "config.json"
        original = b'{\r\n  "zone": 33\r\n}\r\n'
        adjacent.write_bytes(original)
        profile = local / "Pupue" / "config.json"
        with patch.dict(os.environ, {"LOCALAPPDATA": str(local)}), _frozen(old, bundle):
            h.check("is_frozen() True", paths.is_frozen())
            h.eq("app_dir is the exe folder", paths.app_dir(), old)
            h.eq("bundle_dir is _MEIPASS", paths.bundle_dir(), bundle)
            h.eq("an adjacent config is selected first", paths.config_path(), adjacent)
            h.eq("migration preserves the exact file bytes", profile.read_bytes(), original)
            adjacent.write_bytes(b'{"zone":44}')
            h.eq("ongoing sidecar edits are still used in that folder", paths.config_path(), adjacent)
            h.eq("the existing user profile is never replaced by migration",
                 profile.read_bytes(), original)
            h.eq("log path lives next to the exe", paths.log_path(), old / "pupue.log")
            h.check("describe() mentions frozen", "frozen" in paths.describe(), paths.describe())

        with patch.dict(os.environ, {"LOCALAPPDATA": str(local)}), _frozen(moved, bundle):
            h.eq("a moved executable uses the already migrated profile", paths.config_path(), profile)
            h.falsy("no config sidecar is generated beside the moved executable",
                    (moved / "config.json").exists())

        h.section("paths: first launch with clean bundled settings")
        fresh = scratch / "fresh-local"
        # A coincidentally named file in an unrelated parent is not a migration source.
        (scratch / "config.json").write_bytes(b'{"zone":99}')
        with patch.dict(os.environ, {"LOCALAPPDATA": str(fresh)}), _frozen(moved, bundle):
            target = paths.config_path()
            h.eq("the clean bundle seeds LocalAppData on first launch",
                 target, fresh / "Pupue" / "config.json")
            h.eq("unrelated parent settings are not imported", target.read_bytes(), clean.read_bytes())
            h.falsy("first launch does not require writes in the launch folder",
                    (moved / "config.json").exists())

        h.section("paths: interrupted or invalid migration")
        fallback = scratch / "fallback"
        adjacent.write_bytes(b'{broken')
        with patch.dict(os.environ, {"LOCALAPPDATA": str(fallback)}), _frozen(old, bundle):
            h.eq("an existing malformed sidecar remains the selected path",
                 paths.config_path(), adjacent)
            h.falsy("malformed settings do not seed a new profile", fallback.exists())
            adjacent.with_suffix(".json.bak").write_bytes(original)
            h.eq("a loadable sidecar backup can seed the profile", paths.config_path(), adjacent)
            new_profile = fallback / "Pupue" / "config.json"
            h.eq("the sidecar backup is imported intact", new_profile.read_bytes(), original)
        new_profile.rename(new_profile.with_suffix(".json.bak"))
        with patch.dict(os.environ, {"LOCALAPPDATA": str(fallback)}), _frozen(moved, bundle):
            h.eq("the durable backup takes precedence over bundled settings",
                 paths.config_path(), new_profile)
            h.falsy("the durable backup is left for the config loader to recover",
                    new_profile.exists())

        h.section("paths: failed profile creation and missing bundle")
        blocked = scratch / "not-a-directory"
        blocked.write_bytes(b"test")
        with patch.dict(os.environ, {"LOCALAPPDATA": str(blocked)}), _frozen(moved, bundle):
            h.eq("failed profile creation falls back to the extracted bundle",
                 paths.config_path(), clean)
        with patch.dict(os.environ, {"LOCALAPPDATA": ""}), _frozen(moved, bundle):
            h.eq("without LocalAppData the bundle is usable directly", paths.config_path(), clean)
        clean.unlink()
        with patch.dict(os.environ, {"LOCALAPPDATA": ""}), _frozen(moved, bundle):
            h.eq("without either fallback the loader receives the absent adjacent path",
                 paths.config_path(), moved / "config.json")

        h.section("paths: writability probe")
        h.check("writable for a fresh file in an existing dir",
                paths._writable(scratch / "x.json"))
        h.falsy("not writable inside a missing directory",
                paths._writable(scratch / "nope" / "x.json"))
