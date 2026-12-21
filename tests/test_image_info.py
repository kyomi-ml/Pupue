"""Verify offline package fingerprints without opening a device or personal profile."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

from core import diagnostics, doctor, firmware_update as fw, image_info
from tests.test_diagnostics import _snapshot
from tests.test_simple import make_cfg, make_trigger


def _identity(h, root):
    region = b"\x01\x02\x03" + b"\xff" * (fw._BOOTLOADER_ADDRESS - 3)
    short_hex = fw._hex_record(0, region[:3]) + b"\r\n:00000001FF\r\n"
    expected = hashlib.sha256(region).hexdigest()
    h.eq("erased tail included", image_info.application_sha256(short_hex), expected)
    h.eq("record boundaries and line endings ignored",
         image_info.application_sha256(fw._encode_application(region)), expected)
    other = fw._hex_record(0, b"\x01\x02\x04") + b"\n:00000001FF\n"
    h.ne("one changed byte identifies a new application", image_info.application_sha256(other), expected)
    h.raises("partial image rejected", fw.FirmwareUpdateError,
             image_info.application_sha256, short_hex.splitlines()[0])

    source = root / "firmware_update"
    source.mkdir()
    file = source / "leonardo.hex"
    file.write_bytes(short_hex)
    digest = hashlib.sha256(short_hex).hexdigest()
    app = SimpleNamespace(firmware=6, protocol=5)
    sidecar = root / "firmware-resources.json"
    manifest = source, {file.name: digest}, app
    with patch.object(fw, "_bundle_manifest", return_value=manifest):
        image = image_info.bundled()
        h.eq("short local id", image["short_id"], expected[:12])
        h.eq("no metrics is supported", image_info.resource_comparison(image, {}), "unavailable")
        metrics = dict(application_sha256=digest, manifest_sha256=fw._MANIFEST_SHA256,
                       flash_bytes=15552, static_ram_bytes=1192)
        for invalid in (dict(application_sha256=expected), dict(manifest_sha256="wrong"),
                        dict(static_ram_bytes=True), dict(flash_bytes=32768)):
            sidecar.write_text(json.dumps(metrics | invalid))
            h.falsy("stale or invalid size metadata ignored", "flash_bytes" in image_info.bundled())
        sidecar.write_bytes(b"{" * 9000)
        h.falsy("oversize metadata ignored", "static_ram_bytes" in image_info.bundled())
        sidecar.write_text(json.dumps(metrics))
        image = image_info.bundled()
        h.eq("matching size observations", image_info.resource_comparison(image, metrics), "match")
        h.eq("different size reported", image_info.resource_comparison(image, {"flash_bytes": 112}), "mismatch")
        h.eq("old board has insufficient information",
             image_info.resource_comparison(image, {"static_ram_bytes": 1192}), "unavailable")
        h.eq("boolean does not count as telemetry",
             image_info.resource_comparison(image, {"flash_bytes": True}), "unavailable")
        file.write_bytes(other)
        h.raises("stale HEX rejected even after earlier success", fw.FirmwareUpdateError, image_info.bundled)
    return image


def _views(h, root, image):
    tr, link, *_ = make_trigger(make_cfg())
    tr._recorder = SimpleNamespace()
    with patch.object(image_info, "bundled", return_value=image):
        start = doctor.startup(root / "absent.json", session=tr._recorder)
    h.truthy("startup identifies the bundled file", any(image["short_id"] in value for _, value, _ in start))
    tr._setup_done = tr._board_was_connected = True
    tr._firmware, tr._protocol = 6, 5
    tr._board_stats = {"flash_bytes": 15552, "static_ram_bytes": 1192, "mouse_ready": True}
    tr._board_stats_at = tr.clock()
    link.controller_health = {"build": 26969, "private": "PRIVATE_POST"}
    with patch.object(image_info, "bundled", side_effect=AssertionError("disk access while drawing")):
        view = tr._diagnostic_snapshot(tr._board_stats_at)
        rows = diagnostics.rows(view, {})
        h.truthy("reports the controller build separately", any("26969" in v for _, v, _ in rows))
        h.truthy("sizes never confirm a flash read", any("не считан" in v for _, v, _ in rows))
        tr._board_stats["static_ram_bytes"] += 1
        h.truthy("warns about conflicting measurements",
                 any(t == "warn" and "отличаются" in v for _, v, t in doctor.live(tr)))
        stale = tr._diagnostic_snapshot(tr._board_stats_at + 3)
        h.falsy("stale build suppressed", any("26969" in v for _, v, _ in diagnostics.rows(stale, {})))
        with patch.object(diagnostics, "report_folder", return_value=root):
            output = diagnostics.save_report(view, {})
    data = json.loads(output.with_suffix(".json").read_text(encoding="utf-8"))
    h.eq("raw and normalized digests kept separate", data["bundled_image"], image)
    h.eq("controller build retained in JSON", data["controller_health"]["build"], 26969)
    h.falsy("excluded fields absent", "PRIVATE_" in json.dumps(data))
    with patch.object(image_info, "bundled", side_effect=fw.FirmwareUpdateError("bad bundle")), \
            patch.object(diagnostics, "report_folder", return_value=root):
        h.truthy("diagnostics remain usable without a valid local image",
                 diagnostics.save_report(_snapshot(), {}).is_file())


def run(h):
    h.section("Bundled firmware identity and passive comparison")
    with TemporaryDirectory() as work:
        root = Path(work)
        _views(h, root, _identity(h, root))
