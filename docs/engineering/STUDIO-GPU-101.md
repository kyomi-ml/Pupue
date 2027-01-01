# Silune Studio 1.0.1 hardware recording checks

The **NVIDIA GeForce RTX 5060 Ti** (driver 621.47) passed all 12 combinations in the final run. **AMD Radeon(TM) Graphics** passed 9 of 12. Windows did not expose a usable AV1 hardware encoder on this AMD adapter. FFmpeg decoded all 2,268 frames in 21 successful samples in order. An earlier configuration with a Radeon RX 580 Series failed the Studio hardware probe for every profile. That result describes the tested Windows path, not the specifications of the card.

These are one-second synthetic runs. They establish codec operation on the tested adapters. They do not measure sustained 144 FPS during gameplay or compare Silune with other recorders. No Intel GPU or physical HDR panel was tested.

## Reproduce the matrix

Use the repository root on Windows x64, a Rust toolchain compatible with the workspace, Python 3.10+ and a local FFmpeg with `extractplanes` and `-fps_mode` on PATH. An absolute path in the `FFMPEG` environment variable also works. Use a new output directory for each run.

```powershell
cargo test --locked -p silune-studio --example bench101
cargo build --locked --release -p silune-studio --example bench101
python scripts/bench_studio_101.py target/bench101-run --seconds 1 --kbps 20000 --timeout 20
```

The [driver](../../scripts/bench_studio_101.py) starts a separate hidden [Rust fixture](../../studio/examples/bench101.rs) for each adapter, codec and frame rate. Each invocation pins the selected adapter and checks its actual identity. The fixture uses Studio's normal startup encode/decode probe. Hardware substitution and software fallback are disabled. The driver records failures and timeouts in `report.json`, with successful MP4 files alongside it. If a recording child times out, the driver skips further rates for that adapter and codec.

For a shorter selection, run `target/release/examples/bench101.exe cards` to see the current order, then pass `--adapter 1 --codecs hardware hevc --fps 60 120` to the driver. Index 1 is specific to the example machine. The codec names `hardware`, `hevc`, `hevc-hdr` and `av1` select H.264 Main, HEVC Main, HEVC Main 10 and AV1 Main respectively. The default duration is two seconds per phase, configurable from one to ten.

## Local results

Windows x64 build 26300, rustc 1.97.1, release profile, FFmpeg 9.0.2. The matrix used one trial per combination, one second per phase at 1920 × 1080, a requested 20,000 kbit/s and a 20-second timeout. The MP4 column is the actual file size in megabits divided by its duration in seconds. The short clips include initial keyframes and container overhead. Their achieved rates differ substantially, so the quality scores do not rank codecs at equal output size.

| Adapter | H.264 | HEVC | HEVC Main 10 | AV1 |
| --- | --- | --- | --- | --- |
| NVIDIA GeForce RTX 5060 Ti | Passed 60/120/144 | Passed 60/120/144 | Passed 60/120/144 | Passed 60/120/144 |
| AMD Radeon(TM) Graphics | Passed 60/120/144 | Passed 60/120/144 | Passed 60/120/144 | Encoder unavailable at 60/120/144 |

### NVIDIA GeForce RTX 5060 Ti

