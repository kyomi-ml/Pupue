"""Local counters only. A replay has no capture, device or command interface."""
from collections import deque
from datetime import datetime
import json
from pathlib import Path
import re
import sys
import threading
import time

from .. import __version__, config, diagnostics
from ..release import background_checks
from .performance import Performance
from . import trend

_KIND = "pupue-session-1"
_NAME = re.compile(r"session-[0-9]{8}-[0-9]{6}-[0-9]{6}\.json")
_STATES = {"open": "Не завершён", "ok": "Завершён", "fault": "Сбой", "warning": "Есть замечания"}
_PHASES = ("startup", "environment", "USB", "capture", "detector", "status", "dashboard", "other")
_COUNTERS = ("frames", "errors", "stalls", "reopens", "gaps", "switches", "reconnects", "timeouts", "io", "disconnects")
_LIMIT = 90
_CHECKPOINT_S = 15
_MAX_BYTES = 65536
_RU = dict(errors="ошибки", stalls="зависания", reopens="перезапуски", gaps="пропуски",
           switches="смены захвата", reconnects="подключения", timeouts="тайм-ауты", io="сбои USB", disconnects="обрывы")


def _folder():
    return diagnostics.report_folder() / "sessions"


def _files(folder):
    if folder.is_symlink():
        return []
    return sorted((file for file in folder.glob("session-*.json")
                   if _NAME.fullmatch(file.name) and not file.is_symlink() and file.is_file()), reverse=True)


def read(path):
    path = Path(path)
    if path.is_symlink() or not path.is_file():
        raise ValueError("Select a local session file.")
    with path.open("rb") as stream:
        raw = stream.read(_MAX_BYTES + 1)
    if len(raw) > _MAX_BYTES:
        raise ValueError("Session too large.")
    data = json.loads(raw.decode("utf-8"))
    if (not isinstance(data, dict) or data.get("kind") != _KIND or not isinstance(data.get("status"), str)
            or data["status"] not in _STATES
            or not isinstance(data.get("samples"), list) or not 1 <= len(data["samples"]) <= _LIMIT):
        raise ValueError("Invalid session.")
    last = -1
    for sample in data["samples"]:
        if (not isinstance(sample, dict) or sample.get("phase") not in _PHASES
                or type(sample.get("paused")) is not bool
                or any(type(sample.get(k)) is not int or not 0 <= sample[k] < 2**53
                       for k in ("ms", "gap_ms", *_COUNTERS)) or sample["ms"] < last):
            raise ValueError("Invalid session sample.")
        last = sample["ms"]
    if "trend" in data and not trend.valid(data["trend"]):
        data.pop("trend")
    return data


def replay(data):
    """Rebuild the recent timeline from cumulative counters; never dispatch input."""
    before = None
    for point in data["samples"]:
        delta = {} if before is None else {k: point[k] - before[k] for k in _COUNTERS if point[k] != before[k]}
        elapsed = point["ms"] - before["ms"] if before else 0
        fps = round(1000 * delta.get("frames", 0) / elapsed, 1) if elapsed and not point["paused"] else None
        delta.pop("frames", None)
        yield dict(ms=point["ms"], phase=point["phase"], paused=point["paused"],
                   fps=fps, changes=delta, max_gap_ms=point["gap_ms"])
        before = point


def _recent(folder, skip=None, limit=12):
    result = []
    for path in _files(folder)[:100]:
        if path == skip:
            continue
        try:
            datetime.strptime(path.stem, "session-%Y%m%d-%H%M%S-%f")
            result.append((path, read(path)))
        except (ValueError, OSError, RecursionError):
            continue
        if len(result) >= limit:
            break
    return result


def _summary(file, data):
    last = data["samples"][-1]
    return dict(file=file.name, status=data["status"], duration_s=last["ms"] / 1000,
                frames=last["frames"], errors=last["errors"], max_gap_ms=last["gap_ms"])


