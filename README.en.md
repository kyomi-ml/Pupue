<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Screen recording, instant replay and separate audio tracks</strong></p>

<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v0.8.5/Silune-0.8.5-windows-x64.msi"><strong>Download MSI 0.8.5 · Windows x64</strong></a>　·　<a href="README.md">Русский</a></p>

<p align="center"><a href="#quick-start">Quick start</a>　·　<a href="docs/STUDIO.md#en">Recording guide</a>　·　<a href="https://kyomi-ml.github.io/Silune/en/">Website</a>　·　<a href="CHANGELOG.md">Changelog</a></p>

**Silune** records a game or an application window to a local MP4. Keep the whole session or press a shortcut to save the last few seconds. Pick a source, check the frame, split your audio and watch the clip in one window.

<p align="center"><a href="docs/STUDIO.md#en"><img src="media/studio-en.png" width="832" alt="Silune overview with source, timer, recent clips and audio"></a></p>

**Studio Preview** · Pre-release builds for Windows x64. Screenshots show 0.8.4 and the 0.8.6 editor with sample data. From 0.8.4, Silune runs in one native Rust window with Direct2D and DirectWrite. Local recording works offline without an account. Download links are updated after release verification.

[Silune 1.0.0 roadmap (in Russian)](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md) · [Release and installer versions](https://github.com/kyomi-ml/Silune/blob/master/docs/RELEASE-ARCHIVE.md)

<!-- downloads -->
## Download MSI 0.8.5

[**Download the Windows x64 MSI**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.5/Silune-0.8.5-windows-x64.msi) to install or upgrade Silune. Open Silune from Start.

**Upgrading from Pupue?** Save your changes, quit through **STOP и выход** in the tray menu and make a private backup of `%LOCALAPPDATA%\Pupue`. Keep your previous installer. [Upgrade and recovery](#upgrade-and-recovery)

<a id="verify"></a>
<details>
<summary>Verify a download before you run it</summary>

The MSI has no Authenticode publisher signature. Open PowerShell in your download folder and check the file before running it.

```powershell
$file = ".\Silune-0.8.5-windows-x64.msi"
$expected = 'f132a0951a51971bd03db0c93567bb9ad939bf8afad9f2fdc5b626e4419efc5b'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Checksum mismatch. Do not run this file." }
"SHA-256 matches"
```

To verify the build with GitHub CLI, run `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.5`. The [release records](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v0.8.5) include the signed build manifest, dependency inventory and MSI checksum.

</details>
<!-- /downloads -->

## Quick start

1. Open **Silune** from Start. Choose **Silune Lab → Test recording** to make a six-second video without capturing your desktop or microphone. The file contains test sounds. They stay silent during creation.
2. Choose a source. Select an application window for a single program or a display for the whole desktop. Check for private notifications before starting.
3. Choose a profile in **Recording → Quality**. Start with GPU 1080p60. If the encoder fails, try another adapter or select the CPU 720p30 profile.
4. Enable only the audio you want. Click **Start recording**. After stopping, wait for the MP4 to finish. From 0.8.4 it appears in **Clips**.

## Capture the right moment

| Goal | Steps |
| --- | --- |
| Keep game audio and chat separate | Under **Recording → Mixer**, choose application audio and add chat and an optional microphone. Automatic routing keeps up to five inputs and a full mix. |
| Save the last 30 seconds | Set **Instant replay** to 30 seconds and start capture. Press **Save clip** after the event. The buffer supports 15 seconds to 20 minutes. |
| Use one key for two lengths | In **Shortcuts**, assign a tap to one clip length and a 600 ms hold to the other. The threshold is adjustable. |
| Record a chosen game from 0.8.5 | Choose its window in **Recording**, then set a delay in **App rules** and enable automatic recording. Choose app audio separately. |
| Save clips from markers in 0.8.5 | Enable **Instant replay**, then opt in under **Highlights and clips**. Use **Recording overlays** to add a camera to the next manual session. |
| Find a clip in a large collection | From 0.8.4, paste a folder path in **Clips → Add**. Add games, tags and albums in the clip details. Search by title and filter by date. |

<p align="center"><img src="media/clips-en.png" width="832" alt="Clip library with search and sample videos"></p>

Originals stay on disk. Moving a clip to Silune's **Trash** hides it from the list. Freeing space requires a separate confirmation to delete a replay file. Check every audio track before sharing. A conversation may still have its own track even when you removed it from the mix.

## Make a video from your clips

From 0.8.6, choose a clip and open **Video editor**. Use ← and → to find a cut, press **Split** and remove the part you don't need. Add another clip, adjust the audio mix and choose 9:16 under **Format** for a vertical video. **Export MP4** creates a separate video in your recording folder. [Follow the walkthrough](docs/STUDIO.md#edit-en).

<p align="center"><img src="media/studio-editor-en.png" width="832" alt="Silune editor with three segments, subtitles and a timeline"></p>

## Upgrade and recovery

1. Stop recording, wait for the MP4 to finish and exit Silune completely. Keep the previous MSI and a private copy of `%LOCALAPPDATA%\Pupue`. Back up videos separately if stored elsewhere.
2. Run the verified MSI. The default installation folder is `%LOCALAPPDATA%\Programs\Silune`. Open Silune and check your output folder, shortcuts and a Lab test recording.
3. To roll back, exit Silune and keep a separate copy of the newer data. Uninstall the current version, install the older MSI and restore the original data under the same Windows account.

## Troubleshooting

- **Black frame**. Try a different source and a Lab recording. Protected windows may restrict capture.
- **Recording will not start**. Check free space in your output folder, test the encoder in Lab and choose another quality profile.
- If **the main window does not open**, exit the current session completely and run `Silune.exe --silune`. Include the Windows version and application build when contacting support.

[Support](SUPPORT.md) · [CLI reference](docs/CLI.en.md) · [Privacy](PRIVACY.md) · [Report a bug](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Security](SECURITY.md)

## Development

The Windows app requires Windows x64, stable Rust MSVC, Visual Studio C++ Build Tools and Windows SDK. Quit Silune to release the profile lock before testing. Run these commands from the repository root.

```powershell
.\scripts\test_native_desktop.ps1 -Preview
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --version | Out-String
```

Cargo builds `pupue.exe`. Packaging renames it to `Silune.exe`. The separate site requires Node.js and npm. Run `npm ci --prefix site`, `node site/build.mjs`, then `node --test site/test.mjs` and open `site/dist/index.html`.

Read the [contribution guide](CONTRIBUTING.md) before your first change. Include a regression test with a fix and a screenshot with sample data for visual changes. Remove serial numbers, profiles and private paths from examples.

[Architecture](docs/engineering/ARCHITECTURE.md) · [Rust desktop](https://github.com/kyomi-ml/Silune/blob/master/desktop/README.md) · [Website](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [MSI packaging](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Release workflow](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

## Licenses

Silune is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [icon license](desktop/assets/LICENSE-lucide.txt). Use `Silune.exe --licenses` for a local copy.
