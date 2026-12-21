"""Correlate independently measured 5 V samples with passive board status."""

import argparse
from bisect import bisect_left, bisect_right
from collections import deque
import csv
import json
import math
from pathlib import Path
import sys
import time

from .firmware_update import _bundled_profile
from .hidlink import RawHidLink


_VOLTAGE_COLUMNS = ("seconds", "volts")
_HEALTH_COLUMNS = ("seconds", "usb_disconnects", "mouse_disconnects")
_MAX_CSV_BYTES = 8 * 1024 * 1024
_MAX_CSV_ROWS = 150_000
_PERIOD_S = 0.25
_MAX_HEALTH_GAP_S = 3 * _PERIOD_S
_MIN_COVERAGE = 0.90
_EPSILON = 1e-9


def _read_csv(path, columns, parse):
    path = Path(path)
    if path.stat().st_size > _MAX_CSV_BYTES:
        raise ValueError(f"{path.name} exceeds 8 MiB")
    with path.open(encoding="utf-8-sig", newline="") as file:
        reader = csv.reader(file)
        if tuple(next(reader, ())) != columns:
            raise ValueError(f"{path.name} must start with {','.join(columns)}")
        rows = []
        for line, row in enumerate(reader, 2):
            if not row:
                continue
            if len(row) != len(columns) or len(rows) >= _MAX_CSV_ROWS:
                raise ValueError(f"{path.name} has an unexpected row shape or count at line {line}")
            try:
                seconds = float(row[0])
                values = parse(row[1:])
                if not math.isfinite(seconds) or seconds < 0 or (rows and seconds <= rows[-1][0]):
                    raise ValueError("time must be finite, nonnegative and strictly increasing")
            except ValueError as error:
                raise ValueError(f"{path.name}, line {line}: {error}") from error
            rows.append((seconds, *values))
    if len(rows) < 2:
        raise ValueError(f"{path.name} needs at least two valid sample rows")
    return rows


def _volts(values):
    volts = float(values[0])
    if not math.isfinite(volts) or not 0 <= volts <= 30:
        raise ValueError("expected a finite value between 0 and 30 V")
    return (volts,)


def _counters(values):
    counters = tuple(int(value) for value in values)
    if any(not 0 <= count <= 65535 for count in counters):
        raise ValueError("expected unsigned 16-bit counters")
    return counters


def _coverage(rows, start_s, stop_s):
    """Include leading/trailing holes. Bursts of samples cannot mask a long gap."""
    previous = start_s
    largest = covered = 0.0
    for index, (when, *_) in enumerate(rows):
        gap = when - previous
        if index:
            covered += min(gap, _PERIOD_S)
        largest = max(largest, gap)
        previous = when
    tail = stop_s - previous
    largest = max(largest, tail)
    if rows:
        covered += min(tail, _PERIOD_S)
    fraction = covered / (stop_s - start_s)
    return {"complete": len(rows) >= 2 and largest <= _MAX_HEALTH_GAP_S + _EPSILON
            and fraction + _EPSILON >= _MIN_COVERAGE,
            "coverage_pct": round(100 * fraction, 2), "max_gap_s": round(largest, 6),
            "allowed_gap_s": _MAX_HEALTH_GAP_S, "minimum_pct": _MIN_COVERAGE * 100}


def compare_power(voltage_file, health_file, *, limit_v=4.75, margin_s=0.25, max_gap_s=0.25):
    """Use logger samples near each interval in which the counter increased."""
    if (not math.isfinite(limit_v) or not 0 < limit_v <= 30
            or not math.isfinite(margin_s) or not 0 <= margin_s <= 30
            or not math.isfinite(max_gap_s) or not 0 < max_gap_s <= 30):
        raise ValueError("invalid voltage threshold, margin, or maximum sample gap")
    voltage = _read_csv(voltage_file, _VOLTAGE_COLUMNS, _volts)
    health = _read_csv(health_file, _HEALTH_COLUMNS, _counters)
    times, values = (tuple(series) for series in zip(*voltage))
    if times[-1] <= health[0][0] or health[-1][0] <= times[0]:
        raise ValueError("the measurement streams do not overlap; verify their relative time origin")
    coverage = _coverage(health, min(health[0][0], times[0]), max(health[-1][0], times[-1]))
    resets = 0
    events = []
    breaks = [0]
    gap_tolerance = max_gap_s + _EPSILON
    for previous, current in zip(times, times[1:]):
        breaks.append(breaks[-1] + (current - previous > gap_tolerance))
    minimums = deque()
    first = end = 0
    for (before_s, before_usb, before_mouse), (after_s, after_usb, after_mouse) in zip(health, health[1:]):
        delta_usb = after_usb - before_usb
        delta_mouse = after_mouse - before_mouse
        if delta_usb < 0 or delta_mouse < 0:
            resets += 1
            continue
        if not (delta_usb or delta_mouse):
            continue
        start = max(0, before_s - margin_s)
        stop = after_s + margin_s
        first = bisect_left(times, start, lo=first)
        former_end = end
        end = bisect_right(times, stop, lo=max(first, end))
        while minimums and minimums[0] < first:
            minimums.popleft()
        for i in range(max(former_end, first), end):
            while minimums and values[minimums[-1]] >= values[i]:
                minimums.pop()
            minimums.append(i)
        minimum = values[minimums[0]] if minimums else None
        if minimum is not None and minimum < limit_v:
            status = "low-voltage-sample"
        elif first < end:
            covered = (times[first] - start <= gap_tolerance and stop - times[end - 1] <= gap_tolerance
                       and breaks[end - 1] == breaks[first])
            status = "no-low-sample" if covered else "insufficient-voltage-coverage"
        else:
            status = "insufficient-voltage-coverage"
        health_gap = after_s - before_s
        if health_gap > _MAX_HEALTH_GAP_S + _EPSILON and status != "insufficient-voltage-coverage":
            status = "insufficient-health-coverage"
        events.append({"after_s": before_s, "by_s": after_s, "usb_disconnects": delta_usb,
                       "mouse_disconnects": delta_mouse, "voltage_samples": end - first,
                       "health_gap_s": round(health_gap, 6), "min_volts": minimum, "status": status})
    return {"schema_version": 1, "voltage_samples": len(voltage), "health_samples": len(health),
            "health_coverage": coverage,
            "min_volts": min(values), "limit_v": limit_v, "margin_s": margin_s,
            "max_gap_s": max_gap_s, "counter_resets": resets, "disconnect_intervals": events,
            "below_limit_samples": sum(value < limit_v for value in values)}