def show(source=None):
    try:
        if source is None:
            result = [_summary(p, d) for p, d in _recent(_folder(), limit=60)]
        else:
            if source == "latest":
                recent = _recent(_folder(), limit=1)
                if not recent:
                    raise ValueError("No recorded sessions.")
                path, data = recent[0]
            else:
                path = Path(source)
                if _NAME.fullmatch(source):
                    path = _folder() / path
                data = read(path)
            result = dict(status=data["status"], timeline=list(replay(data)))
            if data.get("trend"):
                result["trend"] = data["trend"]
        print(json.dumps(result, indent=2, allow_nan=False))
        return 0
    except (ValueError, OSError, RecursionError):
        print("No readable Pupue session.", file=sys.stderr)
        return 1


class Session:
    def __init__(self, trigger, folder=None):
        self.trigger = trigger
        self.started = trigger.clock()
        self.file = (folder or _folder()) / f"session-{datetime.now():%Y%m%d-%H%M%S-%f}.json"
        self.samples = deque(maxlen=_LIMIT)
        self.stop = threading.Event()
        self.thread = None
        self.result = None
        self.error = False
        self.previous = []
        self.updates = [("Проверка", "Проверяю локальную папку…", "muted")]
        self.recovery = []
        self.lab = []
        self.preflight = [("Проверка", "Проверяю локальные файлы…", "muted")]
        self.bundled_image = None
        self.points = []
        self.copy_status = None
        self.copy_task = None
        self.previous_usb = None
        self.disconnects = 0
        self.incident = None
        self._incident_key = None
        self.performance = Performance()
        self.trend = trend.Trend()

    def snapshot(self, *, final=False):
        tr = self.trigger
        quality = tr._health.snapshot(tr.clock(), tr.link)
        board = tr._board_stats
        if board and "usb_disconnects" in board and "mouse_disconnects" in board:
            usb = (board["usb_disconnects"], board["mouse_disconnects"])
            if self.previous_usb and usb != self.previous_usb:
                self.disconnects += 1
            self.previous_usb = usb
        phase = tr._phase if tr._phase in _PHASES else "other"
        point = dict(ms=max(0, round((tr.clock() - self.started) * 1000)), paused=bool(tr.paused),
                     phase=phase, frames=tr._frames, errors=tr._errors, stalls=tr._loop_stalls,
                     reopens=tr._reopens, gaps=tr._gap_count, gap_ms=round(tr._longest_gap_ms),
                     switches=0, reconnects=quality["reconnect_attempts"],
                     timeouts=quality["timeouts"] + quality["sync_timeouts"], io=quality["io_errors"],
                     disconnects=self.disconnects)
        self.samples.append(point)
        if self.trend is not None and hasattr(tr, "_intervals"):
            try:
                self.trend.observe(point, tr, self.performance.latest, final=final)
            except (TypeError, ValueError, AttributeError, ArithmeticError, IndexError, KeyError):
                # If optional counters are unavailable keep recording the incident log.
                self.trend = None
        key = tuple(point[k] for k in _COUNTERS[1:])
        changed = key != self._incident_key and any(key)
        if changed:
            self.incident = point
        self._incident_key = key
        return changed

    def save(self, status, failure=None):
        body = dict(kind=_KIND, version=__version__, status=status, samples=list(self.samples),
                    dry_run=bool(self.trigger.dry_run), incident=self.incident, failure=failure)
        # Include a record set after the last periodic sample, even on a short run.
        peak = getattr(self.trigger, "_peak_frame", None)
        if peak is not None:
            body["performance"] = dict(self.performance.latest, peak_frame=peak)
        elif self.performance.latest:
            body["performance"] = self.performance.latest
        if self.trend and self.trend.points:
            body["trend"] = self.trend.points
        payload = json.dumps(body, allow_nan=False, separators=(",", ":")).encode("ascii")
        if len(payload) > _MAX_BYTES:
            body.pop("trend", None)
            payload = json.dumps(body, allow_nan=False, separators=(",", ":")).encode("ascii")
        config._replace_file(self.file, payload)

    def request_backup(self):
        if self.copy_task and self.copy_task.is_alive():
            return
        from .. import restore_point
        def backup():
            try:
                with background_checks():
                    token = restore_point.create(self.trigger.cfg.path)
                    self.points = restore_point.available()
                self.copy_status = ("Копия создана", token, "good")
            except Exception:
                self.copy_status = ("Ошибка", "Проверьте подпись, профиль и место на диске · --recovery", "warn")
        self.copy_status = ("Сохранение", "Проверяю подпись и файлы…", "muted")
        self.copy_task = threading.Thread(target=backup, name="Pupue backup", daemon=False)
        self.copy_task.start()

    def _index(self):
        with background_checks():
            self._read_index()

    def _read_index(self):
        from .. import doctor, recovery, restore_point
        self.preflight = doctor.startup(self.trigger.cfg.path, session=self)
        if any(tone == "warn" for _, _, tone in self.preflight) and not self.trigger._dashboard_note:
            self.trigger._dashboard_note = "Проверка при запуске · откройте / → Старт"
        try:
            self.points = restore_point.available()
        except (ValueError, OSError):
            self.copy_status = ("Копии", "Локальный каталог недоступен", "warn")
        try:
            self.previous = _recent(self.file.parent, self.file)
            saved = False
            if not self.trigger.dry_run and self.trigger.cfg.source_ok:
                try:
                    saved = recovery.remember(self.trigger.cfg.path)
                except config._READ_ERRORS:
                    pass
            self.recovery = recovery.summary_rows(self.trigger.cfg, saved=saved)
            self.lab = _lab_rows()
            self.updates = recovery.update_rows()
        except Exception:
            self.updates = [("Проверка", "Не удалось проверить пакет", "warn")]

    def _record(self):
        try:
            self.file.parent.mkdir(parents=True, exist_ok=True)
            if self.file.parent.is_symlink():
                raise OSError("Redirected session folder")
            self.save("open")
            for old in _files(self.file.parent)[60:]:
                try:
                    read(old)
                    if old != self.file:
                        old.unlink()
                except (OSError, ValueError, RecursionError):
                    continue
            now = time.monotonic()
            next_save = now + _CHECKPOINT_S
            last_incident = now if self.incident is not None else None
            while not self.stop.wait(1):
                # Keep every sample in the replay ring. Flush the first event
                # after a quiet period, then batch repeated counters so a burst
                # of frame gaps cannot force an fsync every second.
                now = time.monotonic()
                if getattr(self.trigger, "_measurements", None) is not None:
                    try:
                        self.performance.sample(self.trigger, now)
                    except (OSError, ValueError, AttributeError, TypeError):
                        # Counters are optional. A failed sample must not stop the journal.
                        self.performance.latest = {}
                changed = self.snapshot()
                new_burst = changed and (last_incident is None or now - last_incident >= _CHECKPOINT_S)
                if changed:
                    last_incident = now
                if new_burst or now >= next_save:
                    self.save("open")
                    next_save = time.monotonic() + _CHECKPOINT_S
        except Exception:
            self.error = True

    def __enter__(self):
        self.trigger._recorder = self
        try:
            self.snapshot()
            self.thread = threading.Thread(target=self._record, daemon=True, name="Pupue journal")
            self.thread.start()
            threading.Thread(target=self._index, daemon=True, name="Pupue local index").start()
        except Exception:
            self.error = True
        return self

    def __exit__(self, exc, value, tb):
        self.stop.set()
        try:
            self.thread.join(timeout=1.5)
            if self.thread.is_alive() or self.error:
                return
            self.snapshot(final=True)
            failure = None
            if exc:
                failure = "io" if issubclass(exc, OSError) else "exception"
            elif self.result or self.trigger.error:
                failure = "runtime"
            status = "fault" if failure else "warning" if self.incident else "ok"
            self.save(status, failure)
        except Exception:
            self.error = True


