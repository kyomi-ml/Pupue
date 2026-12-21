"""
Minimal logger, with rotation and a "no file at all" mode.

Writes timestamped lines to a log file next to the app. Console output is kept
minimal so the trigger stays quiet during use.

Rotation matters here: the engine logs connect attempts, firmware handshakes and
per-click dry-run lines, so an unattended session would grow `pupue.log` without
bound. Two 1 MB backups are kept.

`to_file=False` suppresses all output: nothing is written to disk and nothing
is buffered in memory - the default for a session that should leave no trace.
"""

import json
import logging
import logging.handlers
import os

MAX_BYTES = 1024 * 1024
BACKUPS = 2


def _level_value(level):
    if isinstance(level, int):
        return level
    return getattr(logging, str(level or "INFO").upper(), logging.INFO)


def _drop_handlers(lg):
    for handler in list(lg.handlers):
        lg.removeHandler(handler)
        try:
            handler.close()
        except Exception:
            pass


class JsonFormatter(logging.Formatter):
    """One JSON object per line; safe for ingestion by log tooling."""

    def format(self, record):
        payload = {
            "ts": self.formatTime(record, "%Y-%m-%dT%H:%M:%S"),
            "level": record.levelname,
            "logger": record.name,
            "message": record.getMessage(),
            "module": record.module,
            "thread": record.threadName,
        }
        if record.exc_info:
            payload["exception"] = self.formatException(record.exc_info)
        return json.dumps(payload, ensure_ascii=False, default=str)


def get_logger(path, level="INFO", to_file=True, json_mode=False):
    """Return the process-wide ``pupue`` logger.

    The handler set is rebuilt when the destination, level, file-mode or
    encoding changes; an unchanged call is idempotent (no duplicate lines).  A
    failed file open falls back to a NullHandler instead of raising.
    """
    lg = logging.getLogger("pupue")
    lg.setLevel(_level_value(level))
    lg.propagate = False

    sig = (os.path.abspath(str(path)), _level_value(level), bool(to_file),
           bool(json_mode))
    if getattr(lg, "_pupue_sig", None) == sig and lg.handlers:
        return lg

    _drop_handlers(lg)
    if json_mode:
        fmt = JsonFormatter()
    else:
        fmt = logging.Formatter("%(asctime)s %(levelname)s %(message)s",
                                "%Y-%m-%d %H:%M:%S")
    if to_file:
        try:
            fh = logging.handlers.RotatingFileHandler(
                path, maxBytes=MAX_BYTES, backupCount=BACKUPS,
                encoding="utf-8")
            fh.setFormatter(fmt)
            lg.addHandler(fh)
        except OSError:
            lg.addHandler(logging.NullHandler())
    else:
        lg.addHandler(logging.NullHandler())
    lg._pupue_sig = sig
    return lg
