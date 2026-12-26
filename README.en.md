<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune <sup>5.0.0</sup></h1>
<p align="center"><strong>The Windows editor for Pupue</strong><br>Manage profiles, check a USB mouse and inspect an Arduino Leonardo session.</p>
<p align="center"><a href="https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.msi">Download MSI</a> · <a href="https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.zip">Portable ZIP</a> · <a href="https://github.com/kyomi-ml/Pupue/releases/tag/v5.0.0">Checksums and all files</a> · <a href="README.md">Русский</a></p>

[![Silune window and capture settings](assets/screenshots/silune.gif)](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/silune.mp4)

[Watch with sound · 18 seconds · MP4 1080p60](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/silune.mp4) · [Static preview](assets/screenshots/overview.png)

Pupue runs in the Windows notification area. The PC reads a configured region of the screen and communicates with a Leonardo over RawHID. The firmware handles physical mouse input and device timing. The Silune editor works offline and requires no account. Its interface is in Russian. The labels below match what you will see on screen.

The preview uses sample values. Finalmouse ULX and ZOWIE XL2586X are illustrations. Windows reports the actual display mode. The project's hardware baseline is a SteelSeries Rival 3, Arduino Leonardo and USB Host Shield 2.0.

## Choose a setup

- **Offline editor** — extract the ZIP on Windows x64, open PowerShell in that folder and run `.\pupue.exe --silune`. WebView2 Runtime is required. Select **Подключение → Проверить подключение** for a one-time device check. Select **Открыть без платы** to continue offline.
- **Tray session** — install the MSI and open Pupue from Start. Left-click the tray icon for the editor. Right-click for pause, reconnect and other quick actions. The red control hides the editor in tray mode. Use **STOP и выход** to end the session.
- **Classic editor** — quit the tray session and run `.\pupue.exe --control-center`. This fallback does not require WebView2.

Before installing, download the matching `.sha256` sidecar from [the release](https://github.com/kyomi-ml/Pupue/releases/tag/v5.0.0). The Windows packages have no Authenticode publisher signature. Checksum verification compares the local bytes with the published digest.

```powershell
$file = ".\pupue-5.0.0-windows-x64.msi"
$expected = ((Get-Content -Raw -LiteralPath "$file.sha256").Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) {
    throw "File mismatch. Stop the installation and download the package again."
}
```

## Using the editor

| Section | Workflow |
| --- | --- |
| Обзор | Check the reported board, firmware, protocol and capture area. The offline editor leaves live fields blank. |
| Триггер | Select a monitor, position the region and review colour and timing fields. Display refresh and capture rates are independent. |
| Наведение / Отдача | Review the two independent feature groups. Runtime use requires the corresponding firmware v8 capability. |
| Профили | Save a named preset, review an import, or inspect a prior profile revision. |
| Диагностика | Compare sessions and review the contents of a support archive before sharing. |
| Прошивка | Review the device state, backup and confirmation steps. Cancel before the write if the board is unexpected. |
| Настройки | Set scale, movement, transparency, the background wave, sound and startup preferences. Choose **Открыть** under **Компактное окно** for the small view. |

`Ctrl+K` opens search, `Ctrl+S` applies changes, and `Ctrl+Z` / `Ctrl+Y` move through draft history. Use the arrow keys while the group of tabs has focus. To discard changes choose **Отменить**. If the file changed on disk, review conflicts before applying the draft.

![Display and region controls](assets/screenshots/capture.png)

## Upgrade and recovery

1. Quit with **STOP и выход**. Keep the previous installer and copy the entire `%LOCALAPPDATA%\Pupue` folder to a private backup. A portable build uses the same profile location by default.
2. Install the new MSI, or extract a new ZIP into a separate directory. Do not mix files from different packages. Start `pupue.exe --selftest --deep` and inspect the profile with `--silune`.
3. For rollback, close the app, save any new work separately, uninstall the newer MSI and reinstall the previous version. To restore a profile, preserve the current folder and copy the backup into the original location. Use the same Windows account for protected profiles. Application rollback leaves the firmware unchanged.
4. If the board is absent, check the USB cable and end other sessions before running `pupue.exe --board-status`. An unconfirmed STOP requires a fresh connection and a confirmed idle state before resuming.

[CLI reference](docs/CLI.en.md) · [Support](SUPPORT.md) · [Privacy](PRIVACY.md) · [Security reports](SECURITY.md) · [Release history](CHANGELOG.md)

## Development

Use Windows x64, stable Rust MSVC, Visual Studio C++ Build Tools, Windows SDK and Node.js with npm. Firmware builds use PlatformIO. From the repository root run

```powershell
npm ci --prefix frontend
npm run build --prefix frontend
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --silune
```

[Frontend and physical button tests](frontend/README.md) · [MSI packaging](packaging/msi/README.md) · [Release workflow](RELEASING.md) · [Performance](PERFORMANCE.md) · [Verification and limitations](docs/engineering/QA-5.0.0.md)

Pupue 5.0.0 is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [frontend licenses](frontend/LICENSES.txt). Use `pupue.exe --licenses` for a local copy.
