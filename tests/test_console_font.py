"""Font checks using in-memory console and process stubs only."""
from types import SimpleNamespace
from unittest.mock import Mock, patch

from core.ui import console_font as font


def _environment(h):
    pids = [101]

    def listing(buffer, capacity):
        for i, pid in enumerate(pids[:capacity]):
            buffer[i] = pid
        return len(pids)

    kernel = SimpleNamespace(GetConsoleWindow=Mock(return_value=4), GetConsoleProcessList=listing,
                             OpenProcess=Mock(return_value=8), CloseHandle=Mock())
    user = SimpleNamespace(IsWindowVisible=Mock(return_value=True))
    with (patch.object(font.os, "getpid", return_value=101), patch.object(font.os, "getppid", return_value=100),
          patch.object(font.sys, "frozen", True, create=True), patch.object(font.sys, "_MEIPASS", "test", create=True)):
        h.truthy("private console eligible", font._private_console(kernel, user))
        user.IsWindowVisible.return_value = False
        h.falsy("ConPTY window hidden", font._private_console(kernel, user))
        user.IsWindowVisible.return_value = True
        for members in ([], [100], [101, 202], [100, 101, 102]):
            pids[:] = members
            h.falsy("unknown or shared console skipped", font._private_console(kernel, user))
        pids[:] = [100, 101]
        parent = ["another.exe"]

        def image(_handle, _flags, name, _size):
            name.value = parent[0]
            return True

        kernel.QueryFullProcessImageNameW = image
        h.falsy("foreign shell skipped", font._private_console(kernel, user))
        parent[0] = font.sys.executable
        h.truthy("one-file PyInstaller parent allowed", font._private_console(kernel, user))
        h.eq("process query handles closed", kernel.CloseHandle.call_count, 2)
        kernel.OpenProcess.return_value = 0
        h.falsy("unidentified parent skipped", font._private_console(kernel, user))
    stream = Mock()
    stream.isatty.return_value = False
    with patch.object(font.sys, "stdout", stream):
        redirected = font._access(stream)
        stream.isatty.return_value = True
        with patch.dict(font.os.environ, {"WT_SESSION": "test"}):
            wt = font._access(stream)
    h.eq("redirected output ignored", redirected, None)
    h.eq("Windows Terminal ignored", wt, None)


def _font(height=16):
    return font._Font(index=1, width=8, height=height, family=54, weight=400, face="Consolas")


def _adjustment(h):
    current = [_font()]
    writes = []

    def update(value):
        writes.append(value.height)
        current[0] = font._Font.from_buffer_copy(value)
        if not current[0].width:
            current[0].width = 7
        return True

    stream = object()
    with patch.object(font, "_skip", False), patch.object(font, "_access", return_value=(lambda: current[0], update)):
        for initial in (12, 10):
            current[0] = _font(initial)
            font.adjust(stream)()
        current[0] = _font()
        current[0].family = 48
        font.adjust(stream)()
        h.eq("no shrinking small or raster fonts", writes, [])
        current[0] = _font(13)
        undo = font.adjust(stream)
        h.eq("floor of twelve pixels", current[0].height, 12)
        undo()
        current[0] = _font()
        undo = font.adjust(stream)
        h.eq("normal adjustment", current[0].height, 14)
        font.adjust(stream)()
        h.eq("nested session does not shrink twice", current[0].height, 14)
        undo()
        undo()
        h.eq("full font restored", current[0].signature(), _font().signature())
        h.eq("close idempotent", writes, [12, 13, 14, 16])
        undo = font.adjust(stream)
        current[0].weight = 700
        undo()
        font.adjust(stream)()
        h.eq("manual change kept on restart", (current[0].height, current[0].weight), (14, 700))
        h.eq("manual change prevents further writes", writes, [12, 13, 14, 16, 14])
    for problem in (OSError(), AttributeError(), ValueError()):
        with patch.object(font, "_access", side_effect=problem):
            h.no_raise("unsupported API ignored", lambda: font.adjust(stream)())
    for result in (OSError(), _font(8)):
        writes.clear()
        get = Mock(side_effect=[_font(), result])
        with patch.object(font, "_skip", False), patch.object(font, "_access", return_value=(get, update)):
            font.adjust(stream)()
            h.eq("bad readback rolled back", writes, [14, 16])
    get = Mock(side_effect=[_font(), _font(14), _font(14)])
    write = Mock(side_effect=[True, OSError()])
    with patch.object(font, "_skip", False), patch.object(font, "_access", return_value=(get, write)):
        undo = font.adjust(stream)
        h.no_raise("restore failures harmless", undo)
        font.adjust(stream)()
        h.eq("failed restore prevents repeat shrinking", write.call_count, 2)


def run(h):
    h.section("Terminal: temporary private conhost font")
    _environment(h)
    _adjustment(h)
