# Studio verification on Windows

## 1.0.2 recording controls

The local Windows x64 release binary encoded a six-second synthetic sequence using the worker in `scripts/test_studio_media.py`. Each MP4 decoded in presentation order. All four audio tracks contained the expected isolated impulses. Maximum onset error was 11.38 ms across the seven hardware checks.

| Adapter | 1920 × 1080 formats | Requested rate | Unique frames per file |
| --- | --- | --- | --- |
| NVIDIA GeForce RTX 5060 Ti | H.264, HEVC, HEVC Main 10, AV1 | 144 FPS | 864 |
| AMD Radeon(TM) Graphics | H.264, HEVC, HEVC Main 10 | 60 FPS | 360 |

The CPU control sample had 180 unique frames at 640 × 360 and 30 FPS. The decoder also rejected a deliberately delayed video track. The tests used generated frames. They do not measure sustained game capture, actual HDR display output or capture latency. Intel hardware and AMD AV1 were not exercised in this run.

The desktop tests exercise the three visible tabs, accessible names, search, source and quality controls, paused recording, saving replays and editing shortcuts without overwriting hidden scene assignments. See the [1.0.2 guide](../STUDIO-1.0.2.md#en).

<a id="candidate-101"></a>
## 1.0.1 verification

These measurements describe the local Windows x64 test build. The tagged installer has separate checks for clean installation, upgrades, restoration and removal. See [the 1.0.1 guide](../STUDIO-1.0.1.md) and [the GPU matrix and reproduction commands](STUDIO-GPU-101.md).

| Area | Evidence | Limits |
| --- | --- | --- |
| WGC | Four 4-second software encoding runs at 30 FPS delivered 113, 112, 111 and 115 fresh frames in normal, faster, faster, normal order. Each file contained 120 frames. The third run missed 3 deadlines by over one frame. Two NVIDIA 1080p60 runs delivered 372 and 366 fresh frames over 10 seconds. FFmpeg validated colour, motion, timestamps, seeking and audio in all six files. | Almost completely off-screen windows delivered black frames even when counters advanced. Only tests behind a foreground window inside the desktop bounds count here. No physical border-consent or monitor hotplug test. |
| App rules | Two WGC recordings of the dedicated nonactivating test process across a restart. 63 and 135 frames, zero missed, two markers and one clip per run. Manual stop suppressed a repeat. | The fixture supplies the matching window to the rule engine. No game or store account required. |
| Source privacy | Tests cover an absent crop field, changed display identity during open, changed geometry and snapshot IPC. Only an unambiguous saved display at its original dimensions may restore. | Synthetic identity and geometry changes. Test WGC consent per installed OS. |
| Audio | Regression tests cover silence, delayed blocks after mute, retries, identity checks and duplicates. A separate Windows test restarted a hidden test process, accepted a matching replacement and rejected stale and ambiguous matches. | No microphone, personal audio or physical unplugging in these checks. |
| Export | Software H.264 with 58 reordered frames in 90 frames. Windows decoded 90 timestamps starting at zero. FFmpeg checked frame markers and ten seeks in MP4 and MKV, including frames 59–61 and 89. Four AAC streams matched after M4A extraction. | Generated 1280 × 720 media. A 1 MB cap produced 168,521 bytes in Fast and 91,490 in Quality on this input. File size varies with content. No real clipboard was overwritten. |
| Hardware | NVIDIA RTX 5060 Ti passed 12 of 12 and AMD Radeon(TM) Graphics passed 9 of 12. FFmpeg decoded 2,268 synthetic frames. A D3D11 test transferred generated pixels between the two adapters. Both passed P010 shader readback. | AV1 was unavailable on the integrated AMD adapter. A previous RX 580 configuration failed the hardware test. No evidence for persistent 144 FPS in games, physical Intel encoders, HDR panels or high-refresh monitors. |
| Virtual camera | When the hosted system reaches the session start call, only Windows Server returning HRESULT 0x80070005 is an allowed exception in 1.0.1. A runner lacking session support may only exercise registration and COM activation. | Experimental. No camera registration on the development PC. Delivery to video calling apps remains unverified. |

### Application checks

- Rust 1.101.0 passed workspace formatting and Clippy with warnings denied. The local Rust 1.97.1 desktop-only run passed 634 checks across the selected libraries, binaries, examples and release manifest tests. The alternative feature configuration passed 642 in a separate run. These suites overlap. The hosted jobs also run the command-line integration tests.
- The local release EXE reported Silune 1.0.1 and Windows version 8.2.1. Independent decoding of the silent Lab fixture found 180 distinct video frames and four isolated tracks, with a maximum onset error of 11.38 ms. A deliberately delayed video was rejected.
- On a separate Windows desktop the EXE completed native navigation, recording, playback, portrait export, undo/redo, and draft recovery. The draft and preferences stayed byte-identical. The clip details buttons saved a 123,471-byte M4A and a 199,482-byte compact MP4 from the synthetic workflow. No Windows clipboard use was required.
- The rebuilt release worker also recorded four 6-second 1080p144 synthetic movies with explicit NVIDIA selection and one 1080p60 HEVC Main 10 movie on AMD. Each contained four independently verified audio tracks. The separate synthetic media suite passed 89 tests including GPU conversions, scene rendering and IPC.
- The process used 70 MiB of private memory at the start of the recording UI test. This is one snapshot and excludes subsequent media worker costs. The camera transport passed 60 synthetic 1280 × 720 samples locally without registration. This does not verify operating system delivery.

### Interpreting the results

Silune uses Media Foundation and the codecs installed for the selected adapter. A live probe encodes and decodes sample frames. B-frame reordering is probed for supported software H.264 exports. Realtime recording and streaming keep their low-latency path. The current MSI adds no direct vendor runtime. For the vendor-specific capability surfaces see [NVENC](https://docs.nvidia.com/video-technologies/video-codec-sdk/13.1/nvenc-video-encoder-api-prog-guide/index.html), [AMF](https://github.com/GPUOpen-LibrariesAndSDKs/AMF/blob/master/amf/public/samples/CPPSamples/CapabilityManager/CapabilityManager.cpp) and [oneVPL](https://intel.github.io/libvpl/v2.10/API_ref/VPL_func_vid_encode.html). These API descriptions do not establish support on a particular PC.

No controlled head-to-head game benchmark was performed against Crust, Medal, SteelSeries GG or NVIDIA App. Compare equivalent captures on the same adapter, game replay, display and driver. Match audio inputs, format, bitrate and output resolution. Report fresh and repeated frames, frame-time percentiles, memory and storage together. Separate time spent finalizing a file from steady-state encoding. See [performance notes](../../PERFORMANCE.md).

<a id="candidate-100"></a>
## 1.0.0 candidate

These are local Windows x64 development checks from the 0.9.x milestones. They describe the inputs and builds tested. Release MSI installation, upgrades and the downloadable artifact require separate evidence. See [the acceptance criteria](../SILUNE-1.0.md#qa), [user guide](../STUDIO.md#en) and [interoperability matrix](../STUDIO-INTEROP.md).

### Final local checks before packaging

The release configuration passed 585 tests. A second run without default features passed 592. The two suites overlap. Each left 39 opt-in cases for separate environments. A targeted run of 69 Studio tests included the GPU scene renderer, camera output, media export, recovery and local WebSocket clients. A cross-adapter test copied generated pixels between two GPUs. These checks do not imply that every GPU can encode video.

- **Capture and replay.** During review, a release build recorded one synthetic moving 320 × 180 window with Windows Graphics Capture at 1920 × 1080, 60 fps, 20 Mbit/s using AMDh264Encoder and SSD replay. The 1,023.333-second recording contained 61,400 output frames from 36,263 updates, with zero reported missed output deadlines. FFmpeg checked the recording and two overlapping clips containing 61,231 and 61,246 frames. Each file had a silent AAC mix. After the first two minutes, 912 worker samples showed median, p95 and peak private bytes of 96.35, 97.59 and 97.62 MiB. The last minute grew by 2.62 MiB relative to the first measured minute. Median working set was 75.96 MiB. The main window and GPU allocations are outside this process measurement.
- **Timing.** Packet timestamps from the one-hour file below were rechecked on a common clock, retaining the original timestamps. All 216,000 video packets and 168,750 packets per AAC track were monotonic. The three audio origins were aligned with video. The negative control with 100 ms of added video delay failed as expected. The separate mixer test verified isolation, timing and live level changes on six stereo AAC tracks. Twenty independent exports of the same replay matched byte for byte.
- **Native window.** A private Windows desktop ran the release EXE with a synthetic profile. Recording, playback, undo and redo, portrait export, settings, source release and the optional controls stayed in one window. The local harness excluded OS input overlays. During 287 actual window paints in an instrumented test build, render time was 4.43 ms median and 7.19 ms p95. Intervals between paints were 10.56 ms median and 20.99 ms p95, including pauses between gestures. These timings do not establish presentation latency or high refresh rate performance.
- **Recovery.** Two starts preserved a synthetic draft and an edited preference. The release EXE restored the original preference, SQLite project and export queue to a separate directory. Both databases passed `PRAGMA quick_check`. The external verification script needs SQLite 3.37 or newer to read the application's STRICT tables. Python 3.12 with SQLite 3.54.1 passed.

### Scenes, sound and control

| Check | Observation | Boundary |
| --- | --- | --- |
| Ten nested scenes using one shared window | The software encoder wrote 124 frames and integrated AMD wrote 247. Both reported zero missed frames. | Windows Graphics Capture read one synthetic 320 × 180 window. This does not measure ten independent capture devices. |
| Draft and program | The 30 fps recording contained 105 frames and zero missed. The draft stayed out of the picture until the take at 1,566 ms. FFmpeg samples showed the red-to-blue fade. Pause at 2,566 ms retained the new program on resume. | Synthetic D3D11 cards and a real media worker. |
| Switching and previews | Eight JPEG previews left the active output unchanged. A separate D3D11 test made 100 atomic scene transfers and checked that outgoing resources were released. | These are scene switches within a session. The 100 recording start/stop cycles are a separate target. |
| Layer failures | Removing a required mask blacked out the composition. Stopping the colour-filter helper during a recording left the recording running. | A stressed media composition run wrote 90 frames and missed 56. A separate repeat wrote 90 with no misses. Load affects the result. |
| Audio processing | Synthetic checks covered the 85 Hz high-pass filter, expander, compressor, limiter and sidechain ducking. Ducking reduced the main mix while preserving the separate input level. | Generated samples cannot establish microphone quality or device handoff. |
| OBS imports | Checked local collection and profile parsing, missing references, invalid rates, stale edits and one-time confirmation. A 1280 × 720 profile at 29.97 fps mapped to 30 while retaining the encoder. | Only [documented types and settings](../STUDIO-INTEROP.md#obs) transfer. |
| WebSocket | Tested invalid origin and password, status-only access, permission revocation, recording, pause, marker, scene change and stop. A local obsws-python 1.8.1 client queried status. | One authenticated loopback client. No provider account or full OBS plugin test. |

### Optional local subtitles

A generated MP4 with independent AAC tracks verified that selecting different tracks produced different mono PCM. A separate Windows SAPI stream check read back all 640 synthetic bytes and rejected empty and misaligned input. The debug build ran its speech helper on a synthetic clip after the first job was canceled and retried. This Windows installation had no local SAPI recognizer. The editor reported the missing engine and left the project unchanged. Recognizing spoken words with an installed language model remains unverified.

Tests with supplied phrase results covered trim boundaries, segment speed and position, Unicode, the subtitle limit and overlaps with existing text. One undo restored the original manual line after inserting two generated captions. Stale revisions and an invalid cancellation token were rejected. The desktop test used a simulated reply to exercise selecting a track, canceling, retrying and refreshing the draft.

```powershell
cargo build --locked -p pupue --bin pupue
$env:SILUNE_STAGE_FIXTURE = (Resolve-Path .\target\debug\pupue.exe).Path
cargo test --locked -p silune-studio --lib library::editor::captions::tests -- --include-ignored --test-threads=1
cargo test --locked -p silune-studio --lib speech::tests -- --test-threads=1
cargo test --locked -p silune-desktop --lib editor_auto_captions
```

### Local streaming

The [sender](../../studio/examples/broadcast.rs) uses numbered synthetic video and generated audio. The [loopback test](../../scripts/test_studio_live.py) runs an independent FFmpeg receiver and decodes the saved file and received streams. All frame ranges below are inclusive. The fixture starts the receiver first, then begins recording. It enables live output half a second into that recording.

| Transport | Local MP4 | Received at loopback |
| --- | --- | --- |
| RTMP and SRT, eight seconds each | 240 ordered frames per file | RTMP frames 17–239 and SRT frames 19–239. One AAC mix each. |
| RTMP, separate bitrate, 30 s outage | All 1,560 ordered frames and four AAC tracks | Frames 16–135, then 1,091–1,559. One AAC mix. |
| Encrypted SRT, 30 s outage | All 1,560 ordered frames and four AAC tracks | Frames 16–135, then 1,214–1,559. One AAC mix. |
| Integrated AMD, stop streaming early | Both files retained all 240 frames and four AAC tracks | Muted RTMP had frames 18–208 and no AAC. SRT had frames 16–208 and one AAC mix. |
| RTMPS with test trust | [TLS fixture](../../scripts/test_studio_tls.py) used a temporary test issuer | Unknown issuer and wrong hostname rejected before RTMP. TLS 1.3 succeeded with the test issuer. FFmpeg read 90 ordered video frames. |

Each outage file retained the mix and three isolated tracks, with 2,496,512 decoded samples per track. Maximum measured impulse onset error was 11.38 ms in each run. Reconnection resumes live video and leaves a gap at the receiver. Twitch and YouTube are address presets. No stream was sent to an account on either service.

### Optional camera and device diagnostics

- The [direct reader](../../camera/examples/reader.rs) loaded the local DLL through its COM class factory. With and without a provided allocator it read 30 NV12 frames at 1280 × 720 in 1.02 seconds per run. A second check against the 1.0.0 package DLL took 1.04 and 1.03 seconds. Timestamps increased, and frames were black before and after the feed.
- A D3D11 transport test checked 60 synthetic frames, a scene change and disconnect. The timing regression test obtained 300 output slots over ten simulated seconds for input clocks of 30, 60, 120 and 240 Hz. Those input rates are simulated.
- The optional package was built and inspected. No system camera registration or elevation was performed on the development PC. Exercise UAC acceptance and cancellation, system discovery, a receiving application, stop and uninstall separately on a disposable Windows 11 system.
- A separate 45-minute timing probe used an in-memory controller and a private image at the same raised priority as an armed session. It detected 2,700 of 2,700 changes across 199,139 samples with zero expired samples and a maximum loop gap of 19.147 ms. Another regression check found the same 165 process handles before and after 64 workers exited. Physical input, firmware and USB response were outside these checks.

The first [hosted Windows registration check](https://github.com/kyomi-ml/Silune/actions/runs/52788095918/job/163393926421) reached COM activation after verifying the installed DLL and then reported access denied (0x80070005). The log did not identify which call failed. The revised test queries [software camera support](https://learn.microsoft.com/en-us/windows/win32/api/mfvirtualcamera/nf-mfvirtualcamera-mfisvirtualcameratypesupported) and reports the failing API. Windows may [deny camera creation](https://learn.microsoft.com/en-us/windows/win32/api/mfvirtualcamera/nf-mfvirtualcamera-mfcreatevirtualcamera) under its privacy policy. A denied capability query or current-user creation request is recorded as unavailable. When Windows starts the session the test requires a new device and three changes of luminance through Frame Server. The package checks, direct reader, registered COM activation and removal remain mandatory. A skipped session provides no evidence of video delivery to external applications.

**Experimental camera in 1.0.0.** The [follow-up test](https://github.com/kyomi-ml/Silune/actions/runs/52793041574/job/163414258600) confirmed software camera support and registered COM activation. The system returned access denied at `IMFVirtualCamera::Start` (0x80070005). The underlying reason remains unknown. For version 1.0.0 only, a disposable Windows Server host can report this exact result as an experimental limitation if no new camera remains after the denial. CI reports a warning and verifies removal of the component. This exception excludes client Windows, other failures and future versions. A successful call through Frame Server and a video call using the camera on Windows 11 remain unverified.

### Reproduce a subset locally

From the repository root in an isolated Windows x64 development environment, use the default Cargo target directory. The examples below use synthetic sources. The camera check loads a locally built DLL without registering it. The network tests need FFmpeg with RTMP and SRT, Python with `cryptography` and `obsws-python==1.8.1`, and available loopback ports. Put FFmpeg and that Python environment on PATH.

```powershell
cargo build --locked -p pupue --bin pupue
$env:SILUNE_STAGE_FIXTURE = (Resolve-Path .\target\debug\pupue.exe).Path
cargo test --locked -p silune-studio --lib ui::stage::tests -- --include-ignored --test-threads=1
cargo test --locked -p silune-studio --lib ui::remote::tests -- --include-ignored --test-threads=1
cargo test --locked -p silune-studio --lib scenes::tests -- --include-ignored --test-threads=1
cargo test --locked -p silune-studio --lib virtual_camera::tests -- --include-ignored --test-threads=1
cargo build --locked -p silune-camera --lib
$dll = (Resolve-Path .\target\debug\silune_camera.dll).Path
cargo run --locked -p silune-camera --example reader -- $dll
cargo build --locked -p silune-studio --example broadcast
$sender = (Resolve-Path .\target\debug\examples\broadcast.exe).Path
python -X utf8 scripts/test_studio_live.py $sender rtmp --extra --outage
python -X utf8 scripts/test_studio_live.py $sender srt --encrypted --outage
$artifacts = cargo test --locked -p silune-studio --lib --no-run --message-format=json | ConvertFrom-Json
$tests = $artifacts | Where-Object { $_.executable -and $_.target.name -eq 'silune_studio' }
python -X utf8 scripts/test_studio_tls.py $tests.executable
```

### Scope of hardware and performance results

The adapter table below records integrated AMD Radeon success and RX 580 encoder failure on the available drivers. The physical NVIDIA and Intel matrix, capture cards, camera hardware, exclusive fullscreen games, real speech recognition, multiple physical displays and high-refresh testing remain open. SDR remains the default. The HDR measurements below cover synthetic signals and the Windows encoder on the specified device. Worker-only memory figures exclude the main window, other processes and GPU allocations. Compare only measurements that include the same processes and workload with the [memory budgets](../SILUNE-1.0.md#budget).

### Video formats, timing and load

The codec check uses a private test movie on the selected adapter and reads the result with a Windows decoder. An unavailable format or a late response to an abandoned selection must leave the saved configuration alone. The Windows worker on integrated AMD Radeon Graphics accepted HEVC and rejected AV1. FFmpeg decoded all 90 frames of the 1280 × 720, 30 fps H.264 and HEVC files, with three AAC tracks and a maximum impulse error of 11.38 ms. No physical AV1 test passed on either local adapter.

The synthetic HDR path uses an FP16 scRGB texture, a Rec.2020 PQ shader, D3D11 P010 conversion, the hardware HEVC Main 10 encoder and fragmented MP4. FFmpeg read 12 frames in limited-range 10-bit 4:2:0 and reported BT.2020 non-constant luminance, BT.2020 primaries and SMPTE ST 2084. At 0, 80, 200 and 1,000 cd/m², the center of each decoded grey patch measured 64, 490, 571 and 723 respectively, matching [the PQ reference curve](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.2100-2-201807-S%21%21PDF-E.pdf#page=7). Both chroma samples measured 512. The separate SDR path converted FP16 levels 1, 2.5 and 12.5 to 231, 247 and 254 on the RX 580. This shader check did not require a working encoder on that adapter. A live HDR desktop and physical display remain untested.

The [endurance fixture](../../studio/examples/endurance.rs) also encoded three seconds per profile without pacing, during a concurrent long test on integrated AMD. These rates include CPU-generated frames and upload time. The [independent decoder](../../scripts/test_studio_media.py) checked all frame numbers in order and three audio tracks. The maximum measured audio offset was 11.38 ms.

| Profile | Video bitrate in Mbit/s | Frames decoded | Measured frames/s |
| --- | ---: | ---: | ---: |
| 720p30 | 6 | 90 | 128.43 |
| 1080p60 | 20 | 180 | 105.29 |
| 1080p120 | 35 | 360 | 84.45 |
| 1440p60 | 30 | 180 | 88.63 |
| 1440p120 | 50 | 360 | 91.12 |
| 2160p60 | 60 | 180 | 47.21 |

A separate paced one-hour H.264 run at 1920 × 1080, 60 fps and 20 Mbit/s finished in 3,600.394 seconds on the same adapter. FFmpeg decoded 216,000 unique consecutive video IDs and 172,800,000 samples in each of the three AAC tracks. The mix and both isolated signals matched at the start, midpoint and end. Maximum onset error was 11.38 ms. The synthetic pattern compressed to 271,803,646 bytes. Do not use this file size to estimate game footage.

This fixture generates **every frame** in CPU memory, uploads it and catches up after stalls. Concurrent builds and tests ran during the measurement. 18,275 submissions were more than one frame late, with a worst delay of 11.714 seconds. A capture clock would miss those deadlines. This result measures file integrity, not uninterrupted real-time capture. From minute 2 to the end, 3,491 samples of the generator process showed 282.96 MiB median private bytes, 283.03 MiB p95 and 283.14 MiB peak. Median private bytes in the last minute exceeded the first measured minute by 12.64 MiB, above the 10 MiB growth target. The five-minute median stabilized near 283 MiB after the first ten minutes. The test process included CPU uploads and excluded the application UI.

Under this load the fixture fell below real time at 1080p120, 1440p120 and 2160p60. Prefer 1080p60 on this configuration. Actual game capture, game performance and driver overhead require separate measurements.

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

## 1.0.0 candidate · recording start and stop

The [cycle fixture](../../studio/examples/cycles.rs) keeps one Rust host alive and starts a fresh Windows media worker for each clip. Each recording uses a single red, green or blue scene, software H.264 at 320 × 180 and 30 fps, and zero audio inputs. It waits for the start acknowledgement and at least three reported frames before sending Stop. The next cycle starts only after the matching save acknowledgement and confirmed worker exit. There is a five-second exit deadline.

The [independent verifier](../../scripts/test_studio_cycles.py) copies the worker into a temporary directory, redirects profile paths, then checks the exact set of output files. FFmpeg decodes every movie and checks the single video stream, frame count and colour of every decoded frame. Extra files such as unfinished partials fail the check. Separate negative tests rejected a truncated file, the wrong colour and an incorrect frame count.

| Windows x64 development run | Saved and decoded | Workers exited | Frames decoded | Missed recording slots |
| --- | ---: | ---: | ---: | ---: |
| Initial run during concurrent builds | 100/100 | 100/100 | 809 | 5 in cycle 5 |
| Repeat with the Cargo-built example | 100/100 | 100/100 | 824 | 0 |

Both runs used the same debug worker, SHA-256 `f0620bccf3592c9cc0b8939b175513a67aaab14ca8c4aa3ce5a9918c374d25c1`. Each file decoded to exactly the number of frames reported as written. The missed counter measures skipped recording deadlines, independent of file integrity.

On the repeat, the host had 134 handles after the first cycle, 135 after the last and a maximum of 135 across the post-exit samples. Private Bytes at the same points were 1,921,024, 2,088,960 and 2,117,632, respectively. These are snapshots of the test host after releasing the worker. They exclude the desktop UI, running workers and GPU memory. The test exercises process lifetime and MP4 finalization. It does not measure continuous recording performance or hardware capture.

To repeat, use Windows x64 from the repository root with FFmpeg on PATH or set `FFMPEG` to the executable. The last argument must be a new folder. It retains the recordings, per-cycle events and summary for inspection.

```powershell
cargo build --locked -p pupue --bin pupue
cargo build --locked -p silune-studio --example cycles
$qa = Join-Path (Resolve-Path target) ('cycles-' + [guid]::NewGuid().ToString('N'))
python -X utf8 scripts/test_studio_cycles.py target/debug/examples/cycles.exe target/debug/pupue.exe $qa
```

## 1.0.0 candidate · MKV export and interrupted recordings

The [library tests](../../studio/src/library/copy/tests.rs) used a copy of the hardware encoder probe's 1280×720 HEVC Main video at 30 fps. It contained 90 synthetic frames and three 48 kHz stereo AAC tracks. The test reset the MP4 duration fields and interrupted the final index after the last complete fragment. Recovery preserved the partial and rebuilt an MP4 identical to the original, byte for byte.

Silune then exported the recovered recording to MKV. FFmpeg decoded the result without errors. The encoded stream hashes matched for the video and all three audio tracks. The timestamps and checksums from FFmpeg’s frame MD5 output matched for all 90 decoded frames. Separate three-frame HEVC and AV1 fixtures made with software encoders passed the same checks. This covers AV1 recovery and remuxing only. Hardware AV1 encoding remains unverified.

The H.264 test also compared five encoded streams and verified the four marker timestamps as MKV chapters. Negative tests rejected damaged configuration records for both recovery and export.

To repeat on Windows, set `FFMPEG` to an FFmpeg executable. Set `SILUNE_TEST_HEVC` to a copy of the three-second `Hevc.mp4` from the hardware codec probe to include that additional case. The built-in fixtures run without that file.

```powershell
cargo test --locked -p silune-studio --lib library::copy::tests -- --test-threads=1 --show-output
```

## 1.0.0 candidate · native desktop, DPI and input

From the repository root in PowerShell 7 on Windows, run one of these commands.

```powershell
# Synthetic layouts, keyboard, accessibility and offscreen Direct2D timings
./scripts/test_native_desktop.ps1 -Audit

# The same checks plus synthetic editor jobs and a complete Russian BGRA frame set
./scripts/test_native_desktop.ps1 -Preview
```

The [test script](../../scripts/test_native_desktop.ps1) uses the [native renderer](../../desktop/examples/preview.rs) with generated data. The full local run before the two compact layout adjustments below included 17 passing editor tests and covered 46 views per configuration, from the home screen and scene layers through the editor, stream review and virtual camera controls. Each language was paired with one physical window size and DPI.

| DPI | Language and physical size |
| ---: | --- |
| 96 | ru 710 × 460, en 888 × 576, tr 832 × 520 |
| 120 | de 1110 × 720, ko 1366 × 768 |
| 144 | es 1332 × 864, zh 1200 × 800 |
| 168 | fr 1554 × 1008 |
| 192 | pt 1776 × 1152, ja 1920 × 1080 |

All 460 surfaces contained nonuniform pixels and had the expected byte length. Across 7,334 control instances there were no duplicate IDs within a view, empty accessible names, invalid rectangles or failed centre hit tests. The audit scrolled 798 partially or fully hidden enabled targets into view and verified their entire height and centre. At 832 × 520 the compact scene sidebar showed three of four layers. The full layer list exposed all four. The per-view JSON files contain the IDs for inspection.

[Input tests](../../desktop/src/app/tests.rs) covered all ten languages at each of five DPI settings with app zoom from 90 to 110%. They exercised keyboard navigation, forward and reverse focus wrapping, search, Cyrillic and Japanese input, a surrogate pair, Backspace, selection, filtered paste, Enter, Escape and focus restoration. Injecting the system reduced-motion flag during a reversal removed the reflection, snapped the lens to its destination and left no pending frames after a simulated second. The saved app preference still worked when the system flag cleared. A separate [AccessKit test](../../desktop/src/access.rs) checked stable node IDs, switch state and click support.

### Offscreen frame timing

One local Windows x64 development run used an 8 ms simulated input step. The first draw includes layout and rendering after creating the renderer. The four interaction columns show p95 elapsed milliseconds per rendered frame. The interval column is the highest p95 between consecutive completed paints in any phase, excluding idle gaps.

| Language, size and DPI | First draw | Switch | Reverse | Drag | Settle | Interval | Frames above 8.33 / 16.67 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ru 888 × 576 at 96 | 30.455 | 2.893 | 7.144 | 3.978 | 2.797 | 7.144 | 0 / 0 |
| de 1332 × 864 at 144 | 33.802 | 4.379 | 7.584 | 5.310 | 4.407 | 7.584 | 7 / 0 |
| ru 1776 × 1152 at 192 | 39.393 | 5.455 | 8.245 | 5.897 | 5.340 | 8.245 | 9 / 0 |

Across 1,597 interaction frames, 16 exceeded 8.33 ms and 0 exceeded 16.67 ms. First draws are excluded from those counts. The fixture checks that the renderer goes idle after settling. These timings vary with system load. The tests use no visible window, playback, screen capture or device registration. Actual monitor presentation, Narrator speech, OS input method composition and the readability of every translated string remain outside this check.

### Compact layout follow-up

Inspection of the Russian renders found two actions that required a small scroll to reveal their labels. At 888 × 576 the stream form showed only the upper edge of Review. At 832 × 520 the rule form exposed about 14 pixels of Cancel and Apply. The stream form now reserves extra height for the key preference and privacy message. The rule editor keeps both buttons outside the scrolling fields. The counts above refer to the earlier full run. A second full pass with the revised layouts rendered 460 views in ten locales, checked 7,334 controls and exercised 782 scroll targets. It reported no layout errors. During 1,597 interaction frames, nine exceeded 8.33 ms and none exceeded 16.67 ms. First paint took 31.75–37.67 ms. A new offscreen rendering at the original dimensions showed the full Review button, the full rule actions and the automatic recording toggle before scrolling. Reading the explanation below that toggle still requires a small scroll at 832 × 520. Both action areas also fit at 710 × 460, and the 888 × 576 quality panel exposed all five encoder choices on two rows.
