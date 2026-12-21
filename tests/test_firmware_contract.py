"""
Firmware <-> client contract checks.

These parse the real firmware sources (main.cpp, hidmouserptparser.cpp,
platformio.ini, the board json) and assert that every constant, command byte,
timing default, algorithm constant and identity value still agrees with
`core/codec.py` / `config.json`, and that the mouse passthrough is still
untouched by the command channel. This is what catches drift between the two
sides of the protocol without needing the board.
"""

import configparser
import hashlib
import json
import os
from pathlib import Path
import random
import re

from core import codec, config as config_mod
from tools.stage_firmware_update import (
    APP_LIMIT, RAM_LIMIT, MIN_FLASH_RESERVE, MIN_RAM_RESERVE,
    BUNDLED_DESCRIPTORS, _check_usb_descriptors, _application_metadata, _read_application, _resource_budget,
)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FW = os.path.join(ROOT, "firmware")
MAIN_CPP = os.path.join(FW, "src", "main.cpp")
PARSER_CPP = os.path.join(FW, "src", "hidmouserptparser.cpp")
PARSER_H = os.path.join(FW, "src", "hidmouserptparser.h")
PLATFORMIO = os.path.join(FW, "platformio.ini")
BOARD_JSON = os.path.join(FW, "boards", "leonardo_spoof.json")


def _read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def _define(text, name):
    m = re.search(r"#define\s+" + re.escape(name) + r"\s+([0-9A-Fa-fxX]+)", text)
    if m:
        return m.group(1)
    # PlatformIO style: -D NAME=VALUE
    m = re.search(r"-D\s*" + re.escape(name) + r"\s*=\s*([0-9A-Fa-fxX]+)", text)
    return m.group(1) if m else None


def _assign(text, name):
    """Value of a C initialiser: `name = 5;` (variables, not macros)."""
    m = re.search(re.escape(name) + r"\s*=\s*([0-9A-Fa-fxX]+)\s*;", text)
    return int(m.group(1), 0) if m else None


def _int(value):
    return int(value, 0) if value is not None else None


def _firmware_mix32(cmd, param, seq, key):
    """The exact uint32_t arithmetic from main.cpp, run in Python."""
    m = 0xFFFFFFFF
    h = (key ^ 0x9E3779B9) & m
    h = ((h ^ (cmd & 0xFF)) * 0x85EBCA6B) & m
    h = ((h ^ (param & 0xFF)) * 0xC2B2AE35) & m
    h = ((h ^ (seq & 0xFF)) * 0x27D4EB2F) & m
    h = ((h ^ ((seq >> 8) & 0xFF)) * 0x165667B1) & m
    h ^= h >> 15
    h = (h * 0x2545F491) & m
    h ^= h >> 13
    return h & m


