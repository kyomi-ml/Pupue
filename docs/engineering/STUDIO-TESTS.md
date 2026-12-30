# Studio verification on Windows

## 0.8.6 timeline and session timing

The editor fixtures generate their own MP4 and PCM on Windows. Run the tests from the repository root in an isolated profile.

```powershell
cargo test --locked -p silune-studio --lib library::editor:: -- --include-ignored --test-threads=1
cargo test --locked -p silune-desktop --lib
cargo test --locked -p pupue --lib runner::latency_tests -- --nocapture --test-threads=1
```

| Check | Local result |
| --- | --- |
| Trim 500–2500 ms from a three-second 30 fps reference | Decoding the export recovered exactly frames 15 through 74. Reader timestamps rounded by one 100 ns tick are accepted. |
| Mix and source order | The Windows reader enumerated the fixture's audio in reverse order. Selecting a single track by MP4 order retained the correct pulse. Independent PCM inspection found the expected 600 Hz signal in the second isolated input. |
| Portrait and landscape | Both outputs decoded to completion with FFmpeg. The portrait variant exercised a transition, a speed change and text. |
| Catalog and recovery | The tests reopened an edit, refused a stale write, recovered a damaged current revision, canceled a render, rejected an occupied output path and indexed a finished export. |
| Host timing | A private GDI bitmap and an in-memory controller simulated a button held before each appearance. In a 45-minute virtual session all 2,700 onsets were sent on their detection tick. No screen, microphone, physical button or device was used. |

A 1,210 ms delay inserted between capture and the handler used to pass a stale match to the link. The regression tests reject old samples on cold start, after 40 minutes and after restarting the host session with the same simulated board. The status now distinguishes a host watchdog trip from a missing reply. The time from capture start to writing a new match excludes the delay until a real click. These checks do not establish the cause of an intermittent slowdown on hardware.

To measure wall time separately, run the following test. It takes 45 minutes and does not send physical input.

```powershell
cargo test --locked -p pupue --lib runner::latency_tests::realtime_extended_capture -- --ignored --nocapture
```

## 0.8.5 app rules and optional highlights

The Windows fixture launches its own silent, non-activating 320 × 180 window in two different processes. It exercises real process identity checks, file persistence, Windows Graphics Capture, the packaged worker protocol, software H.264 at 640 × 360 and 30 fps, SSD replay and final MP4 publication. The test substitutes the foreground choice so the user can keep working. No user window, microphone or game was recorded.

| Scenario | Observed on Windows |
| --- | --- |
| First process, manual stop, keep foreground for another 2.1 s | 66 frames, zero missed, one recording, two markers, one clip, no restart |
| New instance of the same executable, simulated focus loss for two seconds | 137 frames, zero missed, one recording, two markers, one clip |
| Profile and files | Manual settings matched byte for byte after both runs. FFmpeg decoded all four outputs with errors treated as failures. |
| Missing camera during test-window capture | 122 frames, zero missed, playable MP4, camera unavailable in final stats |
| Camera and directional key rendering | D3D11 test sampled active and untouched areas. Media Foundation converter read a silent synthetic movie. No physical video device was available. |
| CS2 counter and loopback transport | Three expected counter increases from nine synthetic snapshots, three detections, zero duplicates and zero missed increases. Three authenticated local HTTP requests including a retry produced one signal. Spectator and stale samples were rejected. |
| Speech | Invalid phrase lengths and the session permission gate were tested. No compatible local recognizer was found on the test PC. No microphone was opened. |

For a repeatable Windows check, run the following from the repository root in PowerShell. Use a new private folder. The small test window remains behind other applications. The test process owns its source and drops its profile after success unless `SILUNE_KEEP_FIXTURE_OUTPUT` is set.

```powershell
cargo build --locked -p silune-studio --example host
cargo build --locked -p pupue --bin pupue
$env:SILUNE_RULE_FIXTURE = Join-Path (Resolve-Path target) ('rule-qa-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $env:SILUNE_RULE_FIXTURE | Out-Null
Copy-Item target/debug/pupue.exe (Join-Path $env:SILUNE_RULE_FIXTURE Silune.exe)
Copy-Item target/debug/examples/host.exe (Join-Path $env:SILUNE_RULE_FIXTURE fixture.exe)
cargo test --locked -p silune-studio --lib two_recordings_survive -- --ignored --nocapture
```

Open evidence gaps include a live CS2 match, physical camera and speech input, exclusive fullscreen games and vendor-specific testing on NVIDIA and Intel. The foreground injection does not test desktop activation itself.

## 0.8.4 recording overview, library and adapters

