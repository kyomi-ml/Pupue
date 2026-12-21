"""Bounded runtime measurements and an explicit, local report export."""

import json
import math
import os
import re
import sys
import threading
import time
from collections import deque
from contextlib import suppress
from datetime import datetime, timezone
from pathlib import Path
from typing import NamedTuple

from . import __version__, config, image_info, paths
from .firmware_update import FirmwareUpdateError


SAMPLE_LIMIT = 256
EVENT_WINDOW_S = 60
STAGES = {
    "capture": "Screen capture",
    "frame_gap": "Frame interval",
    "detect": "Colour detection",
    "notify": "Board notify",
    "click": "Click path",
    "usb": "USB status RTT",
    "usb_poll": "USB poll delay",
}

_REPORT_LINE = re.compile(r"p50 (\d{1,9}\.\d{2}) ms · p95 (\d{1,9}\.\d{2}) ms"
                          r"(?: · p99 \d{1,9}\.\d{2} ms)? · n=(\d{1,6})")
_REPORT_NAME = re.compile(r"pupue-\d{8}-\d{6}-\d{6}")
_REPORT_KIND = "pupue-diagnostics"
_RESET_CAUSES = ("Power-on", "External reset", "Brownout", "Watchdog", "JTAG")
_PLAIN_SYMBOLS = str.maketrans({"→": "->", "·": "|", "—": "-"})
_TOPOLOGIES = {"capture-only": "Capture only", "usb-host": "USB Host Shield", "usb-direct": "Windows Raw Input"}
_CONDITION_LABELS = {
    "topology": "Connection", "firmware": "Board firmware", "protocol": "USB protocol",
    "configured_polling_hz": "Mouse poll set", "capture_poll_ms": "Capture poll set",
}
_CONDITION_UNITS = {"configured_polling_hz": " Hz (configured)", "capture_poll_ms": " ms (configured)"}
_QUALITY_FIELDS = ("replies", "late_replies", "timeouts", "sync_timeouts", "io_errors",
                   "reconnect_attempts", "consecutive_misses", "last_reply_age_s")
_RESOURCE_FIELDS = ("flash_bytes", "static_ram_bytes", "min_free_ram_bytes", "malformed_reports", "host_timeouts")
_MOUSE_FIELDS = ("mouse_vid", "mouse_pid", "mouse_poll_ms", "mouse_report_len", "mouse_last_len", "mouse_format")
_MOUSE_FORMAT = {1: "XY8", 2: "XY8 + wheel", 3: "XY16 LE + wheel"}


class Availability:
    """Track when we last saw a successful observation on each local component."""

    def __init__(self):
        self._frame_at = self._board_at = self._mouse_at = None
        self._board_connected = self._mouse_connected = None
        self._mouse_sample = None

    def frame(self, now):
        self._frame_at = now

    def board_lost(self):
        self._board_connected = self._mouse_connected = False
        self._mouse_sample = None

    def board_reply(self, now, stats):
        self._board_at = now
        self._board_connected = True
        self._mouse_connected = stats.get("mouse_ready")
        if self._mouse_connected is False:
            self._mouse_sample = None
            return
        counts = stats.get("reports"), stats.get("dropped")
        if stats.get("physical_recent") is True:
            self._mouse_at = now
        previous = self._mouse_sample
        if not all(type(count) is int and 0 <= count <= 0xffff for count in counts):
            self._mouse_sample = None
            return
        self._mouse_sample = (now, counts, stats.get("mouse_disconnects"), stats.get("usb_disconnects"))
        if previous is None or self._mouse_sample[2:] != previous[2:]:
            return
        age = now - previous[0]
        total, dropped = ((count - old) & 0xffff for count, old in zip(counts, previous[1]))
        if 0 < age <= 2 and dropped < total <= age * 10_000:
            self._mouse_at = now

    def snapshot(self, now):
        def age(value):
            return round(max(0, now - value), 2) if value is not None else None

        return {"frame_age_s": age(self._frame_at), "board_age_s": age(self._board_at),
                "mouse_age_s": age(self._mouse_at), "board_connected": self._board_connected,
                "mouse_connected": self._mouse_connected}


