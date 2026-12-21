"""Deterministic fuzz/property smoke tests (no external fuzz framework).

These are intentionally bounded: a few thousand random inputs on the parsers and
the config validator run in well under a second, yet catch the classic
"malformed board frame / hand-edited JSON crashes the app" regressions.
"""

import random

import numpy as np

from core import codec
from core import config as config_mod


def run(h):
    rng = random.Random(0xC0FFEE)
    h.section("fuzz: protocol parsers")

    parsers = (
        ("parse_pong", lambda b: codec.parse_pong(b, 0x5EED1234)),
        ("parse_stats_frame", codec.parse_stats_frame),
        ("parse_selftest_frame", codec.parse_selftest_frame),
        ("parse_diag_frame", codec.parse_diag_frame),
    )
    failures = 0
    for _ in range(2500):
        size = rng.randrange(0, 81)
        blob = bytes(rng.randrange(256) for _ in range(size))
        for _name, fn in parsers:
            try:
                fn(blob)
            except Exception:
                failures += 1
    h.eq("protocol parsers survive 10000 random frames", failures, 0)

    h.section("fuzz: frame verifier")
    bad = 0
    for _ in range(1500):
        blob = bytes(rng.randrange(256) for _ in range(64))
        try:
            codec.verify(blob, rng.randrange(1 << 32),
                         nonce=bytes(rng.randrange(256) for _ in range(4)))
        except Exception:
            bad += 1
    h.eq("verify() never raises on random frames", bad, 0)

    h.section("fuzz: config validator")
    keys = list(config_mod.DEFAULTS)
    weird = (None, True, False, -1, 10 ** 20, "", "??", [], [1], [1, 2],
             [1, 2, 3], {"a": 1}, 3.14)
    errors = 0
    for _ in range(400):
        data = {key: rng.choice(weird) for key in rng.sample(keys, 12)}
        try:
            cleaned, warnings = config_mod.validate(data)
            assert isinstance(cleaned, dict)
            assert isinstance(warnings, list)
        except Exception:
            errors += 1
    h.eq("validate() never raises on malformed values", errors, 0)

    h.section("fuzz: detector on random frames")
    cfg = config_mod.load("")
    from core.detect import Detector
    det = Detector(cfg)
    errors = 0
    for _ in range(200):
        frame = np.random.default_rng(rng.randrange(1 << 30)).integers(
            0, 256, size=(rng.randrange(1, 8), rng.randrange(1, 8), 4),
            dtype=np.uint8)
        try:
            present, ratio = det.ratio_present(frame)
            assert 0.0 <= ratio <= 1.0
        except Exception:
            errors += 1
    h.eq("detector handles random small frames", errors, 0)