def _check_health_extensions(h):
    h.section("firmware: health extension compatibility")
    stats = bytearray(64)
    stats[0:3] = bytes([codec.CMD_STATS_DATA, codec.PROTO_VERSION, codec.FIRMWARE_VERSION])
    stats[4:7] = codec.PUBLIC_TAG.to_bytes(3, "little")
    stats[37] = 1
    stats[39] = 7
    stats[52:54] = b"\xCD\xAB"
    original = codec.parse_stats_frame(stats)
    h.eq("health v1 still reports EEPROM generation", original["eeprom_generation"], 0xABCD)
    h.falsy("a legacy board does not report synthetic memory data", "flash_bytes" in original)
    stats[54] = 1
    expected = {"flash_bytes": 26218, "static_ram_bytes": 1103, "min_free_ram_bytes": 803,
                "malformed_reports": 65535, "host_timeouts": 255}
    for offset, key in zip((55, 57, 59, 61), tuple(expected)[:4]):
        stats[offset:offset + 2] = expected[key].to_bytes(2, "little")
    stats[63] = expected["host_timeouts"]
    h.eq("all extension counters preserve byte order and older fields",
         codec.parse_stats_frame(stats), {**original, **expected})
    for size in range(54, 64):
        h.eq(f"truncation at byte {size} leaves base health intact",
             codec.parse_stats_frame(stats[:size]), original)
    stats[54] = 2
    h.eq("future resource extension is ignored", codec.parse_stats_frame(stats), original)

    selftest = bytearray(64)
    selftest[0:3] = bytes([codec.CMD_SELFTEST_DATA, codec.PROTO_VERSION, codec.FIRMWARE_VERSION])
    selftest[4:7] = stats[4:7]
    original = codec.parse_selftest_frame(selftest)
    h.falsy("legacy self-test has no invented downstream identity", "mouse_vid" in original)
    selftest[16:26] = bytes((1, 1, 0x34, 0x12, 0x78, 0x56, 2, 6, 4, 3))
    expected = dict(mouse_ready=True, mouse_vid=0x1234, mouse_pid=0x5678, mouse_poll_ms=2,
                    mouse_report_len=6, mouse_last_len=4, mouse_format=3)
    h.eq("downstream identity and both report lengths decode independently",
         codec.parse_selftest_frame(selftest), {**original, **expected})
    for size in range(16, 26):
        h.eq(f"short self-test ({size} bytes) preserves legacy fields",
             codec.parse_selftest_frame(selftest[:size]), original)
    selftest[16] = 2
    h.eq("unknown downstream extension is ignored", codec.parse_selftest_frame(selftest), original)
    selftest[16:26] = bytes((1,)) + bytes(9)
    disconnected = codec.parse_selftest_frame(selftest)
    h.falsy("disconnected device has no stale identity",
            any(disconnected[field] for field in expected))
    selftest[26:29] = bytes((1, 0xDC, 0x01))
    h.eq("stack depth survives a mouse disconnect", codec.parse_selftest_frame(selftest),
         {**disconnected, "peak_stack_bytes": 476})
    for size in (27, 28):
        h.eq(f"truncated stack sample ({size} bytes) is ignored",
             codec.parse_selftest_frame(selftest[:size]), disconnected)
    selftest[26] = 2
    h.eq("unknown stack extension is ignored", codec.parse_selftest_frame(selftest), disconnected)
    selftest[16] = 0
    selftest[26] = 1
    h.eq("stack marker is independent of the descriptor extension",
         codec.parse_selftest_frame(selftest), {**original, "peak_stack_bytes": 476})
    h.falsy("a fresh board may have no persisted settings", original["eeprom_ok"])
    baseline = codec.parse_selftest_frame(selftest)
    selftest[29:39] = bytes((1, 7, 3, 0xCD, 0xAB, 0xFF, 0xFF, 0x82, 0x04, 3))
    selftest[39:47] = bytes((6, 1, 4, 5, 5, 5, 5, 5))
    selftest[47:51] = bytes((0x03, 0x02, 0x01, 0x0F))
    expected = dict(safe_boot=True, eeprom_fault=True, host_recovery_pending=True,
                    crash_streak=3, recovery_attempts=0xABCD, journal_seq=65535,
                    policy_commits=0x0482, fault_history=[6, 1, 4], quick_edges=0x0203,
                    long_holds=0x0F01)
    h.eq("health counters decode little endian and ignore unused history bytes",
         codec.parse_selftest_frame(selftest), {**baseline, **expected})
    for size in range(30, 51):
        h.eq(f"truncated recovery diagnostics ({size} bytes) preserve earlier fields",
             codec.parse_selftest_frame(selftest[:size]), baseline)
    selftest[38] = 9
    h.eq("invalid record count cannot cross the button statistics boundary",
         codec.parse_selftest_frame(selftest), baseline)
    selftest[38] = 8
    selftest[29] = 2
    h.eq("unknown recovery extension is ignored", codec.parse_selftest_frame(selftest), baseline)
    selftest[29] = 1
    legacy = codec.parse_selftest_frame(selftest)
    selftest[51:] = bytes.fromhex("01 03 05 CD AB 00 01 07 00 02 04 0A FF")
    input_health = dict(manual_mouse_only=True, descriptor_known=True, descriptor_fallback=False,
                        last_poll_code=5, poll_errors=0xABCD, learning_reports=256, other_reports=7,
                        policy_reports=1026, usb_wakeups=10, movement_overflows=255)
    h.eq("input health is appended without changing older self-test fields",
         codec.parse_selftest_frame(selftest), {**legacy, **input_health})
    for size in range(51, 64):
        h.eq(f"truncation at byte {size} leaves prior diagnostics intact",
             codec.parse_selftest_frame(selftest[:size]), legacy)
    selftest[52] = 4
    h.eq("unknown layouts fall back to learning and do not imply manual safe mode",
         codec.parse_selftest_frame(selftest),
         {**legacy, **input_health, "manual_mouse_only": False,
          "descriptor_known": False, "descriptor_fallback": True})
    selftest[51] = 2
    h.eq("future input extension is ignored", codec.parse_selftest_frame(selftest), legacy)


def _check_descriptor_guard(h):
    image = bytearray()
    symbols = ""
    for name, descriptor in BUNDLED_DESCRIPTORS.items():
        symbols += f"{len(image):08x} {len(descriptor):08x} t {name}\n"
        image.extend(descriptor)
    _check_usb_descriptors(image, symbols)
    for name, descriptor in BUNDLED_DESCRIPTORS.items():
        changed = bytearray(image)
        changed[image.index(descriptor) + len(descriptor) - 1] ^= 1
        h.raises(f"a changed {name} blocks packaging", ValueError, _check_usb_descriptors, changed, symbols)
        h.raises(f"a duplicated {name} blocks packaging", ValueError, _check_usb_descriptors,
                 image + descriptor, symbols)
    h.raises("extra compiled HID collections block packaging", ValueError, _check_usb_descriptors,
             image, symbols + "00000001 00000002 t _hidMultiReportDescriptorKeyboard\n")


