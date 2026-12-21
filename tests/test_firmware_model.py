"""
Behavioural model of the firmware's RawHID command handler (protocol v2+).

The compiled firmware cannot run on the test machine, so its exact decision
logic from `firmware/src/main.cpp` is mirrored here:

  * the plaintext PING -> PONG handshake,
  * the authenticated frame gate (keyed tag + sequence/replay),
  * the click state machine (randomised delay before the press, hold, cooldown),
  * CMD_SET_TIMING clamping and CMD_NOISE being a no-op,
  * the button arbitration between the physical mouse and the bot,
  * the host watchdog that releases a stuck bot click.

It is driven with the *real bytes the client puts on the wire* — captured through
`RawHidLink` and a fake hidapi device — so this is an end-to-end test of the
PC -> board contract. `test_firmware_contract.py` separately proves the
constants/algorithm in the C source match the ones used here.
"""

import os
import random
import re

from core import codec
from core.hidlink import RawHidLink
from tests import fakes

KEY = 0x5EED1234
NONCE = b"\x01\x02\x03\x04"


class Model:
    """Mirror of main.cpp state (protocol v2+)."""

    def __init__(self, delay_min=5, delay_max=16, hold_min=10, hold_max=31,
                 cooldown_ms=25, key=KEY, rng=None, host_timeout_ms=3000):
        self.key = key
        self.dmin, self.dmax = delay_min, delay_max
        self.hmin, self.hmax = hold_min, hold_max
        self.cooldown = cooldown_ms
        self.host_timeout = host_timeout_ms
        self.now = 0
        self.click_pending = False
        self.click_holding = False
        self.click_at = 0
        self.cooldown_until = 0
        self.presses = []
        self.releases = []
        self.noise_seen = 0
        self.pongs = 0
        self.rejected = 0
        self.last_seq = None
        self.seq_window = 1        # bit k = last_seq - k already accepted
        self.last_host_ms = 0
        self.rng = rng
        self._seq = 0
        # session nonce of the handshake (protocol v4 MAC binding); the harness
        # pins it so frames and verification agree
        self.nonce = NONCE
        # a PING only *proposes* a nonce; the first frame with a valid MAC
        # proves it. The old nonce stays usable inside a grace window.
        self.previous_nonce = None
        self.nonce_provisional = False
        self.nonce_at = 0
        # button arbitration (mirrors physButtons / botLmb)
        self.phys = 0
        self.bot_lmb = False
        self.host_buttons = 0        # what the PC sees (Mouse._buttons)
        self.button_reports = []     # every value pushed to the host

    # --- helpers ---------------------------------------------------------
    def _rand(self, lo, hi):
        """randRange(minIncl, maxExcl) — xorshift in firmware, seeded RNG here."""
        if hi <= lo:
            return lo
        if self.rng is not None:
            return lo + self.rng.randrange(hi - lo)
        self._seq = (self._seq * 1103515245 + 12345) & 0x7FFFFFFF
        return lo + self._seq % (hi - lo)

    # --- button arbitration (mouse + bot share one HID interface) ---------
    def _press(self, bit):
        if not (self.host_buttons & bit):
            self.host_buttons |= bit
            self.button_reports.append(self.host_buttons)

    def _release(self, bit):
        if self.host_buttons & bit:
            self.host_buttons &= ~bit
            self.button_reports.append(self.host_buttons)

    def on_button_mask(self, mask):
        """Mirror of onButtonMask(): forward physical edges, respect the bot."""
        mask &= 0xFF
        changed = mask ^ self.phys
        self.phys = mask
        if not changed:
            return
        for bit in (1, 2, 4, 8, 16, 32, 64, 128):
            if not (changed & bit):
                continue
            down = bool(mask & bit)
            if bit == 1:                      # MOUSE_LEFT is arbitrated
                if down:
                    if not self.bot_lmb:
                        self._press(bit)
                else:
                    if not self.bot_lmb:
                        self._release(bit)
            else:
                self._press(bit) if down else self._release(bit)

    def bot_press(self):
        self.bot_lmb = True
        if not (self.phys & 0x01):
            self._press(1)

    def bot_release(self):
        self.bot_lmb = False
        if not (self.phys & 0x01):
            self._release(1)

    # --- replay guard (mirrors the firmware's 32-frame window) ------------
    def _accept_seq(self, seq):
        """Return True when `seq` is new; update the sliding window."""
        if self.last_seq is None:
            self.last_seq = seq
            self.seq_window = 1
            return True
        delta = (seq - self.last_seq) & 0xFFFF
        if delta >= 0x8000:
            delta -= 0x10000
        if delta > 0:
            if delta < 32:
                self.seq_window = ((self.seq_window << delta) | 1) & 0xFFFFFFFF
            else:
                self.seq_window = 1
            self.last_seq = seq
            return True
        back = (self.last_seq - seq) & 0xFFFF
        if back >= 32 or ((self.seq_window >> back) & 1):
            return False
        self.seq_window |= (1 << back)
        return True

    # --- the firmware's processPacket() -----------------------------------
    def _expire_proposal(self):
        """Mirror expireProvisionalSession(): revert, never take over."""
        if self.nonce_provisional and self.now - self.nonce_at > 1000:
            self.nonce_provisional = False
            if self.previous_nonce is not None:
                self.nonce = self.previous_nonce
                self.previous_nonce = None

    def process(self, pkt):
        self._expire_proposal()
        if not pkt or len(pkt) < 8:
            self.rejected += 1
            return
        # plaintext handshake first
        if pkt[0] == codec.CMD_PING:
            if codec.raw_tag(pkt) != codec.PUBLIC_TAG:
                self.rejected += 1
                return
            self.pongs += 1
            self.pong = bytes(pkt[8:12])
            if self.pong != self.nonce:
                if not self.nonce_provisional:
                    self.previous_nonce = self.nonce
                self.nonce = self.pong
                self.nonce_provisional = True
                self.nonce_at = self.now
            return

        cmd, param, seq, ok = codec.verify(pkt, self.key, nonce=self.nonce)
        proven_old = False
        if not ok and self.previous_nonce is not None:
            cmd, param, seq, ok = codec.verify(pkt, self.key,
                                               nonce=self.previous_nonce)
            proven_old = ok
        if not ok:
            self.rejected += 1
            return
        if proven_old:
            # the real client was here first; it takes its session back
            self.nonce = self.previous_nonce
            self.previous_nonce = None
            self.nonce_provisional = False
        elif self.nonce_provisional:
            # the proposal proved itself: abandon the old session and its guard
            self.nonce_provisional = False
            self.previous_nonce = None
            self.last_seq = None
            self.seq_window = 0
            self.click_pending = self.click_holding = False
            self.bot_release()
        if not self._accept_seq(seq):
            self.rejected += 1
            return
        self.last_host_ms = self.now

        if cmd == codec.CMD_CLICK:
            if (self.click_pending or self.click_holding
                    or self.now < self.cooldown_until):
                return
            self.click_at = self.now + self._rand(self.dmin, self.dmax)
            self.click_pending = True
        elif cmd == codec.CMD_SET_TIMING:
            vals = codec.decode_timing(pkt, self.key)
            vals = [1 if v < 1 else (254 if v > 254 else v) for v in vals]
            dmin, dmax, hmin, hmax = vals
            if dmax <= dmin:
                dmax = dmin + 1
            if hmax <= hmin:
                hmax = hmin + 1
            self.dmin, self.dmax, self.hmin, self.hmax = dmin, dmax, hmin, hmax
        elif cmd == codec.CMD_NOISE:
            self.noise_seen += 1             # authenticated, then ignored

    # --- the firmware's clickTick() / failSafeTick() ----------------------
    def tick(self, ms):
        """Advance the clock 1 ms at a time, exactly like the firmware loop."""
        for _ in range(int(ms)):
            self.now += 1
            self._step()

    def _step(self):
        if self.click_pending and self.now >= self.click_at:
            self.click_pending = False
            self.bot_press()
            self.presses.append(self.now)
            self.click_holding = True
            self.click_at = self.now + self._rand(self.hmin, self.hmax)
        elif self.click_holding and self.now >= self.click_at:
            self.bot_release()
            self.releases.append(self.now)
            self.click_holding = False
            self.cooldown_until = self.now + self.cooldown
        self._fail_safe()

    def _fail_safe(self):
        if not (self.bot_lmb or self.click_pending or self.click_holding):
            return
        if self.now - self.last_host_ms <= self.host_timeout:
            return
        self.click_pending = False
        self.click_holding = False
        self.bot_release()

    def clicks(self):
        return list(zip(self.presses, self.releases))