def availability_rows(availability):
    def describe(age, connected=None, idle=False):
        elapsed = "No sample yet" if age is None else ("<1 s ago" if age < 1 else f"{age:.0f} s ago")
        if connected is False:
            return f"Disconnected · {elapsed}", "warn"
        return elapsed, "muted" if age is None or idle else ("good" if age < 3 else "warn")

    return [
        ("Last frame", *describe(availability.get("frame_age_s"))),
        ("Last board reply", *describe(availability.get("board_age_s"), availability.get("board_connected"))),
        ("Last mouse report", *describe(availability.get("mouse_age_s"), availability.get("mouse_connected"), idle=True)),
    ]


def report_conditions(topology=None, *, firmware=None, protocol=None, configured_polling_hz=None, capture_poll_ms=None):
    """Keep only comparable, non-identifying run settings and received board versions."""
    conditions = {}
    if isinstance(topology, str) and topology in _TOPOLOGIES:
        conditions["topology"] = topology
    for name, value, limit in (("firmware", firmware, 255), ("protocol", protocol, 255),
                               ("configured_polling_hz", configured_polling_hz, 10_000),
                               ("capture_poll_ms", capture_poll_ms, 60_000)):
        if type(value) is int and 1 <= value <= limit:
            conditions[name] = value
    return conditions


def normalize_conditions(value):
    return report_conditions(**{name: value.get(name) for name in _CONDITION_LABELS}) if isinstance(value, dict) else {}


def condition_rows(conditions):
    result = []
    for name, label in _CONDITION_LABELS.items():
        if name in conditions:
            value = conditions[name]
            text = _TOPOLOGIES[value] if name == "topology" else f"{value}{_CONDITION_UNITS.get(name, '')}"
            result.append((label, text, None))
    return result


def condition_warnings(before, after, *, compare_topology=True):
    if not before or not after:
        return [("Run conditions", "One or both recordings have no condition tags.", "warn")]
    result = []
    if compare_topology and before.get("topology") != after.get("topology"):
        result.append(("Run conditions", "Connection modes differ or are incomplete.", "warn"))
    for name, label in _CONDITION_LABELS.items():
        if name == "topology":
            continue
        left, right = before.get(name), after.get(name)
        if left is not None and right is not None and left != right:
            unit = _CONDITION_UNITS.get(name, "").split(" (")[0]
            result.append((label, f"Values differ · {left}{unit} / {right}{unit}", "warn"))
    mouse_path = any(condition.get("topology") in ("usb-host", "usb-direct") for condition in (before, after))
    if mouse_path and any("configured_polling_hz" not in condition for condition in (before, after)):
        result.append(("Mouse poll set", "Configured rate was not recorded for both runs.", "warn"))
    return result


class Timeline:
    def __init__(self):
        self._events = deque(maxlen=256)
        self._lock = threading.Lock()

    def record(self, now, label):
        with self._lock:
            if self._events and self._events[-1][1] == label and now - self._events[-1][0] < 1:
                return
            self._events.append((now, label))

    def recent(self, now):
        with self._lock:
            return [(now - mark, label) for mark, label in self._events if 0 <= now - mark <= EVENT_WINDOW_S]


class Measurements:
    def __init__(self):
        self._lock = threading.Lock()
        self._samples = {stage: deque(maxlen=SAMPLE_LIMIT) for stage in STAGES}

    def elapsed(self, stage, started):
        self.observe(stage, (time.perf_counter() - started) * 1000)

    def observe(self, stage, duration_ms):
        if math.isfinite(duration_ms) and duration_ms >= 0:
            with self._lock:
                self._samples[stage].append(duration_ms)

    def observe_frame(self, capture_ms, detect_ms, gap_ms):
        """Publish a completed frame in one critical section, including the first frame."""
        data = self._samples
        with self._lock:
            if math.isfinite(capture_ms) and capture_ms >= 0:
                data["capture"].append(capture_ms)
            if math.isfinite(detect_ms) and detect_ms >= 0:
                data["detect"].append(detect_ms)
            if gap_ms is not None and math.isfinite(gap_ms) and gap_ms >= 0:
                data["frame_gap"].append(gap_ms)

    def series(self, stage, *, limit=60):
        size = min(SAMPLE_LIMIT, max(0, int(limit)))
        with self._lock:
            return tuple(self._samples.get(stage, ()))[-size:] if size else ()

    def summary(self, *, include_p99=False):
        with self._lock:
            samples = {stage: tuple(values) for stage, values in self._samples.items()}
        result = {}
        for stage, values in samples.items():
            if values:
                ranked = sorted(values)
                n = len(ranked)
                levels = (0.50, 0.95, 0.99) if include_p99 else (0.50, 0.95)
                result[stage] = (n, *(ranked[math.ceil(level * n) - 1] for level in levels))
        return result


