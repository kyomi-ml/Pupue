"""Bounded local history for valid profile revisions."""

import hashlib
import re
from contextlib import suppress
from datetime import datetime, timezone
from pathlib import Path
from typing import NamedTuple

from . import config, integrity


HISTORY_LIMIT = 20
_REVISION_NAME = re.compile(r"(\d{8}T\d{12}Z)-([0-9a-f]{64})\.json")
_PRIVATE_KEYS = {"auth_key", "hid_serial", "log_file"}


class Revision(NamedTuple):
    id: str
    saved_at: datetime
    digest: str


def _folder(path):
    path = Path(path).resolve()
    return path.with_name(f".{path.name}.history")


def _validated(content):
    data = config._decode_config(content)
    normalized, _warnings = config.validate(dict(config.DEFAULTS, **data))
    if integrity.SEAL_FIELD in data and not integrity.check(normalized)[0]:
        raise ValueError("The profile revision has an invalid seal.")
    return normalized


def revisions(path):
    records = []
    for candidate in _folder(path).glob("*.json"):
        match = _REVISION_NAME.fullmatch(candidate.name)
        if match and candidate.is_file() and not candidate.is_symlink():
            try:
                date = datetime.strptime(match[1], "%Y%m%dT%H%M%S%fZ").replace(tzinfo=timezone.utc)
            except ValueError:
                continue
            records.append(Revision(candidate.stem, date, match[2]))
    return sorted(records, reverse=True)


def archive(path, content):
    """Record the previous valid profile while the caller owns the profile lock."""
    _validated(content)
    folder = _folder(path)
    folder.mkdir(exist_ok=True)
    existing = revisions(path)
    digest = hashlib.sha256(content).hexdigest()
    if existing and existing[0].digest == digest:
        return
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    filename = folder / f"{stamp}-{digest}.json"
    config._replace_file(filename, content)
    for old in existing[HISTORY_LIMIT - 1:]:
        with suppress(OSError):
            (folder / f"{old.id}.json").unlink()


def _selected(path, revision_id):
    match = _REVISION_NAME.fullmatch(f"{revision_id}.json")
    if not match:
        raise ValueError("Use a revision ID from --profile-history.")
    file = _folder(path) / match[0]
    if file.is_symlink():
        raise ValueError("The revision is outside the profile history.")
    content = config._read_file(file)
    if hashlib.sha256(content).hexdigest() != match[2]:
        raise ValueError("The revision failed its SHA-256 integrity check.")
    return content, _validated(content)


def changed_settings(path, revision_id):
    """Describe a rollback without displaying credentials or local file paths."""
    _, previous = _selected(path, revision_id)
    current = _validated(config._read_file(path))
    changes = []
    for name in sorted(config.DEFAULTS):
        if current.get(name) == previous.get(name):
            continue
        if name in _PRIVATE_KEYS:
            changes.append((name, "Changed (private value)", None))
        else:
            before, after = repr(current.get(name)), repr(previous.get(name))
            changes.append((name, f"{before} → {after}", None))
    return changes


def restore(path, revision_id):
    """Atomically restore a checked revision and preserve the current good file."""
    path = Path(path).resolve()
    with config._save_lock(path):
        content, _ = _selected(path, revision_id)
        try:
            previous = config._read_file(path)
            _validated(previous)
        except config._READ_ERRORS:
            previous = None
        if content != previous:
            if config._is_protected(previous) and not config._is_protected(content):
                content = config._encode_config(_validated(content), True)
            config._write_profile(path, content, previous)
