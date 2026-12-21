"""Check which synthetic colour pulses are observable at fixed sampling rates."""

import numpy as np

from core.detect import Detector


_TICKS_PER_SECOND = 12_000
_TEAL = (19, 151, 133)


def _observed_phases(detector, blank, visible, samples_per_second, pulse_ms):
    # Integer ticks make both periods and pulse boundaries exact.
    interval = _TICKS_PER_SECOND // samples_per_second
    duration = pulse_ms * (_TICKS_PER_SECOND // 1000)
    samples = range(0, 3 * interval + duration, interval)
    observed = 0
    for onset in range(interval, 2 * interval):
        frames = (visible if onset <= tick < onset + duration else blank for tick in samples)
        if any(detector.ratio_present(frame)[0] for frame in frames):
            observed += 1
    return observed, interval


def run(h):
    h.section("passive cadence: ideal sample clock, synthetic frames")
    detector = Detector({"color": _TEAL, "color_tolerance": 1})
    blank = np.zeros((5, 5, 4), dtype=np.uint8)
    blank[..., 3] = 255
    pulse = blank.copy()
    pulse[2, 2, :3] = _TEAL[::-1]
    h.eq("a blank frame reports no colour", detector.ratio_present(blank), (False, 0.0))
    h.eq("one pixel in a sampled pulse is recognised", detector.ratio_present(pulse), (True, 1 / 25))
    for rate, duration, observed, total in (
            (60, 5, 60, 200), (120, 5, 60, 100),
            (60, 12, 144, 200), (120, 12, 100, 100),
            (60, 20, 200, 200), (120, 20, 100, 100)):
        h.eq(f"{duration} ms synthetic pulse at {rate} Hz is observed in {observed}/{total} phases",
             _observed_phases(detector, blank, pulse, rate, duration), (observed, total))
