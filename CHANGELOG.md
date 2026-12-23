# Changelog

All notable changes to Pupue are documented here. Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions use [Semantic Versioning](https://semver.org/).

## [4.0.0] - 2026-12-23

### Added
- Single self-contained `pupue.exe` (x64, Windows) with embedded portable default profile and verified firmware update bundle.
- Current-user installer and uninstaller (`install.cmd`/`install.ps1`, `uninstall.cmd`/`uninstall.ps1`) plus a portable release ZIP produced by `scripts/package_portable.ps1`: default `%LOCALAPPDATA%\Programs\Pupue`, Start Menu shortcut, Settings → Apps entry, optional Startup/Desktop shortcuts, SHA-256 check when the sidecar is present. No MSI installer and no auto-update.
- Tray-first runtime: context menu (Pause/Resume, Trigger, Next gate, Diagnostics report, Open config/reports/`flash.log`, Build support bundle, Firmware, Show status, How to use, Close), status tooltip, balloon notifications.
- Dark Win32 context menu via uxtheme; application icon generated from the supplied `02-triggerbot.png` artwork and embedded as Win32 ICON + VERSIONINFO.
- Tray-driven firmware update wizard: progress via balloon notifications, physical RESET prompts, backup save, AVRDUDE write, post-flash verification; no console prompts.
- Ed25519 release manifest signing with a pinned public key, CycloneDX SBOM, Windows DACL restrictions for sensitive files, redacted reports/logs, safe file I/O.
- `--selftest --deep`, `--doctor --json`, `--board-status` (read-only handshake/SELFTEST/STATS probe), `--support-bundle` (now including sanitized tails of `flash.log` and `crash.log`), `--flash` preflight with explicit bundle state.
- One-time first-launch onboarding balloon (local `onboarding-v1` marker); a panic handler appends a timestamp and backtrace to `%LOCALAPPDATA%\Pupue\crash.log` before the process exits.
- Firmware: EEPROM v3 with pause percentage, nonce commit after PONG, TTL-safe colour refresh, unpin trust fix, hard hold-interval clamp, accepted/refused counters.
- 223 automated tests (218 unit + 5 CLI), CI, GitHub issue/PR templates, security policy, privacy policy, contributing guide, support/performance docs, code of conduct and English README.

### Changed
- Rewrote the host application from Python 3.1.11 to Rust.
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
- See `docs/rust-port/RELEASE-SECURITY.md` and `SECURITY.md`.
- Ed25519 manifest verification happens before file hashes; CSO/DR1XX controls the release signing seed outside the repository.
- PE Authenticode signing is prepared in the release workflow but requires an owner-supplied code-signing certificate; without it Windows shows an unknown publisher.
- Installers verify `pupue.exe.sha256` when present; updates stay manual (download the newer ZIP and run `install.cmd`), and `--check-update` only verifies a local signed manifest without downloading or installing anything.