def _check_stock_build(h):
    h.section("firmware: packaged Leonardo release")
    _check_descriptor_guard(h)
    recipe = configparser.ConfigParser(interpolation=None)
    recipe.read(Path(ROOT, "packaging", "firmware_update.ini"), encoding="utf-8")
    section = recipe["env:leonardo"]
    h.eq("release default selects the packaged environment", recipe["platformio"]["default_envs"], "leonardo")
    h.eq("release uses the Rival 3 board definition", section["board"], "leonardo_spoof")
    h.eq("release reads the shared board directory", recipe["platformio"]["boards_dir"], "boards")
    h.eq("release uses the quiet pin variant", section["board_build.variant"], "leonardo_quiet")
    h.check("release build disables CDC so Windows sees one HID device",
            "-D CDC_DISABLED" in section["build_flags"])
    h.check("release build flags leave the USB identity to the board file",
            not re.search(r"USB_(?:VID|PID|PRODUCT|MANUFACTURER)", section["build_flags"]))
    pins = section["lib_deps"].split()
    h.check("both release libraries use immutable commit references",
            len(pins) == 2 and all(re.search(r"#[a-f0-9]{40}$", pin) for pin in pins))
    app = _application_metadata(Path(MAIN_CPP))
    h.eq("application metadata matches the Rival 3 identity and protocol versions", app, {
        "usb_vid": 0x1038, "usb_pid": 0x1820, "usb_product": "Rival 3",
        "protocol": codec.PROTO_VERSION, "firmware": codec.FIRMWARE_VERSION,
    })
    # A source checkout may not have staged the optional release bundle yet.
    metrics_path = Path(ROOT, "build", "firmware-resources.json")
    if not metrics_path.exists():
        return
    metrics = json.loads(metrics_path.read_text(encoding="utf-8"))
    stage = metrics_path.parent / "firmware_update"
    raw = (stage / "manifest.json").read_bytes()
    manifest = json.loads(raw)
    image = _read_application(stage / "leonardo.hex")
    h.eq("build metrics match staged manifest", metrics["manifest_sha256"],
         hashlib.sha256(raw).hexdigest())
    h.eq("release manifest matches the actual compile recipe", manifest["application"], app)
    h.eq("build metrics match staged image", metrics["application_sha256"],
         hashlib.sha256(image).hexdigest())
    h.eq("staged image hash matches manifest", manifest["files"]["leonardo.hex"],
         metrics["application_sha256"])
    h.check("packaged image stays inside both resource budgets",
            0 < metrics["flash_bytes"] <= APP_LIMIT - MIN_FLASH_RESERVE
            and 0 < metrics["static_ram_bytes"] <= RAM_LIMIT - MIN_RAM_RESERVE)


