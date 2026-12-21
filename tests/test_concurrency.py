"""Exercise simultaneous saves, launch arbitration and STOP without a desktop."""

import json
import os
from contextlib import contextmanager
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
from unittest.mock import patch
from uuid import uuid4

from core import config as config_mod


_ROOT = Path(__file__).resolve().parents[1]


def _wait_for(*markers):
    deadline = time.monotonic() + 10
    while not all(marker.exists() for marker in markers):
        if time.monotonic() >= deadline:
            missing = ", ".join(marker.name for marker in markers if not marker.exists())
            raise TimeoutError(f"probe did not reach {missing}")
        time.sleep(0.005)


@contextmanager
def _probe(mode, folder, *args):
    command = [sys.executable, "-B", "-m", "tests.test_concurrency", mode, str(folder), *args]
    with subprocess.Popen(command, cwd=_ROOT, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True,
                          creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as child:
        try:
            yield child
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=10)


def _save_revision(path, revision):
    value = 10 + revision
    return config_mod.Config(path, {"zone_width": value, "zone": value}).save()


def _revision(path):
    return json.loads(path.read_bytes())["zone"] - 10


def _save_worker(folder, slot):
    path = folder / "config.json"
    if slot == "first":
        replace = config_mod._replace_file

        def pause_at_backup(target, content):
            if Path(target).name.endswith(".bak"):
                (folder / "first-at-backup").touch()
                _wait_for(folder / "continue-first")
            replace(target, content)

        with patch.object(config_mod, "_replace_file", pause_at_backup):
            _save_revision(path, 1)
    else:
        (folder / "second-started").touch()
        _save_revision(path, 2)


def _test_simultaneous_saves(h, folder):
    h.section("concurrency: independent config writers")
    path = folder / "config.json"
    _save_revision(path, 0)
    with _probe("save", folder, "first") as first:
        _wait_for(folder / "first-at-backup")
        with _probe("save", folder, "second") as second:
            _wait_for(folder / "second-started")
            try:
                second.wait(timeout=0.25)
            except subprocess.TimeoutExpired:
                waited_for_first = True
            else:
                waited_for_first = False
            (folder / "continue-first").touch()
            for name, child in (("first", first), ("second", second)):
                out, _stderr = child.communicate(timeout=10)
                h.eq(f"{name} writer finished", child.returncode, 0, out)
    h.check("the second writer waited during backup rotation", waited_for_first)
    h.eq("primary holds the latest committed revision", _revision(path), 2)
    h.eq("backup holds its immediate predecessor", _revision(folder / "config.json.bak"), 1)

    replace = config_mod._replace_file

    def fail_primary(target, content):
        if Path(target) == path:
            raise OSError("simulated primary publication failure")
        replace(target, content)

    with patch.object(config_mod, "_replace_file", fail_primary):
        h.raises("primary publication errors reach the caller", OSError, _save_revision, path, 3)
    h.eq("failed publication leaves the current primary unchanged", _revision(path), 2)
    h.eq("backup can still recover the last good revision", _revision(folder / "config.json.bak"), 2)


def _test_readers(h, folder):
    h.section("concurrency: config readers during repeated saves")
    path = folder / "reader.json"
    _save_revision(path, 0)
    finished = threading.Event()
    first_read = threading.Event()
    read_updated = threading.Event()
    read_errors = []

    def read_continuously():
        try:
            while not finished.is_set():
                loaded = config_mod.load(path, warn_cb=read_errors.append)
                if loaded.zone() != loaded["zone_width"] or not 10 <= loaded.zone() <= 30:
                    raise ValueError("a reader saw mixed config fields")
                first_read.set()
                if loaded.zone() > 10:
                    read_updated.set()
                finished.wait(0.001)
        except Exception as error:
            read_errors.append(str(error))
            first_read.set()

    reader = threading.Thread(target=read_continuously, daemon=True)
    reader.start()
    try:
        h.check("reader started", first_read.wait(timeout=5))
        for revision in range(1, 21):
            _save_revision(path, revision)
            if revision == 10:
                h.check("reader saw a committed update before the next writes", read_updated.wait(timeout=5))
    finally:
        finished.set()
        reader.join(timeout=5)
    h.falsy("reader terminated", reader.is_alive())
    h.eq("all concurrent reads were complete valid snapshots", read_errors, [])
    h.eq("last submitted revision is readable", _revision(path), 20)
    h.eq("last-good backup also remains readable", _revision(folder / "reader.json.bak"), 19)
    h.eq("completed writes leave no partial files", list(folder.glob("*.tmp")), [])


