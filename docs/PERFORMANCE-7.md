# Editor timing on Windows

## Scope

The 6.0.0 and 7.0.0 candidate editors were tested in one offline headless Chrome 159.0.8154.113 process. The host ran Windows build 26300 on an AMD Ryzen 7 7800X3D. A new browser context loaded each editor at 1100 × 740 CSS pixels. Four runs at each emulated device pixel ratio of 1, 1.25 and 1.5 produced 12 runs per editor. The first version in each pair alternated between rounds. All runs, including the first load, contribute to the summary.

The 6.0.0 HTML came from the Git tag. The local 7.0.0 development bundle included the desktop-only navigation, Lab, the backup interface and the compact glass lens. Both versions received identical local images and synthetic profile data via an in-memory bridge. Browser setup, injection of the test fixture and decoding images can affect the opening timings. The development machine also ran other work during sampling.

## Results

Values are the median across runs with the minimum and maximum in parentheses. Each run contributes one value to each row.

| Measurement | 6.0.0 | 7.0.0 candidate |
| --- | ---: | ---: |
| First rAF after the overview appears in the DOM, ms | 242.50 (234.10–597.30) | 260.85 (244.60–295.70) |
| Second rAF, ms | 266.65 (255.40–620.80) | 285.00 (267.50–333.10) |
| First contentful paint, ms | 296.00 (268.00–660.00) | 310.00 (292.00–352.00) |
| P95 callback interval during reversals, ms | 7.00 (7.00–7.00) | 7.00 (7.00–7.10) |
| Longest callback interval per run, ms | 9.17 (7.10–14.00) | 13.90 (7.10–14.00) |
| Median pointerdown to next rAF, ms | 6.45 (6.10–7.20) | 6.55 (6.20–8.00) |
| P95 pointerdown to next rAF, ms | 20.00 (17.60–22.70) | 23.95 (19.70–31.00) |
| Renderer task time, wave moving, ms/s | 4.61 (2.42–7.63) | 4.60 (3.46–8.97) |
| Renderer task time, wave paused, ms/s | 0.28 (0.20–0.36) | 0.21 (0.18–0.32) |

Over all rapid reversals, 6.0.0 had 0 intervals above 33.3 ms out of 2317. The candidate had 0 out of 2318. P95 for a run with 12 inputs is its slowest input under the nearest-rank method. Individual outliers and the overlapping ranges limit conclusions about speed.

| Editor | DPR | First contentful paint, ms | P95 interval, ms | Median input to callback, ms |
| --- | ---: | ---: | ---: | ---: |
| 6.0.0 | 1 | 386.00 (268.00–660.00) | 7.00 (7.00–7.00) | 6.40 (6.10–6.50) |
| 7.0.0 candidate | 1 | 324.00 (308.00–332.00) | 7.00 (7.00–7.00) | 6.60 (6.40–7.20) |
| 6.0.0 | 1.25 | 296.00 (280.00–308.00) | 7.00 (7.00–7.00) | 7.00 (6.60–7.20) |
| 7.0.0 candidate | 1.25 | 310.00 (292.00–352.00) | 7.00 (7.00–7.00) | 6.55 (6.40–7.30) |
| 6.0.0 | 1.5 | 294.00 (276.00–356.00) | 7.00 (7.00–7.00) | 6.25 (6.10–6.70) |
| 7.0.0 candidate | 1.5 | 304.00 (300.00–344.00) | 7.00 (7.00–7.10) | 6.80 (6.20–8.00) |

## What was measured

- Opening timings start at document navigation. A DOM observer schedules two consecutive requestAnimationFrame callbacks after Overview mounts. The browser reports first contentful paint independently. Animation callbacks can precede the first visible paint.
- Twelve pointer clicks alternate between Overview and the first editor section with a 70 ms wait between clicks, so several reversals occur before the lens settles. The interval sample also includes 320 ms for settling. Each pointer delay starts at the trusted event timestamp and ends when the next animation callback executes.
- The Chrome DevTools Protocol TaskDuration counter estimates renderer task time during a one-second idle sample after a 380 ms settling period on Overview. The second sample follows a pause via the app's own background-wave switch. The test verifies active and paused animation states. These counters exclude separate compositor and GPU work.
- The numbers describe this browser workload. Native executable startup, device latency, physical display refresh rates, Windows scale changes and WebView2 timings at 60/120/144 Hz require separate measurements. No display preferences were changed for this test.

## Reproduction

Use a separate checkout of the [archived desktop toolchain](https://github.com/kyomi-ml/Silune/tree/v0.8.3). Run from that repository root with Node.js, installed frontend dependencies, the local `v0.6.0` archive tag for build 6.0.0, Chrome and Playwright. Follow the [frontend setup](https://github.com/kyomi-ml/Silune/blob/v0.8.3/frontend/README.md) to set SILUNE_PLAYWRIGHT and SILUNE_CHROME when using external installations.

```powershell
$env:SILUNE_TEST_SCHEMA = Join-Path $env:TEMP 'silune-fixture.json'
cargo test --locked --lib export_ui_fixture -- --ignored
node frontend/build.mjs
node frontend/compare-performance.mjs $env:SILUNE_TEST_SCHEMA 4
```

The first JSON line identifies the test environment. Each subsequent line is one run. The test serves local HTML through Playwright routing with the browser offline. It does not open a controller or write a profile.

For a separate in-app check, open **Diagnostics → Interface performance → Measure**. Switch sections and press keys for three seconds, keeping the window visible. Return to Diagnostics to see each of the first two opening callbacks, input count, P95 and maximum input-to-callback delay, frame intervals and available process counters. Only trusted pointer presses and initial key presses contribute timing samples. The test keeps at most 512 input timestamps in memory and records no keys, coordinates or text. Switching away from the window cancels the sample.
