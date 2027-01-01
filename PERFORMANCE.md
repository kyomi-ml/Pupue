# Performance notes

## Silune Studio 1.0.1

The [GPU measurements](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-GPU-101.md) use synthetic images on a GeForce RTX 5060 Ti and integrated AMD Radeon. The test separates input pacing from end-to-end throughput including file finalization. A requested recording rate is not a measurement of game performance. On one Windows 11 PC, four 4-second 30 FPS WGC runs with a moving fixture delivered 113, 112, 111 and 115 fresh frames. All four files contained 120 frames. The middle two runs requested twice the polling rate. The third run missed three deadlines by over one frame. With the RTX 5060 Ti at 1080p60, two 10-second WGC tests yielded 372 and 366 fresh frames respectively. FFmpeg checked colours, movement, timestamps, seeks and audio in each file. Faster polling stays optional.

On the synthetic Direct2D desktop test, tab switching at 888 × 576 had a median render time of 1.83 ms and a 95th percentile of 2.24 ms. At 1776 × 1152, switching took 11.21 ms median and 13.79 ms at the 95th percentile. Dragging at that size reached 19.84 ms at the 95th percentile. On a separate Windows desktop, 269 WM_PAINT samples during interaction measured 7.36 ms median and 17.51 ms at the 95th percentile. These are draw timings, not guaranteed frame rates on physical displays.

Start at 1080p60, compare fresh and repeated frame counters on the same moving content, then check encode and output time. A 60 FPS frame has 16.7 ms, a 120 FPS frame has 8.3 ms and a 144 FPS frame has 6.9 ms. If the encoder is consistently late, reduce the rate or resolution. A static desktop may legitimately repeat frames. The media thread can temporarily request above-normal scheduling under sustained missed deadlines. The process and game priorities stay unchanged.

## Silune 6.0 desktop editor

## Native Rust desktop from 0.8.4

Use the [recording checks](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-TESTS.md) for recent memory and hardware measurements. To compare rendering changes on one machine, build the [native motion example](https://github.com/kyomi-ml/Silune/blob/master/desktop/README.md). Separate cold start, rapid reversals, dragging, playback and idle. During capture include the headless worker in memory totals. The historical results below apply to earlier versions only.

## 5.0.0 desktop editor

The Windows WebView2 test used 290 section and tab selections in 60 seconds at 888 × 576. On this host the p99 frame interval changed from 15.6 to 10.9 ms and the worst interval from 116.8 to 30.0 ms. The p95 time from a scripted click to the next animation frame increased from 16.6 to 17.7 ms. Each build was measured once. See [conditions and limits](docs/engineering/QA-5.0.0.md).

The webview requests CPU rasterization for this profile, leaving compositing available for transforms and opacity. The backdrop mesh is built once. The native clip region supplies the outside silhouette. Verify CPU, memory, frame pacing and power again on high-DPI screens and with a different WebView2 runtime.

Measurements below were made on a Windows 11 x64 development machine using the MSVC release build, one display and no live controller unless stated otherwise.

## 4.1.0 measurements

| Scenario | Result |
|---|---|
| Release exe | **19,188,224 bytes** (~18.3 MiB / 19.2 MB), single file |
| `dist` 4.1.0 MSI / ZIP | 8,253,690 B / 7,866,610 B (local unsigned build) |

## Reference numbers from 4.0.0 (same machine, historical)

| Scenario | Result |
|---|---|
| Cold `--version` / help | 13–29 ms across three runs (not a formal benchmark) |
| `--dry-run --seconds 1` (default profile, 75 FPS config) | 30 frames, ~30 FPS passive cadence, 0 errors |
| `--dry-run --seconds 2` (144 FPS config) | 60 frames, ~30 FPS passive, capture p50 ~3.9 ms / p95 ~7.8 ms / p99 ~8.4 ms |
| Normal 2 s armed run on a board (before final field hardening) | 203 frames, ~101 FPS effective, p50 frame gap ~7.4 ms, p95 ~14.6 ms |
| Firmware bundle (4.0 / firmware 7-era stage) | 27,846 B flash / 1,125 B static RAM (out of 28,672 / 2,560) |

## How to measure

Run the commands below from the Silune installation folder after closing the tray session. Use `pupue.exe` for local Cargo builds.

```powershell
.\Silune.exe --dry-run --seconds 10
.\Silune.exe --doctor --json
```

Silune 7.1.0 reports `frames`, `frames_per_s`, gap statistics, `capture_limited`, per-stage `measurements` and watchdog state in `PUPUE_CAPTURE`. Diagnostic reports use the same capture counters in `frame_health`. For a live controller check, see [Silune Lab → Pixel](docs/SILUNE-7.md#en). Compare the times for each removal separately. A PC reset timestamp records when Silune sent the reset. The first empty frame records when capture observed the change.

## Known budget notes

- Passive/dry-run capture runs at 30 Hz by design; armed capture uses the configured rate up to 240 FPS, with load relief (60/120 FPS) when reads are slow. `FramePacer` uses a 16-read history with hysteresis and start-time slots (no catch-up bursts).
- Silune 7.1.0 runs one GDI capture for the trigger and reuses a BGRA buffer. Compare runs with the same monitor, capture area, frame-rate setting and power mode.
- USB HID polling and board timing are hardware-limited; board-side click timing, TTL and counters are authoritative. Not measured: long soak, power modes, high-DPI multi-monitor capture, real v8 HID under load. Run `--hardware-lab`, `--mouse-bench board` and a 24 h soak before claiming figures.