def _mutex_worker(folder, slot, mutex):
    from pupue import acquire_single_instance

    (folder / f"ready-{slot}").touch()
    _wait_for(folder / "start-launches")
    acquired = acquire_single_instance(mutex)
    (folder / f"result-{slot}-{'ready' if acquired else 'blocked'}").touch()
    (folder / f"finished-{slot}").touch()
    if acquired:
        _wait_for(folder / "release-winner")


def _test_simultaneous_launch(h, folder):
    h.section("concurrency: Windows single-instance gate")
    if os.name != "nt":
        h.skip("simultaneous launch arbitration", "requires Windows named mutexes")
        return
    mutex = "Local\\pupue-test-" + uuid4().hex
    with _probe("mutex", folder, "one", mutex) as one, _probe("mutex", folder, "two", mutex) as two:
        _wait_for(folder / "ready-one", folder / "ready-two")
        (folder / "start-launches").touch()
        _wait_for(folder / "finished-one", folder / "finished-two")
        h.eq("one independent launch obtains the mutex", len(list(folder.glob("result-*-ready"))), 1)
        h.eq("one independent launch is rejected", len(list(folder.glob("result-*-blocked"))), 1)
        (folder / "release-winner").touch()
        for child in (one, two):
            out, _stderr = child.communicate(timeout=10)
            h.eq("launch probe exited cleanly", child.returncode, 0, out)
    with _probe("mutex", folder, "later", mutex) as later:
        out, _stderr = later.communicate(timeout=10)
        h.eq("later probe exited cleanly", later.returncode, 0, out)
        h.check("a future launch can acquire after release", (folder / "result-later-ready").exists())


def _test_stop_during_grab(h, folder):
    h.section("concurrency: STOP during a coloured grab")
    from types import SimpleNamespace
    from core import simple, wintimer
    from tests.fakes import FakeCapture, FakeLink

    link = FakeLink()
    grabbing = threading.Event()
    resume = threading.Event()
    armed_during_grab = []
    exit_codes = []

    class BlockingCapture(FakeCapture):
        def grab(self):
            frame = super().grab()
            armed_during_grab.append(link.trigger_on)
            grabbing.set()
            if not resume.wait(timeout=5):
                raise TimeoutError("test did not release its fake capture")
            return frame

    capture = BlockingCapture(present=True)
    data = dict(config_mod.DEFAULTS, board_trigger=True, noise_enabled=False, dry_run=False)
    cfg = config_mod.Config(folder / "stop.json", data)
    keys = SimpleNamespace(combo_down=lambda _key: False, is_down=lambda _key: False)
    trigger = simple.SimpleTrigger(cfg, link=link, capture=capture, hotkeys_mod=keys)
    trigger._say = lambda _message: None
    worker = threading.Thread(target=lambda: exit_codes.append(trigger.run(seconds=5)), daemon=True)
    with patch.object(wintimer, "begin"), patch.object(wintimer, "end"):
        worker.start()
        try:
            h.check("worker entered the fake capture", grabbing.wait(timeout=5))
            trigger.stop()
        finally:
            resume.set()
            worker.join(timeout=5)

    h.falsy("capture worker stopped", worker.is_alive())
    h.eq("simple session exited cleanly", exit_codes, [simple.EXIT_OK])
    h.eq("STOP arrived while the board policy was armed", armed_during_grab, [True])
    h.eq("no fresh state was sent after STOP", link.trigger_states, [])
    h.eq("no input command was sent after STOP", link.click_calls, 0)
    h.check("STOP was confirmed by the fake board", trigger._stop_confirmed)
    h.falsy("fake board is disarmed", link.trigger_on)
    h.check("capture was closed on exit", capture.closed)


def run(h):
    with tempfile.TemporaryDirectory(prefix="pupue-concurrency-") as temp:
        folder = Path(temp)
        _test_simultaneous_saves(h, folder)
        _test_readers(h, folder)
        _test_simultaneous_launch(h, folder)
        _test_stop_during_grab(h, folder)


if __name__ == "__main__":
    mode, directory, *arguments = sys.argv[1:]
    worker = {"save": _save_worker, "mutex": _mutex_worker}[mode]
    worker(Path(directory), *arguments)
