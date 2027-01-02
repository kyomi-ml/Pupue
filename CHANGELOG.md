# Changelog

## 1.0.5

- Instant replay now keeps compressed video and sound in RAM. Existing SSD settings automatically use memory, including game rules. Recording the whole session to disk remains optional.
- Start the buffer once. Save successive highlights with the shortcut, the main window or the tray. The main window shows the configured shortcut, available history and save progress. When a save takes longer than 750 ms, the existing notification can show progress over the game. The sound plays only on success.
- Silune requests an earlier keyframe when saving, shares encoded samples with the writer and releases older footage under memory pressure. The replay counter tracks the available duration.
- With replay alone, the output folder and free space are checked when saving a clip. A failed save leaves the buffer running.

## 1.0.4

- A replay requested just before or during a pause uses the last complete video segment. Consecutive presses of a replay shortcut now have independent hold timers.
- Right-click the Silune icon near the clock to open a dark Windows menu. Standard menu items replace the glass panels. **Save replay** no longer has a decorative arrow.
- The status line, **Save replay** and **Stop and exit** work as before. Windows uses system colors when high contrast is on or dark menus are unavailable.
- New replay buffers default to 120 seconds on SSD. Existing durations and storage choices stay in place. The main window shows how much footage you can save while the buffer continues to roll.
- Silune confirms successful replay and recording saves in the app or on the active display. **Settings → Personalisation** controls notifications and sound separately. The save sound defaults to 10% and respects existing volume settings, including mute.
- Windows x64, per-user MSI 8.2.4. See the [system tray guide](docs/STUDIO-1.0.4.md#tray-en).

## 1.0.3

- Selecting a clip starts muted playback. If a recording begins on black, the thumbnail generator looks for a frame with visible detail further into the opening.
- Every clip card has a **Remove from library** action. It keeps the original file in place. Use **Clips → Trash → Restore** to bring it back.
- Aligned card layouts and controls across the main window. The optional Trigger section now opens the pixel test directly and displays connection check results immediately.
- Board diagnostics can inspect the package. The Windows build excludes the firmware image and writer, and leaves the board unchanged.
- Windows x64, per-user MSI 8.2.3. See the [recording and clips guide](docs/STUDIO-1.0.3.md#en).

## 1.0.2

- Recording, Clips and Settings share a single window. Choose a source, start or pause recording, and save a replay from the first page.
- Advanced capture options, manual encoder settings and buffer storage appear on request. Replay filtering and size sorting moved into Clips → Filters.
- The main interface and search no longer expose broadcasting, scenes, the studio mixer, virtual camera or remote control. Previous preferences remain on disk. Scene-only shortcuts no longer reserve keys. Lab is available in developer settings.
- Windows x64, per-user MSI 8.2.2. See the [recording and replay guide](docs/STUDIO-1.0.2.md#en).

## 1.0.1

- Added automatic DXGI selection for compatible displays, optional WGC border consent and faster polling, explicit display and crop recall, replay on launch and tray controls. Recording status now distinguishes fresh frames, repeats and encoder pressure.
- Added local Steam and Epic game discovery with explicit executable selection, full-screen start rules and exclusions. Added higher frame rate presets and storage estimates.
- Restored eligible audio devices and unambiguous extra application inputs after an interruption. Added input diagnostics and fixed delayed sound surviving a mute cycle.
- Added size-limited H.264 export, local file copy, a shortcut for the latest saved replay and lossless multitrack AAC extraction. Fixed presentation timing for reordered frames. Added replay filtering and size sorting.
- Windows x64, per-user MSI 8.2.1. The optional camera remains experimental. See the [usage guide](docs/STUDIO-1.0.1.md) and [tested hardware](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-GPU-101.md).

## 1.0.0

- Choose H.264, HEVC or AV1 under Recording → Quality. Silune tests HEVC and AV1 encoding and playback before saving the selected profile. Standard profiles convert HDR input to SDR. HEVC HDR preserves Main 10 video with BT.2020 and PQ for a single Windows Graphics Capture window or display with HDR enabled. Turn off scenes, overlays, streaming and the virtual camera for this profile.
- Save a full MP4 or MKV copy without re-encoding from Clips → Details. MKV preserves the video, every AAC track and replay markers as chapters. After a recording failure, Silune can recover complete fragments of the last full MP4 to a separate file while keeping the original partial.
- Restart an interrupted editor export from its saved project snapshot. The local SQLite queue keeps one job and allows up to two automatic retries. Canceling removes the pending job.
- Add subtitles from up to three minutes of a selected audio track using a local Windows SAPI recognizer. Manual captions remain available. Transcription of an actual recording could not be tested because the development PC lacked a compatible recognizer.
- Build scenes with windows, displays, cameras, text, media and nested layouts. Check up to eight snapshots, edit the draft and switch the recording with a cut, fade or stinger. Apply colour filters, masks and chroma key per layer.
- Filter rumble, reduce background noise, compress speech and limit peaks in the mixer. Let speech lower the game in the main mix while keeping a separate game track for editing.
- Stream to RTMP, RTMPS or SRT. Choose a Twitch or YouTube preset, review the destination and send video with or without the main mix. Keep recording locally through a network outage. Optionally save a Twitch or YouTube key with per-user Windows DPAPI protection. Saving is off by default. Protocol checks used local servers only.
- Import supported OBS scenes or video settings after reviewing the report. Grant a local WebSocket client status, recording or scene access for the current session.
- The virtual camera is experimental in 1.0.0. Installation and direct COM frame delivery passed on Windows Server in GitHub Actions. Windows denied the system session at `IMFVirtualCamera::Start` (`0x80070005`). Video delivery to calling apps remains unverified. The single download includes the component. Installation requires a separate administrator confirmation, and sharing starts only on request.

Hardware HEVC and HEVC HDR checks used synthetic video. Physical HDR display capture and hardware AV1 encoding remain unverified.

[Recording guide](docs/STUDIO.md#en) · [Руководство](docs/STUDIO.md#ru) · [Compatibility](docs/STUDIO-INTEROP.md) · [Test coverage](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-TESTS.md#candidate-100)

## 0.8.6 · Studio Preview

- Edit clips in the main window. Split, reorder, trim, crop and mix recordings with transitions, speed changes, freeze frames, titles and subtitles.
- Save each edit locally, undo or redo recent changes, recover the previous valid revision and export a separate landscape, portrait or square MP4. Cancel an export without replacing the original.
- Reject stale colour samples, tell a stalled host loop apart from a device reply timeout and compare session timing in five-minute windows. Keep the optional device section hidden by default.

## 0.8.5 · Studio Preview

- Save app rules with separate consent for recording and app audio. Set a focus delay and optional stop timer. Manual stop suppresses that process until rearmed or restarted.
- Keep the elapsed time and pause or replay state visible on every tab. Add markers manually, by an optional local phrase or from experimental CS2 events. Save highlights automatically with replay on.
- Choose a camera and a directional key and mouse indicator for the next manual recording. The main video survives a missing camera and warns after saving.
- Changing sources invalidates previous camera choices. Automatic sessions restore the manual recording profile.

## 0.8.4 · Studio Preview

- The main window, preferences, Lab, keyboard shortcuts, mixer, clip library and player use native Rust controls. No WebView2 runtime is required. The website has a separate build.
- Pick a source, request a single preview frame and manage audio and capture from the new overview. Open the last three available videos in place.
- Browse local recordings in Clips. Search by date, game, album or tag. Protect, restore and relocate files without rewriting the originals. Import MP4, MOV and M4V from a local folder.
- Choose a GPU or test its H.264 encoder on synthetic video. Automatic hardware selection can try another adapter. CPU encoding stays an explicit choice.
- Open the recorder even if the optional device profile is unreadable. Advanced device settings are opt-in. Existing profiles are preserved.

## 0.8.3 · Studio Preview

- Pick a source on the home screen. Switch pages without losing the recording controls at the bottom. Keyboard navigation, reduced motion and solid surfaces work in the same window.
- Route up to five inputs to six AAC tracks. Choose separate applications, voice chat, input devices and headphones. Automatic tracks stay isolated when a manual bus already occupies a slot.
- Change volume, mono, mute and delay during capture. Set microphone push to talk before starting. Device identities, process choices, monitoring and manual routing expire when the app exits.
- Recover from a device loss or a closed application without silently enabling a different source. Remove multiple stale selections independently.

## 0.8.2 · Studio Preview

- Under **Recording → Instant replay**, choose 15 seconds to 20 minutes of history. Save independent clips and place markers while optionally keeping the full recording. Every clip preserves the recording's audio tracks.
- Use SSD for long sessions or a 96 MiB compressed RAM buffer for short clips. Active capture now waits for frame deadlines independently of Windows channel timeout rounding.
- Configure up to 24 per-action keyboard or side-button shortcuts. Pair press and hold actions on one key, set independent clip lengths and thresholds, and use **While held** for momentary recording. Shortcuts are opt-in. Existing recording bindings are preserved.

## 0.8.1 · Studio Preview

- Use **Recording** and **Silune Lab → Test recording** inside the main Silune window. The MSI installs one shortcut. The pixel test stays within the main frame and checks that the target fits before starting. The tray reopens Silune or stops the session.
- Select an application, display or region. Capture a PNG, switch sources while paused, configure shortcuts, set custom dimensions, FPS and bitrate, and choose a local folder. Multi-display and DXGI capture still need broader hardware coverage.
- Windows Installer advances to 8.0.1. Existing preferences and the identity of connected hardware are preserved.

## 0.8.0 · Studio Preview

- Open Silune Studio from Start, the tray, the editor or `Silune.exe --studio`. Select a display or window and record H.264 and AAC in a local MP4. Recording works independently of the device session.
- Choose microphone, application or system audio explicitly. Multiple sources automatically produce an ordinary playback mix plus isolated editing tracks. The Lab button checks the encoders with generated video and three independent signals, without playing audio.
- Public versions restart below 1.0.0. The signed schema 3 manifest binds the release channel, public version and Windows build. The Windows Installer version and PE FileVersion advance to 8.0.0, preserving the existing installer family. The old packages remain available under their archive tags.
- This build does not include an embedded firmware image or a firmware writer.

## 7.1.0 · Trigger-only desktop

- The colour trigger is the only automation in the desktop app. Removed pointer control, recoil compensation, their hotkeys, previews, command-line options and runtime statistics. The device firmware and USB identity are unchanged.
- The main editor and native Control Center now expose the same 13 trigger settings. Profiles, diagnostics and the Silune Lab pixel test remain available.
- Existing profiles open without being rewritten. Silune verifies previous seals before migration. Saving a sealed profile removes obsolete controls and writes a v6 profile seal. Keep a backup for use with older versions.

## 7.0.2 · Windows desktop

- Silune clears the colour signal as soon as capture reports no match or fails. Lab clears the previous result before repainting its own target and waits for a blank frame before accepting another match.
- Expand the last-click row in **Silune Lab → Pixel** to review both removals. Each shows when Windows delivered the last click, when the PC sent the reset and when capture first saw a blank frame. The report also counts stale frames and estimates the last click’s time in the Windows queue.
- Clicks during the display transition and while waiting for release still count. When a click and a phase change share a millisecond, the report shows which happened first.
- Added a Windows Installer upgrade check from 7.0.1 that verifies saved preferences and the original 7.0 checkpoint.

## 7.0.1 · Windows desktop

- Fixed a false board timeout on the first status poll after a long pause. The client now starts a new 3.5-second response window on resume and records the age of actual replies separately.
- The main window and tray show when Silune is monitoring without sending clicks. After a timeout, release the activation button and choose **Check and resume**. The client verifies STOP, the USB host, the mouse and fresh board status before resuming.
- **Silune Lab → Pixel** opens a small, silent window on demand. The six stages check a blank area, one pixel outside the detection zone and two appearances at the center. Results include clicks per stage, false clicks, first-click times and the interval between repeated clicks. A live board and XButton 2 are required.
- Automated tests no longer play a Windows beep. The Windows file version now follows the Cargo package version.
- The GitHub release offers a single Windows x64 MSI. The desktop edition includes no firmware image or writer. The release manifest and dependency list remain available in the repository.

## 7.0.0 · Windows desktop

The work from the 6.2.0 review through 7.0.0 ships together. Intermediate milestones below describe development work.

- **6.2.0 RC2** · Preserve a valid profile and backup on stale writes. Handle history-only recovery without seeding a new profile. Retain private permissions and resolve numerical conflicts consistently. Keep unrelated draft fields intact across undo and redo.
- **6.2.0 RC3** · Give sound writes a bounded lock wait outside the session loop. Check the saved desktop state on a second launch. Package only listed assets, detect previous MSI ownership, and separate test installations.
- **6.2.1** · Keep automatic language choice on dismissal. Show import errors inside the dialog, preserve focus and report the full session count.
- **6.3** · Browse verified snapshots, restore to a fresh directory, compare revisions and select fields. Include named presets in the checkpoint.
- **6.4** · Start a quick mouse test, compare timing and sample quality, choose a screen and inspect exports before sharing.
- **6.5** · Find commands and presets, organize folders and favorites, adjust contrast and transparency, and distinguish device illustrations from observations.
- **6.6** · Inspect input and frame timing and localized diagnostics. [Method and measurements](https://github.com/kyomi-ml/Silune/blob/master/docs/PERFORMANCE-7.md).
- **6.7** · Share validated preset collections, review values and select names without replacing existing presets.
- **6.8** · Serve smaller responsive artwork, offer a browser mouse test and show package metadata and copy controls.
- **6.9** · Exercise clean Windows upgrades, privacy, signed manifests and public downloads. [Compatibility reports](https://github.com/kyomi-ml/Silune/issues/new/choose) welcome.
- **7.0** · Windows distribution without a controller image or programmer. Existing device identity and firmware stay unchanged. Windows binaries are unsigned. The release manifest and GitHub provenance checks remain in place.

## 6.2.0 · Development milestone

- Keep the original desktop backup and create a separate verified 6.2 checkpoint. A damaged checkpoint is preserved and retried in a separate directory.
- Include all linked user guides, license notices and illustrations in Windows packages. Test installation, repair and rollback on Windows and ship a separate workflow for a clean QA build.
- Publish a bilingual site with a device matrix, short film and links to the latest stable downloads. Verify the release tag, file digests and attestations after publication.
- The [distribution review](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/DISTRIBUTION-REVIEW.md) is open. The stable download remains 6.0.0.

## 6.1.0

- Show pending edits and compare changes before saving. Keep the compact layout, keyboard focus and the selected motion preference across navigation.
- Check browser frame intervals during rapid navigation and dragging. The test measures Chromium, not the physical refresh rate of a display.
- Exercise MSI upgrades from the published 6.0.0 with six independent profile files and a rollback on a disposable Windows runner.

## 6.0.1

- Preserve damaged profiles before explicit repair and retain Windows protection during revision restores. Bound reads and verify the original v1 settings document before migration.
- Compare a draft against the values the editor displayed, including when a delayed refresh is discarded. Synchronize settings, preserve automatic language selection and confirm preset imports.
- Respect reduced motion while letting the user explicitly run the moving display pattern.
- Separate MSI and script ownership, improve uninstall recovery, preserve offline documentation and verify the selected published tag.

This changelog covers Silune and earlier releases under the Pupue name. Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions use [Semantic Versioning](https://semver.org/).

## [6.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v6.0.0) - 2026-12-27

- The Windows application, installer and shortcuts now use Silune. Packaged builds launch `Silune.exe` and keep the existing profile in `%LOCALAPPDATA%\Pupue`. See the [release notes](https://github.com/kyomi-ml/Silune/blob/v6.0.0/RELEASE_NOTES.md).
- The Windows editor gains a first-run tour, ten language choices, sound preferences and three smaller window sizes.
- [Silune Lab](docs/LAB.md) records local mouse and display tests, compares saved results and exports PDF, PNG, CSV or JSON summaries. Observed application event intervals cannot measure the physical USB polling rate.
- Organise presets with notes and tags, compare changes field by field and recover compatible draft fields. The desktop creates a local backup of supported settings before a major upgrade.
- Run a short view and host performance check on demand. Check Stable or Preview manually, or verify a local package offline. Preparing a verified package leaves installation under user control.
- Mouse and display cards use static illustrations. The interactive model viewer and its rendering dependency have been removed from the desktop build.
- The [guide](docs/SILUNE-6.md) covers the standalone editor, upgrading and using a separate test profile.

## [5.0.0] - 2026-12-26

Silune is the new Windows editor. This release includes the work from the 4.1.x and 4.2 development builds below. The previous public version was 4.0.0.

- Left-click the tray icon for eight sections, searchable settings and an editable draft. A standalone window supports one-time USB status checks without starting a session.
- Select 90%, 100% or 110% under Settings. Choose reduced motion, reduced transparency or an independent pause for the background.
- Windows packages carry the release inventory, license notices and upgrade checks. See [release notes](https://github.com/kyomi-ml/Silune/blob/v5.0.0/RELEASE_NOTES.md) and [verification](docs/engineering/QA-5.0.0.md).

### Changes developed in 4.2.0

### Changed
- Silune remembers normal window placement, fits it to the current work area and falls back to the primary display when the saved monitor is missing. In Settings, “Остановить фоновую волну” pauses the background independently.
- Navigation uses an interruptible indicator, a brief transition on the section title and a cached background. The frame, navigation, overview and capture view follow the compact and reference layouts.
- Pause requests bypass the profile worker. The session checks connection changes, rejects outdated activation requests, checks for pause again after connection and writes reports on a separate worker. A failed STOP stays visible after disconnect.

### Changes developed in 4.1.1

### Added
- Open Silune with a left click on the tray icon or the Silune menu entry. Right-click for quick actions. The new editor uses WebView2. Run `pupue.exe --silune` for offline profile editing without a board. The original Win32 editor remains available through `--control-center`.
- The 888 × 576 default window, 385 × 240 compact view and eight-entry tray menu share the same session. Window preferences persist separately. The offline editor supports draft history, conflict resolution, presets, session diagnostics and a support archive preview.
- The script installer records the installation directory, its creation status and the hash of each copied file. If an older installation lacks an inventory, choose a new directory to preserve the original.

### Changed
- The support bundle now exports selected settings and structured measurements. Check `manifest.json` for the file list and reasons for omissions. Logs, screenshots, text reports and usernames stay out of the bundle.
- New profiles start with a v5 seal. Existing valid profiles remain readable.
- The ZIP uninstaller preserves modified files, unrelated data and pre-existing directories. `-RemoveData` resets the standard profile, its recovery copies, presets, verified revisions and standard logs. Firmware backups, reports and signing material remain.

### Fixed
- Commands that require the controller now reject `--dry-run` and `--safe-mode` before opening the device.

## [4.1.0] - 2026-12-25

Experimental `feature/unibot-aim-assist` release. GPL-3.0-or-later; original Pupue 4.0.0 remains MIT.

### Added
- Unibot-style aim assist (`src/aim.rs`, `src/aim_runtime.rs`): OpenCV-compatible HSV, dilation ×5, 8-connected blobs, FOV-first nearest target, smoothing/speed/aim height, fractional remainder, recoil `move`/`offset`, seeked capture geometry. Upstream Unibot — Copyright (C) 2026 vike256, GPL-3.0-or-later; see `NOTICE-UNIBOT.md`.
- Firmware v8: `CMD_AIM_MOVE 0x0F` (int16 LE dx,dy), `CAP_AIM_MOVE (1<<7)`; per-command ±512 clamp, shared pending/flush path, 400/s command cap with 16-bit counter. The colour trigger and button arbitration are unchanged.
- Host does not accept v7 boards when aim **or** recoil is enabled; both require firmware v8 + `CAP_AIM_MOVE`. Aim and recoil are independent tray toggles (`A`/`J`); `F2` temporarily disables both. Recoil-only on v8 works and is rejected on v7 at startup.
- Native Win32 **Control Center** (`N` / `--control-center`): 36 trigger/aim fields, board/firmware/capability status, validation warnings, save through v5 seal and immediate runtime refresh. `--aim-bench [--seconds N] [--json]` measures capture+detection; `--aim-preview PATH.bmp` writes a two-panel FOV/box + HSV-mask BMP. Tray `B` saves the preview under reports and opens it.
- New tray menu: Aim/Recoil toggles with check marks, Aim preview, Reconnect (`C`), Control Center (`N`), state check marks for Pause/Trigger, aim/F2 state in the status line. Onboarding v2 (marker `onboarding-v2`).
- **Seal v5**: HMAC-SHA256 over all 86 `config::DEFAULTS` keys (including every `aim_*`, `capture_fps`, safety fields). Old v2/v3/v4 seals and the legacy digest still verify; valid v4 profiles upgrade to v5 on save. `Config::save` remembers `seal_ok` and refuses to re-seal an invalid profile. `--seal-config` is the explicit repair; recovery accepts v5 candidates.
- Live reload of a valid `config.json` while the tray runs (safe settings; `dry_run`, `hid_*`, `auth_key`, `expected_build`, `board_trigger` still require a restart). Single-writer guard: profile-mutating CLI commands return exit 3 while an instance holds the controller mutex.
- Aim observability: `report_snapshot` now uses real `frame_health`/quality counters and adds an `aim` block (frames/targets/moves/saturated/enabled/motion_armed/has_target/last_error); `PUPUE_CAPTURE` includes aim counters too.
- New/modified aim config validation: HSV arrays or `H,S,V` strings are normalised/clamped with warnings; unknown aim hotkeys and inverted HSV ranges produce warnings.

### Changed
- Aim target selection is FOV-first: the nearest contour outside the aim FOV no longer suppresses a valid target inside it (deliberate deviation from Unibot, documented in `AIMBOT.md`).
- FOV centre now derives from the actual captured frame size after display clipping; invalid negative recoil offsets are clamped; host clamps `CMD_AIM_MOVE` to ±512 and counts saturated ticks; whole counts above the cap are not queued.
- Recoil/aim runtime is rebuilt on settings changes; aim capture is reopened after display change/resume; remainder is cleared on lost target/inactivity and F2-off.
- Pause is fail-closed: up to 3 STOP confirmations, otherwise the HID handle is closed, reconnection is unarmed; paused reconnect verifies STOP before arm is restored. `startup_failed` retries every 2 s with rate-limited logs; tray `R` now saves a report instead of retrying; `C` reconnects.
- Release: final Ed25519 manifest **schema 2** covers exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256; two-stage signing (payload manifest inside containers + final manifest next to dist). `.msi.sha256` is recomputed after Authenticode. `install.ps1` requires sidecar+manifest, verifies hashes and calls `--check-update`; a missing sidecar is now an error instead of a warning. Version is read from `Cargo.toml` (4.1.0).
- GPL/MIT notice files (`LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`) are included in MSI, ZIP and `install.ps1`; `CONTRIBUTING.md` now states outbound GPL-3.0-or-later. CI runs on all branches; release runs fmt+clippy. USB Host Shield 2.0 remains flagged GPL-2.0 `Open legal review` (not resolved).
- Relative log names always resolve under `%LOCALAPPDATA%\Pupue` (absolute `log_file` still wins), matching privacy docs and surviving uninstall/update.

### Fixed
- Invalid sealed profile could be silently re-sealed by `--enable-aim` or an ordinary save; a manually edited `aim_enabled` was accepted. v5 and `seal_ok` close both paths.
- Recoil bypassed the firmware v8 gate and F2; aim capture became stale after display/resume; negative recoil offset drifted; high aim speeds silently lost counts to the firmware clamp; capture health/quality reports contained hard-coded zeroes.
- The tray menu had no aim/state visibility and CLI settings could be overwritten by a running instance; second-run and startup-failure feedback was missing.
- Signed MSI hashing order (sidecar stale after Authenticode) and unsigned MSI/ZIP manifest gap.
- Long modal UI blocks (Control Center, tray menu, update check, support bundle) were misread as a board failure: stale STATS age triggered `board status timeout`, and after the firmware's 3 s host-silence failsafe the trigger was disarmed. `Runner` now grants a STATS freshness grace around local loop gaps (without hiding real misses), and the watchdog sends an authenticated `CMD_NOISE` keepalive every ~1 s while a modal UI blocks the owner thread. Verified by a temporary debug simulation of a 5 s block on a live v8 board: no reconnect, `host_timeouts` unchanged, armed trigger survived; the hook was removed.

### Known limitations
- Firmware 8 was flashed on 2026-12-26 (`flash.log`: result ok, COM11) and read-only `--board-status` confirmed firmware 8/build 26969 and `CAP_AIM_MOVE`; real aim/recoil/F2/STOP-veto and soak were not run. Control Center live UI test is Win32 automation, not physical clicks. Authenticode was not tested with a real certificate. See `docs/engineering/QA-4.1.0.md`.
- Control Center is not a full graph/dashboard editor; it does not force dark theme. A true one-pass capture pipeline, target hysteresis and richer SBOM remain future work.

## [4.0.0] - 2026-12-23

### Added
- Single self-contained `pupue.exe` (x64, Windows) with embedded portable default profile and verified firmware update bundle.
- Current-user installers: the recommended **WiX 3.14.1 per-user MSI** (`pupue-4.0.0-windows-x64.msi`, source `packaging/msi/Pupue.wxs`, built by `scripts/build_msi.ps1`) installs to `%LOCALAPPDATA%\Programs\Pupue`, creates `Start Menu\Programs\Pupue\Pupue.lnk`, registers Settings → Apps and offers optional `DesktopShortcutFeature` / `AutostartFeature`. Also the portable ZIP with `install.cmd`/`install.ps1` and `uninstall.cmd`/`uninstall.ps1` (`scripts/package_portable.ps1`) with SHA-256 verification, optional Startup/Desktop shortcuts and the `HKCU\...\Uninstall\Pupue` entry. No auto-update.
- Tray-first runtime: context menu (Pause/Resume, Trigger, Next gate, Diagnostics report, Open config/reports/`flash.log`, Build support bundle, Firmware, Show status, How to use, Close), status tooltip, balloon notifications.
- Dark Win32 context menu via uxtheme; application icon generated from the supplied `02-triggerbot.png` artwork and embedded as Win32 ICON + VERSIONINFO.
- Tray-driven firmware update wizard: progress via balloon notifications, physical RESET prompts, backup save, AVRDUDE write, post-flash verification; no console prompts.
- Ed25519 release manifest signing with a pinned public key, CycloneDX SBOM, Windows DACL restrictions for sensitive files, redacted reports/logs, safe file I/O.
- `--selftest --deep`, `--doctor --json`, `--board-status` (read-only handshake/SELFTEST/STATS probe), `--support-bundle` (now including sanitized tails of `flash.log` and `crash.log`), `--flash` preflight with explicit bundle state.
- One-time first-launch onboarding balloon (local `onboarding-v1` marker); a panic handler appends a timestamp and backtrace to `%LOCALAPPDATA%\Pupue\crash.log` before the process exits.
- Explicit read-only update check: tray «Проверить обновления», «Открыть GitHub Releases» and `--check-release` (GitHub Releases API; no background polling, no download, no install).
- Event Horizon UI sounds (14 embedded WAV clips: app start/close, tray menu, pause/resume, trigger on/off, success/warning/error, update-ready, mute/unmute), with immediate tray toggle «Звуки: вкл / выкл» and persisted `sound_enabled` config field. Mapping and disabling are documented in `docs/engineering/SOUNDS.md`.
- Tray «Автозапуск: вкл / выкл» toggle with state check mark: writes/removes the current-user Run entry, removes a Startup shortcut on disable, persists across restarts; MSI uninstall and uninstall.ps1 clean the Run entry too.
- Firmware: EEPROM v3 with pause percentage, nonce commit after PONG, TTL-safe colour refresh, unpin trust fix, hard hold-interval clamp, accepted/refused counters.
- 226 automated tests (221 unit + 5 CLI), CI, GitHub issue/PR templates, security policy, privacy policy, contributing guide, support/performance docs, code of conduct and English README.

### Changed
- The Windows host is written in Rust; the board firmware is C++ (ATmega32U4, Arduino AVR core, USB Host Shield 2.0).
- Configuration lives in `%LOCALAPPDATA%\Pupue\config.json`; the release exe never reads or writes config in its own folder.
- Default profile is a portable copy of the previous `builds/config.json` with the default controller key and a recomputed seal.

### Removed
- Interactive terminal TUI from the runtime, legacy Python host sources from the active tree, and the duplicate tray executable.
- Old online-only assumptions: firmware bundle is now embedded and unpacked to AppData on demand.

### Fixed
- Tray right-click menu could be missed because the notification callback was handled only through `PeekMessage`; it is now handled in `WndProc`.
- Historical Caterina registry entries were counted as multiple bootloaders; only live COM ports count now.
- Second RESET was not awaited in the tray wizard; AVRDUDE could start too early and fail with code 1. The wizard now waits for the bootloader to disappear and reappear.
- Error path no longer closes the tray application; the icon stays for reading/retry.
- Flash failures now write diagnostics to `%LOCALAPPDATA%\Pupue\flash.log`.
- First-run failure when no nearest config/bundle existed: default profile and bundle are embedded.

### Security
- See `docs/engineering/RELEASE-SECURITY.md` and `SECURITY.md`.
- Ed25519 manifest verification happens before file hashes; CSO/DR1XX controls the release signing seed outside the repository.
- PE Authenticode signing is prepared in the release workflow but requires an owner-supplied code-signing certificate; without it Windows shows an unknown publisher.
- Installers verify `pupue.exe.sha256` when present; updates stay manual (download the newer ZIP and run `install.cmd`), and `--check-update` only verifies a local signed manifest without downloading or installing anything.
