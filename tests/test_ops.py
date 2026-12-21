"""Board diagnostics protocol and local config backup checks."""

from pathlib import Path
import tempfile

from core import codec, config as config_mod


def run(h):
    h.section("protocol: selftest / capabilities")
    c = codec.Codec(config_mod.DEFAULT_AUTH_KEY)
    pkt = c.selftest()
    h.eq("selftest frame length", len(pkt), codec.PACKET_SIZE)
    h.check("selftest frame verifies", codec.verify(
        pkt, c.key, nonce=c.nonce)[3])
    post = bytearray(64)
    post[0] = codec.CMD_SELFTEST_DATA
    post[1] = codec.PROTO_VERSION
    post[2] = codec.FIRMWARE_VERSION
    post[8] = 0x01 | 0x02 | 0x04 | 0x08
    post[9] = 0x50
    post[10] = 1
    post[11] = 0xBE
    post[12] = 0xEF
    info = codec.parse_selftest_frame(bytes(post))
    h.check("POST parses", info is not None)
    h.check("POST reports USB/EEPROM/WDT/RawHID",
            info["usb_ready"] and info["eeprom_ok"]
            and info["watchdog"] and info["rawhid"])
    h.eq("POST build", info["build"], 0xEFBE)
    h.check("legacy v4 caps do not claim POST",
            not (codec.LEGACY_V4_CAPS & codec.CAP_SELFTEST))
    h.check("capability constants are distinct",
            len({codec.CAP_BOARD_TRIGGER, codec.CAP_EEPROM, codec.CAP_STATS,
                 codec.CAP_DIAG, codec.CAP_FRAME_POLICY, codec.CAP_SELFTEST,
                 codec.CAP_WATCHDOG}) == 7)

    h.section("config: backups")
    with tempfile.TemporaryDirectory(prefix="pupue-ops-") as temp:
        path = Path(temp) / "config.json"
        cfg = config_mod.Config(path, {"color": [4, 5, 6]})
        cfg.save()
        cfg.save()
        h.check("save creates a backup", Path(cfg.backup_path).exists())
        path.write_text("{broken json", encoding="utf-8")
        warnings = []
        recovered = config_mod.load(path, warn_cb=warnings.append)
        h.eq("corrupt file falls back to the last good backup",
             recovered.get("color"), [4, 5, 6])
        h.check("fallback is warned", bool(warnings))
