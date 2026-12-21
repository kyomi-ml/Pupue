"""Local logging with file output enabled or disabled."""

import json
import logging
from pathlib import Path
import tempfile

from core import logger


def run(h):
    with tempfile.TemporaryDirectory(prefix="pupue-log-") as temp:
        folder = Path(temp)
        path = folder / "pupue.log"
        h.section("logger: file output")
        log = logger.get_logger(path, "INFO")
        try:
            log.info("hello %s", "world")
            log.debug("filtered message")
            text = path.read_text(encoding="utf-8")
            h.check("the log creates the requested file", path.is_file())
            h.check("INFO includes the message and timestamp",
                    "INFO hello world" in text and text[:4].isdigit())
            h.falsy("DEBUG is suppressed at INFO level", "filtered message" in text)
            h.check("repeated setup returns the same logger", logger.get_logger(path, "INFO") is log)
            h.eq("repeated setup keeps only one handler", len(log.handlers), 1)
            log.info("written once")
            h.eq("repeated setup does not duplicate messages",
                 path.read_text(encoding="utf-8").count("written once"), 1)

            logger.get_logger(path, "DEBUG")
            log.debug("allowed at DEBUG")
            h.check("changing the threshold allows DEBUG",
                    "allowed at DEBUG" in path.read_text(encoding="utf-8"))

            h.section("logger: structured output")
            structured = folder / "json.log"
            logger.get_logger(structured, to_file=True, json_mode=True)
            log.warning("structured %s", "message")
            record = json.loads(structured.read_text(encoding="utf-8"))
            h.eq("JSON output has the formatted message", record["message"], "structured message")
            h.eq("JSON output has the level", record["level"], "WARNING")
            h.check("JSON output includes the active thread", bool(record["thread"]))

            h.section("logger: unwritable path")
            logger.get_logger(folder / "missing" / "pupue.log")
            h.check("a failed file open installs a null handler", isinstance(log.handlers[0], logging.NullHandler))
            h.no_raise("logging through the fallback succeeds", log.info, "message")
        finally:
            logger.get_logger(path, to_file=False)
