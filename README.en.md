# Pupue 4.0.0

<p align="center">
  <a href="https://github.com/kyomi-ml/Pupue/actions/workflows/ci.yml"><img src="https://github.com/kyomi-ml/Pupue/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/kyomi-ml/Pupue/releases/latest"><img src="https://img.shields.io/github/v/release/kyomi-ml/Pupue?style=flat-square" alt="GitHub Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/kyomi-ml/Pupue?style=flat-square" alt="GPL-3.0-or-later License"></a>
</p>

<p align="center"><img src="assets/branding/banner.png" alt="Pupue — Windows tray controller and firmware for SteelSeries Rival 3 / Leonardo" width="100%"></p>

**Pupue** is a Windows tray application plus C++ firmware for the **SteelSeries Rival 3 + Leonardo board** stack (ATmega32U4 + USB Host Shield 2.0). The Windows side watches a small screen area (5×8 px in the shipped default profile; 5×10 when zone dimensions are unset), detects a configured colour and sends “colour present / absent” to the board over a protected RawHID channel. The board owns the gate button, click delay, hold, rate limit and colour TTL; if the board link is lost, capture continues locally.

The Windows application and firmware work as one product: Windows handles screen capture, the tray UI, diagnostics and firmware updates; the board enforces the physical gate, timing and clicks. The **protocol v5 / firmware v8** contract and profile format are stable. Firmware changes (EEPROM v3 with v1/v2 migration, edge-latch through TTL, hold-interval lower bound, accepted/refused click counters) are listed in [CHANGELOG.md](CHANGELOG.md).

> **Experimental branch `feature/unibot-aim-assist`.** Adds a Unibot-inspired aimbot: HSV target detection in a FOV, smooth aiming and recoil, with all mouse movement going only through `CMD_AIM_MOVE` → Arduino firmware while the existing colour trigger stays unchanged. The Unibot port is GPL-3.0-or-later, so this branch as a whole is GPL-3.0-or-later; the original Pupue 4.0.0 on `main` remains MIT. Details: [docs/engineering/AIMBOT.md](docs/engineering/AIMBOT.md).

## Status