The normal launcher opens the recorder without starting a device session. The controller requires two saved choices, visibility and launch. The gesture tests count ten separate activations, reset on interruption and check both time limits. Tests cover the threshold, unlock, saved choices, restart and removal in addition to catalog and layout checks for ten languages. The restricted profile test checks the original file bytes, read-only navigation and refusal of device commands. The Windows package test starts the regular entry point on a disposable runner with a malformed controller file, exercises shortcuts, creates a Lab movie, opens the result in Clips and compares the controller file digest. The upgrade fixture separately tests access to a previously saved draft.

The catalog test inserted 10,000 synthetic rows in 6.74 s. The first page, last page and search together took 15.83 ms. A page response was 6,629 bytes. This measures SQLite queries, excluding disk discovery and decoding. The UI requests 24 rows at a time and at most one visible thumbnail at a time. Native tests cover ten languages and four size and scale combinations. The player consumes an explicitly leased IStream. Closing the sheet before a delayed response revokes the grant. The playback smoke test uses a real MP4 created with the Lab fixture.

A real WGC test on a silent, non-activating fixture compared a 156 × 88 PNG with the inline JPEG. FFmpeg checked the colour bars near both edges of the selected region. The source preview was 1,229 bytes. One local MP4 yielded a 256 × 144 JPEG poster. The worker's silent six-second reference decoded to 180 unique frames, four stereo AAC tracks and at most 11.38 ms onset error. A separate RAM, disk and hardware replay test completed twenty pending clips in each configuration.

| Windows 11 hardware | Driver | Local H.264 sample |
| --- | --- | --- |
| AMD Radeon(TM) Graphics, 1002:164e | 32.0.21042.62 | 1080p60 and 720p30 passed, including full decode and four AAC tracks |
| AMD Radeon RX 580 Series, 1002:67df | 31.0.21927.6001 | Encoder timed out at both sizes. An independent FFmpeg AMF attempt could not create the AVC encoder on that adapter. |
| NVIDIA and Intel | No physical adapter of these brands on this host | Selection is covered with fixtures. Hardware validation is open. |

Run these commands from the workspace root with `FFMPEG` pointing to an FFmpeg executable. Use a fresh directory per run. Change the required vendor to NVIDIA on a machine with NVIDIA hardware.

```powershell
cargo test --locked -p silune-studio --lib library:: -- --nocapture
cargo test --locked -p pupue --lib unreadable_controller
$gpu = Join-Path $env:TEMP ("gpu-silune-" + [guid]::NewGuid().ToString("N"))
cargo run --locked -p silune-studio --example gpu_matrix -- $gpu 1080
python -X utf8 scripts/test_studio_gpu.py $gpu --require AMD
```

The 0.8.4 native host opened on an isolated Windows desktop with no browser library or child process. The menu used about 22–25 MiB of private committed memory in the early launch samples. This is a startup observation for the main process. It excludes later recording, playback, GPU allocation and system caches. The runner exercises activation of hidden settings, masks and placement after moving or removing a monitor. Local tests exclude two host input-indicator overlays by their exact Windows class. The hosted check rejects any second visible top-level window for this PID.

The [desktop guide](../../desktop/README.md) describes the reproducible Direct2D workload. A local development build at 888 × 576 drew 180 rapid reversals with a 16.58 ms p95 before caching the procedural surface and 6.46 ms p95 immediately after. The number of reversals over 16.67 ms dropped from eight to zero. This compares two stages during development. The first draw still includes initialization. These are CPU-side layout and rendering times with simulated input and no window manager or physical monitor in the timing loop.

## 0.8.3 mixer and main window

The mixer fixture sends five synthetic frequencies through four inputs for six seconds, with a different signal on each side of the game channel. It never uses speakers, a microphone, another application or a keyboard. The game receives an automatic stem despite the first bus being reserved for the chat. The chat is excluded from playback. A virtual key opens a mono microphone at 1 s with 250 ms delay and releases at 3 s. A half-volume effects input feeds two buses and is muted at 2 s. The independent FFmpeg check decoded 180 sequential video frames and all six stereo AAC streams. It checked the frequencies in both channels at ten points per track, including the absence of chat in the mix and of delayed microphone audio after release.

```powershell
$mix = Join-Path $env:TEMP ("mix-" + [guid]::NewGuid().ToString("N") + ".mp4")
cargo run --locked -p silune-studio --example mixer -- $mix
python -X utf8 scripts/test_studio_mixer.py $mix
cargo test --locked -p silune-studio --lib enumerate_without_starting_capture -- --ignored
```

Local endpoint discovery on Windows 11 listed one input, two outputs and three application sessions. No microphone or headphone stream was opened. Live listening, removal of an active physical endpoint and real multi-application isolation remain separate hardware checks.