def last_lab():
    files = sorted((diagnostics.report_folder() / "lab").glob("lab-*.json"), reverse=True)
    for file in files[:5]:
        try:
            if file.is_symlink() or file.stat().st_size > 2**20:
                continue
            data = json.loads(file.read_text(encoding="utf-8"))
            if not isinstance(data, dict) or data.get("kind") != "pupue-hardware-lab":
                continue
            if (not isinstance(data.get("bridge_deltas", {}), dict)
                    or not isinstance(data.get("alerts"), list) or not isinstance(data.get("counters"), dict)
                    or any(type(data.get(k)) not in (int, float) for k in ("duration_s", "samples"))
                    or type(data["counters"].get("reports", 0)) is not int):
                continue
            float(data["duration_s"])
            int(data["samples"])
            return data
        except (OSError, TypeError, ValueError, KeyError, AttributeError, RecursionError, OverflowError):
            continue
    return {}


def _lab_rows(data=None):
    data = data or last_lab()
    if not data:
        return []
    return [("Замер", f"{float(data['duration_s']):.1f} с · {int(data['samples'])} ответов", None),
            ("Отчёты мыши", str(int(data["counters"].get("reports", 0))), None),
            ("Замечания", str(len(data["alerts"])), "warn" if data["alerts"] else "good"),
            ("Обрывы USB", "Счётчики доступны" if data.get("usb_counters_available") else "Нет данных", None)]


