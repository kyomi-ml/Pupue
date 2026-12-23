# Pupue 4.0.0 — native Rust port


<p align="center">
  <a href="https://github.com/kyomi-ml/Pupue/actions/workflows/ci.yml"><img src="https://github.com/kyomi-ml/Pupue/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/kyomi-ml/Pupue/releases/latest"><img src="https://img.shields.io/github/v/release/kyomi-ml/Pupue?style=flat-square" alt="GitHub Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/kyomi-ml/Pupue?style=flat-square" alt="MIT License"></a>
</p>

<p align="center"><img src="assets/branding/banner.png" alt="Pupue — tray-first colour trigger and controller diagnostics" width="100%"></p>

Pupue is a background tray application for Windows. It watches a small screen area (5×8 px in the shipped default profile; 5×10 when zone dimensions are unset), detects a configured colour and sends “colour present / absent” to a Leonardo board over a protected RawHID channel. The board owns the gate button, click delay, hold, rate limit and colour TTL; if the board link is lost, capture continues locally.

This repository is a complete port of the **host side** of Pupue 3.1.11 from Python to Rust. The `firmware/` directory remains C++ (ATmega32U4 + Arduino AVR core + USB Host Shield 2.0); protocol v5 and firmware v7 are unchanged, while firmware-side fixes (EEPROM v3 with migration, edge-latch through TTL, hold-interval clamp, accepted/refused counters) are summarised in [CHANGELOG.md](CHANGELOG.md). The Python version is frozen in [legacy/python-3.1.11.zip](legacy/python-3.1.11.zip) and is not built, tested or used at runtime; the baseline is the git tag `python-3.1.11-baseline`.

## Status

- Core ported and covered by tests: protocol, config and v2/v3/v4 seals, DPAPI, profiles and history, detector, GDI capture, Win32 HID, diagnostics, reports, mouse benchmarks, Hardware Lab, power diagnostics, firmware formats, recovery and restore points.
- `cargo test --all-targets` — **223 tests** (218 unit + 5 CLI integration), all passing; `cargo check --all-targets` clean.
- **One build:** `dist/pupue.exe` (≈17.5 MB, x64 Windows), self-contained. The embedded default profile and verified firmware bundle live inside it; `dist/` only carries metadata beside it (`pupue.release.json` with an Ed25519 signature, `pupue.exe.sha256`, `pupue.sbom.json`). A user can copy just `pupue.exe`, or install from the release ZIP below.
- **Tray-only UI:** no TUI and no application window. The tray menu has Pause/Resume, Trigger, Next gate, Diagnostics report, Open `config.json`, Open reports, Open `flash.log`, Build support bundle, firmware wizard, Show status, How to use and Close; state is shown in the tooltip and balloon notifications. Everything else is available through CLI flags.
- Port details and deliberate differences: [PORT-STATUS.md](docs/rust-port/PORT-STATUS.md), [ARCHITECTURE.md](docs/rust-port/ARCHITECTURE.md).
- Independent audit and prioritised improvements: [IMPROVEMENTS.md](docs/rust-port/IMPROVEMENTS.md).
- Research inputs: [analysis-core.md](docs/rust-port/analysis-core.md), [analysis-runtime-ui.md](docs/rust-port/analysis-runtime-ui.md), [analysis-ops.md](docs/rust-port/analysis-ops.md).

## Installation

