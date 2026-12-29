# Studio verification on Windows

## 0.8.1 selection and capture

On the Windows 11 rig below, an independent decoder verified the two selected bars of a four-colour Win32 fixture. The 156 × 88 PNG and 126 MP4 frames excluded both outer bars. A separate recording changed windows while paused, closed the old window, then resumed. All 123 frames contained one of the two expected colours, with a single cut at frame 31. Both runs reported zero missed deadlines. Counts vary with command timing.

The embedded Recording page accepts 144 FPS and rejects 241 FPS. The offline browser test covers source search, region, split audio, folder errors, shortcuts, start, pause and Lab in the same document. It checks layouts at four widths and uses simulated encoder events. On a disposable Windows runner the installed app test verifies one visible top-level window throughout Recording → Lab → Overview, a completed Lab movie and unchanged controller settings. Negative desktop origins, vertical offsets and oversized layouts have geometry tests. A generated 103 × 71 BGRA texture made a byte-exact trip between two physical D3D11 adapters with independent row pitches. This transfer test does not capture a desktop.

Pending physical checks include simultaneous displays, display removal during a recording, exclusive fullscreen games and actual DXGI display capture. No personal desktop, system audio or microphone was needed for these fixtures.

Run the reproduction commands below first. Set `$env:FFMPEG` to an independent FFmpeg executable. Use a new folder for each run.

```powershell
cargo test -p silune-studio --locked --lib transfer_only -- --ignored
cargo build -p silune-studio --locked --example host
$hostExe = './target/debug/examples/host.exe'
$app = './target/release/pupue.exe'
& $hostExe $app "$work/part.png" snapshot
& $hostExe $app "$work/part.mp4" crop
& $hostExe $app "$work/change.mp4" switch
python scripts/test_studio_crop.py "$work/part.png" "$work/part.mp4"
python scripts/test_studio_crop.py --switch "$work/change.mp4"
```

## 0.8.0 baseline

Windows 11 x64 build 26300. Hardware tests used the AMD Radeon integrated adapter and its Media Foundation H.264 transform. The display-connected RX 580 did not pass the hardware encoder probe. The successful run used the second adapter. The software path used the Windows H.264 Encoder MFT. No controller, desktop pixels, microphone, audible output or external streaming service was used for these tests.

| Test | Result |
| --- | --- |
| Reference video with frame IDs | 360 distinct frames at 1080p60 on hardware, 180 at 640×360p30 on CPU. All frame numbers matched in presentation order |
| Automatic audio split | The default mix and three stems decoded separately. Spectral tests found each expected impulse and rejected cross-track leakage. Maximum measured offset was 11.4 ms |
| Private Windows Graphics Capture fixture | A non-activating 320×180 test window moving over four colour bars scaled to 1920×1080 at 60 output frames per second. 1,025.032 seconds elapsed. 26,712 source updates, 61,500 encoded frames, zero deadlines late by more than one frame. Static content repeats between updates |
| Long recording decode | All 61,500 frames matched the bar colours. Motion and two seek points passed. The mix and both input tracks each decoded to 49,200,128 samples per channel with the test tones isolated at the beginning, midpoint and end. Maximum onset offset 11.38 ms |
| Long run resources | Single optimized development fixture process, media engine and test window. 892 samples after two minutes of warmup, approximately one per second. Private Bytes median 107.0 MiB, p95 107.3 MiB, peak 107.4 MiB. Working set p95 112.6 MiB. Handles fell from 1,278 to 1,266 |
| Process loopback | Captured only the silent fixture's PID twice. Each session returned 102 packets and 49,152 silent stereo frames. Pause, resume and teardown completed |
| Optimized application EXE | The pipe client started the real worker, recorded hardware video with process audio, paused, resumed and finalized. Closing the source ended capture and preserved a playable file. The child exited within the test deadline |
| Interface | Hidden Win32 buttons and names, repeated resizing, isolated settings persistence, offline editor in ten locales. The new panel currently has English and Russian copy |

These measurements cover the specified fixture. They do not measure unique 1080p game updates, combined tray and replay memory, protected or exclusive full-screen games, actual microphone capture, an hour of drift, or the Intel and NVIDIA paths. The first reference impulses include AAC startup latency. The Lab benchmark does not play audio.

### Reproduce from a Windows checkout

Use a fresh output directory. FFmpeg is an independent test decoder on the developer machine. The application uses Windows codecs.

```powershell
$work = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('silune-media-' + [guid]::NewGuid().ToString('N')))
cargo build --release --locked --bin pupue
./scripts/test_studio_exe.ps1 -Exe ./target/release/pupue.exe
cargo run --locked -p silune-studio --example window -- "$work/long.mp4" hw 1025
python scripts/test_studio_media.py "$work/long.mp4" --window --inputs 2 --duration 1025
cargo run --locked -p silune-studio --example application_audio
cargo run --locked -p silune-studio --example host -- ./target/release/pupue.exe "$work/paused.mp4" hardware
cargo run --locked -p silune-studio --example host -- ./target/release/pupue.exe "$work/closed.mp4" close
```

The window and host examples explicitly create and capture only their own generated window. Run in an interactive session. The hosted release workflow independently decodes the synthetic test generated by the installed EXE. The MSI checks use fresh, disposable hosted machines and preserve the original installer family.
