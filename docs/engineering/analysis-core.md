# Pupue 3.1.11 — core modules analysis for the Rust port

Scope: `core/codec.py`, `config.py`, `integrity.py`, `profile_secrets.py`, `detect.py`, `paths.py`, `profile_history.py`, `profiles/__init__.py`, `profiles/transfer.py` and the tests that pin their behaviour. Baseline commit `cdf793e` ("Pupue 3.1.11 before Rust rewrite"). All facts below were read from source; vectors were produced by executing Python 3.10.0 + numpy 2.2.6 against this tree. Baseline check: `python -B _functest.py --quiet tests.test_codec tests.test_config tests.test_profile_history tests.test_detect tests.test_integrity tests.test_paths tests.test_gate_settings` → 387/387 passed.

## 0. Source map

| File | Lines | Contents |
|---|---|---|
| `core/codec.py` | 773 | protocol v5 constants, `mix32`/`mac40`/`_pad`, `Codec`, `verify`/`payload`, PONG/SELFTEST/DIAG/STATS parsers, gate maps |
| `core/config.py` | 888 | `DEFAULTS`, `ENUMS`/`RANGES`, `validate`, load/save/round-trip, lock, atomic replace, `update_profile_fields`, `protect_profile`, `Config` accessors, `ConfigWatch` |
| `core/integrity.py` | 87 | seal field lists, legacy `digest`, `_signature`, `seal`/`check` |
| `core/profile_secrets.py` | 54 | Windows DPAPI wrap/unwrap of `auth_key` as `auth_key_protected` |
| `core/detect.py` | 66 | BGRA→RGB view, strict per-channel tolerance mask, edge state |
| `core/paths.py` | 144 | source/frozen app dirs, LocalAppData profile seeding, log/settings path, profile-edit guard |
| `core/profile_history.py` | 109 | 20-revision history archive/diff/restore |
| `core/profiles/__init__.py` | 149 | named presets, field/type/shortcut validation |
| `core/profiles/transfer.py` | 117 | `Pupue.settings.json` v1/v2 export/import |
| `core/hotkeys.py` | 24-64 | `VK` map + `_vk()` used by preset conflict checks (not in scope otherwise) |

Firmware mirror (read-only cross-check): `firmware/src/main.cpp` `PROTO_VERSION 5`, `FIRMWARE_VERSION 7`, `AUTH_KEY 0xE21D217E`, `mix32`/`mac40`/`padInit` and reply headers match the Python side. Firmware-only extras (not in codec.py) are marked below.

---

## 1. `core/codec.py` — wire protocol v5

### 1.1 Constants

~~~text
PROTO_VERSION = 5      FIRMWARE_VERSION = 7      PACKET_SIZE = 64      MAX_PAYLOAD = 54
CMD_CLICK=0x01  CMD_SET_TIMING=0x02  CMD_PING=0x03  CMD_DIAG=0x04  CMD_FRAME_POLICY=0x05
CMD_STATS=0x06  CMD_TRIGGER_STATE=0x07  CMD_SET_GATE=0x08  CMD_TRIGGER_STOP=0x09
CMD_SAVE=0x0A  CMD_LOAD=0x0B  CMD_SELFTEST=0x0C  CMD_BOARD_REGISTER=0x0E  CMD_NOISE=0xFF
board→PC: CMD_PONG=0x83  CMD_DIAG_DATA=0x84  CMD_STATS_DATA=0x86  CMD_SELFTEST_DATA=0x8C
PUBLIC_TAG=0x5A17C3   MAX_TRACKED_LEN=16   DIAG_SUMMARY_LEN=0xFF   DIAG_SAMPLE_BYTES=4
DIAG_FRAME_LEN=24     STATS_FRAME_LEN=22   BOARD_ID_SIZE=16
CAP_BOARD_TRIGGER=1<<0 CAP_EEPROM=1<<1 CAP_STATS=1<<2 CAP_DIAG=1<<3 CAP_FRAME_POLICY=1<<4
CAP_SELFTEST=1<<5 CAP_WATCHDOG=1<<6 CAP_BOARD_ID=1<<8
LEGACY_V4_CAPS=0x1F (bits 0..4; a PONG with caps==0 is treated as legacy v4)
~~~

### 1.2 Primitives (all u32 arithmetic wraps mod 2^32; shifts are logical)

~~~text
mix32(cmd, param, seq, key):
  h = key ^ 0x9E3779B9
  h = (h ^ (cmd & 0xFF))  * 0x85EBCA6B
  h = (h ^ (param & 0xFF)) * 0xC2B2AE35
  h = (h ^ (seq & 0xFF))   * 0x27D4EB2F
  h = (h ^ ((seq >> 8) & 0xFF)) * 0x165667B1
  h ^= h >> 15;  h *= 0x2545F491;  h ^= h >> 13;  return h

_pad(seq, key, start, count):   # per-frame keystream
  state = mix32(0x504144, start, seq, key)          # 'PAD'
  repeat count: state = state * 1664525 + 1013904223; emit (state >> 16) & 0xFF

mac40(key, nonce, cmd, param, seq, payload):
  nonce = nonce[:4] padded right with 0x00 to 4 bytes;  n32 = LE32(nonce)
  a = key ^ n32 ^ 0x9E3779B9
  b = rotl32(key, 7) ^ (~n32 & 0xFFFFFFFF) ^ 0x85EBCA6B
  body = [cmd&0xFF, param&0xFF, (seq>>8)&0xFF, seq&0xFF, len(payload)&0xFF] + payload
  for i, x in enumerate(body):
      a = mix32((a + x + i) & 0xFFFFFFFF, b, 0x5A, key)
      b = mix32(b ^ x, a, 0xC3, key)               # uses the NEW a
  return (a & 0xFFFFFF) | ((b & 0xFFFF) << 24)      # 40-bit value, stored LE in bytes 4..8

key_fingerprint(key) = mix32(0xA5A5, 0x5A5A, 0, key) & 0xFFFFFF
~~~

`key` is `int(key) & 0xFFFFFFFF`; key bytes `k0..k3` are the low-to-high bytes of the key.

### 1.3 Frame built by `Codec.build(cmd, param=0, payload=b"", seq=None, mac=None)`

~~~text
 [0] cmd^k0       [1] param^k1       [2] (seq>>8)^k2      [3] (seq&0xFF)^k3
 [4..8] mac40 (40-bit LE) ^ _pad(seq,key,4,5)[0..5]
 [9] len(payload)^k0
 [10..10+len) payload[i] ^ k[i % 4]
 [10+len..64) _pad(seq,key,10+len,64-(10+len))[i] ^ k[i % 4]   # fresh pad seeded with its absolute start
~~~

- `seq=None` → `next_seq()`; `seq &= 0xFFFF`. `payload = payload[:54]` silently; length byte is the truncated length. `mac=None` → computed over the truncated payload; a caller-supplied `mac` is used verbatim (only low 40 bits are wired).
- `next_seq()` returns the current value and post-increments mod 65536 under a lock. `Codec(key, seq=0, nonce=b"\0\0\0\0")`; the instance owns `key`, `seq`, `nonce`, a `threading.Lock`. `ping()` overwrites `self.nonce` (sequence and nonce are not updated atomically together in Python).
- `wire_mac(pkt,key)`: −1 if len<9; recovers `seq` from bytes [2],[3] with key bytes 2,3, then XORs bytes 4..8 with `_pad(seq,key,4,5)`. `raw_tag(pkt)`: −1 if len<7 else LE24 of bytes [4:7].

### 1.4 Builder methods (payload/clamps are exact)

| Method | Cmd | param | payload / rules |
|---|---|---|---|
| `click()` | 0x01 | 0 | empty |
| `timing(dmin,dmax,hmin,hmax)` | 0x02 | 0 | `[c(dmin),c(dmax),c(hmin),c(hmax)]`; `c(v)=max(1,min(254,int(v)))`; does **not** order the pair (validate does) |
| `noise(param=0, tail=b"")` | 0xFF | param | `tail` |
| `diag(duration_ms=3000, reset=True)` | 0x04 | 0 | `[dur>>8, dur&0xFF, reset?1:0]`, dur clamped 100..30000 |
| `frame_policy(length=0)` | 0x05 | 0 | `[len&0xFF]`; ValueError unless `len==0 or 3<=len<16` |
| `stats()` | 0x06 | 0 | empty |
| `trigger_state(present, ttl_ms=0, stop=False)` | 0x07 | `1 if present else 0` | `[state, ttl>>8, ttl&0xFF]`, state = (present?1:0) \| (stop?2:0), ttl clamp 0..5000 |
| `set_gate(gate_button="xbutton2", hold_mode=False, dry_run=False, gate_required=True, arm=False, interval_ms=150, jitter_ms=20, max_per_sec=12, ttl_ms=400, pin_len=0, pause_pct=0)` | 0x08 | `pin_len` | 10 bytes: `[bit, flags, intervalBE, jitterBE, cap, ttlBE, pause]`; bit=`gate_bit_for(gate_button,4)` (0xFF for key/none); flags bit0 arm, bit1 hold, bit2 dry_run, bit3 gate NOT required; interval 1..60000, jitter 0..5000, ttl 50..5000, cap 0..255, pause 0..100; ValueError unless `pin_len==0 or 3<=pin_len<16` |
| `trigger_stop()` | 0x09 | 0 | empty |
| `save_policy()` / `load_policy()` / `selftest()` | 0x0A/0x0B/0x0C | 0 | empty |
| `ping(nonce=None)` | 0x03 | — | plaintext, see 1.5 |