def run(h):
    _check_health_extensions(h)
    _check_stock_build(h)
    src = _read(MAIN_CPP)
    ini = _read(PLATFORMIO)
    parser = _read(PARSER_CPP)
    parser_h = _read(PARSER_H)
    board = json.loads(_read(BOARD_JSON))
    cfg = config_mod.load(os.path.join(ROOT, "config.json"))
    h.section("firmware: sources present")
    for path in (MAIN_CPP, PARSER_CPP, PARSER_H, PLATFORMIO, BOARD_JSON):
        h.check(f"{os.path.basename(path)} exists", os.path.exists(path))

    h.section("firmware: protocol constants")
    proto = _int(_define(src, "PROTO_VERSION"))
    fwver = _int(_define(src, "FIRMWARE_VERSION"))
    h.eq("PROTO_VERSION is defined", proto, codec.PROTO_VERSION)
    h.eq("FIRMWARE_VERSION is defined", fwver, codec.FIRMWARE_VERSION)
    h.eq("CMD_CLICK agrees", _int(_define(src, "CMD_CLICK")), codec.CMD_CLICK)
    h.eq("CMD_SET_TIMING agrees",
         _int(_define(src, "CMD_SET_TIMING")), codec.CMD_SET_TIMING)
    h.eq("CMD_PING agrees", _int(_define(src, "CMD_PING")), codec.CMD_PING)
    h.eq("CMD_DIAG agrees", _int(_define(src, "CMD_DIAG")), codec.CMD_DIAG)
    h.eq("CMD_DIAG_DATA agrees",
         _int(_define(src, "CMD_DIAG_DATA")), codec.CMD_DIAG_DATA)
    h.eq("CMD_NOISE agrees", _int(_define(src, "CMD_NOISE")), codec.CMD_NOISE)
    h.eq("CMD_PONG agrees", _int(_define(src, "CMD_PONG")), codec.CMD_PONG)
    h.eq("PUBLIC_TAG agrees",
         _int(_define(src, "PUBLIC_TAG")), codec.PUBLIC_TAG)
    for name in ("CMD_CLICK", "CMD_SET_TIMING", "CMD_PING", "CMD_DIAG",
                 "CMD_FRAME_POLICY", "CMD_STATS", "CMD_TRIGGER_STATE",
                 "CMD_SET_GATE", "CMD_TRIGGER_STOP", "CMD_SAVE", "CMD_LOAD",
                 "CMD_NOISE", "CMD_PONG", "CMD_DIAG_DATA",
                 "CMD_STATS_DATA"):
        h.check(f"the firmware handles {name}", name in src)

    h.section("firmware: protocol v4 integrity")
    h.check("a 40-bit MAC exists", "mac40(" in src)
    h.check("the MAC is bound to the session nonce",
            "sessionNonce" in src and "n32" in src)
    h.check("a PING proposes the nonce without taking the session",
            "memcpy(sessionNonce, pkt + 8" in src and "nonceProvisional = true" in src)
    h.check("the MAC covers command, param, seq, length and payload",
            "body[4] = len;" in src)
    h.check("the keystream matches the codec",
            "padInit(seq, 4)" in src and "1664525UL" in src)
    h.check("a frame whose MAC does not match is dropped",
            "if (!proven) return;" in src
            and "foreign client / wrong session" in src)
    h.check("the plaintext PING is still accepted first",
            "if (pkt[0] == CMD_PING)" in src
            and "wireTag(pkt) != PUBLIC_TAG" in src)
    h.check("the v4 payload starts at byte 10",
            "reportHeaderSize = 10" in src and "len   = unxor(pkt[9], 0)" in src)
    h.check("the payload limit is derived from the report size before decoding",
            "maxPayloadSize = sizeof(rawhidData) - reportHeaderSize" in src
            and src.index("if (!validPayloadLength(cmd, len)) return;")
            < src.index("body[i] = unxor(pkt[reportHeaderSize + i], i)"))
    h.check("a build fingerprint is reported",
            "buildId()" in src and "out[15] = (uint8_t)(buildId() & 0xFF)" in src)

    h.section("firmware: command flood guard")
    h.check("a per-second command budget exists",
            _int(_define(src, "CMD_FLOOD_PER_SEC")) > 0)
    h.check("a lockout window exists",
            _int(_define(src, "CMD_FLOOD_LOCK_MS")) > 0)
    h.check("exceeding the budget disarms the trigger",
            "stopTrigger();" in src and "cmdLockUntil" in src)
    h.check("a stop command is always allowed through",
            "critical = (cmd == CMD_TRIGGER_STOP" in src)
    h.check("the lockout is counted for the stats frame", "cmdLocked++" in src)
    h.check("the lockout counter is reported",
            "out[32] = (uint8_t)(cmdLocked & 0xFF)" in src)

    h.section("firmware: no host move channel")
    h.falsy("CMD_MOVE is gone from the firmware", "CMD_MOVE" in src)
    h.falsy("CAP_MOVE is gone from the capabilities",
            re.search(r"#define\s+CAP_MOVE\b", src) is not None)
    h.falsy("no botMove helper remains", "botMove(" in src)

    h.section("firmware: board-side trigger")
    h.check("the gate is the physical button bit",
            "(physButtons >> gateBit) & 1" in src)
    h.check("the physical button mask clears on mouse disconnect",
            "mouseWasConnected && !connected" in src
            and "Hid.isReady()" in src and "checkMouseConnection();" in src)
    h.check("every forwarded report updates the physical mask",
            "physButtons = m;" in src)
    h.check("a re-acquired target fires at once (no leftover interval)",
            "trgNextAtMs = 0;" in src)
    h.check("the colour state expires (TTL fail-safe)",
            "<= (uint32_t)trgTtlMs" in src)
    h.check("the board is never armed at boot", "trgEnabled = false;" in src)
    h.check("a stop releases the button immediately",
            "static void stopTrigger()" in src and "if (botLmb) botRelease();" in src)
    h.check("edge and hold modes exist",
            "if (trgHoldMode)" in src and "trgWasPresent" in src)
    h.check("the interval is jittered (triangular, no float)",
            "jitteredInterval()" in src and "(a + b) / 2" in src)
    h.check("a sliding spacing cap is enforced on the board",
            "rateAllows(" in src and "1000UL / trgMaxPerSec" in src
            and "rateCount" not in src)
    h.check("a PING only proposes a session; the old nonce keeps working",
            "previousNonceValid" in src and "NONCE_GRACE_MS" in src
            and "commitProvisionalSession()" in src)
    expire = src.split("static void expireProvisionalSession()")[1].split("static void sendPong")[0]
    h.check("an unproven proposal expires by reverting, not by taking over",
            "memcpy(sessionNonce, previousNonce" in expire
            and "commitProvisionalSession" not in expire)
    h.check("a PING flood cannot flood PONGs", "lastPongMs" in src)
    h.check("dry-run runs the state machine without pressing",
            "if (!clickDryRun)" in src and "clickDryRun = dryRun;" in src)

    h.section("firmware: EEPROM policy storage")
    h.check("the policy block has a magic and a version",
            "EE_MAGIC" in src and "EE_VERSION" in src)
    h.check("integrity is CRC-16 (not just CRC-8)",
            "eeCrc16" in src and "0x1021" in src)
    h.check("a record requires a final commit marker and a matching CRC",
            "buf[eeCommitOffset] == eeCommitted" in src
            and "eeCrc16(buf, 18) == readLe16(buf + 18)" in src)
    h.check("loaded values are range-checked",
            "policyFieldsValid(buf)" in src and "interval >= 1 && interval <= 60000" in src)
    h.check("save/load are real commands",
            "savePolicyToEeprom();" in src and "loadPolicyFromEeprom();" in src)

    h.section("firmware: report framing filter (own-movement bug guard)")
    h.eq("the tracked-length table size matches the codec",
         _int(_define(parser_h, "RPT_MAX_TRACKED_LEN")),
         codec.MAX_TRACKED_LEN)
    h.eq("the sample size matches the codec",
         _int(_define(parser_h, "RPT_SAMPLE_BYTES")),
         codec.DIAG_SAMPLE_BYTES)
    h.check("a live-stream gap threshold exists",
            _int(_define(parser_h, "RPT_TRUST_GAP_MS")) > 0
            and _int(_define(parser_h, "RPT_TRUST_GAP_MS")) <= 500)
    h.check("a bootstrap window exists",
            _int(_define(parser_h, "RPT_BOOTSTRAP_MS")) > 0)
    h.check("the parser counts reports per length",
            "lenVotes[len]++" in parser)
    h.check("two frames within the gap mark the length as a live stream",
            "lenVotes[len] != 0" in parser
            and "<= RPT_TRUST_GAP_MS" in parser
            and "trustedMask |=" in parser)
    h.check("only the busiest trusted length is forwarded",
            "len == best" in parser)
    h.check("a stream of only slow frames is dropped",
            "RPT_BOOTSTRAP_MS" in parser and "lastFlags = 0x02 | 0x04;" in parser)
    rejected = parser.split("if (!shouldForward(len, now))", 1)[1].split("return;", 1)[0]
    h.check("untrusted reports can only release held buttons of the same layout",
            "len == forwardedLength" in rejected and "previousButtonsState &= buf[0]" in rejected
            and "onButtonMask(previousButtonsState)" in rejected
            and "onMouseMove(" not in rejected and "onScroll(" not in rejected)
    h.check("short, null and untracked frames never train the parser",
            parser.index("if (!buf || len < 3 || len >= RPT_MAX_TRACKED_LEN)")
            < parser.index("if (!shouldForward(len, now))"))
    h.check("disconnect clears votes but retains the length policy",
            "Mou.resetLearner(true);" in src and "if (!disconnected)" in parser)

    h.section("firmware: report sampler (CMD_DIAG)")
    h.check("the sampler is driven from the loop", "diagTick();" in src)
    h.check("CMD_DIAG schedules a capture window", "diagAtMs = millis() + window"
            in src)
    h.check("the learner can be reset on request", "Mou.resetLearner();" in src)
    h.check("results are streamed back over RawHID",
            "CMD_DIAG_DATA" in src and "RawHID.write(out, sizeof(out))" in src)
    h.check("the window is clamped", "window > 30000" in src
            and "window < 200" in src)

    h.section("firmware: auth key matches config.json")
    key = _int(_define(ini, "AUTH_KEY"))
    h.eq("AUTH_KEY is defined in platformio.ini", key, cfg.auth_key(),
         f"firmware={key!r} config={cfg.auth_key():#010x}")
    h.check("AUTH_KEY is 32-bit", key is not None and key > 0xFFFF)
    h.check("the old v1 XOR key is gone", "XOR_KEY_INITIAL" not in src
            and "xor_key" not in src)
    h.check("the mixer constants are the documented ones",
            all(c in src for c in ("0x9E3779B9", "0x85EBCA6B", "0xC2B2AE35",
                                   "0x27D4EB2F", "0x165667B1", "0x2545F491")))
    h.check("the mixer shifts match", "h >> 15" in src and "h >> 13" in src)
    h.check("the key fingerprint seeds match",
            "0xA5A5UL" in src and "0x5A5AUL" in src)
    rnd = random.Random(11)
    mismatch = 0
    for _ in range(300):
        c, p = rnd.randrange(256), rnd.randrange(256)
        s = rnd.randrange(65536)
        k = rnd.randrange(0x100000000)
        if _firmware_mix32(c, p, s, k) != codec.mix32(c, p, s, k):
            mismatch += 1
    h.eq("the C mixer arithmetic equals codec.mix32 over 300 random inputs",
         mismatch, 0)
    h.check("the firmware computes the MAC from cmd/param/seq/payload",
            "mac40(cmd, param, seq, body, len, NULL, sessionNonce)" in src)

    h.section("firmware: authentication is enforced")
    h.check("the MAC is compared before any action",
            "if (!proven) return;" in src
            and "foreign client / wrong session" in src)
    h.check("the MAC check comes before the command dispatch",
            src.index("if (!proven) return;")
            < src.index("if (cmd == CMD_CLICK)"))
    h.check("repeats and frames outside the window are dropped",
            "if (delta > 0)" in src and "back >= 32" in src
            and "((seqWindow >> back) & 1u)" in src)
    h.check("a 32-frame sliding window tracks accepted sequences",
            "seqWindow" in src and "uint16_t back" in src
            and "delta < 32" in src)
    h.check("a forward frame shifts the window and marks the newest bit",
            "(seqWindow << delta) | 1u" in src)
    h.check("a late frame is accepted only when its bit is still clear",
            "((seqWindow >> back) & 1u)" in src
            and "seqWindow |= (UINT32_C(1) << back)" in src)
    h.check("a large forward jump is accepted without reopening old frames",
            "else seqWindow = 1u;" in src)
    h.check("a proven new session resets the replay window",
            "commitProvisionalSession" in src and "seqSeen = false;" in src
            and "commitProvisionalSession();" in src)
    h.check("the PING check is plaintext and comes first",
            "if (pkt[0] == CMD_PING)" in src
            and src.index("if (pkt[0] == CMD_PING)")
            < src.index("uint8_t  cmd   = unxor"))
    h.check("only the handshake skips authentication",
            src.count("PUBLIC_TAG") >= 3)

    h.section("firmware: packet size and receive path")
    m = re.search(r"uint8_t\s+rawhidData\s*\[\s*(\d+)\s*\]", src)
    size = int(m.group(1)) if m else None
    h.eq("RawHID buffer is 64 bytes", size, codec.PACKET_SIZE)
    h.check("RawHID.begin uses the same buffer/size",
            "RawHID.begin(rawhidData, sizeof(rawhidData))" in src)
    h.check("the receive loop waits for a full report",
            "rxAvail >= (int)sizeof(rawhidData)" in src)
    h.check("a stale partial report is dropped instead of blocking the next",
            "else if (rxAvail > 0)" in src
            and "while (RawHID.available() > 0)" in src)
    h.check("the drain loop reads the whole report",
            "for (size_t i = 0; i < sizeof(rawhidData); i++)" in src)
    h.check("PONG is written on the RawHID IN endpoint",
            "RawHID.write(out, sizeof(out))" in src)

    h.section("firmware: click timing defaults")
    dmin = _assign(src, "clkDelayMin")
    dmax = _assign(src, "clkDelayMax")
    hmin = _assign(src, "clkHoldMin")
    hmax = _assign(src, "clkHoldMax")
    h.eq("clkDelayMin", dmin, 1)
    h.eq("clkDelayMax", dmax, 3)
    h.eq("clkHoldMin", hmin, 16)
    h.eq("clkHoldMax", hmax, 25)
    h.eq("default delay matches config.json",
         (dmin, dmax), (cfg.get("delay_min_ms"), cfg.get("delay_max_ms")))
    h.eq("default hold matches config.json",
         (hmin, hmax), (cfg.get("hold_min_ms"), cfg.get("hold_max_ms")))
    h.check("timing values are clamped to 1..254 in the firmware",
            "clampTiming" in src and "v > 254" in src)
    h.check("an empty timing range is repaired",
            "if (dmax <= dmin) dmax = dmin + 1" in src
            and "if (hmax <= hmin) hmax = hmin + 1" in src)

    h.section("firmware: click state machine")
    h.check("cooldown constant present",
            _int(_define(src, "CLICK_COOLDOWN_MS")) > 0)
    h.check("cooldown is applied after release",
            "startClickCooldown(now);" in src
            and "if (clickHolding) startClickCooldown(micros());" in src)
    h.check("cooldown compares unsigned elapsed time and clears the active state",
            "(uint32_t)(now - clickCooldownStartedUs) >= CLICK_COOLDOWN_US" in src
            and "clickCooldownActive = false;" in src
            and "clickCooldownUntilUs" not in src)
    h.check("clicks are ignored while pending/holding/in cooldown",
            "clickPending || clickHolding" in src)
    tick_body = src.split("static void clickTick()")[1].split("void setup()")[0]
    h.check("idle ticks retire an expired cooldown before servicing any clicks",
            tick_body.index("clickInCooldown(now);") < tick_body.index("if (clickPending"))
    h.check("the state machine is non-blocking (no delay() in clickTick)",
            "delay(" not in tick_body)
    h.check("the bot goes through the arbitration helpers",
            "botPress();" in tick_body and "botRelease();" in tick_body)

    h.section("firmware: button arbitration (the user's mouse always works)")
    h.check("the physical mask is tracked",
            "onButtonMask" in src and "onButtonMask" in parser
            and "onButtonMask" in parser_h)
    h.check("the bot never presses while the user holds LMB",
            "static void botPress()" in src and "userHoldsLmb()" in src)
    h.check("the bot never releases the user's hold",
            "static void botRelease()" in src)
    h.check("a bot release is guarded, not unconditional",
            "if (!userHoldsLmb()) Mouse.release(MOUSE_LEFT);" in src)
    h.check("physical LMB edges are gated on the bot state",
            "if (!botLmb) Mouse.press(MOUSE_LEFT);" in src
            and "if (!botLmb) Mouse.release(MOUSE_LEFT);" in src)
    h.check("the parser hands over the whole button mask",
            "onButtonMask(buttonsState);" in parser)

    h.section("firmware: fail-safes")
    h.check("a host watchdog exists",
            _int(_define(src, "HOST_TIMEOUT_MS")) >= 1000)
    failsafe = src.split("static void failSafeTick()")[1].split("void setup()")[0]
    h.check("the watchdog clears all armed, pending or held synthetic work",
            "if (!trgEnabled && !clickPending && !clickHolding && !botLmb)" in failsafe
            and "stopTrigger();" in failsafe)
    h.check("a new session cannot inherit work from the previous host",
            "stopTrigger();" in src.split("static void commitProvisionalSession()")[1]
            .split("static void expireProvisionalSession")[0])
    h.check("the watchdog is called from the loop",
            "failSafeTick();" in src)
    h.check("all buttons are released at boot",
            "Mouse.releaseAll()" in src)
    h.check("WDT is enabled in the build", "-D ENABLE_WDT=1" in ini)
    h.check("WDT covers shield initialization and subsequent reinitialization",
            "wdt_enable(WDTO_8S)" in src
            and src.index("wdt_disable();") < src.index("wdt_enable(WDTO_8S)") < src.index("Usb.Init()"))
    h.check("WDT is fed in the loop", "wdt_reset();" in src)
    h.check("safe boot leaves the physical path active with only diagnostics and stop allowed",
            "if (!safeBoot) loadPolicyFromEeprom();" in src
            and "if (safeBoot && cmd != CMD_STATS && cmd != CMD_SELFTEST && cmd != CMD_TRIGGER_STOP) return;" in src
            and src.index("pumpHostShield();") < src.index("int rxAvail = RawHID.available();"))
    h.check("normal mouse reconnect resets the bootstrap window",
            "if (!mouseWasConnected && connected) Mou.startBootstrap();" in src)

    h.section("firmware: passthrough is independent of the command channel")
    for fn in ("onMouseMove", "onButtonDown", "onButtonUp", "onScroll"):
        h.check(f"{fn} implemented in main.cpp", f"void {fn}(" in src)
    for btn in ("MOUSE_LEFT", "MOUSE_RIGHT", "MOUSE_MIDDLE", "MOUSE_PREV",
                "MOUSE_NEXT"):
        h.check(f"passthrough forwards {btn}", btn in src)
    h.check("button bitmasks match the HID report",
            _int(_define(src, "HS_BTN_LEFT")) == 1
            and _int(_define(src, "HS_BTN_RIGHT")) == 2
            and _int(_define(src, "HS_BTN_MIDDLE")) == 4
            and _int(_define(src, "HS_BTN_PREV")) == 8
            and _int(_define(src, "HS_BTN_NEXT")) == 16)
    h.check("movement is accumulated then flushed (throttle)",
            "pendX" in src and "flushMoves" in src)
    h.check("large deltas are split for Mouse.move()",
            "passthroughMoveSplit" in src)
    h.check("the split keeps the remainder until nothing is left",
            "} while (x || y || z);" in src)
    mouse_body = src.split("void onMouseMove")[1].split("void onScroll")[0]
    h.check("an accumulator overflow flushes before adding the delta",
            "wouldOverflow" in mouse_body
            and mouse_body.index("spillPhysical();") < mouse_body.index("pendX += xMovement"))
    h.check("Usb.Task() is pumped in loop()", "Usb.Task();" in src)
    h.check("host shield report parser is registered",
            "Hid.SetReportParser(0, &Mou)" in src)
    noise_body = src.split("else if (cmd == CMD_NOISE)")[1].split("}")[0]
    h.check("noise never touches the passthrough path",
            "Mouse." not in noise_body and "botLmb" not in noise_body)
    mouse_section = src.split("static void flushMoves()")[1].split(
        "// --- RawHID command handling ---")[0]
    h.check("the movement/button path never touches the command channel",
            not any(tok in mouse_section
                    for tok in ("AUTH_KEY", "kByte", "unxor", "tag24",
                                "processPacket")),
            "the passthrough must not depend on the PC command channel")

    h.section("firmware: mouse report parser")
    h.check("6-byte report layout supported", "len >= 6" in parser)
    h.check("boot-mouse 4-byte layout supported", "len >= 4" in parser)
    h.check("X/Y read as little-endian int16",
            "(int16_t)(((uint16_t)buf[3] << 8) | buf[2])" in parser
            and "(int16_t)(((uint16_t)buf[5] << 8) | buf[4])" in parser)
    h.check("boot wheel follows X/Y",
            "if (len >= 4) scrollValue = (int8_t)buf[3];" in parser)
    h.check("optional health telemetry is read-only and versioned",
            "out[54] = 1;" in src and "writeLe16(out + 59, minFreeRam);" in src
            and "writeLe16(out + 61, Mou.malformedReports);" in src)
    h.check("downstream information comes from the live descriptor cache",
            "writeLe16(out + 18, Hid.vendor());" in src and "return VID;" in src
            and "writeLe16(out + 20, Hid.product());" in src and "return PID;" in src)
    budget = _resource_budget(".data 16 8388864\n.text 25000 0\n.bss 1000 8388880\n.noinit 8 8389880\n")
    h.eq("initialized data is in the flash budget", budget["flash_bytes"], 25016)
    h.eq("uninitialized and noinit data count against RAM", budget["static_ram_bytes"], 1024)
    for label, output in (
            ("missing sections", ".text 1 0"),
            ("flash", f".text {APP_LIMIT - MIN_FLASH_RESERVE} 0\n.data 1 0\n.bss 0 0"),
            ("SRAM", f".text 1 0\n.data 1 0\n.bss {RAM_LIMIT - MIN_RAM_RESERVE} 0")):
        rejected = False
        try:
            _resource_budget(output)
        except ValueError:
            rejected = True
        h.check(f"staging rejects invalid resource budget ({label})", rejected)
    h.check("button states tracked to avoid repeats",
            "previousButtonsState" in parser)
    h.check("buttons up to 32 are scanned", "MOUSE_BUTTONS_MAX 32" in parser)

    h.section("firmware: USB identity matches config.json")
    hwids = board["build"]["hwids"]
    vid, pid = hwids[0]
    h.eq("board VID == config hid_vid", int(vid, 16), cfg.vid())
    h.eq("board PID == config hid_pid", int(pid, 16), cfg.pid())
    h.eq("product string is the spoofed name",
         board["build"]["usb_product"], "Rival 3")
    h.eq("vendor", board.get("vendor"), "SteelSeries")
    h.eq("mcu is the Leonardo (atmega32u4)", board["build"]["mcu"], "atmega32u4")
    h.eq("flash size limit", board["upload"]["maximum_size"], 28672)
    h.eq("upload protocol", board["upload"]["protocol"], "avr109")
    h.check("the board file documents why the PID was chosen",
            "check-identity" in json.dumps(board))

    h.section("firmware: CDC disabled (no COM port)")
    h.check("spoof env disables CDC", "-D CDC_DISABLED" in ini)
    h.check("spoof env turns debug serial off", "-D DEBUG_SERIAL=0" in ini)
    h.check("debug env exists for bring-up", "[env:debug]" in ini)
    h.check("debug env enables serial", "-D DEBUG_SERIAL=1" in ini)
    h.check("default env is spoof", "default_envs = spoof" in ini)
    h.check("HID-Project dependency pinned", "NicoHood/HID" in ini)
    h.check("USB Host Shield dependency present",
            "USB_Host_Shield_2.0" in ini)
    h.check("board dir points at the spoof board", "boards_dir = boards" in ini)

    h.section("firmware: identity is driver-safe (regression guard)")
    try:
        from core import winusb
        if winusb.winreg is None:
            h.skip("identity has no vendor INF/filter conflict",
                   "winreg unavailable")
        else:
            info = winusb.check_identity(cfg.vid(), cfg.pid())
            h.check("no vendor filter driver is attached to the spoofed VID/PID",
                    info["filters"] == {},
                    f"{info['filters']} - a vendor filter here makes the RawHID "
                    f"command interface unstartable (Code 10)")
            mi00 = [c for c in info["inf_claims"] if c["mi"] == 0]
            h.check("no installed INF claims MI_00 of the spoofed VID/PID",
                    mi00 == [],
                    f"{[c['inf'] for c in mi00]} claim MI_00, which is where "
                    f"the HID-Project RawHID command interface lives")
    except Exception as e:
        h.skip("identity has no vendor INF/filter conflict",
               f"{type(e).__name__}: {e}")

    h.section("firmware: build artifacts")
    elf = os.path.join(FW, ".pio", "build", "spoof", "firmware.elf")
    hexf = os.path.join(FW, ".pio", "build", "spoof", "firmware.hex")
    if not os.path.exists(elf):
        h.skip("built spoof firmware carries the right identity",
               "firmware.elf not built yet (run: pio run -e spoof)")
    else:
        blob = open(elf, "rb").read()
        expected = bytes([0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x40,
                          cfg.vid() & 0xFF, cfg.vid() >> 8,
                          cfg.pid() & 0xFF, cfg.pid() >> 8,
                          0x00, 0x01, 0x01, 0x02, 0x03, 0x01])
        h.check("device descriptor carries the configured VID/PID",
                expected in blob, f"looking for {expected.hex(' ')}")
        h.check("product string compiled in", b"Rival 3" in blob)
        h.check("manufacturer string compiled in", b"SteelSeries" in blob)
        old = bytes([0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x40,
                     0x38, 0x10, 0x24, 0x18, 0x00, 0x01, 0x01, 0x02, 0x03, 0x01])
        h.falsy("the old colliding PID 0x1824 is gone", old in blob)
        h.check("firmware.hex exists", os.path.exists(hexf))
        if os.path.exists(hexf):
            hex_text = open(hexf, encoding="ascii").read()
            h.check("hex file is an intel hex record set",
                    hex_text.startswith(":") and ":00000001FF" in hex_text)
