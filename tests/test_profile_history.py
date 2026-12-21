"""Round trips for reversible profile changes."""

import json
import tempfile
from pathlib import Path
from unittest.mock import patch

from core import config, integrity, profile_history


def run(h):
    with tempfile.TemporaryDirectory(prefix="pupue-history-") as temp:
        folder = Path(temp)
        path = folder / "config.json"
        original = {"zone": 5, "dry_run": True, "auth_key": "0x11111111"}
        path.write_text(json.dumps(original), encoding="utf-8")
        config.update_profile_field(path, "zone", 9)
        previous, = profile_history.revisions(path)
        h.eq("the same edit stores a verified profile revision and the traditional backup",
             json.loads(Path(str(path) + ".bak").read_text(encoding="utf-8")), original)
        h.eq("a subsequent matching edit does not duplicate history", len(profile_history.revisions(path)), 1)
        config.update_profile_field(path, "auth_key", "0x22222222")
        change_rows = profile_history.changed_settings(path, previous.id)
        h.eq("diff reports an actionable setting change and hides changed authentication material",
             change_rows, [("auth_key", "Changed (private value)", None), ("zone", "9 → 5", None)])
        profile_history.restore(path, previous.id)
        h.eq("restore preserves exact previous profile bytes", json.loads(path.read_text(encoding="utf-8")), original)
        h.eq("rollback also preserves the replaced profile as a revision", len(profile_history.revisions(path)), 3)
        damaged = profile_history._folder(path) / f"{previous.id}.json"
        damaged.write_text(json.dumps({"zone": 77}), encoding="utf-8")
        h.raises("tampered profile revision fails before writing", ValueError, profile_history.restore, path, previous.id)
        h.eq("tampered revision leaves the profile intact", json.loads(path.read_text(encoding="utf-8")), original)
        h.raises("revision IDs cannot address arbitrary paths", ValueError, profile_history.restore, path, "../other")
        other = folder / "other.json"
        h.eq("history is scoped to the selected profile", profile_history.revisions(other), [])

        cfg = config.load(path)
        cfg.data = integrity.seal(cfg.data)
        cfg.save()
        with patch.object(profile_history, "HISTORY_LIMIT", 3):
            for zone in (11, 12, 13, 14):
                config.update_profile_field(path, "zone", zone)
        latest = profile_history.revisions(path)
        h.eq("history retention is bounded", len(latest), 3)
        profile_history.restore(path, latest[0].id)
        cfg = config.load(path)
        h.check("a historical sealed profile restores with a valid seal", cfg.get("zone") == 13
                and integrity.check(cfg.data)[0])
