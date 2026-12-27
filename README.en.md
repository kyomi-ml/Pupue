<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Mouse and display tests, profiles and Arduino Leonardo diagnostics for Windows</strong></p>
<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v7.0.2/Silune-7.0.2-windows-x64.msi"><strong>Download Silune 7.0.2 · Windows x64</strong></a>　·　<a href="README.md">Русский</a></p>

[![Silune 7.0.0 desktop overview with sample data](media/overview-7.png)](docs/SILUNE-7.md#en)

<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/silune-6.mp4">6.0 · Video with sound · 48 s · 1080p60</a>　·　<a href="#screenshots">Screenshots</a>　·　<a href="docs/SILUNE-7.md#en">User guide</a>　·　<a href="CHANGELOG.md">Changelog</a></p>

[Website](https://kyomi-ml.github.io/Silune/) · [15-second video with sound](https://kyomi-ml.github.io/Silune/assets/silune-short.mp4) · [Windows CI](https://github.com/kyomi-ml/Silune/actions/workflows/ci.yml) · [Download checks](#verify)

**Silune 7.0.2 for Windows** fixes stray clicks after a Lab target disappears. The report shows when the last click arrived and when capture first saw a frame without a match. The Windows package works with your existing controller and contains no firmware image or programmer. [Guide for 7.0.2](docs/SILUNE-7.md#en) · [Try your mouse in the browser](https://kyomi-ml.github.io/Silune/lab/)

**Silune** shows which movements, button presses and scroll events reach your Windows application. Use Silune Lab to compare two mouse tests or inspect your display with solid colours. The profile editor and Lab run locally without a controller or an account.

With a compatible Arduino Leonardo, Silune runs in the Windows notification area. The PC reads a selected region of the screen and the board handles mouse input. Overview shows the connection state, firmware version and protocol.

<!-- downloads -->
## Download Silune 7.0.2

[**Download the Windows x64 MSI**](https://github.com/kyomi-ml/Silune/releases/download/v7.0.2/Silune-7.0.2-windows-x64.msi) to install or upgrade Silune. Open Silune from Start. The editor requires Microsoft Edge WebView2 Runtime.

**Upgrading from Pupue?** Save your changes, quit through **STOP и выход** in the tray menu and make a private backup of `%LOCALAPPDATA%\Pupue`. Keep your previous installer. [Upgrade and recovery](#upgrade-and-recovery)

<a id="verify"></a>
<details>
<summary>Verify a download before you run it</summary>

The MSI has no Authenticode publisher signature. Open PowerShell in your download folder and check the file before running it.

```powershell
$file = ".\Silune-7.0.2-windows-x64.msi"
$expected = 'f0f0fbab2094dc84b29d5a72959e8f2808493f5dbd93254a930598810edbf495'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Checksum mismatch. Do not run this file." }
"SHA-256 matches"
```

To verify the build with GitHub CLI, run `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v7.0.2`. The [release records](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v7.0.2) include the signed build manifest, dependency inventory and MSI checksum.

</details>
<!-- /downloads -->

## Choose a setup

- **First launch.** Open Silune from Start after installing the MSI. With a fresh profile, the welcome tour lets you choose a language, review detected devices and set the scale.
- **Tray session.** A returning user may see Silune in the tray. Left-click its icon to open the editor. Right-click for quick actions.
- **Offline editor.** Quit any active tray session and run the following command in PowerShell from the application folder. Choose **Connection → Check connection** for a one-time board status check. The [user guide](docs/SILUNE-6.md#en) shows how to use a separate test profile.

```powershell
.\Silune.exe --silune
```

### First steps

1. **Test your mouse.** In **Silune Lab → Mouse**, choose 15 seconds and select **Start**. Move, press buttons and scroll inside the test area. Save the result in **Reports**, run the test again and compare the two records.
2. **Inspect your display.** In **Silune Lab → Display**, try solid colours, the gradient and the moving bar. Press `Esc` to exit the expanded view.
3. **Save a profile.** In **Profiles**, name your preset and add tags or notes. On import, choose individual fields, review the draft and select **Apply**.

## Check a connected board in 7.0.2

Open **Silune Lab → Pixel** in a live session. Hold XButton 2 over the light pad until the release prompt. Six stages check the center of the detection zone and the first pixel outside it. See the [test window](media/pixel-window-7.png) and [example report with sample data](media/pixel-7.png).

Look for zero clicks in rows 4 and 6. Expand the last-click row to compare both removals. When a click and the start of removal share a millisecond, the report shows “<1 ms before” or “<1 ms after”.

After a timeout, the editor and tray show **Monitoring only**. Wait for the board to reconnect, release the activation button and choose **Check and resume**. If STOP is unconfirmed, check the board connection first.

## Screenshots

| [Overview](media/overview-7.png) | [Silune Lab](media/lab-7.png) |
| --- | --- |
| [![Connection state and device details](media/overview-7.png)](media/overview-7.png) | [![Input testing in Silune Lab](media/lab-7.png)](media/lab-7.png) |
| **[Profiles](media/profiles-7.png)** | **[Settings](media/settings-7.png)** |
| [![Named presets and folders](media/profiles-7.png)](media/profiles-7.png) | [![Scale, compact window, language and sound settings](media/settings-7.png)](media/settings-7.png) |

The [6.0 video](media/silune-6.mp4) and screenshots use sample data. The Finalmouse ULX and ZOWIE XL2586X are static illustrations. Windows reports your actual display mode. The project's reference setup uses a SteelSeries Rival 3, Arduino Leonardo and USB Host Shield 2.0. [Device catalogue and test coverage](docs/DEVICES.md)

**Reading the numbers.** The display refresh rate measures screen updates per second. Capture FPS controls how often the app reads a region. The Silune Lab **Events / s** metric describes the motion events delivered to the window. Measuring USB polling requires a separate test. [Measurement notes and exports](docs/LAB.md)

### Quick actions

| Task | Where to find it |
| --- | --- |
| Find and apply a setting | `Ctrl+K` opens search, `Ctrl+S` applies a draft, `Ctrl+Z` and `Ctrl+Y` undo and redo changes |
| Compare results | Open **Silune Lab → Reports**. Export a summary as JSON, CSV, PNG or PDF |
| Shrink the window | In **Settings**, choose a widget size and open the compact window. The options are Nano, Mini, Compact and Classic |
| Check frame timing | In **Diagnostics**, start a three-second sample of frame intervals and host process activity |
| Check for updates | Choose a channel in **Settings** and start a manual check |

## Upgrade and recovery

Close Silune before upgrading and copy `%LOCALAPPDATA%\Pupue` to a private folder. Silune 7.0.2 also saves `upgrade-backups\before-v7.0` on first normal launch with an existing valid profile. This checkpoint contains portable settings and available desktop preferences, window placement, presets and drafts. Keep a separate full backup for local credentials and Lab results.

Silune uses `Silune.exe`. The MSI installs to `%LOCALAPPDATA%\Programs\Silune` by default. Silune uses the existing `%LOCALAPPDATA%\Pupue` data folder. Leave it in place.

1. Back up your profile, then run the new MSI over an earlier MSI installation.
2. Run `.\Silune.exe --selftest --deep` in the application folder. Open `.\Silune.exe --silune` to review your profile. If the editor offers to recover a draft, check the changes before applying them.
3. To roll back, quit Silune and save new work separately. Uninstall the current MSI and reinstall the previous one. If necessary, restore your backup under the same Windows account. [Version 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0) uses `pupue.exe`.

An application update leaves the board firmware untouched. During a tray session, the red control hides the editor. Choose **STOP и выход** in the tray menu to end the session.

## Troubleshooting

- **Editor unavailable.** Check the WebView2 Runtime. Once the tray session has ended, run `.\Silune.exe --control-center` for the classic editor.
- **Need diagnostics?** Run `.\Silune.exe --doctor` in the application folder. To check a connected board separately, end other sessions and run `.\Silune.exe --board-status`.
- **STOP unconfirmed.** Keep the session paused, check the USB connection and wait for confirmation before resuming.

[Support](SUPPORT.md) · [CLI reference](docs/CLI.en.md) · [Privacy](PRIVACY.md) · [Report a bug](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Security](SECURITY.md)

## Development

Use Windows x64, stable Rust MSVC, Visual Studio C++ Build Tools, Windows SDK and Node.js with npm. Firmware builds use PlatformIO. Close Silune before running tests so the profile lock is free. Run the following from the repository root.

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

Cargo keeps the target name `pupue`. Packaging renames the executable to `Silune.exe`. To reproduce version 7.0.2, use the [v7.0.2 tag](https://github.com/kyomi-ml/Silune/tree/v7.0.2). To preview the website, run `node site/build.mjs`, then `node --test site/test.mjs` and open `site/dist/index.html`.

Read the [contribution guide](CONTRIBUTING.md) before your first change. Include a regression test with a fix and a screenshot with sample data for visual changes. Remove serial numbers, profiles and private paths from examples.

[Architecture](docs/engineering/ARCHITECTURE.md) · [Frontend](https://github.com/kyomi-ml/Silune/blob/master/frontend/README.md) · [Website](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [MSI packaging](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Release workflow](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

## Licenses

Silune is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [frontend licenses](frontend/LICENSES.txt). Use `Silune.exe --licenses` for a local copy.