Release archives are published as `pupue-4.0.0-windows-x64.zip` in [GitHub Releases](https://github.com/kyomi-ml/Pupue/releases). The ZIP contains `pupue.exe`, its metadata, the root documentation and the install/uninstall scripts. **There is no MSI installer and no auto-update yet**; the downloadable release is the update channel.

1. Extract the ZIP anywhere.
2. Run `install.cmd`, or `powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1`. By default it installs to `%LOCALAPPDATA%\Programs\Pupue`, creates a current-user Start Menu shortcut and registers Pupue in **Settings → Apps**. The installer verifies `pupue.exe` against `pupue.exe.sha256` when that sidecar is present.
3. Optional switches: `-InstallDir PATH`, `-StartWithWindows`, `-DesktopShortcut`, `-NoLaunch`, `-NoStartMenu`, `-NoRegistry`, `-Force` (stop a running Pupue), `-SourceDir PATH`.
4. From the repository: `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -SourceDir dist`.
5. Uninstall from **Settings → Apps → Pupue**, or run `uninstall.cmd` / `uninstall.ps1` in the install folder. Profile, logs and firmware backups in `%LOCALAPPDATA%\Pupue` are kept unless `-RemoveData` is passed.

The scripts are [install.ps1](scripts/install.ps1), [install.cmd](scripts/install.cmd), [uninstall.ps1](scripts/uninstall.ps1), [uninstall.cmd](scripts/uninstall.cmd). Installation is optional: `pupue.exe` is still a portable single file.

## Quick start

1. Run `pupue.exe`; it creates `%LOCALAPPDATA%\Pupue\config.json` from the embedded default and lives in the notification area. The first launch shows a one-time onboarding balloon and writes `%LOCALAPPDATA%\Pupue\onboarding-v1`; the balloon is not shown again. Pin the icon under Windows 11’s `^` overflow if needed.
2. Right-click the tray icon: the dark menu (uxtheme) has Pause/Resume, Trigger, Next gate, Diagnostics report, Open config, Open reports, Open `flash.log`, Build support bundle, Firmware, Show status, How to use and Close.
3. Edit `config.json` for anything not in the menu. **Changes are picked up after a restart; live config reload is not implemented.**
4. Firmware: `--flash` in a terminal starts the console wizard; from the tray the same wizard uses balloon notifications and no console input. Wait for the physical RESET prompts (up to 90 s each): the first enters Caterina, the second confirms the bootloader has disappeared and reappeared; if the board is already in the bootloader, a second RESET is not needed. AVRDUDE is bundled; the wizard verifies the board afterwards and writes `%LOCALAPPDATA%\Pupue\flash.log`. On error the tray stays alive to retry or close. Success shows a notification and closes the app.
5. Optional: `--register-board` stores a stable board ID; `--rollback-firmware BACKUP` restores a saved backup.

## Screenshots

<table>
  <tr>
    <td width="38%" valign="top"><img src="assets/screenshots/tray-menu@2x.png" alt="Pupue dark tray menu in the Windows notification area" width="396"><br><sub>Tray menu — real screenshot</sub></td>
    <td width="62%" valign="top"><img src="assets/screenshots/board-status.png" alt="pupue.exe --board-status output: handshake, SELFTEST and STATS" width="720"><br><sub><code>--board-status</code> — read-only handshake, SELFTEST and live STATS</sub></td>
  </tr>
</table>

## CLI overview

```text
pupue.exe --selftest [--deep] | --dry-run --seconds N | --config PATH | --stock
pupue.exe --doctor [--json] | --board-status | --usb-info | --licenses | --support-bundle
pupue.exe --history | --replay [SESSION] | --recovery
pupue.exe --compare-reports BEFORE AFTER | --report-trends [REPORT...]
pupue.exe --power-compare VOLTAGE_CSV HEALTH_CSV
pupue.exe --hardware-lab [--voltage CSV] [--seconds N]
pupue.exe --mouse-bench direct --mouse-device N | --mouse-bench board | --list-mice
pupue.exe --compare-mouse-bench DIRECT BOARD | --mouse-check | --mouse-test
pupue.exe --mouse-buttons-direct [--mouse-device N]
pupue.exe --record-board-health CSV [--seconds N]
pupue.exe --usb-info | --licenses | --flash | --rollback-firmware BACKUP
pupue.exe --register-board
pupue.exe --profile-history | --profile-diff REV | --restore-profile REV
pupue.exe --seal-config | --protect-profile | --repair-profile
pupue.exe --create-point | --list-points | --inspect-point ID | --restore-point ID NEW_FOLDER
pupue.exe --check-update [SOURCE] | --rollback-app VERSION NEW_FOLDER
```

Defaults: tray mode; no arguments needed. `--seconds N` runs bounded headless capture and exits. `--dry-run` never sends commands to the board. `--config PATH` overrides the AppData config location. `--report-trends` without arguments uses the last 20 reports. `--check-update` without an argument checks `updates\` next to the application; it only verifies a signed release manifest in a local folder and never downloads or installs anything.

## Diagnostics

- `pupue.exe --selftest --deep` — DPAPI round-trip, Ed25519 release manifest, embedded firmware bundle.
- `pupue.exe --doctor --json` — health/config/capture summary as JSON.
- `pupue.exe --board-status` — read-only probe of the connected board: HID handshake, SELFTEST and live STATS, then closes. It never sends gate/trigger/timing commands; exit code 0 means the handshake succeeded.
- `pupue.exe --support-bundle` — writes a sanitized bundle to `%LOCALAPPDATA%\Pupue\support\pupue-support-*` (doctor output, redacted config, latest session, recent reports, log tail, and sanitized tails of `flash.log` and `crash.log`); the tray menu can build the same bundle and shows its path. Review it before sharing.
- `pupue.exe --dry-run --seconds N` — capture-only run; prints `PUPUE_CAPTURE` JSON (`frames`, `frames_per_s`, gap percentiles, `measurements`).
- Reports are saved as TXT+JSON under `%LOCALAPPDATA%\Pupue\reports`; `--compare-reports` and `--report-trends` compare them.
- A panic appends a timestamp and backtrace to `%LOCALAPPDATA%\Pupue\crash.log` before the process exits; it stays local and a sanitized tail is included in a support bundle.
- See [SUPPORT.md](SUPPORT.md) for troubleshooting and what to attach, and [PERFORMANCE.md](PERFORMANCE.md) for the measured numbers and how to reproduce them.

## What is verified

- 223 automated tests (218 unit + 5 CLI), `cargo check --all-targets`, `cargo fmt --check`, release build.
- Release `--selftest --deep` on a fresh `PUPUE_DATA_DIR`: embedded config seeds, firmware bundle verifies, DPAPI round-trip, Ed25519 release manifest, SHA-256 of exe.
- A real field flash on 2026-12-23 over COM11 completed: backup saved, AVRDUDE wrote the bundle, `verify_restart` passed, and a live HID probe reported proto 5, firmware 7, build 26969, `ee_version=3`, `eeprom_ok=true`, flash 27,846 B / static RAM 1,125 B. `board_id` is optional and was not registered in that test.
- Not re-verified: hardware benchmarks and restore points against a real signature. Hardware behaviour still needs a matrix across Windows versions, DPI and monitor setups before broad deployment; see [SUPPORT.md](SUPPORT.md) and [PORT-STATUS.md](docs/rust-port/PORT-STATUS.md) for the honest checklist.

## Build from source

Host build requirements: Windows 10/11 x64, Rust 1.85+ (tested on 1.97.1), MSVC Build Tools and Windows SDK `rc.exe` (the icon/version resource is compiled by `build.rs`). Packaging and firmware staging additionally need Node.js 20+, Python 3.10+ and PlatformIO; they are not required just to build the host.

```powershell
cargo test --all-targets
cargo check --all-targets
cargo build --release
node scripts\package_release.mjs                 # signed dist + SBOM; needs the signing seed
powershell -File scripts\package_portable.ps1   # release ZIP with install/uninstall scripts
```

For a local machine where MSVC is not on PATH, `scripts\cargo.ps1` loads VS Build Tools (2019/2022) and a project-local Cargo home. `python scripts\stage_firmware_update.py` rebuilds the verified firmware bundle and updates the pinned manifest hash (needs PlatformIO or network for the first toolchain download). See [CONTRIBUTING.md](CONTRIBUTING.md).

## Security and privacy

- Ed25519 release manifest verification, pinned public key, SBOM; see [RELEASE-SECURITY.md](docs/rust-port/RELEASE-SECURITY.md).
- Windows DPAPI-protected controller key, current-user DACLs, bounded/safe file I/O, redacted reports, safe support bundle.
- No telemetry, no accounts, no background network. Local data is in `%LOCALAPPDATA%\Pupue\` (the installer defaults to `%LOCALAPPDATA%\Programs\Pupue` and writes a current-user uninstall entry and shortcuts); delete the data folder to remove local data. See [PRIVACY.md](PRIVACY.md).
- Report vulnerabilities privately via GitHub Security → Report a vulnerability ([SECURITY.md](SECURITY.md)).
- **Authenticode note:** development builds are not code-signed by a public CA; the release workflow supports an owner-supplied certificate. Always check SHA-256 and the Ed25519 manifest.

## Limitations

- Windows x64 only; one board (Leonardo/ATmega32U4 + USB Host Shield) and one Rival 3-family mouse are the tested hardware.
- Tray UI is the supported UI; rich settings editing is via `config.json` (there is no full graphical settings dialog yet). Config edits apply after restart.
- No MSI installer and no auto-update channel: `--check-update DIR` checks local files only and never installs. The downloadable GitHub release is the update channel.
- Debug PlatformIO environment exceeds flash; the production `spoof` and staged bundle fit.
- No guarantee of third-party anti-cheat acceptance. See [SECURITY.md](SECURITY.md).

## Support, licence and third parties

- [SUPPORT.md](SUPPORT.md) — troubleshooting and what to include in an issue.
- [CONTRIBUTING.md](CONTRIBUTING.md) — development setup and PR rules; [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- [PERFORMANCE.md](PERFORMANCE.md) — reference measurements.
- MIT © 2026 DR1XX. See [LICENSE](LICENSE), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and the AVRDUDE/licence files inside `assets/firmware_update/`.
- Historical release notes for 2.x–3.1.11: [docs/history/](docs/history/).