class Cfg:
    def __init__(self, key=KEY):
        self._key = key

    def vid(self):
        return 0x1038

    def pid(self):
        return 0x1820

    def auth_key(self):
        return self._key

    def get(self, k, d=None):
        return self._key if k == "auth_key" else d


def _session(key=KEY, timing=None, noise=None, clicks=1, ping=False):
    """One real client session: capture the bytes it actually puts on the wire.

    Everything comes from the same `RawHidLink` (one sequence counter), exactly
    like the running program — reusing frames from different sessions would look
    like a replay to the firmware.
    """
    fake = fakes.install_fake_hid(key=key)
    try:
        link = RawHidLink(Cfg(key), None)
        link.connect()
        link.codec.nonce = NONCE          # protocol v4: pin the session nonce
        dev = fake.devices[-1]
        out = {"clicks": [], "timing": None, "noise": None, "ping": None,
               "nonce": None, "session_nonce": bytes(link.codec.nonce)}
        if ping:
            packet, nonce = link.codec.ping(nonce=NONCE)
            link._write(packet)
            out["ping"], out["nonce"] = dev.payloads()[-1], nonce
            out["session_nonce"] = bytes(nonce)
        if timing:
            link.set_timing(*timing)
            out["timing"] = dev.payloads()[-1]
        for _ in range(clicks):
            link.click()
            out["clicks"].append(dev.payloads()[-1])
        if noise:
            link.send_noise(param=noise[0], tail=noise[1])
            out["noise"] = dev.payloads()[-1]
        return out
    finally:
        fakes.remove_fake_hid()