- Core covered by tests: protocol, config and v2/v3/v4 seals, DPAPI, profiles and history, detector, GDI capture, Win32 HID, diagnostics, reports, mouse benchmarks, Hardware Lab, power diagnostics, firmware formats, recovery and restore points.
- `cargo test --all-targets` — **249 tests** (244 unit + 5 CLI integration), all passing; `cargo check --all-targets` clean; `cargo clippy --all-targets -- -D warnings` clean.
- **One exe:** `dist/pupue.exe` (≈18.2 MiB, x64 Windows), self-contained. It embeds the default profile and the verified firmware bundle; `dist/` also contains metadata (`pupue.release.json` with an Ed25519 signature, `pupue.exe.sha256`, `pupue.sbom.json`), the MSI, the portable ZIP and their `.sha256` files. A single `pupue.exe` still works, but the MSI is recommended for normal users.
- **Tray-only UI:** no TUI and no application window. The tray menu has Pause/Resume, Trigger, Next gate, Diagnostics report, Open config.json, Open reports, Open flash.log, Build support bundle, Firmware Leonardo, Show status, How to use, Check for updates, Open GitHub Releases, Sounds on/off, Autostart on/off and Close; state is shown in the tooltip and balloon notifications. Everything else is available through CLI flags. The first launch shows a one-time onboarding balloon (marker `%LOCALAPPDATA%\Pupue\onboarding-v1`).
- **Event Horizon sounds:** 14 embedded WAV clips for start/close, tray menu, pause/resume, trigger on/off, success/warning/error, update available and the sound toggle. Disable via tray **Sounds on/off** or `"sound_enabled": false` in `config.json`; mapping — [SOUNDS.md](docs/engineering/SOUNDS.md).
- **Autostart:** the tray **Autostart on/off** item (with a check mark for state) creates or removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Pupue`; disabling also removes a Startup-folder shortcut if present. Works for MSI and portable installs; the change applies immediately and persists across restarts.
- Architecture and project state: [ARCHITECTURE.md](docs/engineering/ARCHITECTURE.md), [STATUS.md](docs/engineering/STATUS.md).
- Independent audit and prioritised improvements: [IMPROVEMENTS.md](docs/engineering/IMPROVEMENTS.md).
- Research and audit inputs: [analysis-core.md](docs/engineering/analysis-core.md), [analysis-runtime-ui.md](docs/engineering/analysis-runtime-ui.md), [analysis-ops.md](docs/engineering/analysis-ops.md).

## Installation

Pupue 4.0.0 is published on [GitHub Releases](https://github.com/kyomi-ml/Pupue/releases) in three forms: the **recommended MSI installer**, the portable ZIP and a standalone `pupue.exe`. There is no auto-update: install a newer release over the old one manually.

### MSI (recommended)

Download `pupue-4.0.0-windows-x64.msi` and `pupue-4.0.0-windows-x64.msi.sha256`, compare the first column of the `.sha256` file, then run the MSI — the standard Windows installer wizard opens. That is installer UI; after launch the application opens no windows and lives strictly in the system tray.

- The package is a **WiX 3.14.1** per-user MSI: no administrator rights are required, and files go to `%LOCALAPPDATA%\Programs\Pupue` by default.
- Default features: `MainFeature` (application, documentation, firmware tools) and `StartMenuShortcutFeature` — `Start Menu\Programs\Pupue\Pupue.lnk`.
- Optional features: `DesktopShortcutFeature` (desktop shortcut) and `AutostartFeature` (Startup-folder shortcut). Select them with `ADDLOCAL`, including the full feature set you need, for example:

  ```powershell
  msiexec /i .\pupue-4.0.0-windows-x64.msi ADDLOCAL=MainFeature,StartMenuShortcutFeature,DesktopShortcutFeature,AutostartFeature
  ```

- Close a running Pupue from the tray before installing or upgrading: the MSI does not stop the process itself. The profile, logs and firmware backups in `%LOCALAPPDATA%\Pupue` are not touched by install, upgrade or uninstall.
- Uninstall from **Settings → Apps → Pupue**. Installed files and shortcuts are removed; data in `%LOCALAPPDATA%\Pupue` stays (delete it manually if you no longer need it).
- The MSI, like `pupue.exe`, gets an Authenticode signature only when the owner certificate is configured in the release workflow. Check `.msi.sha256`; the Ed25519 `pupue.release.json` covers `pupue.exe` and its metadata, not the MSI.

### Portable ZIP and install.ps1

`pupue-4.0.0-windows-x64.zip` (+ `.zip.sha256`) contains `pupue.exe`, metadata, documentation, images and install/uninstall scripts:

1. Extract the ZIP anywhere.
2. Run `install.cmd`, or `powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1`. By default it installs to `%LOCALAPPDATA%\Programs\Pupue`, creates a current-user Start Menu shortcut and registers Pupue in **Settings → Apps**. The installer verifies `pupue.exe` against `pupue.exe.sha256` when that sidecar is present.
3. Optional switches: `-InstallDir PATH`, `-StartWithWindows`, `-DesktopShortcut`, `-NoLaunch`, `-NoStartMenu`, `-NoRegistry`, `-Force` (stop a running Pupue), `-SourceDir PATH`.
4. From the repository: `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -SourceDir dist`.
5. Uninstall from **Settings → Apps → Pupue**, or run `uninstall.cmd` / `uninstall.ps1` in the install folder. Profile, logs and firmware backups in `%LOCALAPPDATA%\Pupue` are kept unless `-RemoveData` is passed.

The scripts are [install.ps1](scripts/install.ps1), [install.cmd](scripts/install.cmd), [uninstall.ps1](scripts/uninstall.ps1), [uninstall.cmd](scripts/uninstall.cmd). Installation is optional: `pupue.exe` is still a portable single file.

## Quick start

1. Run `pupue.exe`; it creates `%LOCALAPPDATA%\Pupue\config.json` from the embedded default and lives in the notification area. The first launch shows a one-time onboarding balloon and writes `%LOCALAPPDATA%\Pupue\onboarding-v1`; the balloon is not shown again. Pin the icon under Windows 11’s `^` overflow if needed.
2. Right-click the tray icon: the dark menu (uxtheme) has Pause/Resume, Trigger, Next gate, Diagnostics report, Open config, Open reports, Open `flash.log`, Build support bundle, Firmware, Show status, How to use, Check for updates, Open GitHub Releases, Sounds on/off, Autostart on/off and Close.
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
pupue.exe --check-update [SOURCE] | --check-release | --rollback-app VERSION NEW_FOLDER
```

