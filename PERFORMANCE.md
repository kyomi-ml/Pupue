# Performance notes (4.0.0, reference machine)

Measured on the development Windows 11 x64 machine with MSVC release build (LTO, panic=abort), a Rival 3/Host Shield Pupue board and one display. Numbers are observations, not guarantees; use `--dry-run --seconds N` and the per-stage `measurements` in the report/JSON for your setup.

| Scenario | Result |
|---|---|
| Cold `--version` / help | 13–29 ms across three runs on the reference machine (not a formal benchmark) |
| `--dry-run --seconds 1` (default profile, 75 FPS config) | 30 frames, ~30 FPS passive cadence, 0 errors |
| `--dry-run --seconds 2` with 144 FPS config | 60 frames, ~30 FPS passive, capture p50 ~3.9 ms / p95 ~7.8 ms / p99 ~8.4 ms |
| Normal 2 s armed run on the board (before final field hardening) | 203 frames, ~101 FPS effective, p50 frame gap ~7.4 ms, p95 ~14.6 ms |
| Firmware bundle | 27,846 B flash / 1,125 B static RAM (out of 28,672 / 2,560) |
| Release exe | 17,459,200 bytes — ≈17.5 MB / 16.7 MiB, single file |

## How to measure

```powershell
.\pupue.exe --dry-run --seconds 10
.\pupue.exe --doctor --json
```

The `PUPUE_CAPTURE` JSON includes `frames`, `frames_per_s`, `gap_p50_ms`, `gap_p95_ms`, `gap_p99_ms`, `capture_limited`, and a per-stage `measurements` object (capture/detect/frame_gap). Runtime reports include a comparable snapshot. Treat short-run 30 FPS as expected passive cadence, not a performance regression.

## Known budget notes

- Passive/dry-run captures at 30 Hz by design; armed capture uses the configured rate up to 240 FPS, with load relief (60/120 FPS) when capture takes too long.
- FramePacer uses 16-read history with hysteresis; capture is start-time based, no catch-up bursts.
- `runner` reuses a BGRA buffer and avoids per-frame heap allocation in MAC/padding.
- USB HID polling and board timing are hardware-limited; board-side click timing, TTL and counters are authoritative.
- Not measured: long soak, Low/High power modes, high-DPI multi-monitor capture, private-HID under load. Run `--hardware-lab`/`--mouse-bench board`/a 24 h soak before claiming figures.