| Codec | Target FPS | Baseline FPS | Recording FPS | Baseline 1% low | Recording 1% low | Burst FPS | Drain ms | MP4 Mbit/s | PSNR Y dB | SSIM Y |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| H.264 | 60 | 59.99 | 59.98 | 58.22 | 58.53 | 147.0 | 85 | 17.07 | 42.52 | 0.98786 |
| H.264 | 120 | 119.95 | 119.99 | 114.42 | 113.76 | 164.5 | 89 | 18.90 | 42.66 | 0.98865 |
| H.264 | 144 | 143.98 | 143.97 | 133.28 | 137.37 | 150.5 | 87 | 19.36 | 42.79 | 0.98907 |
| HEVC | 60 | 59.98 | 59.98 | 58.56 | 58.41 | 51.6 | 197 | 15.55 | 43.63 | 0.99167 |
| HEVC | 120 | 120.00 | 119.96 | 114.38 | 111.08 | 139.2 | 70 | 16.66 | 42.82 | 0.99057 |
| HEVC | 144 | 143.94 | 143.94 | 137.29 | 135.29 | 147.5 | 154 | 17.08 | 42.44 | 0.99014 |
| HEVC Main 10 | 60 | 59.97 | 59.98 | 58.50 | 57.97 | 154.2 | 119 | 14.26 | 43.84 | 0.99202 |
| HEVC Main 10 | 120 | 119.98 | 119.95 | 80.52 | 113.19 | 169.9 | 93 | 15.33 | 42.93 | 0.99086 |
| HEVC Main 10 | 144 | 143.96 | 143.98 | 137.88 | 97.41 | 167.8 | 107 | 15.12 | 42.52 | 0.99040 |
| AV1 | 60 | 59.97 | 59.97 | 58.30 | 58.38 | 156.8 | 258 | 17.54 | 44.83 | 0.99373 |
| AV1 | 120 | 119.97 | 120.00 | 115.30 | 111.52 | 174.7 | 212 | 17.92 | 42.95 | 0.99066 |
| AV1 | 144 | 143.94 | 143.98 | 134.30 | 117.07 | 187.0 | 292 | 18.17 | 42.68 | 0.99039 |