class ReportLearner:
    """Mirror of HIDMouseReportParser's report-framing learner.

    A mouse interface can carry frames that are not mouse reports (battery or
    charging status, vendor keep-alives). A known descriptor fixes the length
    and optional ID. Otherwise the learner trusts lengths seen twice within
    RPT_TRUST_GAP_MS and forwards the busiest one. An explicit pin wins.
    """

    TRACKED = 16
    SAMPLE = 4
    # Must match RPT_TRUST_GAP_MS in firmware/src/hidmouserptparser.h.
    TRUST_GAP_MS = 200
    BOOTSTRAP_MS = 150

    def __init__(self, now=0, layout_length=0, layout_id=0, pinned=0):
        self.layout_length = layout_length
        self.layout_id = layout_id
        self.pinned = pinned
        self.rejections = dict(malformed=0, learning=0, other=0, policy=0)
        self.votes = [0] * self.TRACKED
        self.last_seen = [0] * self.TRACKED
        self.first = [bytes(self.SAMPLE) for _ in range(self.TRACKED)]
        self.last = [bytes(self.SAMPLE) for _ in range(self.TRACKED)]
        self.trusted = (1 << pinned) if pinned else 0
        self.total = 0
        self.dropped = 0
        self.learner_start = now
        self.last_flags = 0
        # what the pointer saw (the part that matters to the user)
        self.forwarded_frames = []

    def trusted_length(self):
        best, best_votes = 0, 0
        for i in range(self.TRACKED):
            if (self.trusted >> i) & 1 and self.votes[i] > best_votes:
                best, best_votes = i, self.votes[i]
        return best

    def should_forward(self, length, now):
        self.last_flags = 0
        seen = self.last_seen[length]
        if self.votes[length] and ((now - seen) & 0xFFFFFFFF) <= self.TRUST_GAP_MS:
            self.trusted |= (1 << length)
        self.votes[length] = min(0xFFFF, self.votes[length] + 1)
        self.last_seen[length] = now

        best = self.pinned or self.layout_length or self.trusted_length()
        if best:
            if length == best:
                self.last_flags = 0x01
                return True
            self.last_flags = 0x02
            return False
        if ((now - self.learner_start) & 0xFFFFFFFF) < self.BOOTSTRAP_MS:
            self.last_flags = 0x01
            return True
        self.last_flags = 0x02 | 0x04
        return False

    def _reject(self, reason):
        self.last_flags = 0x06 if reason == "learning" else 0x02
        self.dropped = (self.dropped + 1) & 0xFFFF
        self.rejections[reason] = min(0xFFFF, self.rejections[reason] + 1)
        return False

    def feed(self, frame, now):
        """Returns True when the frame is forwarded (as a real mouse report)."""
        self.total = (self.total + 1) & 0xFFFF
        if self.layout_id and frame:
            if frame[0] != self.layout_id:
                return self._reject("other")
            frame = frame[1:]
        length = len(frame)
        if not 3 <= length < self.TRACKED:
            return self._reject("malformed")
        sample = bytes(frame[:self.SAMPLE]).ljust(self.SAMPLE, b"\0")
        if not self.votes[length]:
            self.first[length] = sample
        self.last[length] = sample
        if not self.should_forward(length, now):
            if self.pinned:
                return self._reject("policy")
            return self._reject("learning" if self.last_flags & 4 else "other")
        self.forwarded_frames.append((now, bytes(frame)))
        return True