Defaults: tray mode; no arguments needed. `--seconds N` runs bounded headless capture and exits. `--dry-run` never sends commands to the board. `--config PATH` overrides the AppData config location. `--report-trends` without arguments uses the last 20 reports. `--check-update` without an argument checks `updates\` next to the application; it only verifies a signed release manifest in a local folder and never downloads or installs anything. There is no network auto-update.

## Profiles and protocol compatibility

- `config.json` schema 1 is read with the same defaults, ranges, warnings and preservation of unknown/retired keys.
- v2/v3/v4 seals and the legacy unversioned digest are verified with canonical JSON (`sort_keys=True`, `ensure_ascii=True`, default separators). Protocol v5 and seal golden vectors are pinned by tests; the root `config.json` seal is checked by `--selftest`.
- `auth_key_protected` (DPAPI, user scope, UI forbidden) is read and saved; conflicting `auth_key` + `auth_key_protected` is rejected. With a broken primary and a protected `.bak`, DPAPI mode survives the next `save`.
- Profile history (up to 20 revisions), presets, portable transfer and restore points keep their names/limits; writes go through the named profile mutex and atomic replace with `.bak`.
- The protocol v5 command/timing layout and firmware v8 contract are stable; older v7 boards are accepted only with `aim_enabled=false`. `--stock` selects 0x2341:0x8036 and stock key 0x5EED1234.

## Architecture in brief

`src/` is one library `pupue` plus a thin `main.rs`. Pure modules (codec, config, integrity, detect, diagnostics, trend, profiles, power_diagnostics, firmware formats, release) do not depend on UI state; Windows adapters (screen, win_hid, hidlink, hotkeys, priority, wintimer, console_input, tray) encapsulate Win32; `runner.rs` is the single owner of HID/capture/session, while `tray.rs`/`terminal_panel.rs` are the tray and headless shells. See [ARCHITECTURE.md](docs/engineering/ARCHITECTURE.md).

## Limitations

- **UI:** tray only; there is no full graphical settings editor or graph view — settings are edited in `config.json` and apply after a restart.
- **Journal/health/trend:** aggregate journal, `--history` and `--replay`; no full 90-second history or automatic rollups.
- **Signing and updates:** Authenticode for the exe and MSI is present only when the owner-supplied certificate is configured; `--check-update` never downloads or installs, and there is no auto-update. The Ed25519 manifest covers `pupue.exe` and its metadata.
- **Hardware:** a real flash and live probe were verified on 2026-12-23; hardware benchmarks, `--hardware-lab`, mouse-bench/check/test, `--register-board`, soak and restore points against a real signature were not run.
- **Firmware:** the debug PlatformIO environment exceeds flash; the production `spoof` and staged bundle fit. Click timing is verified by protocol/tests, not on a live game.

## Build from source

Host build requirements: Windows 10/11 x64, Rust 1.85+ (tested on 1.97.1), MSVC Build Tools and Windows SDK `rc.exe` (the icon/version resource is compiled by `build.rs`). Packaging and firmware staging additionally need Node.js 20+, Python 3.10+ and PlatformIO; they are not required just to build the host.

```powershell
cargo test --all-targets
cargo check --all-targets
cargo build --release
node scripts\package_release.mjs                 # signed dist + SBOM; needs the signing seed
powershell -File scripts\build_msi.ps1            # MSI via WiX 3.14.1
powershell -File scripts\package_portable.ps1   # release ZIP with install/uninstall scripts
powershell -File scripts\build_msi.ps1           # MSI via WiX 3.14.1
```

`scripts\build_msi.ps1` builds the MSI: on first use it downloads **WiX 3.14.1** (SHA-256 pinned) into `%TEMP%\pupue-wix314` (archive `%TEMP%\wix314-binaries.zip`), stages the payload, then runs `heat` → `candle` → `light`. The installer source is [packaging/msi/Pupue.wxs](packaging/msi/Pupue.wxs); the result is `dist/pupue-4.0.0-windows-x64.msi` plus `.msi.sha256`. The first run needs network access; no administrator rights are required.

For a local machine where MSVC is not on PATH, `scripts\cargo.ps1` loads VS Build Tools (2019/2022) and a project-local Cargo home. `python scripts\stage_firmware_update.py` rebuilds the verified firmware bundle and updates the pinned manifest hash (needs PlatformIO or network for the first toolchain download). See [CONTRIBUTING.md](CONTRIBUTING.md).

## What is verified

- 249 automated tests (244 unit + 5 CLI), `cargo check --all-targets`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, release build.
- Release `--selftest --deep` on a fresh `PUPUE_DATA_DIR`: embedded config seeds, firmware bundle verifies, DPAPI round-trip, Ed25519 release manifest, SHA-256 of exe.
- A real field flash on 2026-12-23 over COM11 completed: backup saved, AVRDUDE wrote the bundle, `verify_restart` passed, and a live HID probe reported proto 5, firmware 7, build 26969, `ee_version=3`, `eeprom_ok=true`, flash 27,846 B / static RAM 1,125 B. `board_id` is optional and was not registered in that test.
- Not re-verified: hardware benchmarks and restore points against a real signature. Hardware behaviour still needs a matrix across Windows versions, DPI and monitor setups before broad deployment; see [SUPPORT.md](SUPPORT.md) and [STATUS.md](docs/engineering/STATUS.md) for the honest checklist.

## Security and privacy

- Ed25519 release manifest verification, pinned public key, SBOM; see [RELEASE-SECURITY.md](docs/engineering/RELEASE-SECURITY.md).
- Windows DPAPI-protected controller key, current-user DACLs, bounded/safe file I/O, redacted reports, safe support bundle.
- No telemetry, no accounts, no background network. Local data is in `%LOCALAPPDATA%\Pupue\` (installers default to `%LOCALAPPDATA%\Programs\Pupue` and write current-user uninstall entries and shortcuts); uninstalling keeps the data folder. See [PRIVACY.md](PRIVACY.md).
- Report vulnerabilities privately via GitHub Security → Report a vulnerability ([SECURITY.md](SECURITY.md)).
- **Authenticode note:** development builds of the exe and MSI are not code-signed by a public CA; the release workflow signs both only when an owner-supplied certificate is configured. Always check the relevant `.sha256`, the MSI hash and the Ed25519 manifest.

## Support, licence and third parties

- [SUPPORT.md](SUPPORT.md) — troubleshooting and what to include in an issue.
- [CONTRIBUTING.md](CONTRIBUTING.md) — development setup and PR rules; [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- [PERFORMANCE.md](PERFORMANCE.md) — reference measurements.
- GPL-3.0-or-later for this branch (original Pupue MIT text: [LICENSE-MIT-PUPUE.txt](LICENSE-MIT-PUPUE.txt)). See [NOTICE-UNIBOT.md](NOTICE-UNIBOT.md), [LICENSE](LICENSE), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and the AVRDUDE/licence files inside `assets/firmware_update/`.
- Archive of notes for earlier releases: [docs/history/](docs/history/) and [legacy/README.md](legacy/README.md).