Windows initially rejected conversion from full-range BT.2020 PQ RGB10 to studio-range P010 in the D3D11 video processor, after activating the NVIDIA HEVC transform. Silune now checks the exact conversion before choosing that processor. If the driver does not advertise it, two pixel shader passes write the Y and UV planes of [P010](https://learn.microsoft.com/en-us/windows/win32/api/dxgiformat/ne-dxgiformat-dxgi_format) directly on the GPU. The fallback keeps the PQ transfer function and uses BT.2020 coefficients. A separate GPU readback test verified the upper ten bits, both chroma channels, six reference colours, a crop with an odd origin, and black letterbox bars on NVIDIA and AMD. The startup probe tests the conversion before allowing HDR. The throughput phase feeds the encoder precomputed P010 and does not measure live HDR conversion.

A separate Windows Graphics Capture test used the NVIDIA H.264 transform with a synthetic 320 × 180 moving window, scaled to 1080p60. Two ten-second files decoded with FFmpeg. The independent test checked the colour bars, motion, two seek positions and three audio tracks. They contained 600 frames each, with 372 and 366 fresh frames at normal and faster polling respectively. Neither missed a deadline by more than one frame. A source may deliver fewer unique frames than the output timeline.

The rebuilt release worker independently recorded six-second 1080p144 synthetic samples with all four NVIDIA encoders and a six-second 1080p60 HEVC Main 10 sample on AMD. FFmpeg verified 864 unique frames per NVIDIA file, 360 frames for AMD, monotonically increasing timestamps, four isolated audio tracks and a maximum impulse onset error of 11.38 ms. This worker test is unpaced and checks media correctness.

### AMD Radeon(TM) Graphics

| Codec | Target FPS | Baseline FPS | Recording FPS | Baseline 1% low | Recording 1% low | Burst FPS | Drain ms | MP4 Mbit/s | PSNR Y dB | SSIM Y |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| H.264 | 60 | 59.97 | 59.98 | 58.52 | 57.28 | 98.5 | 124 | 24.26 | 47.99 | 0.99668 |
| H.264 | 120 | 119.95 | 119.96 | 112.48 | 113.67 | 103.2 | 150 | 35.96 | 50.39 | 0.99820 |
| H.264 | 144 | 143.93 | 143.94 | 134.91 | 136.03 | 102.8 | 432 | 37.64 | 51.33 | 0.99856 |
| HEVC | 60 | 60.00 | 59.97 | 58.54 | 58.47 | 110.8 | 136 | 23.10 | 45.43 | 0.99463 |
| HEVC | 120 | 119.96 | 119.99 | 114.73 | 109.98 | 110.8 | 140 | 25.56 | 41.83 | 0.98890 |
| HEVC | 144 | 143.98 | 143.95 | 135.38 | 111.54 | 106.2 | 125 | 25.43 | 41.69 | 0.98922 |
| HEVC Main 10 | 60 | 59.99 | 59.98 | 58.41 | 58.49 | 102.8 | 158 | 22.39 | 45.80 | 0.99519 |
| HEVC Main 10 | 120 | 119.94 | 119.97 | 113.57 | 113.51 | 102.1 | 302 | 26.15 | 42.31 | 0.99033 |
| HEVC Main 10 | 144 | 143.95 | 143.94 | 136.07 | 134.55 | 117.7 | 147 | 25.27 | 41.93 | 0.99003 |

### Repeat and interpret the test

The earlier RX 580 and integrated Radeon tests ran on a different configuration. On the integrated GPU that run independently decoded 972 frames. The unpaced runs including file finalization at a target of 144 FPS measured 116–121 FPS. A second decode reproduced its frame counts, order, PSNR and SSIM. The final matrix above includes background build activity, so timing fluctuations, especially the single HEVC 60 burst on NVIDIA, should be remeasured before tuning. No run in the final matrix timed out.

Use the adapter index reported by `bench101.exe cards`. The two-adapter test below expects both devices. All checks use generated frames, without opening personal sources or playing sound.

```powershell
cargo test --locked -p silune-studio --lib convert::p010_tests:: -- --ignored --test-threads=1
cargo build --locked --release --bin pupue --features desktop-only
python scripts/test_studio_media.py --worker target/release/pupue.exe --adapter 0 --encoder hevc_hdr --fps 144
```

## What the measurements cover

- **Baseline and recording** use a CPU-rendered moving pattern with gradients, detailed edges, parallax and a binary frame number. After eight warm-up uploads both phases submit the same NV12 or P010 frames to D3D11 and flush the immediate context. The baseline leaves the initialized encoder idle. The recording phase also submits to Studio's encoder and MP4 muxer. Each period includes the wait for the next frame. Flush submits commands without waiting for GPU completion, so this is a paced producer proxy. There is no swap chain, screen acquisition, camera or audio input.
- **1% low** is the reciprocal of the mean of the slowest 1% of producer periods, rounded up to a whole sample count. Each one-second result uses only one or two such samples. Small differences in either direction can reflect scheduling noise. Longer repeated trials are needed for conclusions about latency.
- **Drain** starts after the last paced period, including its wait, and ends when the encoder finishes and the MP4 is published. **Burst** uses a separate fresh pipeline to render, upload, encode, drain and publish as quickly as possible, without per-frame waits or explicit flushes. Setup time is excluded. The `startup_ms` field reports the first pipeline's setup only, which took 472–683 ms across the successful runs. Short burst rates include the cost of draining. Only the paced files receive independent decoding and quality scores.
- **Quality** comes from FFmpeg decoding every paced MP4 at its native luma depth. The scorer checks exact frame count and order, computes global Y-plane PSNR and averages SSIM over non-overlapping 8 × 8 windows with population moments. The peaks are 255 or 1023. P010 uses the same eight-bit pattern shifted into ten-bit code values. This checks code preservation through the Main 10 path. It does not evaluate HDR display brightness, tone mapping or chroma fidelity.

## External frame-time exports

Add one or more options such as `--external "Other recorder=run.csv"` or `--external "Baseline=baseline.json"`. A CSV must contain a column named `MsBetweenPresents`, `FrameTime` or `frame_ms` in milliseconds for a single process and comparable interval. JSON accepts an object with a `frame_ms` array. Use 100–500,000 finite, positive values up to 60,000 ms each in UTF-8 files up to 16 MiB. The driver imports the label, sample count and aggregate timing into the separate `external` list. It never launches a competing recorder.

Use identical hardware, game scene, settings, duration and timing source for a comparison. Game presentation times and the synthetic producer periods measure different workloads. The import was checked with synthetic CSV and JSON fixtures. No external recorder runs were provided or measured here.