def run(h):
    rng = random.Random(4)

    h.section("firmware model: click packet from the real client")
    s = _session(clicks=3)
    pkt, pkt2, pkt3 = s["clicks"]
    fw = Model(rng=rng)
    fw.process(pkt)
    h.check("firmware schedules a press", fw.click_pending)
    fw.tick(fw.dmax)
    h.check("press emitted after the delay", bool(fw.button_reports))
    fw = Model(rng=rng)
    fw.process(pkt)
    fw.tick(fw.dmax)
    press_at = fw.presses[0]
    h.between("press delay respects the configured window", press_at,
              fw.dmin, fw.dmax - 1)
    h.check("exactly one button transition at press",
            fw.button_reports.count(1) == 1, str(fw.button_reports))
    fw.tick(fw.hmax)
    h.eq("the bot releases the button", fw.host_buttons & 1, 0)
    h.check("a press and a release were emitted", len(fw.button_reports) >= 2)
    hold = fw.releases[0] - fw.presses[0]
    h.between("hold inside [hmin, hmax)", hold, fw.hmin, fw.hmax - 1)
    h.falsy("click state cleared", fw.click_pending or fw.click_holding)

    h.section("firmware model: cooldown")
    fw = Model(rng=rng)
    fw.process(pkt)
    fw.tick(fw.dmax)
    fw.tick(fw.hmax)
    transitions = len(fw.button_reports)
    fw.process(pkt2)                             # inside the cooldown
    fw.tick(1)
    h.eq("a click inside the cooldown is ignored", len(fw.button_reports),
         transitions)
    fw.tick(fw.cooldown + 1)
    fw.process(pkt3)
    fw.tick(fw.dmax + fw.hmax)
    h.check("a click after the cooldown is accepted",
            len(fw.button_reports) > transitions, str(fw.button_reports))

    h.section("firmware model: randomization")
    observed = []
    for _ in range(60):
        fresh = Model(rng=rng)
        fresh.process(pkt)
        fresh.tick(fresh.dmax)
        if fresh.presses:
            observed.append(fresh.presses[0])
    h.eq("every click produced a press", len(observed), 60)
    h.check("the delay is not constant (randomised)", len(set(observed)) > 1,
            str(sorted(set(observed))[:8]))
    h.check("every delay is inside the window",
            all(5 <= d <= 15 for d in observed), str(sorted(set(observed))))

    h.section("firmware model: authentication")
    fw = Model(rng=rng)
    fw.process(pkt)
    h.check("a real client packet is accepted", fw.click_pending)
    foreign = _session(key=KEY ^ 0x01020304, clicks=1)["clicks"][0]
    fw = Model(rng=rng, key=KEY)
    fw.process(foreign)
    h.falsy("a packet from a foreign key is rejected", fw.click_pending)
    h.eq("the rejection was counted", fw.rejected, 1)
    fw = Model(rng=rng)
    fw.process(bytes(b ^ 0x01 for b in pkt))
    h.falsy("a corrupted packet is rejected", fw.click_pending)
    fw.process(pkt[:6])
    h.falsy("a truncated packet is rejected", fw.click_pending)
    fw.process(b"")
    h.falsy("an empty packet is rejected", fw.click_pending)
    fw.process(pkt)
    h.check("a valid packet after junk still works", fw.click_pending)
    fw2 = Model(rng=rng)
    fw2.process(pkt)
    seq_before = fw2.last_seq
    fw2.click_pending = False
    fw2.process(pkt)                              # exact same frame again
    h.eq("the replayed frame did not advance the sequence",
         fw2.last_seq, seq_before)
    h.falsy("the replay did not schedule a second click", fw2.click_pending)
    h.check("the replay was counted as rejected", fw2.rejected >= 1)

    h.section("firmware model: old sequences are rejected")
    c = codec.Codec(KEY, seq=100, nonce=NONCE)
    newer = c.build(codec.CMD_CLICK)
    older = c.build(codec.CMD_CLICK, seq=50)
    fw3 = Model(rng=rng)
    fw3.process(newer)
    h.check("the newer frame is accepted", fw3.click_pending)
    seq_before = fw3.last_seq
    rejected_before = fw3.rejected
    fw3.click_pending = False
    fw3.process(older)
    h.eq("a lower sequence does not move last_seq back", fw3.last_seq,
         seq_before)
    h.falsy("an old frame cannot schedule a click", fw3.click_pending)
    h.eq("the old frame was counted as rejected", fw3.rejected,
         rejected_before + 1)

    h.section("firmware model: consecutive frames are not replays")
    fw4 = Model(rng=rng)
    c = codec.Codec(KEY, seq=100, nonce=NONCE)
    for _ in range(12):
        fw4.process(c.build(codec.CMD_NOISE))
    h.eq("every consecutive frame was accepted", fw4.noise_seen, 12)
    h.eq("no consecutive frame was rejected", fw4.rejected, 0)

    h.section("firmware model: late frames inside the window")
    fw5 = Model(rng=rng)
    c = codec.Codec(KEY, seq=100, nonce=NONCE)
    fw5.process(c.build(codec.CMD_NOISE, seq=100))
    fw5.process(c.build(codec.CMD_NOISE, seq=102))   # 101 is skipped
    h.eq("the forward jump opened a gap", fw5.noise_seen, 2)
    fw5.process(c.build(codec.CMD_NOISE, seq=101))   # late, not seen yet
    h.eq("the late frame was accepted once", fw5.noise_seen, 3)
    h.eq("the late frame did not move the high-water mark", fw5.last_seq, 102)
    fw5.process(c.build(codec.CMD_NOISE, seq=101))   # duplicate
    h.eq("the duplicate was rejected", fw5.noise_seen, 3)
    h.eq("the duplicate was counted", fw5.rejected, 1)

    h.section("firmware model: the window is 32 frames wide")
    fw6 = Model(rng=rng)
    c = codec.Codec(KEY, seq=100, nonce=NONCE)
    fw6.process(c.build(codec.CMD_NOISE, seq=100))
    fw6.process(c.build(codec.CMD_NOISE, seq=200))   # large forward jump
    h.eq("the large jump moved the high-water mark", fw6.last_seq, 200)
    fw6.process(c.build(codec.CMD_NOISE, seq=100))   # far outside
    h.eq("a frame older than 32 is rejected", fw6.noise_seen, 2)
    fw6.process(c.build(codec.CMD_NOISE, seq=199))   # just inside
    h.eq("a frame just inside the window is accepted", fw6.noise_seen, 3)

    h.section("firmware model: sequence wrap-around")
    fw7 = Model(rng=rng)
    c = codec.Codec(KEY, seq=0xFFFE, nonce=NONCE)
    for _ in range(4):
        fw7.process(c.build(codec.CMD_NOISE))
    h.eq("the sequence wrapped without a rejection", fw7.noise_seen, 4)
    h.eq("the high-water mark followed the wrap", fw7.last_seq, 1)
    fw7.process(c.build(codec.CMD_NOISE, seq=0xFFFF))
    h.eq("a duplicate across the wrap is rejected", fw7.noise_seen, 4)

    h.section("firmware model: PING/PONG handshake")
    ps = _session(ping=True)
    ping_pkt = ps["ping"]
    fw = Model(rng=rng)
    fw.process(ping_pkt)
    h.eq("a PING is answered", fw.pongs, 1)
    h.falsy("a PING never clicks", fw.click_pending)
    h.eq("the nonce is echoed", fw.pong, bytes(ping_pkt[8:12]))
    h.eq("the PONG echoes the client nonce, not a keystream",
         fw.pong, ps["nonce"])
    fw.now = 200
    fw.click_pending = True
    fw.process(ping_pkt)
    h.eq("public discovery cannot refresh the watchdog", fw.last_host_ms, 0)
    h.check("repeated discovery keeps the same session", fw.click_pending)
    another = bytearray(ping_pkt)
    another[8] ^= 1
    fw.process(another)
    h.check("a bare PING cannot cancel work (it only proposes)",
            fw.click_pending and fw.nonce_provisional)
    old = codec.Codec(KEY, nonce=bytes(ping_pkt[8:12]), seq=fw.last_seq or 0)
    fw.process(old.noise(0))
    h.check("an old-nonce frame takes the session back", not fw.nonce_provisional)
    fw.now = 400
    fw.click_pending = True
    fw.process(another)
    new = codec.Codec(KEY, nonce=bytes(another[8:12]))
    fw.process(new.noise(0))
    h.falsy("a proved new session drops pending actions", fw.click_pending)
    h.eq("the proved nonce is the one now required", fw.nonce, bytes(another[8:12]))
    fw.now = 2000
    fw.nonce_provisional, fw.previous_nonce = True, NONCE
    fw.nonce = b"\x07\x07\x07\x07"
    fw.process(ping_pkt)
    h.check("an unclaimed proposal expires back to the old session",
            fw.nonce == NONCE and not fw.nonce_provisional)
    fw = Model(rng=rng, key=0x11111111)
    fw.process(ping_pkt)
    h.eq("a board with another key still answers PING (plaintext)", fw.pongs, 1)
    bad = bytearray(ping_pkt)
    bad[4] = bad[5] = bad[6] = 0
    fw = Model(rng=rng)
    fw.process(bytes(bad))
    h.eq("a PING without the public tag is not answered", fw.pongs, 0)

    h.section("firmware model: CMD_SET_TIMING")
    ts = _session(clicks=1, timing=(20, 40, 8, 12))
    fw = Model(rng=rng)
    fw.process(ts["timing"])
    h.eq("delay min updated", fw.dmin, 20)
    h.eq("delay max updated", fw.dmax, 40)
    h.eq("hold min updated", fw.hmin, 8)
    h.eq("hold max updated", fw.hmax, 12)
    fw.process(ts["clicks"][0])
    fw.tick(40)
    h.check("the new delay window is used", fw.button_reports)
    h.between("the press honours the new window", fw.presses[0], 20, 39)

    bad_timing = bytearray(codec.Codec(KEY, nonce=NONCE).timing(1, 1, 1, 1))
    fw = Model(rng=rng)
    fw.process(bytes(bad_timing))
    h.eq("firmware repairs an empty delay range", (fw.dmin, fw.dmax), (1, 2))
    h.eq("firmware repairs an empty hold range", (fw.hmin, fw.hmax), (1, 2))

    # the client clamps before sending, so poke the raw bytes the firmware reads
    # (protocol v4: payload starts at [10], the 5-byte MAC at [4..8])
    handmade = bytearray(codec.Codec(KEY).build(codec.CMD_SET_TIMING))
    k0, k1, k2, k3 = codec._key_bytes(KEY)
    kb = (k0, k1, k2, k3)
    body = bytes([0, 255, 0, 255])
    for i, v in enumerate(body):
        handmade[10 + i] = v ^ kb[i % 4]
    handmade[9] = 4 ^ k0
    seq = (handmade[2] ^ k2) << 8 | (handmade[3] ^ k3)
    mac = codec.mac40(KEY, NONCE, codec.CMD_SET_TIMING, 0, seq, body)
    ks = codec._pad(seq, KEY, 4, 5)
    for i in range(5):
        handmade[4 + i] = ((mac >> (8 * i)) & 0xFF) ^ ks[i]
    fw = Model(rng=rng)
    fw.nonce = NONCE
    fw.process(bytes(handmade))
    h.eq("0x00 is clamped up to 1", fw.dmin, 1)
    h.eq("0xFF is clamped down to 254", fw.dmax, 254)

    h.section("firmware model: the MAC is enforced (protocol v4)")
    good = codec.Codec(KEY, nonce=NONCE).click()
    fw = Model(rng=rng)
    fw.nonce = NONCE
    fw.process(good)
    h.check("a correctly MAC'd click is accepted", fw.click_pending)
    # same frame, one MAC byte flipped
    for byte in range(4, 9):
        broken = bytearray(good)
        broken[byte] ^= 0x01
        fw = Model(rng=rng)
        fw.nonce = NONCE
        fw.process(bytes(broken))
        h.falsy(f"a click with MAC byte {byte} corrupted is rejected",
                fw.click_pending)
    # a frame from another session (different nonce) must not verify
    fw = Model(rng=rng)
    fw.nonce = NONCE
    fw.process(codec.Codec(KEY, nonce=b"\x09\x09\x09\x09").click())
    h.falsy("a frame from a different session is rejected", fw.click_pending)
    h.check("the rejection was counted", fw.rejected >= 1)

    h.section("firmware model: CMD_NOISE is a no-op")
    ns = _session(noise=(3, b"\x01\x02"))
    fw = Model(rng=rng)
    fw.process(ns["noise"])
    h.eq("noise is accepted (authenticated)", fw.noise_seen, 1)
    h.falsy("noise schedules no click", fw.click_pending)
    fw.tick(1000)
    h.eq("noise produces no button traffic", len(fw.button_reports), 0)
    h.eq("noise does not touch the timing",
         (fw.dmin, fw.dmax, fw.hmin, fw.hmax), (5, 16, 10, 31))

    h.section("firmware model: button arbitration (the user's hold survives)")
    # 1) user holds LMB, bot clicks: the release must NOT be forwarded
    fw = Model(rng=rng)
    fw.on_button_mask(1)                     # physical LMB down
    h.eq("user press reaches the host", fw.host_buttons & 1, 1)
    fw.process(pkt)
    fw.tick(fw.dmax + fw.hmax + 2)
    h.eq("the bot did not cancel the user's hold", fw.host_buttons & 1, 1,
         str(fw.button_reports))
    fw.on_button_mask(0)                     # physical release
    h.eq("the user's own release is forwarded", fw.host_buttons & 1, 0)

    # 2) bot clicks while nothing is held: press and release happen
    fw = Model(rng=rng)
    fw.process(pkt)
    fw.tick(fw.dmax)
    h.eq("bot press reaches the host", fw.host_buttons & 1, 1)
    fw.tick(fw.hmax)
    h.eq("bot release reaches the host", fw.host_buttons & 1, 0)

    # 3) the user presses LMB *during* the bot's hold
    fw = Model(rng=rng)
    fw.process(pkt)
    fw.tick(fw.dmax)                         # bot is holding now
    fw.on_button_mask(1)                     # user presses too
    prior = len(fw.button_reports)
    fw.on_button_mask(0)                     # user lets go first
    h.eq("the bot's own hold is kept", fw.host_buttons & 1, 1)
    fw.tick(fw.hmax + 1)
    h.eq("the bot releases at the end", fw.host_buttons & 1, 0)

    # 4) other buttons are always forwarded unchanged
    fw = Model(rng=rng)
    fw.on_button_mask(2)                     # right button
    h.eq("right button forwarded", fw.host_buttons & 2, 2)
    fw.on_button_mask(18)                    # right + XButton2
    h.eq("XButton2 (the gate key) is forwarded", fw.host_buttons & 16, 16)
    fw.on_button_mask(0)
    h.eq("all released", fw.host_buttons, 0)

    h.section("firmware model: constants match the real header")
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    header = open(os.path.join(root, "firmware", "src",
                              "hidmouserptparser.h"),
                  encoding="utf-8").read()
    for name, model in (("RPT_TRUST_GAP_MS", ReportLearner.TRUST_GAP_MS),
                        ("RPT_BOOTSTRAP_MS", ReportLearner.BOOTSTRAP_MS)):
        match = re.search(r"#define\s+%s\s+(\d+)" % name, header)
        h.check(f"{name} is present in the firmware header", bool(match))
        if match:
            h.eq(f"{name} matches the Python model", model, int(match.group(1)))

    h.section("firmware model: report framing (charging-status frames)")
    # The reported bug: while charging, the mouse interface emits occasional
    # non-mouse frames; forwarding them moved the cursor and pressed buttons.
    learner = ReportLearner()
    mouse = bytes([0x00, 0x00, 0x10, 0x00, 0xF0, 0xFF])       # 6-byte report
    status = bytes([0x04, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00])  # 7-byte status
    now = 0
    forwarded_status = 0
    for i in range(600):                      # ~0.6 s of a 1 kHz mouse stream
        now += 1
        learner.feed(mouse, now)
        if i % 500 == 0:                      # one status frame per 0.5 s
            if learner.feed(status, now + 1):
                forwarded_status += 1
            now += 1
    h.check("the mouse report length is trusted", learner.trusted_length() == 6,
            str(learner.votes[:8]))
    h.check("only the bootstrap frame may slip through, nothing later",
            forwarded_status <= 1, f"{forwarded_status} status frames forwarded")
    h.check("the later status frames were dropped", learner.dropped >= 1)
    h.check("mouse frames kept flowing",
            len(learner.forwarded_frames) >= 590,
            str(len(learner.forwarded_frames)))

    # only status frames (wireless mouse is off / charging): nothing reaches the
    # PC once the short bootstrap window is over
    learner = ReportLearner()
    now = 0
    forwarded = 0
    for i in range(20):
        now += 1000                           # one frame per second
        if learner.feed(status, now):
            forwarded += 1
    h.eq("a lone status stream is dropped after the bootstrap window",
         forwarded, 0)
    h.check("nothing is forwarded once only slow frames exist",
            all(now - t > ReportLearner.BOOTSTRAP_MS
                for t, _ in learner.forwarded_frames))

    # a real mouse that only reports when it is moved must work immediately
    learner = ReportLearner()
    now = 5000                                # long after boot
    forwarded = 0
    for i in range(10):
        now += 1                              # a fast burst on first movement
        if learner.feed(mouse, now):
            forwarded += 1
    h.check("a mouse that starts moving later still works", forwarded >= 9,
            str(forwarded))
    h.eq("and its length is trusted", learner.trusted_length(), 6)

    # Unsupported frames are unusable even before the learner settles.
    learner = ReportLearner()
    long_frame = bytes([0x00] * 20)
    h.falsy("an out-of-table length is rejected right after boot",
            learner.feed(long_frame, 10))
    h.falsy("and is dropped once nothing fast was ever seen",
            learner.feed(long_frame, 5000))
    for size in (0, 1, 2):
        h.falsy(f"reject truncated report with {size} bytes", learner.feed(bytes(size), 10))
    h.eq("malformed reports cannot train the learner", sum(learner.votes), 0)
    learner = ReportLearner(now=0xFFFFFF00)
    learner.feed(b"\x00\x01\x02", 0)
    learner.feed(b"\x00\x03\x04", 1)
    h.eq("millis zero is a valid timestamp", learner.trusted_length(), 3)
    h.eq("the first diagnostic sample is retained", learner.first[3], b"\x00\x01\x02\x00")

    h.section("firmware model: descriptor framing and rejection reasons")
    learner = ReportLearner(layout_length=4, layout_id=7)
    sample = b"\x00\x01\xFE\x03"
    h.check("a recognized layout works on the first frame after idle",
            learner.feed(bytes([7]) + sample, 10000))
    for now in range(10001, 10201):
        learner.feed(bytes([4]) + sample, now)
        learner.feed(bytes([7]) + sample + b"\x00", now)
    h.eq("unrelated identifiers cannot train the learner", learner.votes[4], 1)
    h.eq("a busier unrelated length cannot replace the descriptor",
         learner.forwarded_frames, [(10000, sample)])
    learner.feed(bytes([7, 0, 0]), 10202)
    learner.pinned = 6
    learner.feed(bytes([7]) + sample, 10203)
    h.eq("unrelated IDs, lengths, pins and malformed frames remain distinguishable",
         learner.rejections, dict(malformed=1, learning=0, other=400, policy=1))
    h.eq("each rejected frame contributes to just one counter",
         learner.dropped, sum(learner.rejections.values()))
    learner = ReportLearner()
    learner.feed(sample, 500)
    h.eq("an unknown first report after idle counts as learning",
         learner.rejections["learning"], 1)

    h.section("firmware model: host watchdog (never leave the button stuck)")
    fw = Model(rng=rng, host_timeout_ms=3000)
    fw.process(pkt)
    fw.tick(fw.dmax - 1)
    fw.click_pending = True
    fw.click_at = fw.now            # press on the next step
    fw._step()
    h.eq("bot is holding", fw.host_buttons & 1, 1)
    fw.click_holding = True
    fw.click_at = fw.now + 10 ** 6  # pretend the release was never scheduled
    fw.tick(fw.host_timeout + 2)
    h.eq("the watchdog released the button", fw.host_buttons & 1, 0)
    h.falsy("watchdog cleared the pending state", fw.click_pending)