def panel_rows(trigger, name):
    recorder = getattr(trigger, "_recorder", None)
    if name == "lab":
        from ..hardware_lab import controller_rows
        rows = list(recorder.lab) if recorder else []
        rows.extend(controller_rows(getattr(trigger.link, "controller_health", None)))
        return rows + [("Проверка", "pupue.exe --hardware-lab --seconds 300", "muted")]
    if not recorder:
        return [("Сеанс", "История недоступна", "muted")]
    if name == "restorepoint":
        rows = [recorder.copy_status] if recorder.copy_status else []
        rows.extend([("В копии", "Подписанный EXE, профиль и штатный образ платы", None),
                     ("Создание", "/ → Сохранить копию → Enter", "muted"),
                     ("Восстановление", "В новую папку · без записи на плату", "muted"),
                     ("Просмотр", "pupue.exe --inspect-point ID", None),
                     ("Команда", "pupue.exe --restore-point ID ПАПКА", None)])
        rows.extend(("Копия", token, None) for token in recorder.points[:8])
        return rows
    if name in ("startup", "doctor"):
        from .. import doctor
        if name == "startup":
            return [*recorder.preflight, *doctor.live(trigger)]
        rows = [r for r in recorder.preflight if r[2] == "warn"]
        rows.extend(r for r in doctor.live(trigger) if r[2] == "warn")
        rows.extend(doctor.advice(recorder.samples[-1] if recorder.samples else {},
                                  post=getattr(trigger.link, "controller_health", None)))
        if recorder.error:
            rows.append(("История", "Проверьте доступ к локальным отчётам", "warn"))
        if recorder.previous:
            _, data = recorder.previous[0]
            rows.append(("Прошлый сеанс", _STATES[data["status"]], "muted"))
            rows.extend(doctor.advice(data["samples"][-1], data["status"]))
        return rows
    if name in ("updates", "recovery"):
        return getattr(recorder, name) or [("Проверка", "Загрузка…", "muted")]
    if recorder.error:
        return [("Журнал", "Не удалось записать сеанс", "warn")]
    if not recorder.previous:
        return [("Сеансы", "Нет предыдущих сеансов" if not recorder.error else "Ошибка записи", "muted")]
    if name == "replay":
        path, data = recorder.previous[0]
        events = [ev for ev in replay(data) if ev["changes"]]
        last = data["samples"][-1]
        rows = [("Прошлый сеанс", _STATES[data["status"]], None),
                ("Кадры", f"{last['frames']} · пауза между кадрами до {last['gap_ms']} мс", None)]
        rows.extend(trend.rows(data.get("trend")))
        rows.extend((f"{ev['ms']/1000:.1f} с", " · ".join(f"{_RU[k]} {v:+d}" for k, v in ev["changes"].items()), "warn")
                    for ev in events[-6:])
        return rows + [("Полный повтор", "pupue.exe --replay", "muted")]
    rows = []
    for path, data in recorder.previous:
        stamp = datetime.strptime(path.stem, "session-%Y%m%d-%H%M%S-%f")
        summary = _summary(path, data)
        rows.append((stamp.strftime("%d.%m %H:%M"), f"{_STATES[data['status']]} · {summary['frames']} кадров · "
                     f"{summary['duration_s']:.0f} с", "warn" if data["status"] != "ok" else None))
    return rows