def rows(snapshot, summary):
    """Use the same labels and measurements in the display and saved report."""
    board = snapshot["board"]
    fps = snapshot["fps"]
    rate = "—" if fps is None else f"{fps:.0f}"
    info = [
        ("Session", snapshot["session"], snapshot.get("session_tone", "brand")),
        ("Profile", snapshot["profile"], None),
        ("Board", snapshot["controller"], snapshot.get("controller_tone")),
        ("Capture", f"{snapshot['capture']} · {rate} fps · "
                    f"{snapshot['frames']} frames · {snapshot['errors']} errors", None),
    ]
    if "elapsed_s" in snapshot:
        minutes, seconds = divmod(int(snapshot["elapsed_s"]), 60)
        info.append(("Elapsed", f"{minutes // 60:02}:{minutes % 60:02}:{seconds:02}", "muted"))
    frame = snapshot.get("frame_health")
    if frame and "diagnosis" in frame:
        info.extend(capture_rows(frame))
    local_image = snapshot.get("bundled_image")
    if local_image:
        info.append(("Образ в Pupue", f"SHA-256 · {local_image['short_id']}", "muted"))
    info.extend(image_info.board_rows(local_image, board, snapshot.get("controller_health")))
    if snapshot.get("controller_health"):
        from .hardware_lab import controller_rows
        info.extend(controller_rows(snapshot["controller_health"]))
    if frame:
        info.append(("Frame health", f"{frame['gaps_over_100ms']} >100 ms · max {frame['max_gap_ms']:.1f} ms · "
                     f"{frame['stalls']} stalls · {frame['reopens']} reopens", None))
    quality = snapshot.get("quality")
    if quality:
        timeouts = quality["timeouts"] + quality.get("sync_timeouts", 0)
        tone = "warn" if quality["consecutive_misses"] else None
        info.extend([
            ("USB quality", f"{quality['replies']} replies · {quality['late_replies']} late · "
                            f"{timeouts} timeouts · {quality['io_errors']} I/O errors", tone),
            ("USB recovery", f"{quality['reconnect_attempts']} attempts · "
                             f"{quality['consecutive_misses']} missed in a row", tone),
        ])
    if "availability" in snapshot:
        info.extend(availability_rows(snapshot["availability"]))
    info.extend(condition_rows(normalize_conditions(snapshot.get("conditions"))))
    if board:
        gate = "held" if board.get("gate_held") else "released"
        info.append(("HID", f"gate {gate} · {board.get('dropped', 0)} drops · {board.get('cmd_locked', 0)} locked", None))
        drawn = board.get("last_delay_ms") or 0
        held = board.get("last_hold_ms") or 0
        if drawn or held:
            info.append(("Last click",
                         f"delay {drawn} ms · hold {held} ms", "muted"))
        info.extend(board_health_rows(board))
    mouse = _host_mouse(snapshot)
    if mouse:
        layout = _MOUSE_FORMAT.get(mouse["mouse_format"], "unknown")
        selected = mouse["mouse_report_len"] or "—"
        last = mouse["mouse_last_len"] or "—"
        info.extend([
            ("Host mouse", f"VID {mouse['mouse_vid']:04X} · PID {mouse['mouse_pid']:04X}", None),
            ("Mouse format", f"{layout} · selected {selected} B · last {last} B", None),
        ])
        if mouse["mouse_poll_ms"]:
            info.append(("Host polling", f"{mouse['mouse_poll_ms']} ms · USB Host Shield interval", None))
    for stage, (samples, p50, p95, *p99) in summary.items():
        if stage == "click":
            continue
        extra = f" · p99 {p99[0]:.2f} ms" if p99 else ""
        info.append((STAGES[stage], f"p50 {p50:.2f} ms · p95 {p95:.2f} ms{extra} · n={samples}", None))
    if not summary:
        info.append(("Latency", "Waiting for samples", "muted"))
    # End-to-end estimate: the average wait for the next frame (half an
    # interval) plus the PC-side work plus the delay the board itself drew.
    # This is what the user actually feels, so it belongs next to the parts.
    if "capture" in summary and "detect" in summary:
        frame_wait = summary.get("frame_gap", (0, 0.0))[1] / 2
        notify = summary.get("notify", (0, 0.0))[1]
        drawn = (board or {}).get("last_delay_ms") or 0
        estimate = frame_wait + summary["capture"][1] + summary["detect"][1] + notify + drawn
        detail = f"~{estimate:.0f} ms · detect {summary['detect'][1]:.1f}"
        if notify:
            detail += f" · notify {notify:.1f}"
        if drawn:
            detail += f" · board delay {drawn}"
        info.append(("Expected click", detail, "muted"))
    tk = summary.get("click")
    if tk:
        samples, p50, p95, *p99 = tk
        extra = f" · p99 {p99[0]:.2f} ms" if p99 else ""
        tail = "good" if p95 <= 25 else "warn" if p95 > 50 else "muted"
        info.append(("Measured path",
                     f"p50 {p50:.2f} ms · p95 {p95:.2f} ms{extra} · n={samples}",
                     tail))
    if snapshot.get("performance"):
        from .runtime.performance import rows as performance_rows
        info.extend(performance_rows(snapshot["performance"], brief=True))
    return info