def record_health(output, duration, *, link=None, observer=None):
    """Record only time and cumulative disconnect counts from an idle board."""
    if not math.isfinite(duration) or not 1 <= duration <= 600:
        raise ValueError("health duration must be between 1 and 600 seconds")
    output = Path(output)
    if output.exists():
        raise FileExistsError(output)
    link = RawHidLink(_bundled_profile()) if link is None else link
    try:
        identity = link.handshake() if link.connect() else {}
        if not identity.get("ok"):
            raise ValueError("unable to identify the selected Leonardo running Pupue firmware")
        if observer:
            observer.start(identity, link)
        status = link.read_stats(timeout_ms=300)
        has_health = bool(status) and all(column in status for column in _HEALTH_COLUMNS[1:])
        if not has_health and (not observer or not status):
            raise ValueError("the board does not report USB Host health counters")
        columns = _HEALTH_COLUMNS if has_health else ("seconds", "reports", "dropped")
        if status.get("trigger_on") is not False or status.get("state") != 0:
            raise ValueError("board health recording requires a disarmed, idle board")
        # Sample on a fixed grid. Polling, scheduler delays and timeouts must
        # not accumulate into drift or trigger back-to-back catch-up reads.
        started = time.monotonic()
        samples = []
        expected = math.ceil(duration / _PERIOD_S)
        for slot in range(expected):
            target = started + slot * _PERIOD_S
            delay = target - time.monotonic()
            if delay > 0:
                time.sleep(delay)
            if slot:
                if time.monotonic() >= min(target + _PERIOD_S, started + duration):
                    continue
                status = link.read_stats(timeout_ms=200)
            elapsed = time.monotonic() - started
            if status is None:
                if type(getattr(link, "stats_io_error_count", None)) is int and link.stats_io_error_count:
                    raise ValueError("board health recording interrupted by a USB I/O error")
                continue
            if status.get("trigger_on") is not False or status.get("state") != 0:
                raise ValueError("board health recording stopped because the board is armed or busy")
            counters = tuple(status.get(name) for name in columns[1:])
            if not all(type(count) is int and 0 <= count <= 65535 for count in counters):
                raise ValueError("the board stopped providing valid USB Host health counters")
            if elapsed < duration:
                samples.append((elapsed, *counters))
                if observer:
                    observer.observe(elapsed, status)
        remaining = started + duration - time.monotonic()
        if remaining > 0:
            time.sleep(remaining)
        if observer:
            observer.finish(link)
        measured = _coverage(samples, 0, duration)
        if not measured["complete"] or len(samples) < expected * _MIN_COVERAGE:
            raise ValueError(f"Incomplete board health recording: {len(samples)}/{expected} samples, "
                             f"{measured['coverage_pct']}% coverage, max gap {measured['max_gap_s']} s")
        # A failed or interrupted run must never masquerade as a valid CSV.
        with output.open("x", newline="", encoding="utf-8") as file:
            writer = csv.writer(file)
            writer.writerow(columns)
            writer.writerows((f"{when:.6f}", usb, mouse) for when, usb, mouse in samples)
        return len(samples)
    finally:
        link.close()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    compare = actions.add_parser("compare", help="compare external voltage and board health CSV files offline")
    compare.add_argument("voltage", type=Path)
    compare.add_argument("health", type=Path)
    compare.add_argument("--limit-v", type=float, default=4.75)
    compare.add_argument("--margin-s", type=float, default=0.25)
    compare.add_argument("--max-gap-s", type=float, default=0.25)
    record = actions.add_parser("record-board", help="read bundled board health without screen or input capture")
    record.add_argument("output", type=Path)
    record.add_argument("--seconds", type=float, default=360)
    args = parser.parse_args(argv)
    try:
        if args.action == "compare":
            result = compare_power(args.voltage, args.health, limit_v=args.limit_v,
                                   margin_s=args.margin_s, max_gap_s=args.max_gap_s)
            print(json.dumps(result, indent=2))
        else:
            from pupue import acquire_single_instance

            if sys.platform != "win32" or not acquire_single_instance():
                raise ValueError("recording requires Windows with no other Pupue instance")
            count = record_health(args.output, args.seconds)
            print(f"Saved {count} passive health samples to {args.output}")
    except (OSError, ValueError, csv.Error) as error:
        print(str(error), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
