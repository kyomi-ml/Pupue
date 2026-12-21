"""Identify the bundled application without reading the controller's flash."""
import json

from . import firmware_update as fw


_LIMITS = {"flash_bytes": fw._BOOTLOADER_ADDRESS, "static_ram_bytes": 2560}


def application_sha256(hex_bytes):
    """Hash the same padded bytes that the existing backup reader returns."""
    return fw._sha256(fw._application_bytes(hex_bytes))


def _sizes(values):
    if not isinstance(values, dict):
        return {}
    return {key: values[key] for key, limit in _LIMITS.items()
            if type(values.get(key)) is int and 0 < values[key] <= limit}


def _metrics(path, hex_sha256):
    """A missing or stale optional build report must never be treated as evidence."""
    try:
        if path.is_symlink() or not path.is_file():
            return {}
        with path.open("rb") as stream:
            data = stream.read(8193)
        if len(data) > 8192:
            return {}
        metrics = json.loads(data)
        # The older metrics schema names its hash of the raw Intel HEX file
        # application_sha256. Check that digest before using either size.
        if (isinstance(metrics, dict) and metrics.get("manifest_sha256") == fw._MANIFEST_SHA256
                and metrics.get("application_sha256") == hex_sha256):
            sizes = _sizes(metrics)
            if sizes.keys() == _LIMITS.keys():
                return sizes
    except (OSError, ValueError, RecursionError):
        pass
    return {}


def bundled():
    """Verify all image inputs afresh. Call on the startup worker or explicit export."""
    source, files, app = fw._bundle_manifest()
    image = fw._asset_bytes(source, files, "leonardo.hex")
    digest = application_sha256(image)
    hex_digest = files["leonardo.hex"]
    return dict(application_sha256=digest, short_id=digest[:12], hex_sha256=hex_digest,
                firmware=app.firmware, protocol=app.protocol,
                **_metrics(source.parent / "firmware-resources.json", hex_digest))


def resource_comparison(image, observation):
    """Resource sizes can disprove a match but cannot authenticate device code."""
    expected, observed = _sizes(image), _sizes(observation)
    if any(expected[k] != observed[k] for k in expected.keys() & observed.keys()):
        return "mismatch"
    if observed and expected.keys() == observed.keys() == _LIMITS.keys():
        return "match"
    return "unavailable"


def board_build(post):
    value = post.get("build") if isinstance(post, dict) else None
    return value if type(value) is int and 0 <= value <= 65535 else None


def board_rows(image, observation, post=None):
    rows = []
    build = board_build(post)
    if build is not None:
        rows.append(("Сборка платы", f"{build} · номер может повторяться", "muted"))
    state = resource_comparison(image, observation)
    if state == "mismatch":
        rows.append(("Память платы", "Размеры отличаются от образа в Pupue", "warn"))
    elif state == "match":
        rows.append(("Память платы", "Размеры совпадают · хеш платы не считан", "muted"))
    return rows
