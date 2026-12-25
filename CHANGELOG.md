# Changelog

All notable changes to Pupue are documented here. Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions use [Semantic Versioning](https://semver.org/).

## [Unreleased] — feature/unibot-aim-assist

### Added
- Unibot-style aim assist port (`src/aim.rs`, `src/aim_runtime.rs`): HSV detection, dilation/connected components, nearest target, smoothing/speed/aim FOV, fractional remainder, recoil in `move`/`offset` modes. Upstream Unibot — Copyright (C) 2026 vike256, GPL-3.0-or-later; this branch is therefore GPL-3.0-or-later (original MIT text preserved as `LICENSE-MIT-PUPUE.txt`, see `NOTICE-UNIBOT.md`).
- Firmware v8: `CMD_AIM_MOVE 0x0F` (int16 LE dx,dy), `CAP_AIM_MOVE (1<<7)`, aim counts join the existing pending/flush/Mouse.move path; command flood cap 150→400/s with 16-bit counter. Existing Pupue colour trigger and button arbitration are unchanged.
- Aim settings: `aim_enabled`, `aim_hold_keys`, `aim_toggle_key`, `aim_speed`, `aim_smoothing_factor`, `aim_y_speed_multiplier`, `aim_height`, `aim_capture_fov_x/y`, `aim_fov_x/y`, `aim_max_fps`, `aim_screen_center_offset`, `aim_group_x/y`, `aim_lower_color`/`aim_upper_color`, `aim_recoil_enabled/mode/x/y/max_offset/recover`. See `docs/engineering/AIMBOT.md`.
- Host accepts v7 boards only with `aim_enabled=false`; aim requires firmware v8 + `CAP_AIM_MOVE`.
- 249 tests (244 unit + 5 CLI), including 22 aim-core tests.
- Safe aim toggle CLI: `pupue.exe --enable-aim` / `--disable-aim` update and reseal the profile; hand-editing `aim_enabled` in sealed JSON puts the app into capture-only mode.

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
