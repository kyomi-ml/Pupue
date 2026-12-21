"""Local restore sets. Never start an executable or program a board on restore."""
from datetime import datetime
import hashlib
import json
from pathlib import Path
import re
import shutil
import tempfile

from . import __version__, config, firmware_update as fw, paths, profile_secrets, recovery

_ID = re.compile(r"[0-9]{8}-[0-9]{6}-[0-9]{6}")
_MANIFEST = "pupue.release.json"


def home():
    root = paths._profile_path("restore-points")
    if not root or root.resolve() != root.absolute():
        raise ValueError("LOCALAPPDATA is unavailable or redirected.")
    return root


def available():
    return sorted((p.name for p in home().glob("*") if _ID.fullmatch(p.name)
                   and p.resolve() == p.absolute() and (p / "index.dpapi").is_file()), reverse=True)


def _small(path, limit=1024 * 1024):
    if path.resolve() != path.absolute() or not path.is_file():
        raise ValueError("Missing or redirected file.")
    with path.open("rb") as stream:
        raw = stream.read(limit + 1)
    if not raw or len(raw) > limit:
        raise ValueError("Invalid file length.")
    return raw


def _copy_app(source, target, info):
    parents = set()
    for name in (*info["files"], _MANIFEST):
        destination = target / name
        if destination.parent not in parents:
            destination.parent.mkdir(exist_ok=True, parents=True)
            parents.add(destination.parent)
        shutil.copyfile(source / name, destination)


def _check_set(root, token):
    raw = profile_secrets._transform(_small(root / "index.dpapi", 8192), protect=False)
    index = json.loads(raw)
    if not isinstance(index, dict) or index.get("id") != token or index.get("schema") != 1:
        raise ValueError("Invalid restore point.")
    app = root / "app"
    signed = recovery._verified(app, index["version"])
    profile = _small(app / "config.json")
    image = _small(root / "leonardo.hex")
    manifest = _small(root / "manifest.json", 65536)
    if (not recovery._protected(profile) or index != _index(token, signed, profile, manifest, image)):
        raise ValueError("Restore point content changed.")
    return signed, profile, index, image


def _index(token, info, profile, manifest, image):
    data = json.loads(manifest)
    if (data["board"] != "arduino-leonardo" or info["build_inputs"]["firmware-manifest.json"] != fw._sha256(manifest)
            or data["files"]["leonardo.hex"] != fw._sha256(image)):
        raise ValueError("Firmware and application do not belong to the same release.")
    fw._verify_application_image(image)
    return dict(schema=1, id=token, version=info["version"], firmware=data["application"]["firmware"],
                package=hashlib.sha256(json.dumps(info, sort_keys=True).encode()).hexdigest(),
                profile=fw._sha256(profile), manifest=fw._sha256(manifest), image=fw._sha256(image))


def create(profile, *, source=None, version=__version__, bundle=None):
    """Use only the app's pinned bundle in the EXE. Source tooling can archive a verified old release."""
    root = home()
    root.mkdir(exist_ok=True, parents=True)
    source = Path(source or paths.app_dir()).absolute()
    info = recovery._verified(source, version)
    content = _small(Path(profile).absolute())
    if not recovery._protected(content):
        raise ValueError("Use a verified DPAPI profile before making a restore point.")
    if bundle is None:
        bundle, files, _ = fw._bundle_manifest()
        image = fw._asset_bytes(bundle, files, "leonardo.hex")
    else:
        if paths.is_frozen():
            raise ValueError("External bundle rejected.")
        image = _small(bundle / "leonardo.hex")
    manifest = _small(bundle / "manifest.json", 65536)
    token = datetime.now().strftime("%Y%m%d-%H%M%S-%f")
    index = _index(token, info, content, manifest, image)
    if shutil.disk_usage(root).free < sum((source / n).stat().st_size for n in info["files"]) + 2**22:
        raise OSError("Insufficient space for a restore point.")
    with tempfile.TemporaryDirectory(dir=root) as work:
        stage = Path(work) / "point"
        _copy_app(source, stage / "app", info)
        (stage / "app" / "config.json").write_bytes(content)
        (stage / "manifest.json").write_bytes(manifest)
        (stage / "leonardo.hex").write_bytes(image)
        (stage / "index.dpapi").write_bytes(profile_secrets._transform(json.dumps(index).encode(), protect=True))
        _check_set(stage, token)
        stage.rename(root / token)
    return token


def inspect(token, current=None, destination=None):
    if not _ID.fullmatch(token):
        raise ValueError("Choose an ID from --list-points.")
    root = home() / token
    from . import image_info
    info, profile, index, image = _check_set(root, token)
    digest = image_info.application_sha256(image)
    result = dict(id=token, version=info["version"], bundled_firmware=index["firmware"],
                  application_sha256=digest, image_id=digest[:12], verified=True, profile_changed=None)
    if current is not None:
        try:
            old = config._decode_config(profile)
            now = config._decode_config(_small(Path(current).absolute()))
            result["profile_changed"] = sorted(k for k in config.DEFAULTS
                                               if now.get(k, config.DEFAULTS[k]) != old.get(k, config.DEFAULTS[k]))
        except config._READ_ERRORS:
            pass
    if destination is not None:
        target = Path(destination).absolute()
        if target.exists() or target.resolve() != target or target.is_relative_to(home()):
            raise ValueError("Choose a new folder outside the archive.")
        target.parent.mkdir(exist_ok=True, parents=True)
        with tempfile.TemporaryDirectory(dir=target.parent) as work:
            stage = Path(work) / "recovered"
            _copy_app(root / "app", stage, info)
            (stage / "config.json").write_bytes(profile)
            if recovery._verified(stage, info["version"]) != info or _small(stage / "config.json") != profile:
                raise ValueError("Copy verification failed.")
            stage.rename(target)
        result["restored_to"] = str(target)
        result["board_written"] = False
    return result


def command(args, profile):
    try:
        if args.list_points:
            result = dict(points=available())
        elif args.create_point:
            result = dict(created=create(profile))
        else:
            token, dest = args.restore_point or (args.inspect_point, None)
            result = inspect(token, profile, dest)
        print(json.dumps(result, indent=2))
        return 0
    except Exception as exc:
        print(f"Restore point unavailable ({type(exc).__name__}). Check --recovery, profile and destination.")
        return 1