The compact layout at 888 × 576 and the expanded layout at 1330 × 875 have measured geometry tests for the rail, toolbar, search, first section, banner and bottom controls. The 12 px window buttons respond to proximity without moving their 20 px hit boxes. Separate tests exercised reduced motion, fallback without WebGL2 and loss and restoration of the context. On headless Chromium 159, the 1100 × 740 motion fixture at 150% scale had a 33.4 ms p95 frame interval with a multisampled background. After limiting the drawing surface to about 1.05 million pixels and smoothing only the strands, the repeat measured 16.8 ms during interaction and 16.7 ms after settling. A later run during compilation and site checks reached 33.3 ms p95 at 150% and 16.8 ms at 100%. These are browser observations under different system loads. They do not measure installed WebView2 memory, presentation to a display or 120 Hz operation.

## 0.8.2 instant replay

The test clock drives the Media Foundation encoders for 22 seconds with 400, 600 and 800 Hz pulses. At 18.5 s it requests twenty 15 s clips, then requests one at the end and immediately stops. Each burst produced twenty matching MP4 hashes and matching marker files within its run. A separate FFmpeg decode read the frame IDs and checked timing, mix and isolation in all four audio tracks. The 15.5 s clip started at the preceding IDR at 3.0 s. The last clip began at 7.0 s. The first burst contains two markers, the last clip three.

| Windows 11 output | Encoder | First burst, frame interval | Final clip |
| --- | --- | --- | --- |
| SSD and simultaneous session | CPU 360p30 | [90, 555) | [210, 660) |
| RAM only | CPU 360p30 | [90, 555) | [210, 660) |
| SSD only | AMD integrated 1080p60 | [180, 1110) | [420, 1320) |

Separate WGC tests used the actual worker from the local release build, a small non-activating window and only its silent audio process. Software replay in RAM produced two clips of 462 and 470 frames. Hardware recording and disk replay produced 1,056 frames plus clips of 920 and 936 frames. Both runs reported zero missed deadlines. All five outputs passed independent checks of colour bars, motion, seek, duration and silence. A separate unit test uses simulated timestamps to verify rotation, eviction and pinned data over 20 minutes.

Two additional 20-minute wall-clock runs wrote a full recording and two overlapping 20-minute clips each on the SSD. All six MP4 files decoded from start to finish (325,153 frames in total), including seeks, motion and silent process-only audio. The debug workers accepted 52.86 and 37.37 frames/s at a 60 fps target. Their p95 Private Bytes after 120 seconds were 96.1 and 95.4 MiB. These numbers exclude the desktop and GPU allocations. Do not treat them as a 60 fps guarantee. A separate 392.7-second instrumented run accepted 23,554 frames and missed nine deadlines. The small test window updates less often than the configured encode rate.

A local release build then ran the same 20-minute SSD exercise on the integrated AMD encoder at 1080p60. Over 1,202.816 s the worker accepted 72,153 frames (59.99 fps), reported 16 missed deadlines and received 43,949 source updates. Two overlapping clips contained 72,016 and 72,027 frames and a marker each. All 216,196 frames across the three files decoded successfully, with silent audio. After the first 120 s, the worker's p95 Private Bytes were 101.5 MiB and its p95 working set was 89.6 MiB. This excludes the UI process tree and GPU allocations. Repeated source frames do not represent unique updates.

Shortcut tests cover presses just below and exactly at the configured threshold, late release, key repeat, never starting a momentary recording on release, failed preference writes and restoration after abandoned input capture. Browser fixtures assign the same chord to two clip lengths, edit a threshold and select recording until release. A separate disposable Windows test registers and releases one chord and posts a notification only to its own thread. It does not exercise a physical keyboard.

Run in fresh folders with the decoder from the reproduction section.

```powershell
cargo run --locked -p silune-studio --example replay -- ./target/clip-ssd ssd sw
python scripts/test_studio_replay.py ./target/clip-ssd
cargo run --locked -p silune-studio --example replay -- ./target/clip-ram ram sw only
python scripts/test_studio_replay.py ./target/clip-ram
cargo run --locked -p silune-studio --example replay -- ./target/clip-gpu ssd hw only
python scripts/test_studio_replay.py ./target/clip-gpu --fps 60
cargo build -p silune-studio --locked --example host
./target/debug/examples/host.exe ./target/release/pupue.exe ./target/ram.mp4 replay
./target/debug/examples/host.exe ./target/release/pupue.exe ./target/combined.mp4 combined
./target/debug/examples/host.exe ./target/release/pupue.exe ./target/long-window.mp4 combined 1200
# Supply the accepted frame count printed for each file.
python scripts/test_studio_window.py ./target/long-window.mp4 $acceptedFrames --silent
```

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
