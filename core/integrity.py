"""Settings integrity: seal config.json and notice when it changes.

`auth_key` decides who may drive the board and `color` decides when, so a local
process that can edit config.json can hijack both. This module stores a
HMAC-style digest of the *security relevant* fields (keyed with the auth key
itself) inside the file and compares it at startup:

  * the digest catches an edit made between runs (accidental or not);
  * it cannot be forged without knowing `auth_key`... except that `auth_key` is
    in the same file, so this is tamper *evidence*, not tamper *proof*. It turns
    "silently running with someone else's settings" into a loud warning, which
    is the realistic win here.

`seal()` writes the digest, `check()` returns (ok, reason).
"""

import hashlib
import hmac
import json

# fields that change what the program *does*, as opposed to cosmetics
SEALED_KEYS = (
    "auth_key", "hid_vid", "hid_pid", "hid_serial",
    "color", "color_tolerance", "zone", "zone_width", "zone_height",
    "monitor", "zone_offset_x", "zone_offset_y",
    "trigger_mode", "always_enabled", "board_trigger", "gate_button",
    "target_process", "max_clicks_per_sec", "dry_run",
    "delay_min_ms", "delay_max_ms", "hold_min_ms", "hold_max_ms",
    "mouse_report_len",
)

SEAL_FIELD = "config_seal"
_PREFIX = "v4:"
_LEGACY_PREFIXES = ("v2:", "v3:")
_EXTRA_KEYS = ("expected_build", "disarm_on_focus_loss", "toggle_key",
               "trigger_ttl_ms", "hold_click_interval_ms", "interval_jitter_ms")
_CONFIG_FIELDS = ("poll_ms", "noise_enabled", "disarm_on_resolution_change", "log_file",
                  "log_to_file", "log_json", "watchdog_enabled", "max_frame_age_ms",
                  "profile_name", "schema_version")


def digest(data, key_field="auth_key"):
    """Digest of the sealed fields (keyed with the raw auth_key string)."""
    key = str(data.get(key_field, ""))
    parts = []
    for name in SEALED_KEYS:
        parts.append(f"{name}={data.get(name, '')!r}")
    blob = "|".join(parts).encode("utf-8", "replace")
    return hashlib.sha256(key.encode("utf-8", "replace") + b"\x00" + blob) \
        .hexdigest()[:32]


def _signature(data, prefix):
    fields = (*SEALED_KEYS, *_EXTRA_KEYS)
    if prefix == "v3:":
        # v3 also covered every ai_* key. Those settings are gone, but the old
        # seal has to keep verifying, so the rule is reproduced only here.
        fields += tuple(name for name in data if name.startswith("ai_"))
    if prefix in ("v3:", _PREFIX):
        fields += _CONFIG_FIELDS
    content = json.dumps({name: data.get(name) for name in fields}, sort_keys=True,
                         allow_nan=False).encode("ascii")
    key = str(data.get("auth_key", "")).encode("utf-8")
    return prefix + hmac.new(key, content, hashlib.sha256).hexdigest()


def seal(data):
    """Return a new v3 seal. Existing seals remain readable."""
    data = dict(data)
    data[SEAL_FIELD] = _signature(data, _PREFIX)
    return data


def check(data):
    """(ok, reason). `reason` is a human sentence, always present."""
    stored = data.get(SEAL_FIELD)
    if not stored:
        return False, ("config.json is not sealed yet - run "
                       "'python pupue.py --seal-config' to lock the current "
                       "settings in")
    prefix = str(stored)[:3]
    expected = _signature(data, prefix) if prefix in _LEGACY_PREFIXES + (_PREFIX,) else digest(data)
    if not isinstance(stored, str) or not hmac.compare_digest(stored.encode("utf-8", "replace"), expected.encode("ascii")):
        return False, ("the security-relevant settings changed since the seal "
                       "(auth_key / colour / zone / limits). If you changed "
                       "them yourself, re-seal with '--seal-config'")
    return True, "settings match the seal"
