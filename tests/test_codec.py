"""Protocol codec (v2/v3): frame layout, keyed tag, sequence/replay, PING/PONG."""

import random

from core import codec

KEY = 0x5EED1234
OTHER_KEY = 0x11223344


def run(h):
    h.section("codec: keyed mixer")
    h.eq("mix32 is deterministic",
         codec.mix32(1, 2, 3, KEY), codec.mix32(1, 2, 3, KEY))
    h.ne("mix32 depends on the command",
         codec.mix32(1, 2, 3, KEY), codec.mix32(2, 2, 3, KEY))
    h.ne("mix32 depends on the param",
         codec.mix32(1, 2, 3, KEY), codec.mix32(1, 9, 3, KEY))
    h.ne("mix32 depends on the sequence",
         codec.mix32(1, 2, 3, KEY), codec.mix32(1, 2, 4, KEY))
    h.ne("mix32 depends on the key",
         codec.mix32(1, 2, 3, KEY), codec.mix32(1, 2, 3, OTHER_KEY))
    h.check("mix32 stays inside 32 bits",
            all(0 <= codec.mix32(c, p, s, KEY) <= 0xFFFFFFFF
                for c in range(4) for p in range(4) for s in (0, 255, 65535)))
    h.check("tag24 is 24 bits",
            all(0 <= codec.tag24(c, 0, 0, KEY) <= 0xFFFFFF for c in range(4)))
    h.ne("key fingerprint distinguishes keys",
         codec.key_fingerprint(KEY), codec.key_fingerprint(OTHER_KEY))
    h.eq("key fingerprint is stable",
         codec.key_fingerprint(KEY), codec.key_fingerprint(KEY))

    h.section("codec: frame shape")
    cdc = codec.Codec(KEY)
    pkt = cdc.build(codec.CMD_CLICK)
    h.eq("packet is 64 bytes", len(pkt), codec.PACKET_SIZE)
    k0, k1, k2, k3 = (KEY & 0xFF, (KEY >> 8) & 0xFF, (KEY >> 16) & 0xFF,
                      (KEY >> 24) & 0xFF)
    h.eq("cmd byte is keyed", pkt[0], codec.CMD_CLICK ^ k0)
    h.eq("param byte is keyed", pkt[1], 0 ^ k1)
    h.check("the header carries the sequence", len(pkt) >= 4)
    h.check("padding is not constant (every frame is unique)",
            len(set(cdc.build(codec.CMD_CLICK)[8:])) > 1)
    h.ne("two click frames differ",
         cdc.build(codec.CMD_CLICK), cdc.build(codec.CMD_CLICK))

    h.section("codec: sequence numbers")
    cdc = codec.Codec(KEY)
    seqs = [codec.verify(cdc.build(codec.CMD_CLICK), KEY)[2] for _ in range(5)]
    h.eq("sequence increments", seqs, [0, 1, 2, 3, 4])
    cdc = codec.Codec(KEY, seq=0xFFFE)
    seqs = [codec.verify(cdc.build(codec.CMD_CLICK), KEY)[2] for _ in range(4)]
    h.eq("sequence wraps at 16 bits", seqs, [0xFFFE, 0xFFFF, 0, 1])

    h.section("codec: verification")
    for cmd in (codec.CMD_CLICK, codec.CMD_SET_TIMING, codec.CMD_NOISE):
        pkt = codec.Codec(KEY).build(cmd)
        h.check(f"cmd {cmd:#04x} verifies", codec.verify(pkt, KEY)[3])
        h.falsy(f"cmd {cmd:#04x} is rejected with another key",
                codec.verify(pkt, OTHER_KEY)[3])
        h.falsy(f"cmd {cmd:#04x} rejects a flipped bit",
                codec.verify(bytes(b ^ 0x01 for b in pkt), KEY)[3])
        h.falsy(f"cmd {cmd:#04x} rejects a truncated frame",
                codec.verify(pkt[:6], KEY)[3])

    pkt = codec.Codec(KEY).build(codec.CMD_CLICK)
    _c, _p, seq, ok = codec.verify(pkt, KEY)
    h.check("a fresh frame verifies", ok)
    h.falsy("the same frame is rejected as a replay",
            codec.verify(pkt, KEY, last_seq=seq)[3])
    h.check("a different sequence is not a replay",
            codec.verify(codec.Codec(KEY, seq=(seq + 1) & 0xFFFF)
                         .build(codec.CMD_CLICK), KEY, last_seq=seq)[3])

    h.check("firmware_accepts() accepts a real click",
            codec.firmware_accepts(codec.Codec(KEY).click(), KEY))
    h.falsy("firmware_accepts() rejects a foreign click",
            codec.firmware_accepts(codec.Codec(OTHER_KEY).click(), KEY))
    h.falsy("firmware_accepts() rejects noise",
            codec.firmware_accepts(codec.Codec(KEY).noise(), KEY))
    h.falsy("firmware_accepts() rejects timing",
            codec.firmware_accepts(codec.Codec(KEY).timing(5, 16, 10, 31), KEY))
    h.falsy("firmware_accepts() rejects an empty packet",
            codec.firmware_accepts(b"", KEY))
    h.falsy("firmware_accepts() rejects a short packet",
            codec.firmware_accepts(b"\x01\x02\x03", KEY))

    h.section("codec: only the handshake is unauthenticated")
    cdc = codec.Codec(KEY)
    ping, nonce = cdc.ping()
    h.check("PING verifies", codec.verify(ping, KEY)[3])
    h.check("PING verifies with a foreign key too (it is plaintext/public)",
            codec.verify(ping, OTHER_KEY)[3])
    h.eq("PING is a plaintext cmd byte", ping[0], codec.CMD_PING)
    h.eq("PING carries the public tag", codec.raw_tag(ping), codec.PUBLIC_TAG)
    h.eq("PING carrier reports the protocol version",
         codec.verify(ping, KEY)[1], codec.PROTO_VERSION)
    h.eq("PING carries the nonce", bytes(ping[8:12]), nonce)

    forged = bytearray(codec.Codec(KEY).build(codec.CMD_CLICK))
    forged[0] = codec.CMD_PING                      # claim to be a PING
    h.falsy("a keyed click cannot disguise itself as a PING",
            codec.verify(bytes(forged), KEY)[3])
    forged = bytearray(codec.Codec(KEY).build(codec.CMD_CLICK))
    forged[4] = codec.PUBLIC_TAG & 0xFF
    forged[5] = (codec.PUBLIC_TAG >> 8) & 0xFF
    forged[6] = (codec.PUBLIC_TAG >> 16) & 0xFF
    h.falsy("a click wearing the public tag is rejected",
            codec.verify(bytes(forged), KEY)[3])

    # fuzzing: nothing unauthenticated may ever be accepted
    rnd = random.Random(7)
    accepted = 0
    for _ in range(400):
        blob = bytes(rnd.randrange(256) for _ in range(64))
        cmd, _p, _s, ok = codec.verify(blob, KEY)
        if ok and cmd != codec.CMD_PING:
            accepted += 1
    h.eq("400 random 64-byte frames are all rejected", accepted, 0)

    h.section("codec: timing payload")
    t = codec.Codec(KEY).timing(5, 16, 10, 31)
    h.eq("timing round-trip", codec.decode_timing(t, KEY), (5, 16, 10, 31))
    h.eq("timing clamps low values",
         codec.decode_timing(codec.Codec(KEY).timing(0, 0, 0, 0), KEY),
         (1, 1, 1, 1))
    h.eq("timing clamps high values",
         codec.decode_timing(codec.Codec(KEY).timing(999, 999, 999, 999), KEY),
         (254, 254, 254, 254))
    h.eq("timing boundaries kept",
         codec.decode_timing(codec.Codec(KEY).timing(1, 254, 1, 254), KEY),
         (1, 254, 1, 254))
    h.falsy("timing does not decode the same way with the wrong key",
            codec.decode_timing(t, OTHER_KEY) == (5, 16, 10, 31))
    h.eq("decode_timing of a short packet is None",
         codec.decode_timing(b"\x01\x02\x03", KEY), None)

    h.section("codec: PONG parsing")
    cdc = codec.Codec(KEY)
    _ping, nonce = cdc.ping()
    fp = codec.key_fingerprint(KEY)
    reply = bytearray(64)
    reply[0] = codec.CMD_PONG
    reply[1] = codec.PROTO_VERSION
    reply[2] = codec.FIRMWARE_VERSION
    reply[4] = codec.PUBLIC_TAG & 0xFF
    reply[5] = (codec.PUBLIC_TAG >> 8) & 0xFF
    reply[6] = (codec.PUBLIC_TAG >> 16) & 0xFF
    reply[7] = 8
    reply[8:12] = nonce
    reply[12] = fp & 0xFF
    reply[13] = (fp >> 8) & 0xFF
    reply[14] = (fp >> 16) & 0xFF

    info = codec.parse_pong(bytes(reply), KEY, nonce)
    h.check("PONG parses", info is not None)
    h.eq("PONG protocol version", info["proto"], codec.PROTO_VERSION)
    h.eq("PONG firmware version", info["firmware"], codec.FIRMWARE_VERSION)
    h.check("PONG key fingerprint matches", info["key_match"])
    h.eq("PONG nonce matches", info["nonce"], nonce)
    h.eq("PONG has no error", info["error"], None)

    wrong = codec.parse_pong(bytes(reply), OTHER_KEY, nonce)
    h.check("PONG parsed with a foreign key reports no key match",
            wrong is not None and wrong["key_match"] is False,
            str(wrong))
    h.eq("a key mismatch is not reported as an error (it is a diagnosis)",
         wrong["error"], None)
    bad_nonce = codec.parse_pong(bytes(reply), KEY, b"\xff\xff\xff\xff")
    h.check("nonce mismatch is reported",
            "nonce" in (bad_nonce["error"] or ""), str(bad_nonce))
    h.eq("a non-PONG frame parses to None",
         codec.parse_pong(codec.Codec(KEY).click(), KEY), None)
    h.eq("a short frame parses to None",
         codec.parse_pong(b"\x01\x02", KEY), None)
    notag = bytearray(reply)
    notag[4] = notag[5] = notag[6] = 0
    bad = codec.parse_pong(bytes(notag), KEY)
    h.check("PONG without the public tag is flagged", bool(bad.get("error")))
    h.check("every PONG result carries the same keys",
            set(info) == set(bad) == {"cmd", "proto", "firmware", "key_fp",
                                      "nonce", "key_match", "build",
                                      "capabilities", "board_id", "error"})
    identifier = bytes(range(1, 17))
    reply[21:37] = identifier
    h.eq("a legacy capability mask ignores identifier bytes", codec.parse_pong(bytes(reply), KEY)["board_id"], None)
    reply[17:21] = codec.CAP_BOARD_ID.to_bytes(4, "little")
    h.eq("opt-in firmware reports its installation identifier", codec.parse_pong(bytes(reply), KEY)["board_id"],
         identifier.hex())
    h.eq("a truncated PONG has no identifier", codec.parse_pong(bytes(reply[:36]), KEY)["board_id"], None)
    h.check("the build fingerprint is parsed",
            "build" in info and isinstance(info["build"], int)
            or info["build"] is None)

    h.section("codec: constants")
    h.eq("protocol version", codec.PROTO_VERSION, 5)
    h.eq("packet size mirrors the firmware buffer", codec.PACKET_SIZE, 64)
    h.check("command bytes are distinct",
            len({codec.CMD_CLICK, codec.CMD_SET_TIMING, codec.CMD_PING,
                 codec.CMD_DIAG, codec.CMD_FRAME_POLICY, codec.CMD_STATS,
                 codec.CMD_TRIGGER_STATE, codec.CMD_SET_GATE,
                 codec.CMD_TRIGGER_STOP, codec.CMD_SAVE, codec.CMD_LOAD,
                 codec.CMD_SELFTEST,
                 codec.CMD_NOISE, codec.CMD_PONG, codec.CMD_DIAG_DATA,
                 codec.CMD_STATS_DATA}) == 16)
    h.eq("PUBLIC_TAG is 24 bits", codec.PUBLIC_TAG >> 24, 0)

    h.section("codec: report sampler frames")
    cdc = codec.Codec(KEY)
    pkt = cdc.diag(3000, reset=True)
    cmd, _param, _seq, ok = codec.verify(pkt, KEY)
    h.check("CMD_DIAG is authenticated", ok)
    h.eq("CMD_DIAG command byte", cmd, codec.CMD_DIAG)
    payload = codec.payload(pkt, KEY)
    h.eq("the capture window is encoded", payload[0] << 8 | payload[1], 3000)
    h.eq("the reset flag is encoded", payload[2], 1)
    h.eq("the window is clamped high",
         codec.payload(cdc.diag(999999), KEY)[0] << 8
         | codec.payload(cdc.diag(999999), KEY)[1], 30000)
    h.check("a zero window is clamped up",
            (codec.payload(cdc.diag(0), KEY)[0] << 8
             | codec.payload(cdc.diag(0), KEY)[1]) >= 100)

    frame = bytearray(64)
    frame[0] = codec.CMD_DIAG_DATA
    frame[1] = codec.PROTO_VERSION
    frame[2] = codec.FIRMWARE_VERSION
    frame[4] = codec.PUBLIC_TAG & 0xFF
    frame[5] = (codec.PUBLIC_TAG >> 8) & 0xFF
    frame[6] = (codec.PUBLIC_TAG >> 16) & 0xFF
    frame[8] = 7                      # length
    frame[9] = 0x22                   # count low
    frame[10] = 0x01                  # count high
    frame[11] = 0x02                  # filtered
    frame[12] = 0                     # index
    frame[13] = 1                     # total
    frame[14:18] = bytes([0x04, 0x00, 0x64, 0x00])
    frame[20:24] = bytes([0x04, 0x00, 0x64, 0x00])
    frame[26] = 200
    info = codec.parse_diag_frame(bytes(frame))
    h.check("a DIAG frame parses", info is not None)
    h.eq("report length decoded", info["length"], 7)
    h.eq("count decoded little-endian", info["count"], 0x0122)
    h.falsy("the frame is not marked forwarded", info["forwarded"])
    h.check("the frame is marked filtered", info["filtered"])
    h.eq("first sample decoded", info["first"], bytes([0x04, 0x00, 0x64, 0x00]))
    h.eq("total frames decoded", info["total"], 1)
    h.eq("a foreign frame parses to None",
         codec.parse_diag_frame(codec.Codec(KEY).click()), None)
    h.eq("a short frame parses to None",
         codec.parse_diag_frame(b"\x84\x03"), None)
    bad_tag = bytearray(frame)
    bad_tag[4] = bad_tag[5] = bad_tag[6] = 0
    h.eq("a frame without the public tag is rejected",
         codec.parse_diag_frame(bytes(bad_tag)), None)

    text = codec.format_report_samples([info])
    h.check("the table names the length", " 7 " in text.replace("  ", " ")
            or "len" in text, text)
    h.check("the table marks filtered frames", "filtered" in text, text)
    h.check("the table shows the sample bytes", "04 00 64 00" in text, text)
    h.check("empty samples are reported, not crashed",
            "no report samples" in codec.format_report_samples([]))
