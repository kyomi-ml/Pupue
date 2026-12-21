"""Run a bounded offline endurance check with synthetic frames and settings."""

import argparse
import gc
import math
import os
import random
import sys
import time
import tracemalloc

import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

from core import codec
from core import config as config_mod
from core.detect import Detector


def positive_float(value):
    value = float(value)
    if not math.isfinite(value) or value <= 0:
        raise argparse.ArgumentTypeError("expected a finite positive number")
    return value


def _sample(label, iterations, elapsed, baseline):
    gc.collect()
    current, peak = tracemalloc.get_traced_memory()
    growth = max(0, current - baseline) / 1024
    print(f"{label}: iterations={iterations} elapsed={elapsed:.3f}s "
          f"rate={iterations / max(elapsed, 1e-9):,.0f}/s "
          f"retained_growth={growth:.1f} KiB peak={peak / 1024:.1f} KiB", flush=True)
    return growth


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--iterations", type=int, help="stop after N iterations (default: 20000)")
    ap.add_argument("--duration", type=positive_float, help="stop after N elapsed seconds")
    ap.add_argument("--seed", type=int, default=1234)
    ap.add_argument("--report-every", type=positive_float, default=5.0,
                    help="progress interval in seconds (default: 5)")
    ap.add_argument("--max-growth-kib", type=positive_float, default=1024.0,
                    help="maximum retained traced memory above warm-up (default: 1024 KiB)")
    ns = ap.parse_args(argv)
    if ns.iterations is not None and ns.iterations <= 0:
        ap.error("--iterations must be greater than zero")
    if ns.iterations is None and ns.duration is None:
        ns.iterations = 20000
    rng = random.Random(ns.seed)

    det = Detector(config_mod.load(""))
    codec_obj = codec.Codec(config_mod.DEFAULT_AUTH_KEY)
    blank = np.zeros((32, 32, 4), dtype=np.uint8)
    matching = np.full((32, 32, 4), (250, 100, 250, 255), dtype=np.uint8)

    def exercise(i):
        packet = codec_obj.click()
        if not codec.verify(packet, codec_obj.key, nonce=codec_obj.nonce)[3]:
            raise RuntimeError("generated report failed round-trip verification")
        present = i % 2 == 0
        if det.ratio_present(matching if present else blank) != (present, float(present)):
            raise RuntimeError("synthetic frame returned an unexpected detection result")
        if i % 100 == 0:
            zone = rng.randrange(1, 100)
            cleaned, _warnings = config_mod.validate({
                "color": [rng.randrange(256) for _ in range(3)],
                "zone": zone,
            })
            if cleaned["zone"] != zone:
                raise RuntimeError("valid config changed unexpectedly")

    tracemalloc.start()
    stage = "warm-up"
    completed = 0
    try:
        for i in range(128):
            exercise(i)
        gc.collect()
        baseline, _ = tracemalloc.get_traced_memory()
        tracemalloc.reset_peak()
        start = time.perf_counter()
        next_report = ns.report_every
        stage = "check"
        while True:
            exercise(completed)
            completed += 1
            elapsed = time.perf_counter() - start
            limit_met = ((ns.iterations is not None and completed >= ns.iterations) or
                         (ns.duration is not None and elapsed >= ns.duration))
            if limit_met or elapsed >= next_report:
                growth = _sample("final" if limit_met else "progress", completed, elapsed, baseline)
                if growth > ns.max_growth_kib:
                    raise RuntimeError(f"retained growth {growth:.1f} KiB exceeds "
                                       f"{ns.max_growth_kib:g} KiB limit")
                next_report = elapsed + ns.report_every
            if limit_met:
                print("RESULT: OK")
                return 0
    except KeyboardInterrupt:
        print(f"RESULT: INTERRUPTED after {completed} iterations", file=sys.stderr)
        return 130
    except Exception as error:
        print(f"RESULT: FAILED in {stage} after {completed} iterations: "
              f"{type(error).__name__}: {error}", file=sys.stderr)
        return 1
    finally:
        tracemalloc.stop()


if __name__ == "__main__":
    sys.exit(main())
