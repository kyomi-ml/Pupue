<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Record a window, isolate audio tracks and keep the original video on your PC</strong></p>
<p align="center"><strong>Silune 0.8.3 · Studio Preview</strong></p>

[Silune 1.0.0 roadmap (in Russian)](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md) · [Release and installer versions](https://github.com/kyomi-ml/Silune/blob/master/docs/RELEASE-ARCHIVE.md)

**Studio Preview** adds local H.264 recording, automatic audio separation and a silent recording test. In the main Silune menu choose **Recording**. To check the encoder, go to **Silune Lab → Test recording**. No board, account or network is required. [Recording guide](docs/STUDIO.md#en)

<p align="center"><a href="docs/STUDIO.md"><img src="media/studio-en.png" width="832" alt="The Silune home screen with source selection and recording controls"></a></p>

In **Recording → Mixer**, choose a game, voice chat and microphone. Your MP4 contains a full mix for playback and separate tracks for editing. Keep a conversation out of the mix, save it on a separate track or enable push to talk. [Set up the mixer](docs/STUDIO.md#mixer-en).

Choose 15 seconds to 20 minutes under **Recording → Instant replay**. Use **Save clip** under the timer to save recent footage with separate audio tracks. You can also keep the full recording. The download below tracks the last verified installer. Studio versions below 1.0.0 are marked Pre-release on GitHub.

Open **Recording → Shortcuts** to bind a short press to a 15-second clip and a 600 ms hold on the same keys to a longer replay. Choose **While held** for momentary recording. You can set the delay and clip length independently.

<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v0.8.2/Silune-0.8.2-windows-x64.msi"><strong>Download MSI 0.8.2 · Windows x64</strong></a>　·　<a href="README.md">Русский</a></p>

<p align="center"><a href="#quick-start">Quick start</a>　·　<a href="#single-pixel-test">Test a connected board</a>　·　<a href="#screenshots">Screenshots</a>　·　<a href="https://kyomi-ml.github.io/Silune/assets/silune-short.mp4">Video with sound</a></p>

[![Silune Lab shows the clicks recorded in each of six test phases. Sample data](media/pixel-7.png)](#single-pixel-test)

**The colour trigger** checks a small area of your screen for a colour. While you hold the activation button, a compatible controller can send clicks when the colour matches. Silune Lab lets you check both parts of the response. Did a click arrive when the dot appeared? Did the clicks stop when it disappeared?

The **colour trigger** is the only remaining mouse automation. Aim assist and recoil control have been removed along with their settings, shortcuts and commands. You control the pointer. The profile editor, mouse tests and display checks run locally without a controller or an account.

[Website](https://kyomi-ml.github.io/Silune/) · [Try your mouse in the browser](https://kyomi-ml.github.io/Silune/lab/) · [Changelog](CHANGELOG.md) · [Windows CI](https://github.com/kyomi-ml/Silune/actions/workflows/ci.yml) · [Download checks](#verify)

For the previous version, see the [Silune 7.0.2 guide](https://github.com/kyomi-ml/Silune/blob/v0.7.2/docs/SILUNE-7.md#en).

<!-- downloads -->
## Download MSI 0.8.2

[**Download the Windows x64 MSI**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.2/Silune-0.8.2-windows-x64.msi) to install or upgrade Silune. Open Silune from Start. The editor requires Microsoft Edge WebView2 Runtime.

**Upgrading from Pupue?** Save your changes, quit through **STOP и выход** in the tray menu and make a private backup of `%LOCALAPPDATA%\Pupue`. Keep your previous installer. [Upgrade and recovery](#upgrade-and-recovery)

<a id="verify"></a>
<details>
<summary>Verify a download before you run it</summary>

The MSI has no Authenticode publisher signature. Open PowerShell in your download folder and check the file before running it.

```powershell
$file = ".\Silune-0.8.2-windows-x64.msi"
$expected = 'e43e68fd920a07806c7736f5d5e17dca8b43c0f4398cf008df0e817f38f298e5'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Checksum mismatch. Do not run this file." }
"SHA-256 matches"
```

To verify the build with GitHub CLI, run `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.2`. The [release records](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v0.8.2) include the signed build manifest, dependency inventory and MSI checksum.

</details>
<!-- /downloads -->

## Quick start

Open **Silune → Recording**. Check the output directory, choose a window and enable only the audio you want. With two or more sources, the MP4 contains both the mix and the separate tracks. **Test recording** in Lab creates a reference recording without capturing your screen. [Recording guide](docs/STUDIO.md#en)

### Colour trigger

[![Colour trigger settings](media/trigger-7.png)](media/trigger-7.png)

1. **Open Silune from Start.** On a fresh profile, choose a language and scale. If the editor is hidden, click the tray icon. Right-click to reopen Silune or stop and exit.
2. **Check Overview.** With a controller connected, you can see its connection state, firmware version and protocol. A live session needs a compatible board that is already set up and a mouse connected to it. [Tested devices](docs/DEVICES.md)
3. **Open Trigger.** Check the three tabs below. For your first test, choose XButton 2 and turn off always-on mode. Select **Apply**.
4. If you are in the offline editor, close it and start Silune again from the Start menu. In the live session, check that the board is connected and the trigger is on. If paused, release XButton 2 and select **Resume**.
5. **Go to Silune Lab → Pixel.** Centre the main window on the detection area, then select **Start test** and follow the prompts. Press `Esc` to cancel the test.

| Tab | What to set | What to check |
| --- | --- | --- |
| **Capture** | Display, area size, position, capture rate, colour and tolerance | Check the display number, area size and colour shown in Lab |
| **Activation** | Trigger mode and activation button | Check that the selected button is the one you hold |
| **Timing** | Colour signal lifetime and repeat interval | Compare your interval with the mean interval in the report |

**Without a controller**, quit the tray session and run `.\Silune.exe --silune` in PowerShell from the application folder. Create a profile or open **Silune Lab → Mouse**. Move inside the test pad, press buttons and scroll the wheel. The offline editor also offers a one-time **Connection → Check connection** action.

## Single-pixel test

Start a live session with a controller and enable the colour trigger. Place the pointer on the light pad in the [test area](media/pixel-window-7.png). Hold **XButton 2** until asked to release it. Keep the mouse still and avoid pressing the left button. The window counts manual clicks too.

| Phases | What appears | Expected clicks |
| --- | --- | --- |
| 1 and 2 | A blank area, then a dot outside the zone | 0 in each phase |
| 3 and 5 | The dot appears at the centre twice | At least 1 each time |
| 4 and 6 | The dot disappears after each pass | 0 after each removal |

Expand **Last click relative to removal**. The first pass is on the left and the second on the right. `<1 ms before` means the click arrived before removal began. `<1 ms after` counts as a false click. The report separately records when the PC sent the clear signal and when capture first saw a blank frame. [Test procedure](docs/SILUNE-7.md#en)

## Screenshots

| [Overview](media/overview-7.png) | [Silune Lab](media/lab-7.png) |
| --- | --- |
| [![Connection state and device details](media/overview-7.png)](media/overview-7.png) | [![Input test in Silune Lab](media/lab-7.png)](media/lab-7.png) |
| **[Profiles](media/profiles-7.png)** | **[Settings](media/settings-7.png)** |
| [![Named presets and folders](media/profiles-7.png)](media/profiles-7.png) | [![Scale, language and sound settings in the previous release](media/settings-7.png)](media/settings-7.png) |

Screenshots use sample data. Windows reports your display mode. **Events / s** in Lab measures motion events received by the window. [Measurement notes](docs/LAB.md) · [7.1 preview with sound](media/silune-short.mp4) · [Download the 6.0 video](https://github.com/kyomi-ml/Silune/releases/download/v0.6.0/silune-6.mp4)

- **Profiles.** Save a named preset and add tags or notes. On import, choose individual fields and review your draft. `Ctrl+K` opens search, `Ctrl+Z` and `Ctrl+Y` undo and redo changes, and `Ctrl+S` applies them.
- **Reports.** Save two mouse tests in Lab and select both for comparison. Export the summary as JSON, CSV, PNG or PDF.
- **Settings.** Choose the language, scale and sound level. All sections stay in the same window. Check for updates on demand.

## Upgrade and recovery

1. Save your changes and choose **STOP и выход** from the tray menu. During a live session the red button only hides the editor. Back up the entire `%LOCALAPPDATA%\Pupue` folder privately and keep your previous installer. If you set `PUPUE_DATA_DIR`, back up that folder instead.
2. Run the verified MSI over an earlier MSI installation. The default installation folder is `%LOCALAPPDATA%\Programs\Silune`. Updating Silune leaves the board firmware untouched. The Windows package contains no firmware image or programmer.
3. Review your presets, draft and trigger settings. On the first normal launch with a valid existing profile, Silune creates a checkpoint under `upgrade-backups\before-v0.8`. The full backup from step one also preserves credentials and Lab results.

> **Upgrading from 7.0.2.** Silune validates the v5 seal on your old profile. Saving writes a v6 seal and omits retired fields. The 7.0.2 build cannot verify v6. [Profile compatibility](docs/CLI.en.md#profile-compatibility)

To roll back, quit Silune, keep any new data separately and reinstall the previous version. Restore your original profile backup under the same Windows account. [Version 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v0.5.0) used `pupue.exe`.

## Troubleshooting

- **[Monitoring only](media/observation-7.png).** Clicks are disabled. Once the board reconnects, release the activation button and choose **Check and resume**. If STOP is unconfirmed, keep the session paused and check the USB connection.
- **Editor unavailable.** Check that WebView2 Runtime is installed. Quit the tray session and try reopening with `.\Silune.exe --silune`.
- **Need diagnostics?** Quit the tray session. From the application folder run `.\Silune.exe --selftest --deep`, then `.\Silune.exe --doctor`. For a separate controller check, run `.\Silune.exe --board-status`. Inspect reports before sharing them.

[User guide](docs/SILUNE-7.md#en) · [Support](SUPPORT.md) · [CLI reference](docs/CLI.en.md) · [Privacy](PRIVACY.md) · [Report a bug](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Security](SECURITY.md)

## Development

The Windows app requires Windows x64, stable Rust MSVC, Visual Studio C++ Build Tools, Windows SDK and Node.js with npm. Quit Silune to release the profile lock before testing. Run these commands from the repository root.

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

Cargo builds `pupue.exe`. Packaging renames it to `Silune.exe`. To preview the site, run `node site/build.mjs`, then `node --test site/test.mjs` and open `site/dist/index.html`.

Read the [contribution guide](CONTRIBUTING.md) before your first change. Include a regression test with a fix and a screenshot with sample data for visual changes. Remove serial numbers, profiles and private paths from examples.

[Architecture](docs/engineering/ARCHITECTURE.md) · [Frontend](https://github.com/kyomi-ml/Silune/blob/master/frontend/README.md) · [Website](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [MSI packaging](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Release workflow](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

## Licenses

Silune is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [frontend licenses](frontend/LICENSES.txt). Use `Silune.exe --licenses` for a local copy.
