"""Settings integrity (core/integrity.py) - the config seal.

The seal is tamper *evidence*: it notices that the security-relevant settings
changed between runs, and turns a silent hijack into a loud warning.
"""

import json
import os
import tempfile

from core import config as config_mod
from core import integrity


def run(h):
    h.section("integrity: digest")
    base = dict(config_mod.DEFAULTS)
    d1 = integrity.digest(base)
    h.check("a digest is 32 hex chars", len(d1) == 32 and
            all(c in "0123456789abcdef" for c in d1), d1)
    h.eq("the digest is stable", integrity.digest(base), d1)

    changed = dict(base)
    changed["color"] = [1, 2, 3]
    h.check("changing the target colour changes the digest",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["auth_key"] = "0x11111111"
    h.check("changing the auth key changes the digest",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["zone"] = 9
    h.check("changing the zone changes the digest",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["color_tolerance"] = 5
    h.check("the colour tolerance is covered by the seal",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["max_clicks_per_sec"] = 5
    h.check("the click cap is covered by the seal",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["zone_width"] = 3
    h.check("the zone width is covered by the seal",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["zone_height"] = 10
    h.check("the zone height is covered by the seal",
            integrity.digest(changed) != d1)
    changed = dict(base)
    changed["log_level"] = "DEBUG"
    h.check("a cosmetic key does not change the digest",
            integrity.digest(changed) == d1)
    changed = dict(base)
    changed["app_name"] = "whatever"
    h.check("the window title is not part of the seal",
            integrity.digest(changed) == d1)

    h.section("integrity: seal() / check()")
    sealed = integrity.seal(base)
    h.check("seal() stores a versioned digest", sealed[integrity.SEAL_FIELD].startswith("v4:"))
    h.check("v2 seals still verify", integrity.check(dict(base, config_seal=integrity._signature(base, "v2:")))[0])
    legacy = dict(base, ai_model_sha256="old-model")
    h.check("a v3 seal with retired AI fields still verifies",
            integrity.check(dict(legacy, config_seal=integrity._signature(legacy, "v3:")))[0])
    for field in ("log_file", "disarm_on_resolution_change", "poll_ms", "noise_enabled"):
        h.falsy("v4 covers " + field, integrity.check(dict(sealed, **{field: "changed"}))[0])
    h.check("profiles with a legacy digest still verify",
            integrity.check(dict(base, config_seal=integrity.digest(base)))[0])
    h.truthy("a cosmetic change keeps a new seal",
             integrity.check(dict(sealed, log_level="DEBUG"))[0])
    h.check("seal() does not modify the input dict",
            integrity.SEAL_FIELD not in base)
    ok, reason = integrity.check(sealed)
    h.check("a freshly sealed config checks out", ok, reason)

    tampered = dict(sealed)
    tampered["auth_key"] = "0xDEADBEEF"
    ok, reason = integrity.check(tampered)
    h.falsy("a tampered auth key is detected", ok)
    h.check("the warning names the fields", "security-relevant" in reason,
            reason)

    plain = dict(base)
    ok, reason = integrity.check(plain)
    h.falsy("an unsealed config is reported (not silently accepted)", ok)
    h.check("the reason tells you how to seal", "--seal-config" in reason,
            reason)

    tampered = dict(sealed)
    tampered[integrity.SEAL_FIELD] = "0" * 32
    ok, _ = integrity.check(tampered)
    h.falsy("a wrong stored digest is detected", ok)

    h.section("integrity: config round-trip")
    d = tempfile.mkdtemp(prefix="pupue-seal-")
    path = os.path.join(d, "config.json")
    cfg = config_mod.Config(path, dict(config_mod.DEFAULTS))
    cfg.save()
    h.check("a config saved without a seal stays unsealed",
            integrity.SEAL_FIELD not in
            json.load(open(path, encoding="utf-8")))

    sealed_data = integrity.seal(dict(config_mod.DEFAULTS))
    cfg = config_mod.Config(path, sealed_data)
    cfg.save()
    on_disk = json.load(open(path, encoding="utf-8"))
    h.check("a sealed config stays sealed when saved",
            on_disk.get(integrity.SEAL_FIELD))
    h.check("and still verifies", integrity.check(on_disk)[0])

    cfg.data["zone"] = 7
    cfg.save()
    on_disk = json.load(open(path, encoding="utf-8"))
    h.check("our own save re-seals (no false alarm)", integrity.check(on_disk)[0])
    h.check("the new value is on disk", on_disk["zone"] == 7)

    # an external edit (someone else writes the file) must be caught
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    data["color"] = [10, 20, 30]
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f)
    with open(path, encoding="utf-8") as f:
        on_disk = json.load(f)
    ok, reason = integrity.check(on_disk)
    h.falsy("an external edit is caught on the next start", ok)
    h.check("the reason mentions re-sealing", "--seal-config" in reason, reason)