(`CMD_BOARD_REGISTER=0x0E` exists as a constant only; firmware requires 16-byte payload. Firmware `validPayloadLength`: SET_TIMING ≥4, DIAG/TRIGGER_STATE ≥3, FRAME_POLICY ≥1, SET_GATE ≥9, BOARD_REGISTER ==16, most others any length ≤54.)

### 1.5 PING / PONG (the only unauthenticated exchange)

`ping(nonce=None) -> (pkt, nonce)`: 64-byte buffer, all zero except `[0]=0x03, [1]=PROTO_VERSION(5), [4]=0xC3, [5]=0x17, [6]=0x5A, [7]=4, [8:12]=nonce`. `nonce = os.urandom(4)` if None else `bytes(nonce[:4]).ljust(4, b"\0")`; stores `self.nonce = nonce`; returns `(pkt, nonce)`.

PONG layout (firmware `sendPong` / `parse_pong`): `[0]=0x83 [1]=proto [2]=firmware [4..6]=PUBLIC_TAG LE [7]=8 [8..12]=nonce echo [12..15]=key fingerprint LE24 [15..17]=build LE16 [17..21]=caps LE32 [21..37]=board_id` (the last 16 bytes only when `CAP_BOARD_ID` set; firmware always sends 64 bytes; caps=0x17F for current build).

`parse_pong(pkt, key, nonce=None)` always returns a dict with keys `cmd, proto, firmware, key_fp, nonce, key_match, build, capabilities, board_id, error` (or `None`):
- `None` if `len<8` or `pkt[0]!=0x83`.
- proto=`pkt[1]`, firmware=`pkt[2]`, nonce=`bytes(pkt[8:12])`. Bad `raw_tag` → `error="PONG without the public tag"` (still parsed).
- `len>=15`: key_fp=LE24(12), key_match = (key_fp == key_fingerprint(key)); `len>=17`: build=LE16(15); `len>=21`: capabilities=LE32(17); if `caps & CAP_BOARD_ID` and `len>=37`: board_id = `pkt[21:37].hex()` only if `valid_board_id` (16 bytes, not all 0x00 and not all 0xFF), else `None`.
- If `nonce` is not None and decoded nonce != `nonce[:4].ljust(4,0)` → `error="nonce mismatch"` (overwrites an earlier error).
- A wrong key gives `key_match=False` and `error=None` — it is a diagnosis, not an error.

### 1.6 `verify`, `payload`, `firmware_accepts`

~~~text
verify(pkt, key, last_seq=None, nonce=b"\0\0\0\0") -> (cmd, param, seq, ok)
  if not pkt or len(pkt) < 10: return (None, None, None, False)
  if pkt[0] == CMD_PING: return (CMD_PING, pkt[1], 0, raw_tag(pkt) == PUBLIC_TAG)   # plaintext, key-ignored
  cmd = pkt[0]^k0; param = pkt[1]^k1; seq = ((pkt[2]^k2)<<8) | (pkt[3]^k3)
  body = payload(pkt, key); expected = mac40(key, nonce, cmd, param, seq, body)
  if wire_mac(pkt, key) != expected: return (cmd, param, seq, False)
  if last_seq is not None and seq == last_seq: return (cmd, param, seq, False)
  return (cmd, param, seq, True)
~~~

- Never raises for arbitrary bytes; on `ok=False` the header values returned are the decrypted (untrusted) guesses.
- Default `nonce` is four zero bytes: callers using a session nonce **must** pass it. The firmware additionally uses a 32-frame sliding replay window (not just equality), a 1000 ms previous-nonce grace window, optional "safe boot" write bans, 150 cmd/s flood lock, PONG 10 ms rate limit — firmware-only, port separately if modelling the board.
- `payload(pkt,key)`: `b""` if len<10; `length=pkt[9]^k0` capped at 54; `end=min(10+length,len(pkt))`; returns `pkt[10+i]^key[i%4]` for `i<end-10`. Never raises; may be short.
- `decode_timing(pkt,key)`: `None` unless payload length ≥4, else first four bytes tuple.
- `firmware_accepts(pkt,key,nonce=zero)`: true iff `verify(...)[3]` is true and the decoded `cmd == CMD_CLICK` (no `last_seq`).
- A forged frame with `pkt[0]&0xFF == CMD_PING` is treated as PING before any key/seq decoding; a keyed click cannot disguise itself because the tag then mismatches `PUBLIC_TAG`. A keyed frame whose XORed cmd is 3 is also PING-parsed.

### 1.7 Board→PC parsers (all return `None` when foreign/short; unknown lengths are tolerated where noted)

- **`parse_selftest_frame(pkt)`** — `None` if `len<16` or `pkt[0]!=0x8C`. **No PUBLIC_TAG check.** always: `proto=pkt[1]`, `firmware=pkt[2]`, `flags=pkt[8]` (bit0 usb_ready, bit1 eeprom_ok, bit2 watchdog, bit3 rawhid), `ee_magic=pkt[9]`, `ee_version=pkt[10]`, `build=LE16(11)`. `len>=26 && pkt[16]==1`: `mouse_ready=pkt[17]&1`, `mouse_vid=LE16(18)`, `mouse_pid=LE16(20)`, `mouse_poll_ms=pkt[22]`, `mouse_report_len=pkt[23]`, `mouse_last_len=pkt[24]`, `mouse_format=pkt[25]`. `len>=29 && pkt[26]==1`: `peak_stack_bytes=LE16(27)`. `len>=51 && pkt[29]==1 && pkt[38]<=8`: `safe_boot=pkt[30]&1`, `eeprom_fault=pkt[30]&2`, `host_recovery_pending=pkt[30]&4`, `crash_streak=pkt[31]`, `recovery_attempts=LE16(32)`, `journal_seq=LE16(34)`, `policy_commits=LE16(36)`, `fault_history=list(pkt[39:39+pkt[38]])`, `quick_edges=LE16(47)`, `long_holds=LE16(49)`. `len>=64 && pkt[51]==1`: `manual_mouse_only=pkt[52]&1`, `descriptor_known=pkt[52]&2`, `descriptor_fallback=pkt[52]&4`, `last_poll_code=pkt[53]`, `poll_errors=LE16(54)`, `learning_reports=LE16(56)`, `other_reports=LE16(58)`, `policy_reports=LE16(60)`, `usb_wakeups=pkt[62]`, `movement_overflows=pkt[63]`.
- **`parse_diag_frame(pkt)`** — `None` unless `len>=24 && pkt[0]==0x84 && raw_tag==PUBLIC_TAG`. `proto=pkt[1], firmware=pkt[2], length=pkt[8], count=LE16(9), forwarded=pkt[11]&1, filtered=pkt[11]&2, index=pkt[12], total=pkt[13], first=bytes(pkt[14:18]), last=bytes(pkt[20:24]), reported=pkt[26] if len>26 else 0`. (`last_at = 14+6` gap; `DIAG_SUMMARY_LEN=0xFF` is the pseudo-length.)
- **`parse_stats_frame(pkt)`** — `None` unless `len>=22 && pkt[0]==0x86 && raw_tag==PUBLIC_TAG`. Always: `proto=pkt[1], firmware=pkt[2], clicks=LE16(8), dropped=LE16(10), mouse_len=(None if pkt[12] in (0,0xFF) else pkt[12]), pinned_len=(None if pkt[13] in (0,0xFF) else pkt[13]), last_delay_ms=LE16(14), last_hold_ms=LE16(16), trusted_mask=LE16(18), reports=LE16(20), state=pkt[22] if len>22 else 0, trg_flags=pkt[23] if len>23 else 0 ` (bit0 trigger_on, bit1 color_present, bit2 gate_held, bit3 hold_mode, bit4 dry_run) `; gate_bit=pkt[24] if len>24 else None; trigger_clicks=LE16(25) if len>26 else 0; trigger_blocked=LE16(27) if len>28 else 0; trigger_interval_ms=LE16(29) if len>30 else 0; trigger_cap=pkt[31] if len>31 else 0; cmd_locked=LE16(32) if len>33 else 0; nonce_xor=pkt[34] if len>34 else None`. `len>=54 && pkt[37]==1`: `reset_flags=pkt[38]`, `health=pkt[39]` (bit0 usb_host_ready, bit1 usb_host_running, bit2 mouse_ready), `usb_disconnects=LE16(40)`, `mouse_disconnects=LE16(42)`, `physical_buttons=LE16(44)`, `physical_recent=bool(pkt[36])`, `last_wheel = pkt[46]-256 if pkt[46]>=128 else pkt[46]` (signed i8), `wheel_events=LE16(47)`, `buttons_seen=LE16(49)`, `eeprom_source=pkt[51]`, `eeprom_generation=LE16(52)`. `len>=64 && pkt[54]==1`: `flash_bytes=LE16(55)`, `static_ram_bytes=LE16(57)`, `min_free_ram_bytes=LE16(59)`, `malformed_reports=LE16(61)`, `host_timeouts=pkt[63]`.
- `format_report_samples(frames, duration_s=None)`: summary frame has `length==0xFF`; total = summary.count else sum of per-length counts; rows sorted by `-count`; status FORWARDED/filtered/−; string output is UI-only. `button_name_for_bit(bit)` reverse maps xbutton2/xbutton1/middle/right/left else `bit{n}`/`?`.