def zone_rows(sample, width, height, offset, color, tolerance):
    """A one-pixel-per-cell magnifier of the live capture zone."""
    if not sample:
        return [("Зона", f"{width}×{height} · жду кадр", "muted")]
    rows = sample.get("rows") or ()
    shown_w = min(max(1, width), len(rows[0]) if rows else 0, 18)
    shown_h = min(max(1, height), len(rows), 16)
    left = max(0, (len(rows[0]) - shown_w) // 2) if rows else 0
    top = max(0, (len(rows) - shown_h) // 2)
    result = [
        ("Лупа зоны", f"{width}×{height} · X {offset[0]:+d} · Y {offset[1]:+d}", "muted"),
        ("Стрелки", "сдвиг на 1 px · захват обновится сразу", "muted"),
        ("Метка", f"RGB {color[0]},{color[1]},{color[2]} · допуск {tolerance}", "muted"),
        ("Пиксели", "◆ совпал · · не совпал", None),
    ]
    clip = max(1, shown_w - (2 if shown_w >= 3 else 0))
    for y in range(top, top + shown_h):
        row = rows[y]
        cells = []
        for x in range(left, left + shown_w):
            matched, rgb = row[x]
            cells.append("◆" if matched else "·")
        line = "".join(cells[:clip])
        result.append(("", ("│" + line + "│") if shown_w >= 3 else line, None))
    return result


def capture_rows(frame):
    detail = {"capture": "захват", "detector": "анализ", "detect": "анализ",
              "before_capture": "до захвата", "between_ticks": "между кадрами"}
    diagnosis = {"healthy": "норма", "waiting for frame": "ожидание", "paused": "пауза",
                 "capture off": "выключен", "slow capture": "медленный захват", "slow detector": "медленный анализ",
                 "fallback active": "резерв", "reopening display": "перезапуск",
                 "capture error": "ошибка захвата", "detector error": "ошибка анализа"}
    text = diagnosis.get(frame["diagnosis"], frame["diagnosis"])
    if text.startswith("delay "):
        text = "задержка"
    result = [("Захват", text, None)]
    if frame.get("capture_limited") or frame.get("limited_frames"):
        state = "временно 60 FPS" if frame.get("capture_limited") else "обычный лимит"
        result.append(("Нагрузка захвата", f"{state} · кадров при снижении {frame.get('limited_frames', 0)}", "muted"))
    if frame["slow_stage"]:
        result.append(("Последняя задержка", f"{detail.get(frame['slow_stage'], 'цикл')} · {frame['slow_ms']:.1f} мс", None))
    counts = frame.get("slow_counts") or {}
    if any(counts.values()):
        parts = [f"{detail.get(stage, stage)} {number}" for stage, number in counts.items() if number]
        result.append(("Задержки по причинам", " · ".join(parts), "muted"))
    return result


def _host_mouse(snapshot):
    """Only public model IDs and the layout observed by the USB host parser."""
    data = snapshot.get("host_mouse")
    if (not isinstance(data, dict) or data.get("mouse_ready") is not True
            or snapshot["board"].get("mouse_ready") is not True
            or any(type(data.get(name)) is not int or not 0 <= data[name] <= 65535 for name in _MOUSE_FIELDS)
            or not data["mouse_vid"]):
        return {}
    return {name: data[name] for name in _MOUSE_FIELDS}


def board_health_rows(board):
    if not all(name in board for name in ("reset_flags", "usb_host_ready", "mouse_ready",
                                         "usb_disconnects", "mouse_disconnects")):
        return []
    flags = board["reset_flags"]
    cause = ", ".join(name for bit, name in enumerate(_RESET_CAUSES) if flags & (1 << bit))
    host = "ready" if board["usb_host_ready"] else "not ready"
    mouse = "connected" if board["mouse_ready"] else "absent"
    result = [
        ("Last reset", cause or "Unavailable through the bootloader", None),
        ("USB Host", f"{host} · mouse {mouse} · losses {board['usb_disconnects']}/{board['mouse_disconnects']}", None),
    ]
    source = board.get("eeprom_source", 0)
    if source in (2, 3) and "eeprom_generation" in board:
        result.append(("Board settings", f"Slot {'A' if source == 2 else 'B'} · generation {board['eeprom_generation']}", None))
    elif source == 1:
        result.append(("Board settings", "Previous EEPROM format", None))
    sizes = [f"{label} {board[key]} B" for key, label in (("flash_bytes", "Flash"),
             ("static_ram_bytes", "Static RAM"), ("min_free_ram_bytes", "Min free RAM"))
             if type(board.get(key)) is int]
    if sizes:
        result.append(("Board resources", " · ".join(sizes), None))
    if "peak_stack_bytes" in board:
        result.append(("Stack sample", f"{board['peak_stack_bytes']} B · observed maximum", None))
    if "malformed_reports" in board and "host_timeouts" in board:
        result.append(("Host errors", f"{board['malformed_reports']} malformed reports · "
                       f"{board['host_timeouts']} timeouts", None))
    return result


def print_rows(items):
    encoding = getattr(sys.stdout, "encoding", None) or "utf-8"
    for label, message, _tone in items:
        line = f"{label:<17} {message}".translate(_PLAIN_SYMBOLS)
        print(line.encode(encoding, errors="replace").decode(encoding), flush=True)


def report_folder():
    appdata = Path(os.environ.get("LOCALAPPDATA", ""))
    home = appdata / "Pupue" if appdata.is_absolute() else paths.app_dir()
    return home / "reports"


def save_report(snapshot, summary, events=()):
    folder = report_folder()
    folder.mkdir(parents=True, exist_ok=True)
    now = datetime.now().astimezone()
    output = folder / f"pupue-{now:%Y%m%d-%H%M%S-%f}.txt"
    events = tuple(events)
    if not snapshot.get("bundled_image"):
        # A report can be requested while the background check is still running.
        with suppress(FirmwareUpdateError):
            snapshot = dict(snapshot, bundled_image=image_info.bundled())
    display_rows = rows(snapshot, summary)
    lines = [f"Pupue {__version__} · Diagnostics", f"Saved {now.isoformat(timespec='seconds')}", ""]
    lines.extend(f"{label:<17} {value}" for label, value, _tone in display_rows)
    lines.extend(["", f"Events in the last {EVENT_WINDOW_S} seconds"])
    lines.extend(f"  {age:5.1f} s ago  {event}" for age, event in events)
    if not events:
        lines.append("  No events")
    lines.extend(["", f"Latency uses the latest {SAMPLE_LIMIT} measurements per stage.",
                  "USB status RTT includes host scheduling. USB poll delay is the last gap between host checks.",
                  "Frame interval measures time between successful observations, including any stalls.",
                  "The report contains aggregate measurements and local state changes."])
    document = {
        "kind": _REPORT_KIND, "schema_version": 1, "pupue_version": __version__,
        "saved_at": now.isoformat(), "event_window_seconds": EVENT_WINDOW_S,
        "measurements": {
            name: {"samples": n, "p50_ms": p50, "p95_ms": p95, **({"p99_ms": p99[0]} if p99 else {})}
            for name, (n, p50, p95, *p99) in summary.items()
        },
        "status": {label: value for label, value, _ in display_rows if label not in STAGES.values()},
        "events": [{"age_seconds": round(age, 3), "label": label} for age, label in events],
    }
    conditions = normalize_conditions(snapshot.get("conditions"))
    if conditions:
        document["conditions"] = conditions
    if "elapsed_s" in snapshot:
        document["elapsed_s"] = snapshot["elapsed_s"]
    if snapshot.get("performance"):
        document["performance"] = snapshot["performance"]
    if snapshot.get("quality"):
        document["quality"] = {key: snapshot["quality"].get(key) for key in _QUALITY_FIELDS}
    if snapshot.get("frame_health"):
        document["frame_health"] = {key: snapshot["frame_health"].get(key) for key in
                                    ("gaps_over_100ms", "max_gap_ms", "stalls", "reopens",
                                     "switches", "fallback_failures", "fallback_timeouts", "diagnosis",
                                     "capture_limited", "limited_frames",
                                     "slow_stage", "slow_ms", "slow_counts") if key in snapshot["frame_health"]}
    if snapshot.get("controller_health"):
        from .hardware_lab import EXTENDED
        post = snapshot["controller_health"]
        document["controller_health"] = {key: post[key] for key in EXTENDED if key in post}
        build = image_info.board_build(post)
        if build is not None:
            document["controller_health"]["build"] = build
    image = snapshot.get("bundled_image")
    if image:
        document["bundled_image"] = {key: image[key] for key in (
            "short_id", "application_sha256", "hex_sha256", "firmware", "protocol",
            "flash_bytes", "static_ram_bytes") if key in image}
        document["resource_comparison"] = image_info.resource_comparison(image, snapshot["board"])
    if snapshot.get("fps_history"):
        document["fps_history"] = list(snapshot["fps_history"])[-60:]
    resources = {name: snapshot["board"][name] for name in _RESOURCE_FIELDS
                 if type(snapshot["board"].get(name)) is int}
    if resources:
        document["board_resources"] = resources
    mouse = _host_mouse(snapshot)
    if mouse:
        document["host_mouse"] = mouse
    if "availability" in snapshot:
        document["availability"] = {key: snapshot["availability"].get(key) for key in (
            "frame_age_s", "board_age_s", "mouse_age_s", "board_connected", "mouse_connected")}
    machine_readable = output.with_suffix(".json")
    history = snapshot.get("trend")
    if history:
        from .runtime import trend
        if trend.valid(history):
            document["trend"] = history
            lines.extend(trend.report_lines(history))
    payload = (json.dumps(document, indent=2, ensure_ascii=False, allow_nan=False) + "\n").encode("utf-8")
    if len(payload) > 65536 and "trend" in document:
        payload = (json.dumps(document, separators=(",", ":"), ensure_ascii=False, allow_nan=False)
                   + "\n").encode("utf-8")
    config._replace_file(machine_readable, payload)
    try:
        config._replace_file(output, ("\n".join(lines) + "\n").encode("utf-8"))
    except OSError:
        with suppress(OSError):
            machine_readable.unlink()
        raise
    return output


def _read_report(path):
    path = Path(path)
    with path.open("rb") as stream:
        raw = stream.read(65537)
    if len(raw) > 65536:
        raise ValueError("Report exceeds 64 KiB")
    text = raw.decode("utf-8-sig")
    if path.suffix.casefold() == ".json":
        return _read_json_report(text)
    header, _, body = text.partition("\n")
    if not header.startswith("Pupue ") or not header.rstrip().endswith(" · Diagnostics"):
        raise ValueError("Expected a Pupue diagnostics report")
    date_line = body.partition("\n")[0].strip()
    saved_at = datetime.fromtimestamp(path.stat().st_mtime, timezone.utc)
    if _REPORT_NAME.fullmatch(path.stem):
        with suppress(ValueError):
            saved_at = datetime.strptime(path.stem[6:], "%Y%m%d-%H%M%S-%f").astimezone(timezone.utc)
    if date_line.startswith("Saved "):
        with suppress(ValueError):
            saved_at = datetime.fromisoformat(date_line[6:]).astimezone(timezone.utc)
    labels = {label: stage for stage, label in STAGES.items()}
    data = {}
    conditions = {}
    topology_choices = {label: mode for mode, label in _TOPOLOGIES.items()}
    condition_fields = {label: name for name, label in _CONDITION_LABELS.items()}
    for line in body.splitlines():
        label, separator, value = line.partition("  ")
        if not separator:
            continue
        value = value.strip()
        if label in labels:
            match = _REPORT_LINE.fullmatch(value)
            if match is not None:
                p50, p95, n = match.groups()
                if 0 < int(n) <= SAMPLE_LIMIT and float(p50) <= float(p95):
                    data[labels[label]] = (int(n), float(p50), float(p95))
        if label in condition_fields:
            field = condition_fields[label]
            if field == "topology":
                conditions[field] = topology_choices.get(value)
            else:
                suffix = _CONDITION_UNITS.get(field, "")
                captured = value.removesuffix(suffix) if value.endswith(suffix) else ""
                if captured.isascii() and captured.isdecimal() and len(captured) <= 5:
                    conditions[field] = int(captured)
    return saved_at, data, normalize_conditions(conditions)


def _read_json_report(text):
    try:
        report = json.loads(text)
        if (not isinstance(report, dict) or report.get("kind") != _REPORT_KIND
                or report.get("schema_version") != 1):
            raise ValueError
        saved_at = datetime.fromisoformat(report["saved_at"])
        if saved_at.tzinfo is None or not isinstance(report["measurements"], dict):
            raise ValueError
        samples = {}
        for stage, measurement in report["measurements"].items():
            if stage not in STAGES:
                continue
            n, p50, p95 = (measurement[name] for name in ("samples", "p50_ms", "p95_ms"))
            if (type(n) is not int or not 1 <= n <= SAMPLE_LIMIT
                    or type(p50) not in (int, float) or type(p95) not in (int, float)
                    or not 0 <= p50 <= p95 or not math.isfinite(p95)):
                raise ValueError
            samples[stage] = (n, p50, p95)
    except (ValueError, TypeError, KeyError, OverflowError, RecursionError) as error:
        raise ValueError("Expected a valid Pupue diagnostics JSON report") from error
    return saved_at.astimezone(timezone.utc), samples, normalize_conditions(report.get("conditions"))


def report_condition_rows(path):
    _, _, conditions = _read_report(path)
    return condition_rows(conditions)


class TrendPoint(NamedTuple):
    saved_at: datetime
    samples: int
    p50: float
    p95: float


def report_trends(paths):
    """Return chronological latency data for each stage from distinct report files."""
    distinct = {}
    for path in map(Path, paths):
        identity = path.resolve().with_suffix("")
        if identity not in distinct or path.suffix.casefold() == ".json":
            distinct[identity] = path
    trends = {}
    for saved_at, samples, _ in sorted(map(_read_report, distinct.values()), key=lambda report: report[0]):
        for stage, (count, p50, p95) in samples.items():
            trends.setdefault(stage, []).append(TrendPoint(saved_at, count, p50, p95))
    return trends


def _change(before, after):
    delta = after - before
    threshold = max(0.25, before * 0.1)
    return 1 if delta >= threshold else -1 if delta <= -threshold else 0


def compare_reports(before_path, after_path):
    """Compare only matching measurements, including reports from Pupue 1.9."""
    _, earlier, before_conditions = _read_report(before_path)
    _, latest, after_conditions = _read_report(after_path)
    result = []
    for name in STAGES:
        before, after = earlier.get(name), latest.get(name)
        if before is None and after is None:
            continue
        if before is None or after is None:
            result.append((STAGES[name], "Missing in one report", "muted"))
            continue
        n1, typical1, tail1 = before
        n2, typical2, tail2 = after
        typical, tail = _change(typical1, typical2), _change(tail1, tail2)
        if min(n1, n2) < 20:
            comparison = "Few samples"
        elif typical > 0:
            comparison = "Typical slower"
        elif tail > 0:
            comparison = "Tail slower"
        elif typical < 0 or tail < 0:
            comparison = "Improved"
        else:
            comparison = "Stable"
        tone = "warn" if comparison.endswith("slower") else None
        label = STAGES[name]
        result.append((label, f"{comparison} · p50 {typical1:.2f} → {typical2:.2f} ms", tone))
        result.append(("", f"p95 {tail1:.2f} → {tail2:.2f} ms · n {n1} → {n2}", None))
    if not result:
        result.append(("Comparison", "No stage has measurements", "muted"))
    result.extend(condition_warnings(before_conditions, after_conditions))
    return result


def report_files():
    reports = {}
    for path in report_folder().glob("pupue-*"):
        if path.suffix not in (".txt", ".json") or not _REPORT_NAME.fullmatch(path.stem) or not path.is_file():
            continue
        if path.stem not in reports or path.suffix == ".json":
            reports[path.stem] = path
    return [reports[stem] for stem in sorted(reports, reverse=True)]


def compare_recent_reports():
    paths = report_files()[:2]
    if len(paths) < 2:
        raise ValueError("Save at least two reports with [R]")
    return [("Reports", f"{paths[1].stem[6:21]} → {paths[0].stem[6:21]}", "brand"),
            *compare_reports(paths[1], paths[0])]
