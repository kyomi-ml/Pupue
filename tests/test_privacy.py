"""Check that the terminal runtime stays local and does not install hooks."""

import ast
from pathlib import Path
import tempfile

from core import config, logger


ROOT = Path(__file__).resolve().parents[1]
NETWORK_MODULES = {"socket", "urllib", "requests", "http", "httpx", "aiohttp", "ftplib",
                   "smtplib", "ssl", "telnetlib"}
GUI_MODULES = {"tkinter", "pystray", "PIL", "PyQt5", "PyQt6", "PySide2", "PySide6"}
HOOK_APIS = ("SetWindowsHookEx", "WH_KEYBOARD_LL", "WH_MOUSE_LL", "RegisterHotKey",
             "SetWinEventHook", "RawInput")
PERSISTENCE = ("CurrentVersion\\\\Run", "shell:startup", "StartupApproved", "schtasks",
               "TaskScheduler", "winreg.CreateKey", "winreg.SetValue", "winreg.DeleteKey",
               "CreateKeyEx", "KEY_SET_VALUE")


def _sources():
    paths = [ROOT / "pupue.py", ROOT / "simple_trigger.py", *(ROOT / "core").glob("*.py")]
    return {path.name: path.read_text(encoding="utf-8") for path in paths}


def _imports(source):
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Import):
            yield from (alias.name.split(".", 1)[0] for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:
            yield node.module.split(".", 1)[0]


def run(h):
    h.section("privacy: terminal runtime imports")
    sources = _sources()
    imports = {name: set(_imports(source)) for name, source in sources.items()}
    for label, forbidden in (("network", NETWORK_MODULES), ("GUI", GUI_MODULES)):
        hits = sorted(f"{name}: {module}" for name, modules in imports.items()
                      for module in modules & forbidden)
        h.eq(f"the console runtime has no {label} imports", hits, [])

    h.section("privacy: no global input hooks or autostart")
    for label, forbidden in (("global input hooks", HOOK_APIS), ("autostart", PERSISTENCE)):
        hits = sorted(f"{name}: {marker}" for name, source in sources.items()
                      for marker in forbidden if marker in source and
                      (name, marker) != ("mouse_bench.py", "RawInput"))
        h.eq(f"runtime has no calls that install {label}", hits, [])
    h.falsy("the passive bench cannot synthesize Windows input",
            any(api in sources["mouse_bench.py"] for api in ("SendInput", "mouse_event", "keybd_event")))
    keys = sources["hotkeys.py"]
    h.check("hotkeys poll key state", "GetAsyncKeyState" in keys)
    h.falsy("keyboard code does not synthesize input",
            any(api in keys for api in ("keybd_event", "SendInput", "mouse_event")))

    h.section("privacy: file logging is opt-in")
    h.falsy("default settings do not enable a log file", config.DEFAULTS.get("log_to_file"))
    with tempfile.TemporaryDirectory(prefix="pupue-privacy-") as temp:
        path = Path(temp) / "pupue.log"
        log = logger.get_logger(path, "DEBUG", to_file=False)
        log.info("file output is disabled")
        h.falsy("disabled logging creates no log file", path.exists())
        try:
            logger.get_logger(path, "DEBUG", to_file=True)
            log.info("file output is enabled")
            h.check("enabled logging writes to the selected file", path.is_file())
        finally:
            logger.get_logger(path, to_file=False)