### 1.8 Gate resolution (pure functions shared by config, presets and UI)

~~~text
GATE_BUTTONS (bit index; bit n = 1<<n in the board's HID button byte):
  0: left, lmb, 0x01        1: right, rmb, 0x02       2: middle, mmb, wheel, 0x04
  3: xbutton1, m4, back, 0x05   4: xbutton2, m5, forward, 0x06   0xFF: none
GATE_VK = {0:"0x01", 1:"0x02", 2:"0x04", 3:"0x05", 4:"0x06"}   (bit → Windows VK string)
KEY_GATES: lalt|leftalt|left_alt|0xa4→lalt; ralt|rightalt|right_alt|0xa5→ralt; alt|0x12→alt;
  lctrl|0xa2→lctrl; rctrl|0xa3→rctrl; ctrl|control|0x11→ctrl;
  lshift|0xa0→lshift; rshift|0xa1→rshift; shift|0x10→shift
~~~

`gate_kind(name, default=("mouse",4))`: `key=str(name or "").strip().lower()`; "none"|"off"|"disabled" → `("none",None)`; in `GATE_BUTTONS` → mouse bit (0xFF → none); in `KEY_GATES` → `("key", name)`; else parse `int(key,16)` if starts "0x" else decimal; look up `f"0x{code:02x}"` first in GATE_BUTTONS then KEY_GATES; else return `default`. A typo therefore falls back to **XButton2** (never to "no gate") unless the caller passes a different default (`binding_conflicts` passes `("invalid",None)`). `gate_bit_for(name, default=4)` → bit for mouse else `0xFF`. `gate_hotkey_name(name)` → "" for none, the key name for key, else left/right/middle/xbutton1/xbutton2.

### 1.9 Test vectors (reproduce exactly)

~~~text
K=0xE21D217E  STOCK=0x5EED1234  OTHER=0x11223344
mix32(1,2,3,K) = 0x7B4D1380     mix32(0,0,0,K)=0x01F5FE1A    mix32(1,0,0,K)=0x574D49DE
mix32(255,255,65535,K)=0xB3285E74   mix32(1,2,3,STOCK)=0x8A4F6FE6   mix32(1,2,3,OTHER)=0x4874321D
mix32(0xA5A5,0x5A5A,0,K)=0xCDB24073 → key_fingerprint(K)=0xB24073
key_fingerprint(STOCK)=0x8A3177   key_fingerprint(OTHER)=0xEE23B9   key_fingerprint(0)=0x360B87
_pad(seq=0,key=K,start=4,count=5)=A33BB0DCBC     _pad(1,K,4,5)=0C58FDCDE5     _pad(4660,K,4,5)=422ECF2735
_pad(0,K,10,54)=E330FD260859A67FA6D6265FF3C128B216E3F7B70850F7B9BE3571FD85EE94FBAF5CB9D26D77E8F6FC20992D0439BDBA3EF9FED9567A
mac40(K, 00000000, cmd=1, param=0, seq=0, b"") = 0xB041CC81FB
mac40(K, 01020304, cmd=2, param=0, seq=5, [1,3,16,25]) = 0x824FC16F89
frame CMD_CLICK, K, seq=0, nonce=00000000:
  7F211DE258BA7C9D0C7E9D11E0C47678BB9DD8F73BBD8DE0355068C2EA557671EA5BC0146C1FFBCF8919D17DA4301356F514820184CF7A18A05840D8E33B285B
frame CMD_CLICK, K, seq=5, nonce=01020304:
  7F211DE728ADCD51717E24017575834674E60303750D5382D094ED68369A1497F504966101B43C86AA3D1027F5C3572CA641444C1F8188B56A487ABD3DFC1D5E
frame CMD_SET_TIMING [1,3,16,25], K, seq=0, nonce=00000000:
  7C211DE276E47A40397A7F220DFB91EB63EA9CE15CC9C1D988E750E1C3F88C1337C2A5B155E084D105C56A383E10248C716826AB9A3E524AF53D87F563FAE20C
frame ping(nonce=01020304):
  03050000C3175A040102030400000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
frame set_gate() defaults (bit=4,flags=0,interval=150,jitter=20,cap=12,ttl=400,pause=0,param=pin_len=0), K, seq=0, nonce=0:
  76211DE243C133CA13747A211D747E3511E3EE21F0E8E9B0F3AA7EFDB59EFEE8D1DECD2C94302B50A8DCC65D5C7B66D1D3CB4ED4CF46FE2F5FBCF0EF2B9BDF70
  payload = 04 00 00 96 00 14 0C 01 90 00 ; trigger_state(True,400,False) payload=010190 ; diag()=0BB801
verify click-frame(seq=0,nonce=0): (1,0,0,True); with last_seq=0 → ok=False; with OTHER key → ok=False
verify click-frame(seq=5,nonce=01020304): with nonce 01020304 → True; with nonce 00000000 → False
PONG bytes: 83050700C3175A08010203047340B234127F0100000102030405060708090A0B0C0D0E0F10 + zeros to 64
  parse_pong(K, nonce=01020304) → cmd=131, proto=5, firmware=7, key_fp=11681907 (0xB24073),
  key_match=True, build=0x1234, capabilities=0x17F, board_id="0102030405060708090a0b0c0d0e0f10", error=None.
  wrong key → key_match=False, error=None; nonce=FFFFFFFF → error="nonce mismatch".
~~~

---

## 2. `core/integrity.py` — config seal (tamper evidence, not proof)

`SEAL_FIELD = "config_seal"`. Lists (order is frozen; exact order goes into signatures):
- `SEALED_KEYS` (24): `auth_key, hid_vid, hid_pid, hid_serial, color, color_tolerance, zone, zone_width, zone_height, monitor, zone_offset_x, zone_offset_y, trigger_mode, always_enabled, board_trigger, gate_button, target_process, max_clicks_per_sec, dry_run, delay_min_ms, delay_max_ms, hold_min_ms, hold_max_ms, mouse_report_len`
- `_EXTRA_KEYS` (6): `expected_build, disarm_on_focus_loss, toggle_key, trigger_ttl_ms, hold_click_interval_ms, interval_jitter_ms`
- `_CONFIG_FIELDS` (10): `poll_ms, noise_enabled, disarm_on_resolution_change, log_file, log_to_file, log_json, watchdog_enabled, max_frame_age_ms, profile_name, schema_version`
- v4 field order = SEALED_KEYS + _EXTRA_KEYS + _CONFIG_FIELDS (40 names). `target_process` is retired but stays in SEALED_KEYS; `max_frame_age_ms` stays in DEFAULTS only so old seals keep verifying.

**Legacy unversioned digest** (still accepted when seal has no known prefix): `digest(data, key_field="auth_key")`: `blob = "|".join(f"{name}={data.get(name,'')!r}" for name in SEALED_KEYS).encode("utf-8","replace")`; `sha256(str(data.get(key_field,"")).encode("utf-8","replace") + b"\0" + blob).hexdigest()[:32]`. Uses **Python repr** (single quotes, `True`/`False`/`None`, `[250, 100, 250]`). A Rust port needs a repr-compatible formatter for the handful of types used here.

**Versioned signature** `_signature(data, prefix)`: fields = SEALED_KEYS + _EXTRA_KEYS; `"v3:"` additionally appends every key of `data` starting with `ai_` (in data order; JSON is sorted so irrelevant); `"v3:"` and `"v4:"` also append _CONFIG_FIELDS. `content = json.dumps({name: data.get(name) for name in fields}, sort_keys=True, allow_nan=False).encode("ascii")` — Python default separators are `", "` and `": "`, `ensure_ascii=True` (non-ASCII as `\uXXXX`, surrogate pairs), and absent fields appear as `null`. `key = str(data.get("auth_key","")).encode("utf-8")`. Result = `prefix + hmac.new(key, content, sha256).hexdigest()`. `seal(data)` returns a **copy** with `config_seal = _signature(data,"v4:")`; input dict unchanged. `check(data)`: missing/falsy seal → `(False, "config.json is not sealed yet - run 'python pupue.py --seal-config' to lock the current settings in")`; `prefix = str(stored)[:3]`; if prefix ∈ {v2:,v3:,v4:} compute `_signature`, else `digest`; compare with `hmac.compare_digest` on UTF-8 (stored with errors=replace) vs ASCII; mismatch → `(False, "the security-relevant settings changed since the seal (auth_key / colour / zone / limits). If you changed them yourself, re-seal with '--seal-config'")`; success → `(True,"settings match the seal")`. Non-str stored seal returns False safely. Covered: cosmetic keys (log_level, app_name, ui_*) are NOT covered; v4 also covers log_file, log_to_file, log_json, poll_ms, noise_enabled, disarm_on_resolution_change, watchdog_enabled, max_frame_age_ms, profile_name, schema_version, toggle_key, trigger_ttl_ms, hold_click_interval_ms, interval_jitter_ms, expected_build, disarm_on_focus_loss. Startup: `pupue.py` treats `not source_ok` or sealed+invalid as `blocked_profile` (forced dry_run, log_to_file False, "capture-only mode"); an unsealed valid profile is allowed with a warning only when dry_run is false.

**Vectors (dict(config.DEFAULTS))**: `digest() = 9317847059d968e79ece8f80820472c8`; `_signature(...,"v2:") = v2:42db6137b3dcc3325d8fc98a3e99c84f678f9e49304071aa8bccc20532610888`; `_signature(...,"v3:") = v3:cd36ca8d6fe5b205c717c955f05eeea3a0ef959bc08f7a1890841c1911df2a65`; `seal() = v4:cd36ca8d6fe5b205c717c955f05eeea3a0ef959bc08f7a1890841c1911df2a65`. The v4 HMAC content is 883 bytes, SHA-256 `d4fa37522fe24f24107e3368fd50633baf09b29c571a2537ce0b3d68120166c6`; head `{"always_enabled": false, "auth_key": "0xE21D217E", "board_trigger": false, "color": [250, 100, 250], ...}` (sorted keys, spaces after `:` and `,`). (v3==v4 suffix for defaults because no `ai_*` key is present.) Changing `log_level` keeps the seal valid; changing `log_file` invalidates it. `digest` after `color=[1,2,3]`: `9c60bcf2c333869696b81afa0836432b`.

---

## 3. `core/config.py` — defaults, validation, load/save

### 3.1 Constants and all 62 DEFAULTS

`CONFIG_SCHEMA_VERSION=1; CAPTURE_RATES=(30,60,75,90,120,144,240); DEFAULT_CAPTURE_FPS=60; SIMPLE_CAPTURE_SIZE=(5,10); DEFAULT_VID=0x1038; DEFAULT_PID=0x1820; DEFAULT_AUTH_KEY=0xE21D217E; STOCK_AUTH_KEY=0x5EED1234.`

~~~text
schema_version=1  ui_compact=False  ui_mini=False  ui_eco=False  ui_resources=False  ui_theme="silver"
ui_speed="normal"  ui_order="status"  ui_intro=True  ui_color=""  ui_density="normal"  ui_glow="soft"
ui_stripe_width="normal"  ui_motion="soft"  capture_fps=60  profile_name=""  watchdog_enabled=True
watchdog_timeout_ms=5000  log_json=False  ui_shimmer=True  color=[250,100,250]  color_tolerance=60
zone=5  zone_width=0  zone_height=0  monitor=1  zone_offset_x=0  zone_offset_y=0  trigger_mode="edge"
hold_click_interval_ms=150  always_enabled=False  toggle_key=""  max_clicks_per_sec=12  interval_jitter_ms=20
click_pause_chance=0.06  click_pause_extra_ms=90  mouse_report_len=0  board_trigger=False  gate_button="xbutton2"
trigger_ttl_ms=400  log_to_file=False  disarm_on_focus_loss=False  disarm_on_resolution_change=True  app_name="Pupue"
expected_build=""  noise_enabled=True  noise_min_gap_ms=120  noise_max_gap_ms=600  hid_vid="0x1038"
hid_pid="0x1820"  hid_serial=""  auth_key="0xE21D217E"  delay_min_ms=1  delay_max_ms=3  hold_min_ms=16
hold_max_ms=25  capture_backend="mss"  poll_ms=2  max_frame_age_ms=0  dry_run=False  log_file="pupue.log"
log_level="INFO"
~~~

`ENUMS`: ui_theme=(aqua,ice,mint,violet,mono,silver); ui_speed=(slow,normal,fast); ui_order=(status,capture,controller); ui_density=(normal,air,tight); ui_glow=(off,soft,bright); ui_stripe_width=(narrow,normal,wide); ui_motion=(off,soft,strong); trigger_mode=(edge,hold). `LOG_LEVELS=(DEBUG,INFO,WARNING,ERROR,CRITICAL)`.

`RANGES` (clamped, "(lo,hi)"): color_tolerance(0,255); zone(1,4096); zone_width(0,4096); zone_height(0,4096); monitor(1,16); zone_offset_x/y(−10000,10000); hold_click_interval_ms(0,60000); interval_jitter_ms(0,60000); click_pause_chance(0.0,1.0); click_pause_extra_ms(0,60000); mouse_report_len(0,15); trigger_ttl_ms(50,5000); max_clicks_per_sec(0,40); noise_min_gap_ms/noise_max_gap_ms(1,600000); delay_min/max, hold_min/max(1,254); max_frame_age_ms(0,1000); poll_ms(1,1000); watchdog_timeout_ms(500,60000).

`BOOL_KEYS` (15): always_enabled, noise_enabled, dry_run, board_trigger, log_to_file, log_json, ui_shimmer, watchdog_enabled, ui_compact, ui_mini, ui_eco, ui_resources, ui_intro, disarm_on_focus_loss, disarm_on_resolution_change. `STR_KEYS`: log_file, gate_button, app_name. `OPTIONAL_STR_KEYS`: toggle_key, expected_build, profile_name, hid_serial. `INTERNAL_KEYS`: config_seal, schema_version. `TIMING_PAIRS`: (delay_min_ms,delay_max_ms), (hold_min_ms,hold_max_ms). `RETIRED_KEYS` = target_process, show_zone_marker, overlay_enabled, overlay_opacity, tray_enabled + all `ai_*` (enabled,key,model,model_sha256,input_size,region,confidence,iou,max_detections,classes,yolo,fov,head_priority, aim_point,sensitivity,speed,smoothing,max_step_px,deadzone_px,prediction_ms,max_fps,max_frame_age_ms,cpu_affinity, show_preview,gpu,backend,fp16,benchmark_cache). Retired keys stay readable until `save()` drops them; unknown keys are kept and warned. `STEALTH_PROFILE` + `apply_profile(name)` only supports "stealth": board_trigger=True, trigger_ttl_ms=300, always_enabled=False, dry_run=False, max_clicks_per_sec=20, log_to_file=False, noise_enabled=False, disarm_on_resolution_change=True; returns (new_dict, changed list).

### 3.2 `validate(data) -> (data, warnings)` — in-place, order matters, must never raise

1. `data.pop("kill_key","panic_key","exit_key")`. `schema_version = _num(..., 1, int)`; warn if >1; clamp 1..1; `capture_backend="mss"` always.
2. Enums: `str(...).strip().lower()`; not allowed → warn and default.
3. `color = parse_color(...)`: list/tuple ≥3 → `[int(float(x)) for x in v[:3]]`; str "#rrggbb" or "#rgb" (doubled) or "r,g,b" → ints via float; invalid/≤2 → default copy; then each clamped 0..255. (e.g. ["4.9","5.1","6.0"]→[4,5,6]; [-5,300,7]→[0,255,7]; "inf,0,0"→default; "#f0a"→[255,0,170].) `ui_color`: must be str and either "" or regex `#[a-fA-F0-9]{6}` else ""+warning. `capture_fps`: `type(rate) is int` and in CAPTURE_RATES, else 60 (floats rejected).
4. RANGES: cast float if default is float else int; `_num` catches TypeError/ValueError/OverflowError and rejects non-finite floats → default; `fixed=max(lo,min(hi,raw))`; warn iff changed; store int or float.
5. `mouse_report_len` in (1,2) → 0 + warning. BOOL_KEYS via `_as_bool(v, None)`: bool passes; finite int/float → `bool(v)`; str → true set {"1","true","yes","on","y"}, false set {"0","false","no","off","n",""} after strip/lower; otherwise None. None → `DEFAULTS[key]`, except `dry_run` present-but-invalid → **True** + warning "invalid dry_run value; controller output is disabled".
6. STR_KEYS: numeric (not bool) converted (integer-valued float → int string); then must be str and non-blank → `.strip()` else warn and default. OPTIONAL_STR_KEYS: numeric converted, str → `.strip()`, other → default (blank allowed).
7. hid_vid/hid_pid via `_hexint` ("0x…" → `int(s,16)` else `int(s,10)`; non-str → `int(v)`; errors → default); range 0..0xFFFF else default+warning; stored canonical `"0x%04X"` (uppercase). Auth_key: missing/None/"" → default + warning; else `_hexint`; out of 0..0xFFFFFFFF → default+warning; stored `"0x%08X"`. (4660 → "0x00001234", "0x1FFFFFFFF" → default, True → 1 → "0x00000001".) `xor_key` popped with warning.
8. noise gaps swapped if max<min. TIMING_PAIRS: if hi<=lo then hi=lo+1 (+warning). **After clamping**, lo may be 254 and hi becomes **255** (e.g. validate({"delay_min_ms":254,"delay_max_ms":254}) → (254,255)); do not re-clamp.
9. log_level: str strip upper; invalid → "INFO". Unknown keys (not DEFAULTS/INTERNAL/RETIRED) → warning each. Returns the same dict object + warnings list (clean defaults produce `[]`; unknown `config_seal` is not unknown).

`_hexint` examples: "0x1038"→4152, " 0X1038 "→4152, 4152→4152, "4152"→4152, "bogus"/None→default, True→1, "-1"→−1, "0x-1"→default. `_as_bool`: "YES"→True, " off "→False, ""→False, "yep"/nan/None→default. `_num`: str floats accepted only when cast=float; int("3.9") fails → default (parse_color is the exception via float). `parse_color(str/hex)` accepts no floats for "#"; "r,g,b" uses float truncation toward zero.

### 3.3 `Config` typed accessors (no validation; tolerate garbage)

`vid()/pid()` `_hexint` with defaults; `auth_key()` default; `auth_key_is_default()` compares to DEFAULT_AUTH_KEY; `max_clicks_per_sec()` int default 12; `zone()` `max(1,int(...))` fallback 5; `zone_px(simple=False)`: simple → `(w>0?w:5, h>0?h:10)` with each 0..4096 clamped; else `side=2*zone`, per-axis `w=int(zone_width or 0)` else side, clamp 1..4096. Examples: default→(10,10); simple default→(5,10); {"zone_width":3,"zone_height":10}→(3,10); only height 10, zone 5 → (10,10); negative widths → fallback (10,10). `monitor()` max(1,int(... or 1)) fallback 1; `zone_offset()` int pair fallback 0; `interval_s()` max(0, int(hold_click_interval_ms)/1000) fallback 0.15; `natural_interval_s()` = `max(0, base + gauss(0, jitter) + (chance>0 and random()<chance ? pause_extra : 0))/1000` where base=hold_click_interval_ms float, jitter≥0, chance clamped 0..1; `mouse_report_len()` int if 3..15 else 0; `trigger_ttl_ms()` clamp 50..5000 fallback 400; `app_name()` strip → first 40 chars or "Pupue"; `expected_build()` `_hexint` & 0xFFFF; `noise_gap_s()` `random.randint(lo,hi)/1000` (inclusive, swaps if needed); `timing()` 4 ints from _num with DEFAULTS; no ordering fixup. `gate_button()`: `name=str(data.get("gate_button","xbutton2") or "xbutton2").strip().lower()`; gate_kind: key→the normalized key name; none→"none"; `name in GATE_BUTTONS`→name as typed (m5, left, etc. remain aliases); `name.isdigit() or startswith("0x")`→`GATE_VK.get(val,"xbutton2")` (so "1"→"0x01", "6"→"0x06", "0xA3"→"rctrl"); otherwise "xbutton2". Raw data is not rewritten by this accessor.

### 3.4 Loading, saving, locking, hot reload

- `_read_file(path)`: on Windows retries `PermissionError` 5 times with sleeps 0.01…0.05 then retries; non-Windows re-raises. `_replace_file(path, content)`: temp `<name>.<random>.tmp` in same dir, write+flush+`os.fsync`, `os.replace` up to 6 attempts (sleep 0.01·(attempt+1)) only for winerror 5/32/33; unlink temp in finally.
- `_decode_config(content, *, encrypted=False)`: decode `utf-8-sig`; `json.loads` with `parse_float=_finite_json_float` and `parse_constant=_finite_json_float` (rejects NaN/Infinity/ −Infinity and overflowing exponents like 1e309); must be dict else ValueError "top level is not an object"; if not encrypted and "auth_key_protected" present: if "auth_key" also present → ValueError "Conflicting controller keys."; `data["auth_key"] = unprotect(pop(FIELD))`. `_is_protected(content)` = content is not None and decode(encrypted=True) has auth_key_protected. `_encode_config(data, protected=False)`: shallow copy; if protected replace auth_key with `protect(auth_key)` at key `auth_key_protected`; `json.dumps(indent=4, ensure_ascii=False, allow_nan=False) + "\n"` UTF-8.
- `load(path, warn_cb=None)` never raises: `data=dict(DEFAULTS)`; `source_ok = not path`; try primary decode→ `source_ok=True, update data`. On `_READ_ERRORS=(OSError,ValueError,RecursionError)` try `<path>.bak`: FileNotFoundError → warn only if original error wasn't FileNotFoundError; other read error → warn "backup also failed…"; success → warn "loaded last-good backup" (source_ok stays False). Then `Config(path,data)`, `normalize()`, warnings to cb. Corrupt/missing primary + bad backup + missing backup → defaults. A non-dict top-level is rejected.
- `Config.save()`: sets schema_version=1; pops all RETIRED_KEYS; if seal field present → `integrity.seal(self.data)`; under `_save_lock(path)`: try read+decode previous (on FileNotFoundError/ValueError/RecursionError → None); encode current with `protected=_is_protected(previous)`; `_write_profile(path, content, previous)`; returns backup_path if previous is not None. **save() does not call validate()**.
- `_write_profile(path, content, previous)`: if previous is not None → replace `<path>.bak` with previous; if previous != content → `profile_history.archive(path, previous)` (swallows _READ_ERRORS); then replace primary. Backup is published before the primary. If previous is None (invalid primary), the old primary is simply overwritten (the .bak untouched — this is the repair path).
- `_save_lock(path)`: key = `os.path.normcase(os.path.realpath(path))`. Windows: `CreateMutexW(None,False, "Global\pupue-config-" + sha256(os.fsencode(key)).hexdigest())`, `WaitForSingleObject(...,10000)`; 0x102 → TimeoutError "another writer still holds …"; accept 0x0 and 0x80 (abandoned); ReleaseMutex+CloseHandle. Non-Windows: `flock(LOCK_EX)` on `key + ".lock"` (file left in place). Guard is **not** reentrant on POSIX; Windows mutex is thread-recursive.
- `update_profile_fields(path, fields)`: `fields` keys must be ⊆ `DEFAULTS − {schema_version}` else ValueError "Unsupported profile setting."; under lock: decode current; `updated=dict(stored, **fields)`; if stored has seal: `normalized,_=validate(dict(DEFAULTS,**stored))`; `integrity.check(normalized)[0]` must pass else ValueError "profile seal did not match"; then `normalized,_=validate(dict(normalized,**fields))`; `updated[SEAL_FIELD]=seal(normalized)[SEAL_FIELD]`. No-op check compares `stored.get(k)==v` — returns without writing. Writes `updated` **raw** (e.g. stored "7" stays string) with protection flag from previous. This "normalize only for the seal, never rewrite other stored fields" is pinned by test_gate_settings.
- `ConfigWatch`: stamp `(st_mtime_ns, st_size)`, missing → `(0,0)`; `changed()`, `ack()`.
- `protect_profile(path)`: under lock; decode previous; `data,warnings = validate(dict(DEFAULTS,**raw))`; requires **no warnings** and (if seal present) valid seal, else ValueError "Review and validate the primary profile before migration."; `sealed=integrity.seal(data)`; `content=_encode_config(sealed, True)`; round-trip check `_decode_config(content) != sealed` → "Profile encryption round trip failed."; `prior=_encode_config(dict(raw, auth_key=data["auth_key"]), True)`; `_write_profile(path, content, prior)` — **both** new primary and .bak, and the archive written by _write_profile, hold the DPAPI-wrapped key, never plaintext.
- Validation vectors: validate(dict(DEFAULTS)) → warnings []; validate({"trigger_mode":"HOLD","zone":0,"poll_ms":0, "max_clicks_per_sec":9999,"click_pause_chance":2.0,"color_tolerance":-5,"hid_vid":4152,"hid_pid":"bogus", "delay_min_ms":30,"delay_max_ms":10,"hold_min_ms":0,"hold_max_ms":0,"noise_min_gap_ms":900,"noise_max_gap_ms":100, "toggle_key":"   ","always_enabled":"yes","noise_enabled":"no","dry_run":1,"color":"250, 100, 250"}) → hold, mss, zone 1, max_clicks_per_sec 40, chance 1.0, tol 0, INFO, hid_vid "0x1038", hid_pid "0x1820", delay_max 31, hold_min 1, hold_max 2, noise gaps (100,900), toggle_key "", always_enabled True, noise_enabled False, dry_run True, color [250,100,250]. validate({"mouse_report_len":2})→0; {"hid_vid":"0x1ffff","hid_pid":-1,"auth_key":"0x1FFFFFFFF"}→all defaults; {"hid_pid":"4152"}→"0x1038".

---

## 4. `core/profile_secrets.py` — DPAPI wrapper

- `FIELD="auth_key_protected"`. `protect(key)` requires `re.fullmatch(r"0x[0-9A-Fa-f]{8}", key)` else ValueError "Invalid controller key."; returns standard **base64** (with `=` padding) of the DPAPI blob.
- `unprotect(token)`: token must be `str`, `1<=len<=12000` else "Invalid protected profile."; `base64.b64decode(token, validate=True)`; decrypt; plaintext must match `rb"0x[0-9A-Fa-f]{8}"` else "Invalid protected controller key."; returns ASCII str. Input length for `_transform` must be `0<len<=8192` ("Invalid controller key data.").
- `_transform(source, protect=…)`: fails unless `os.name=="nt"` with "This profile requires Windows DPAPI." `DATA_BLOB{size:DWORD,data:c_void_p}`; calls `crypt32.CryptProtectData` or `CryptUnprotectData` with (blob, NULL, NULL, NULL, NULL, **dwFlags=1** [CRYPTPROTECT_UI_FORBIDDEN], &out). Default user scope (no LOCAL_MACHINE), no description/entropy/prompt. On FALSE → ValueError "Windows could not process the protected controller key."; output copied with `string_at(out.data,out.size)`; finally zeroizes input buffer and output blob, then `kernel32.LocalFree(out.data)`. Ciphertext is user+machine-bound and non-deterministic; cannot be mocked on non-Windows. Tests monkeypatch `_transform` (Rust: inject a trait/function for tests).
- On disk `auth_key_protected` replaces `auth_key`; `_decode_config` converts it back on load; both present → ValueError; DPAPI failure during load → load falls back to .bak → defaults if that fails (source_ok False) — never silently plaintext. recovery.repair must not replace a DPAPI failure with a plain backup (test_v25).

---

## 5. `core/detect.py` — detector math (hot path)

- Input frame: BGRA `(H,W,4)` uint8 (mss). `_rgb_u8` = frame.reshape(-1,4)[:, 2::-1] → channels (R,G,B), alpha ignored. `Detector(cfg)` accepts dict or Config: `color=np.array(cfg.get("color",[250,100,250]),dtype=np.int16)`, `tol=int(cfg.get("color_tolerance",60))`, `prev_present=False`.
- `_mask_rgb(rgb,color,tolerance)`: `tol=max(1,int(tolerance))` (so tolerance 0 behaves as ±0 against integer channels, not "never match"); for each channel: `(c > value−tol) & (c < value+tol)` — **both strict**. Any pixel satisfying R,G,B simultaneously matches. Compare in signed/int space (bounds may be <0 or >255; do not use u8 sub).
- `ratio_present(frame)`: `matched=count_nonzero(mask)`, `total=max(1,H*W)`; returns `(matched>0, matched/total)` — any single matching pixel anywhere in the zone fires; ratio is informational, never a threshold. `matching_pixels` returns int count. `edge_fire(present)`: `fire = present and not prev_present; prev_present=present`; returns fire; `reset_edge()` sets prev_present=False (next True fires).
- Vectors (color [250,100,250], tol 70, solid 10×10 BGRA): exact → (True,1.0); (180,100,250) → (False,0.0) [edge out]; (181,100,250) → (True,1.0); one target pixel in 10×10 → (True,0.01); tol 0: exact → True, (249,100,250) → False. _rgb_u8([10,20,30,40]) → [30,20,10]. Random/malformed values must never panic (`validate` gives ints 0..255). Default terminal capture size is 5×10 (`zone_px(simple=True)`), legacy square is `2*zone`.

---

## 6. `core/profiles/__init__.py` — named presets

- `FIELDS` (23, exact order): ui_compact, ui_shimmer, monitor, gate_button, toggle_key, zone, zone_width, zone_height, zone_offset_x, zone_offset_y, ui_mini, ui_resources, ui_eco, ui_theme, ui_speed, ui_order, ui_color, ui_stripe_width, ui_glow, ui_motion, ui_density, ui_intro, capture_fps. (Equal as a set to transfer `_KEYS`.) `_LEGACY_KEYS = FIELDS(11 oldest) | {ai_key}`; `_V25_KEYS = FIELDS(18) | {ai_key}`; `_RETIRED={ai_key}`. `MAX_PRESETS=9`; `_NAME=re.compile(r"[\w][\w .-]{0,23}")` (Unicode `\w`; fullmatch; must equal strip; 1..24 chars). `LOCAL_KEYS="ptadcgfrbmwvshku"`; `_RESERVED` = VK values of those 16 letters plus {0x1B,0x0D,0x08,0x25,0x26,0x27,0x28}.
- `snapshot(data)` = `{f:data.get(f,DEFAULTS[f]) for f in FIELDS}`. `_check(fields)`: dict, keys exactly FIELDS, for each: `type(value) is type(DEFAULTS[f])` and str len ≤32; then validate({**DEFAULTS,**fields}) and require `fields == snapshot(normalized)` (rejects non-canonical e.g. "HOLD", out-of-range, "60.0"); then `binding_conflicts` must be empty. `binding_conflicts(data)`: (a) if `always_enabled` false: `gate_kind(gate, ("invalid",None))` → invalid ⇒ "Неизвестная кнопка удержания"; else `gate_hotkey_name(gate)` if nonempty → seen ("Удержание", `_vk(name)`); (b) toggle_key stripped; empty skip; `_vk` None ⇒ "…неизвестная клавиша"; in _RESERVED ⇒ "…занята панелью"; else compare with each seen: equal, or generic↔side-specific modifier: (0x10↔0xA0/0xA1), (0x11↔0xA2/0xA3), (0x12↔0xA4/0xA5) ⇒ "…используют одну клавишу"; append. (`_vk` from hotkeys: names in VK, or numeric 0<vk<0x100.)
- File: `_path(path)` → sibling `.{config_name}.profiles.json` of resolved profile path; reject if that path is a symlink. `presets(path)`: missing → {}; read ≤65537 bytes (oversize >65536 → ValueError); decode via `config._decode_config(raw, encrypted=True)` (no DPAPI); require dict, ≤9 entries, casefold-unique names; each name matches _NAME and equals strip; migrate **only** if `fields.keys()` is exactly _LEGACY_KEYS or _V25_KEYS → `snapshot(dict minus ai_key)` (in memory only; file not rewritten); `_check`. `edit(path,name,data,*,previous=None)`: name check; lock on preset file; load current; `items.get(name) != previous` → "Preset changed"; data None = delete; else new name must have len<9 and no casefold collision; `items[name]=snapshot(data)`; _check; dump `indent=2, ensure_ascii=False, allow_nan=False + "\n"` via `_replace_file`; return items. `revision(path,id)` = snapshot of `profile_history._selected` + `profile_name`.

---

## 7. `core/profiles/transfer.py` — portable settings exchange

- `FILENAME="Pupue.settings.json"`; `_LIMIT=16*1024`; `_FORMAT="pupue.settings"`; `_VERSION=2`. `_KEYS` (23) = the preset FIELDS set listed above. `_V1_KEYS = _KEYS | {"ai_key"}`. File is sibling of the resolved config; if it resolves to the active profile path → ValueError. lstat: must be regular file, `st_nlink==1`, no `FILE_ATTRIBUTE_REPARSE_POINT` (reject symlink/hardlink); read ≤16385 bytes. JSON decode `utf-8-sig` with `object_pairs_hook=_unique` → duplicate object keys anywhere → "Duplicate key in portable settings"; `RecursionError` → ValueError; top-level keys exactly `{"format","version","settings","sha256"}`; format exact; `type(version) is int` (bool rejected), version ∈ {1,2}. v1: settings keys exactly _V1_KEYS, `_digest(settings)==sha256`, then filter out ai_key (digest is over v1 fields including ai_key). v2: digest over settings. Then `_validate`.
- `_digest(fields)` = `sha256(json.dumps(fields, allow_nan=False, sort_keys=True, separators=(",",":")).encode("ascii") ).hexdigest()` (no spaces; default ensure_ascii=True). Not authentication. Defaults snapshot digest: `7cc397c7f93afe203181829aa5cae101b18091815eb12bafa4847d0e4081eeec`.
- `_validate`: `_check(fields)`; `ui_mini && ui_compact` → "Ambiguous display mode"; for gate_button & toggle_key `fullmatch("[a-zA-Z0-9_]*")` (no whitespace/newlines/hyphens); toggle_key nonempty: `_vk(value) in set(VK.values())` else "Unsupported virtual key"; `gate_kind(gate_button)[0]=="none"` → "Disabled gate cannot be shared". `portable(data)` selects the 23 keys from data/defaults and validates. `existing(path)` returns None only on FileNotFoundError. `write(path, fields, *, previous)`: validate; doc = {format, version:2, settings, sha256}; dump `indent=2, allow_nan=False + "\n"` UTF-8; lock; `existing(path) != previous` → "Export destination changed"; `_replace_file`. Note export intentionally excludes always_enabled, dry_run, auth_key, hid_*, profile_name, etc.

---

## 8. `core/profile_history.py` — bounded valid revisions

- `HISTORY_LIMIT=20`. Folder = `resolved_profile.parent / (".{profile.name}.history")`. Revision file name: `{UTC now:%Y%m%dT%H%M%S%fZ}-{sha256(content).hexdigest()}.json`; revision id = stem (`<stamp>-<sha256>`); regex `(\d{8}T\d{12}Z)-([0-9a-f]{64})\.json`. `revisions` scans `*.json`, regular non-symlink only, parses UTC time, sorted reverse by id. `Revision(id, saved_at, digest)`.
- `_validated(content)`: `_decode_config`; `validate(dict(DEFAULTS,**data))`; if seal present must `integrity.check` else ValueError "The profile revision has an invalid seal." `archive(path,content)` (caller holds the profile lock): validate; mkdir exist_ok; compute digest; if newest existing has same digest → no-op; write with `_replace_file`; prune `existing[HISTORY_LIMIT-1:]` (after adding one, 20 remain). Pruning failures are suppressed.
- `_selected(path,id)`: id regex on `f"{id}.json"` (rejects path traversal); file must not be symlink; sha256(content) must equal id digest → "The revision failed its SHA-256 integrity check."; returns (content, normalized).
- `changed_settings(path,id)`: compare sorted(DEFAULTS) keys of current vs selected (direction: current → rollback previous, e.g. current zone "9" vs revision "5" → ("zone","9 → 5",None)); private keys `{"auth_key","hid_serial", "log_file"}` → "Changed (private value)". returns list of 3-tuples. Used by `--profile-diff`.
- `restore(path,id)`: resolve path; under profile lock: select revision; read current and validate; on _READ_ERRORS treat previous=None; if content != previous: if previous protected and content is not → `_encode_config(_validated (content), True)` (re-encrypt via DPAPI); `_write_profile(path, content, previous)` → .bak + archive(current) + primary. A tampered revision raises before any write. Sealed historical profiles restore with a valid seal (seal is inside).
- `--profile-history` lists `saved_at.astimezone().isoformat(timespec="seconds")`, id; `--restore-profile id`.

---

## 9. `core/paths.py` — source vs frozen (PyInstaller/Nuitka) layout

- `is_frozen()` = `bool(sys.frozen)`. `app_dir()`: frozen → `Path(sys.executable).resolve().parent`; source → `Path(core/paths.py).resolve().parent.parent` (project root). `bundle_dir()`: frozen → `sys._MEIPASS` if truthy else exe parent; source → app_dir. `_writable(t)`: exists → `os.access(t,W_OK)` else parent is dir and `os.access(parent,W_OK)`. `_profile_path(name)`: `%LOCALAPPDATA%` must be set and absolute → `base/"Pupue"/name`. `_config_files(p)` = [p, p.with_name(p.name+".bak")]; `_has_config(p)` = any is_file of those OR `p.with_name(p.name+".last-good").is_file()`. `_seed_content(p)`: first of p/.bak that reads + `_decode_config` succeeds; raw bytes. `_seed_profile(profile,content)`: mkdir parents; lock; if `not _has_config(profile)` → `_replace_file(profile,content)`; OSError → False (never overwrites).
- `config_path(name="config.json")`: not frozen → `app_dir()/name`. Frozen: `profile=_profile_path(name)`; `have_profile=profile && _has_config(profile)`; `bundled=bundle_dir()/name`. Order: (1) sidecar `_has_config` → if profile and not have_profile: seed profile once from sidecar content (silently if invalid); return sidecar; (2) have_profile → profile; (3) bundled seed content exists → try `_seed_profile(profile, content)` → profile on success else bundled; (4) else profile if available else sidecar. `.last-good` counts for have_profile/existence but is never a seed source. Returns a path that may not exist (caller `config.load` handles).
- `update_profile_field(profile,key,value)`: resolve; if frozen and bundle_dir != app_dir and path inside bundle → PermissionError "profile is bundled"; require `path.is_file()` and `path.is writable` else PermissionError "profile is unavailable for editing"; delegate to `config.update_profile_field`.
- `log_path(name)`: absolute name → itself; else `app_dir()/name` if writable else `bundle_dir()/name`. `settings_path(value,default="pupue.log")`: `value or default`; absolute → itself else `log_path`. `describe()` text.

---

## 10. Proposed Rust API layout

Suggested crate `pupue-core` (lib) + thin Win32 layer; modules 1:1 with the Python files.

~~~rust
pub mod codec {
    pub const PACKET_SIZE: usize = 64; pub const MAX_PAYLOAD: usize = 54;
    pub const PROTO_VERSION: u8 = 5;  pub const FIRMWARE_VERSION: u8 = 7;
    pub type Frame = [u8; PACKET_SIZE];
    pub fn mix32(cmd: u32, param: u32, seq: u32, key: u32) -> u32;
    pub fn mac40(key: u32, nonce: &[u8; 4], cmd: u8, param: u8, seq: u16, payload: &[u8]) -> u64;
    pub fn key_fingerprint(key: u32) -> u32;
    pub fn pad(seq: u16, key: u32, start: usize, count: usize) -> Vec<u8>;
    pub struct Codec { /* key: u32, seq: Mutex<u16> (or AtomicU16), nonce: [u8; 4] or Mutex */ }
    impl Codec {
        pub fn new(key: u32, seq: u16, nonce: [u8; 4]) -> Self;
        pub fn next_seq(&self) -> u16;
        pub fn build(&self, cmd: u8, param: u8, payload: &[u8], seq: Option<u16>, mac: Option<u64>) -> Frame;
        pub fn click(&self) -> Frame;
        pub fn timing(&self, dmin: i32, dmax: i32, hmin: i32, hmax: i32) -> Frame;
        /* noise, diag, frame_policy, stats, trigger_state, set_gate, trigger_stop, save_policy,
           load_policy, selftest, ping(&mut self, Option<[u8;4]>) -> (Frame, [u8;4]) */
    }
    pub struct Verified { pub cmd: Option<u8>, pub param: Option<u8>, pub seq: Option<u16>, pub ok: bool }
    pub fn verify(pkt: &[u8], key: u32, last_seq: Option<u16>, nonce: &[u8; 4]) -> Verified;
    pub fn payload(pkt: &[u8], key: u32) -> Vec<u8>;
    pub fn firmware_accepts(pkt: &[u8], key: u32, nonce: &[u8; 4]) -> bool;
    pub struct Pong { pub cmd: u8, pub proto: u8, pub firmware: u8, pub key_fp: Option<u32>,
        pub nonce: Vec<u8>, pub key_match: Option<bool>, pub build: Option<u16>,
        pub capabilities: u32, pub board_id: Option<[u8; 16]>, pub error: Option<PongError> }
    pub fn parse_pong(pkt: &[u8], key: u32, nonce: Option<&[u8]>) -> Option<Pong>;
    pub struct Selftest { /* proto, firmware, flags, usb_ready, eeprom_ok, watchdog, rawhid, ee_magic,
        ee_version, build, then Option fields for each length-guarded group */ }
    pub fn parse_selftest_frame(pkt: &[u8]) -> Option<Selftest>;
    pub struct DiagFrame { pub proto: u8, pub firmware: u8, pub index: u8, pub total: u8,
        pub length: u8, pub count: u16, pub forwarded: bool, pub filtered: bool,
        pub first: [u8; 4], pub last: [u8; 4], pub reported: u8 }
    pub fn parse_diag_frame(pkt: &[u8]) -> Option<DiagFrame>;
    pub struct StatsFrame { /* all fields from 1.7; Option for length-guarded ones */ }
    pub fn parse_stats_frame(pkt: &[u8]) -> Option<StatsFrame>;
    pub enum GateKind { Mouse(u8), Key(&'static str), None, Invalid }
    pub fn gate_kind(name: Option<&str>, default: GateKind) -> GateKind;
    pub fn gate_bit_for(name: Option<&str>, default: u8) -> u8;        // 0xFF for non-mouse
    pub fn gate_hotkey_name(name: Option<&str>) -> &'static str;
    pub fn raw_tag(pkt: &[u8]) -> i32;  pub fn wire_mac(pkt: &[u8], key: u32) -> i64;
}

pub mod profile {   // config.py + integrity.py + profile_secrets.py + history + presets + transfer
    pub type Obj = serde_json::Map<String, Value>;   // serde_json feature "preserve_order"
    pub struct Config { pub path: Option<PathBuf>, pub data: Obj, pub source_ok: bool,
                        pub profile_restricted: bool }
    pub fn validate(data: &mut Obj) -> Vec<Warning>;       // total over arbitrary Values; never panics
    pub fn load(path: Option<&Path>, warn: &mut dyn FnMut(&str)) -> Config;
    pub fn decode_config(content: &[u8], encrypted: bool) -> Result<Obj, ProfileError>;
    pub fn encode_config(data: &Obj, protected: bool) -> Result<Vec<u8>, ProfileError>;
    pub fn update_profile_fields(path: &Path, fields: &Obj) -> Result<(), ProfileError>;
    pub fn protect_profile(path: &Path) -> Result<(), ProfileError>;
    impl Config {
        pub fn auth_key(&self) -> u32;  pub fn vid(&self) -> u16;  pub fn pid(&self) -> u16;
        pub fn zone_px(&self, simple: bool) -> (u32, u32);
        pub fn timing(&self) -> (i64, i64, i64, i64);  pub fn gate_button(&self) -> String;
        pub fn natural_interval_s(&self) -> f64;  pub fn save(&mut self) -> io::Result<Option<PathBuf>>;
    }
    pub fn seal(data: &Obj) -> Obj;  pub fn check(data: &Obj) -> (bool, String);
    pub fn digest(data: &Obj) -> String;      // legacy repr-based, 32 lowercase hex
    pub trait Dpapi { fn protect(&self, key: &str) -> Result<String, SecretError>;
                      fn unprotect(&self, token: &str) -> Result<String, SecretError>; }
    pub struct WindowsDpapi;   // CryptProtectData/CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, LocalFree, zeroize
    pub fn protect(key: &str) -> Result<String, SecretError>;
    pub fn unprotect(token: &str) -> Result<String, SecretError>;
    pub struct Revision { pub id: String, pub saved_at: DateTime<Utc>, pub digest: [u8; 32] }
    pub fn revisions(path: &Path) -> Vec<Revision>;
    pub fn archive(path: &Path, content: &[u8]) -> Result<(), ProfileError>;
    pub fn changed_settings(path: &Path, id: &str) -> Result<Vec<(String, String, Option<String>)>, ProfileError>;
    pub fn restore(path: &Path, id: &str) -> Result<(), ProfileError>;
    pub fn presets(path: &Path) -> Result<BTreeMap<String, Obj>, ProfileError>;
    pub fn edit(path: &Path, name: &str, data: Option<&Obj>, previous: Option<&Obj>) -> Result<Obj, ProfileError>;
    pub fn binding_conflicts(data: &Obj) -> Vec<String>;
    pub mod transfer { pub const FILENAME: &str = "Pupue.settings.json"; pub const LIMIT: usize = 16 * 1024;
        pub fn read(path: &Path) -> Result<Obj, ProfileError>;
        pub fn write(path: &Path, fields: &Obj, previous: Option<&Obj>) -> Result<(), ProfileError>;
        pub fn portable(data: &Obj) -> Result<Obj, ProfileError>; }
    pub struct ProfileLock; impl ProfileLock { pub fn acquire(path: &Path) -> Result<Self, LockError>; }
    pub struct ConfigWatch;   // changed(), ack()
}

pub mod paths {
    pub struct Locations { pub frozen: bool, pub app_dir: PathBuf, pub bundle_dir: PathBuf,
                           pub local_app_data: Option<PathBuf> }
    impl Locations { pub fn config_path(&self, name: &str) -> PathBuf;
        pub fn log_path(&self, name: &str) -> PathBuf;
        pub fn settings_path(&self, value: &str, default: &str) -> PathBuf;
        pub fn is_bundled(&self, p: &Path) -> bool; }
    pub fn update_profile_field(loc: &Locations, profile: &Path, key: &str, value: Value)
        -> Result<(), ProfileError>;
}

pub mod detect {
    pub struct Detector { pub color: [i32; 3], pub tol: i32, pub prev_present: bool }
    impl Detector {
        pub fn new(color: [i32; 3], tolerance: i32) -> Self;
        pub fn from_config(cfg: &Config) -> Self;
        pub fn ratio_present(&self, bgra: &[u8], w: usize, h: usize) -> (bool, f64);
        pub fn matching_pixels(&self, bgra: &[u8]) -> usize;
        pub fn edge_fire(&mut self, present: bool) -> bool;
        pub fn reset_edge(&mut self);
    }
}
~~~

Design notes: (1) keep profile state as a JSON map with typed accessors — Python accepts loosely typed input, preserves unknown keys and normalizes; a strict serde struct would reject valid old profiles. (2) `validate` mirrors the mutating pipeline and coercion precedence; return structured warnings. (3) `ProfileLock` is an RAII guard held across read→modify→write; use the same Windows mutex name to interoperate with Python during migration; do not nest acquire. (4) DPAPI behind a trait so tests can substitute identity as they patch `_transform`. (5) Codec sequence needs a lock/atomic; `ping` vs `build` nonce consistency can be improved without changing wire bytes.

---

## 11. Critical risks / porting gotchas

1. **Seal canonicalisation is the #1 compatibility trap.** v2/v3/v4 seals = HMAC-SHA256 over Python `json.dumps(..., sort_keys=True)` bytes with default separators `", "`/`": "`, `ensure_ascii=True` and missing fields → `null`; the HMAC key is the UTF-8 **string** `"0xE21D217E"`, not the 4 raw key bytes. `serde_json::to_string` differs (no spaces, no `\uXXXX` escaping, different unicode). Write a small Python-compatible serializer or every existing seal breaks. Legacy unversioned seals need Python `repr` (`True`, `None`, single quotes, list spacing). Golden vectors: section 2.
2. **Do not "clean up" seal field lists or defaults.** `target_process` (retired) and `max_frame_age_ms` (legacy) are part of v4; adding/removing a field silently invalidates (or unprotects) all profiles. Keep `_CONFIG_FIELDS`, `_EXTRA_KEYS`, `SEALED_KEYS` order; v3 also includes every `ai_*` key present; v2 has no config fields.
3. **Raw vs normalized persistence.** `update_profile_fields` persists untouched fields as-is (e.g. `"zone":"7"`) but computes the seal over the normalized view; `save()` does not validate. Don't normalize on write.
4. **Lock/timeout/atomicity.** Named mutex must use the exact normcased resolved-path hash name; 10 s wait; accept WAIT_ABANDONED; backup before primary; archive failure swallowed; `save()` ignores an invalid primary (previous=None); `update_profile_fields`/`restore` refuse damaged seals before writing. `os.replace` retry only for winerrors 5/32/33; temp fsync + cleanup; read PermissionError retries.
5. **Python coercion is part of validation.** `int("3.9")` fails but `float("3.9")` works in `parse_color`; bool strings ("yes"/"no"/"on"/"off") accepted; numeric strings accepted for ints; invalid `dry_run` present forces True; exact integer type for `capture_fps`/`version`; float clamps; 16-bit hex formatting. `test_fuzz` feeds 400 random malformed dicts and requires `validate` never raise. With serde `Value`, avoid unwraps; JSON integers beyond i64 (e.g. 10^20) must clamp/default rather than error.
6. **JSON edge cases.** `load` rejects NaN/Infinity/1e309 (→.bak), top-level non-object, invalid UTF-8; BOM handled. Duplicate keys are last-wins in Python; keep. `_encode_config` is `indent=4, ensure_ascii=False` + `\n`; preserve key insertion order for byte-identical saves if golden tests compare bytes. `os.path.realpath`/`normcase` on Windows resolves symlinks/substs and lowercases even for non-existent paths; Rust `canonicalize` fails on missing paths.
7. **DPAPI failures must not downgrade.** primary and .bak from `protect_profile` are both wrapped; conflicting `auth_key` + `auth_key_protected` raises; failed unprotect during load falls back to .bak/defaults (source_ok False), never plaintext; no entropy/description, user scope, flags=1; zeroize buffers; round-trip self-check. Non-Windows: error; gate tests behind `cfg(windows)` or the trait.
8. **Presets / transfer / history strictness.** Presets: exact keys+types, snapshot-equality after validate, Unicode name regex + casefold uniqueness, 9 limit, exact legacy key sets, CAS `previous`, symlink check, size caps. Transfer: duplicate JSON keys anywhere, hardlink/nlink check, reparse attribute, 16 KiB cap, exact top-level key set, v1 filtering, toggle_key in `VK.values()`, gate "none" forbidden, digest canonicalisation. History: id regex (no traversal), sha256 match, symlink rejection, 20 revisions, archive only valid content, restore keeps DPAPI. Rust `to_lowercase` ≠ Python `casefold` (`ß`→`ss`); use a casefold crate. Python `\w` vs Rust regex `\w` differ on some Unicode marks/connector chars.
9. **Codec traps.** Wrap every `mix32` multiply; `b` in `mac40` uses new `a`; mask `~n32`; mac LE in bytes 4..8 via `_pad(seq,key,4,5)`; payload XOR key `i%4`; trailing pad seeded with absolute `start=10+len`; PING plaintext with byte1=PROTO_VERSION, byte7=4, nonce 8..12; `verify` handles PING before key XOR and ignores nonce for it; default nonce zeros; `last_seq` is equality only; payload length capped 54 on build/decode; selftest parser has no tag check; PONG may return data + error; stats defaults differ between len 22 and 23; `set_gate` param=`pin_len`; clamps exact; timing builder clamps but does not order.
10. **Detector.** Strict inequalities (exactly ±tol is OUT); `tol=max(1,int(tolerance))`; any pixel fires; ratio = count/(w*h) with `max(1,area)`; compare in signed ints to avoid u8 underflow; BGRA order; alpha ignored; `edge_fire` is a rising-edge latch reset by `reset_edge`; 1×1 frames work.
11. **Paths.** Frozen precedence: adjacent config → LocalAppData → bundled template; seeding copies exact bytes once and never overwrites an existing profile; malformed sidecar still wins and blocks seeding; `.last-good` counts for existence only; `bundle_dir` falls back to exe dir without `_MEIPASS`; editing a bundled profile is forbidden; `log_path` falls back from app dir to bundle dir; `LOCALAPPDATA` must be absolute.
12. **Migration/testing.** Baseline tests are the spec (387 core checks). Port them 1:1 first (`test_codec`, `test_config`, `test_integrity`, `test_profile_history`, `test_detect`, `test_paths`, `test_gate_settings`); add golden vectors from this document and cross-language parity tests (seals, frames, PONG). Keep `Config.source_ok`/`profile_restricted` semantics for the startup dry-run logic in `pupue.py`.
