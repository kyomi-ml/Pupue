# Performance notes

## Silune 6.0 desktop editor

Open **Diagnostics** in the Windows app to measure frame intervals and the host process for three seconds. See [Silune Lab](docs/LAB.md) for what the counters include. The earlier measurements below apply to the named builds only.

## 5.0.0 desktop editor

The Windows WebView2 test used 290 section and tab selections in 60 seconds at 888 × 576. On this host the p99 frame interval changed from 15.6 to 10.9 ms and the worst interval from 116.8 to 30.0 ms. The p95 time from a scripted click to the next animation frame increased from 16.6 to 17.7 ms. Each build was measured once. See [conditions and limits](docs/engineering/QA-5.0.0.md).

The webview requests CPU rasterization for this profile, leaving compositing available for transforms and opacity. The backdrop mesh is built once. The native clip region supplies the outside silhouette. Verify CPU, memory, frame pacing and power again on high-DPI screens and with a different WebView2 runtime.


Measured on the development Windows 11 x64 machine with the MSVC release build (LTO, panic=abort), one display and no live controller. Numbers are observations, not guarantees; use `--dry-run --seconds N`, the per-stage `measurements` in JSON, and `--aim-bench` on your own profile.

## 4.1.0 measurements

| Scenario | Result |
|---|---|
| `--aim-bench --seconds 1 --json` (release exe; 256×256 FOV, 60 fps limit, no target on screen) | **57 frames (~56.98/s)**, capture+detect frame_ms p50 6.34 / p95 9.57 / p99 10.10, max 10.10, errors 0 |
| Aim preview BMP (256×256 FOV) | 520×256 side-by-side frame+mask BMP, 399,414 bytes |
| Release exe | **19,188,224 bytes** (~18.3 MiB / 19.2 MB), single file |
| `dist` 4.1.0 MSI / ZIP | 8,253,690 B / 7,866,610 B (local unsigned build) |

The `--aim-bench` number includes the GDI capture of the FOV and the real HSV/dilation/component detector; it is the right budget check before enabling aim in a game. It is not a GPU/desktop-duplication benchmark. `--aim-preview` is a single capture and does not measure throughput.

## Reference numbers from 4.0.0 (same machine, historical)

| Scenario | Result |
|---|---|
| Cold `--version` / help | 13–29 ms across three runs (not a formal benchmark) |
| `--dry-run --seconds 1` (default profile, 75 FPS config) | 30 frames, ~30 FPS passive cadence, 0 errors |
| `--dry-run --seconds 2` (144 FPS config) | 60 frames, ~30 FPS passive, capture p50 ~3.9 ms / p95 ~7.8 ms / p99 ~8.4 ms |
| Normal 2 s armed run on a board (before final field hardening) | 203 frames, ~101 FPS effective, p50 frame gap ~7.4 ms, p95 ~14.6 ms |
| Firmware bundle (4.0 / firmware 7-era stage) | 27,846 B flash / 1,125 B static RAM (out of 28,672 / 2,560) |

## How to measure

Run these commands from the installed Silune 6.0 directory. Earlier packages and unpackaged Cargo builds use `pupue.exe`.

```powershell
.\Silune.exe --aim-bench --seconds 5 --json
.\Silune.exe --aim-preview report\aim-preview.bmp
.\Silune.exe --dry-run --seconds 10
.\Silune.exe --doctor --json
```

`PUPUE_CAPTURE` includes `frames`, `frames_per_s`, gap stats, `capture_limited`, per-stage `measurements` and an `aim` object (`frames`, `targets`, `moves_sent`, `saturated`, `enabled`, `motion_armed`, `has_target`, `last_error`). Runtime reports embed the same real `frame_health` plus `aim`; since 4.1 they are no longer hard-coded zeros. Treat short-run 30 FPS in `--dry-run` as the expected passive cadence, not a regression.

## Known budget notes

- Passive/dry-run capture runs at 30 Hz by design; armed capture uses the configured rate up to 240 FPS, with load relief (60/120 FPS) when reads are slow. `FramePacer` uses a 16-read history with hysteresis and start-time slots (no catch-up bursts).
- `runner` reuses its BGRA buffer and avoids per-frame heap allocation in MAC/padding. **Aim still owns a second GDI capture and allocates mask/dilation/component buffers per captured aim frame**; the two captures are not yet unified. This is the main remaining performance follow-up, especially at 512–1024 px FOV / high FPS.
- Aim host step is capped at ±512 counts per axis; `saturated_ticks` reports limit hits. High `aim_speed`/large FOV can hit this, so wall-clock responsiveness is not equivalent to raw target distance.
- USB HID polling and board timing are hardware-limited; board-side click timing, TTL and counters are authoritative. Not measured: long soak, power modes, high-DPI multi-monitor capture, real v8 HID under load. Run `--hardware-lab`, `--mouse-bench board` and a 24 h soak before claiming figures.
