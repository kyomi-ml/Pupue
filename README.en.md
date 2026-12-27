<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Mouse input, display tests and profiles for Windows</strong><br>Inspect an Arduino Leonardo session or open the profile editor offline.</p>
<p align="center"><a href="README.md">Русский</a> · <a href="docs/SILUNE-6.md#en">Explore 6.0.0</a> · <a href="docs/CLI.en.md">5.0.0 commands</a> · <a href="docs/DEVICES.md">Devices</a> · <a href="CHANGELOG.md">Changelog</a></p>

[![Silune 6.0.0 editor preview](media/silune-6.gif)](media/silune-6.mp4)

<p align="center"><a href="media/silune-6.mp4">Watch 6.0.0 with sound</a> · <a href="media/overview-6.png">Still image</a> · <a href="docs/SILUNE-6.md#en">Run a local build</a></p>

| Choose a version | Where to get it | What you can do |
| --- | --- | --- |
| **5.0.0 · stable** | [MSI, ZIP and checksums](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0) | Install the app, edit a profile offline or open a tray session |
| **6.0.0 · candidate** | [Build from source](#development) · [Test locally](docs/SILUNE-6.md#en) | Try Silune Lab, interactive models, widgets and personalisation. The candidate has no public release yet |

**Silune** runs in the Windows notification area. The PC reads a configured region of the screen and communicates with a Leonardo over RawHID. The firmware handles physical mouse input and device timing. The profile editor and Silune Lab work without a controller or an account.

In 6.0.0, the app, installer and Start menu shortcut all use the **Silune** name. The executable is `Silune.exe`. Your profile remains in `%LOCALAPPDATA%\Pupue` so the editor can use existing settings after an upgrade from 5.0.0.

The preview uses sample values. The 6.0.0 editor reconstructs [Finalmouse ULX Lion / Medium](docs/ULX.md) and [ZOWIE XL2586X](docs/ZOWIE.md) from dimensions without manufacturer CAD files. Windows reports the actual display mode. The project's hardware baseline is a SteelSeries Rival 3, Arduino Leonardo and USB Host Shield 2.0. [Review the evidence by device](docs/DEVICES.md).

## Try 6.0.0 without a controller

Quit any active tray session with **STOP и выход**. Open PowerShell in the installation folder or extracted ZIP and run `.\Silune.exe --silune`. The [local walkthrough](docs/SILUNE-6.md#en) shows how to use a separate test profile and how to launch a source build.

1. Select **Silune Lab → Mouse**, start a 15-second run and move, press buttons and scroll inside the test area. Compare two runs in Reports, then export a JSON, CSV, PNG or PDF summary. The rate measures events arriving at the window. USB polling requires a separate measurement.
2. Try solid colours, the gradient and the moving bar under **Silune Lab → Display**. Press `Esc` to exit the expanded view.
3. In **Settings**, choose a language, a widget size and interface sounds. Open the 3D mouse model and drag to rotate, or use the arrow keys. Press `Home` to reset the view.

## Download stable 5.0.0

The 5.0.0 release uses the former name **Pupue** for the Start menu shortcut and `pupue.exe` for its executable. Its profile editor is called Silune.

<p align="center">
  <a href="https://github.com/kyomi-ml/Silune/releases/download/v5.0.0/pupue-5.0.0-windows-x64.msi"><img alt="Download 5.0.0 MSI for Windows x64" src="https://img.shields.io/badge/Windows_x64-Download_MSI-e9eaec?style=for-the-badge&amp;labelColor=25272b"></a>
  <a href="https://github.com/kyomi-ml/Silune/releases/download/v5.0.0/pupue-5.0.0-windows-x64.zip"><img alt="Download portable 5.0.0 ZIP" src="https://img.shields.io/badge/Portable-ZIP-383a40?style=for-the-badge&amp;labelColor=25272b"></a>
</p>

[Watch 5.0.0 with sound · 18 seconds · MP4 1080p60](https://github.com/kyomi-ml/Silune/releases/download/v5.0.0/silune.mp4) · [Animated preview](assets/screenshots/silune.gif) · [Still image](assets/screenshots/overview.png)

The 5.0.0 editor is in Russian. The labels below match what you will see on screen.

<a id="choose-a-setup"></a>

## Choose a setup for 5.0.0

- **Offline editor** — extract the ZIP on Windows x64, open PowerShell in that folder and run `.\pupue.exe --silune`. WebView2 Runtime is required. Select **Подключение → Проверить подключение** for a one-time device check. Select **Открыть без платы** to continue offline.
- **Tray session** — install the MSI and open Pupue from Start. Left-click the tray icon for the editor. Right-click for pause, reconnect and other quick actions. The red control hides the editor in tray mode. Use **STOP и выход** to end the session.
- **Classic editor** — quit the tray session and run `.\pupue.exe --control-center`. This fallback does not require WebView2.

Before installing, download the matching `.sha256` sidecar from [the release](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0). The Windows packages have no Authenticode publisher signature. Checksum verification compares the local bytes with the published digest.

```powershell
$file = ".\pupue-5.0.0-windows-x64.msi"
$expected = ((Get-Content -Raw -LiteralPath "$file.sha256" -ErrorAction Stop).Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) {
    throw "File mismatch. Stop the installation and download the package again."
}
```

## Using the 5.0.0 editor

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

For 5.0.0, substitute `pupue.exe` for `Silune.exe` in the commands below.

1. Quit with **STOP и выход**. Keep the previous installer and copy the entire `%LOCALAPPDATA%\Pupue` folder to a private backup. A portable build uses the same profile location by default.
2. Install the new MSI, or extract a new ZIP into a separate directory. Do not mix files from different packages. Run `.\Silune.exe --selftest --deep` and inspect the profile with `--silune`.
3. For rollback, close the app, save any new work separately, uninstall the newer MSI and reinstall the previous version. To restore a profile, preserve the current folder and copy the backup into the original location. Use the same Windows account for protected profiles. Application rollback leaves the firmware unchanged.
4. If the board is absent, check the USB cable and end other sessions before running `.\Silune.exe --board-status`. An unconfirmed STOP requires a fresh connection and a confirmed idle state before resuming.

[CLI reference](docs/CLI.en.md) · [Support](SUPPORT.md) · [Privacy](PRIVACY.md) · [Security reports](SECURITY.md) · [Release history](CHANGELOG.md)

## Development

Use Windows x64, stable Rust MSVC, Visual Studio C++ Build Tools, Windows SDK and Node.js with npm. Firmware builds use PlatformIO. The following commands build the current checkout. To reproduce 5.0.0, use the [v5.0.0 tag](https://github.com/kyomi-ml/Silune/tree/v5.0.0) and its instructions. Run from the repository root.

```powershell
npm ci --prefix frontend
node --test (Get-ChildItem frontend -File -Filter *.test.mjs).FullName
npm run build --prefix frontend
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --version | Out-String
```

Cargo retains the package name `pupue` for compatibility. Packaging gives the executable its installed name, `Silune.exe`. Both builds report `Silune 6.0.0` when run with `--version`.

[Open the built editor with a separate test profile](docs/SILUNE-6.md#en). To preview the website, run `node site/build.mjs`, then `node --test site/test.mjs` and open `site/dist/index.html`. [Website build guide](site/README.md)

Compare both films in `site/dist/features/index.html` with **Watch 5.0** and **Preview 6.0**. [6.0.0 film with sound · 48 seconds · 1080p](media/silune-6.mp4)

## Your first contribution

1. Read the [contribution guide](CONTRIBUTING.md) and pick a small change. Hardware reports are welcome. Use the [device catalogue and form](docs/DEVICES.md) to record the exact model, connection and observed outcome.
2. Create a topic branch in your fork. Edit maintained frontend sources in `frontend/` and rebuild the editor. For a bug fix, include a regression test that demonstrates the issue.
3. In the pull request describe the change, commands run and remaining limitations. Include a screenshot using sample data for visual changes. Remove serial numbers, profiles, usernames and private paths.

## Project references

[Frontend and physical button tests](frontend/README.md) · [MSI packaging](packaging/msi/README.md) · [Release workflow](RELEASING.md) · [Performance](PERFORMANCE.md) · [Verification and limitations](docs/engineering/QA-5.0.0.md)

Silune is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [frontend licenses](frontend/LICENSES.txt). Use `Silune.exe --licenses` for a local copy.
