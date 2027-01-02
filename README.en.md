<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Game recording, instant replay and clip editing for Windows</strong></p>

<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v1.0.4/Silune-1.0.4-windows-x64.msi"><strong>Download MSI 1.0.4 · Windows x64</strong></a>　·　<a href="README.md">Русский</a></p>

<p align="center"><a href="#quick-start">Quick start</a>　·　<a href="docs/STUDIO-1.0.4.md#en">Recording guide</a>　·　<a href="https://kyomi-ml.github.io/Silune/">Website</a>　·　<a href="CHANGELOG.md">Changelog</a></p>

Record a whole match or save the last two minutes with one key. Trim the clip and make an MP4 for chat in the same window. **Silune** works offline and requires no account.

<p align="center"><a href="docs/STUDIO-1.0.4.md#en"><img src="media/studio-en.png" width="832" alt="Silune main window with the source picker, recording controls, recent clips and audio"></a></p>

**Silune** opens with three tabs by default — **Recording**, **Clips** and **Settings**. Press <kbd>Ctrl</kbd> + <kbd>K</kbd> to find a command. Screenshots use sample data.

**New in 1.0.4 — [a dark system tray menu](docs/STUDIO-1.0.4.md#tray-en).** Right-click the Silune icon near the clock to check recording status or save a replay. Windows now draws the menu and uses system colors when high contrast is on or dark menus are unavailable.

<!-- downloads -->
## Download MSI 1.0.4

[**Download the Windows x64 MSI**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.4/Silune-1.0.4-windows-x64.msi) to install or upgrade Silune. Open Silune from Start.

**Upgrading from Pupue?** Save your changes, quit through **STOP и выход** in the tray menu and make a private backup of `%LOCALAPPDATA%\Pupue`. Keep your previous installer. [Upgrade and recovery](#upgrade-and-recovery)

<a id="verify"></a>
<details>
<summary>Verify a download before you run it</summary>

The MSI has no Authenticode publisher signature. Open PowerShell in your download folder and check the file before running it.

```powershell
$file = ".\Silune-1.0.4-windows-x64.msi"
$expected = '6439a4a3f9f3e42cb28933cb8f282cd76b8afd59c7a15bf25eecb78c0602f950'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Checksum mismatch. Do not run this file." }
"SHA-256 matches"
```

To verify the build with GitHub CLI, run `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v1.0.4`. The [release records](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v1.0.4) include the signed build manifest, dependency inventory and MSI checksum.

</details>
<!-- /downloads -->

## Quick start

1. On the **Recording** tab, click **Choose a source**. Select the game window or a screen under **Display · Auto**. Use **Preview frame** to check for private notifications.
2. Choose what to capture under **Audio**. For a game window, **App and other audio** keeps the game and other apps on separate tracks. Enable your microphone separately.
3. Click **Start recording**. When you're done, click **Stop** and wait for the MP4 to appear in **Clips**.

## Capture the right moment

Before playing, open **Instant replay** and enable **Keep recent footage**. New buffers in 1.0.4 default to **120 seconds on SSD**. Silune keeps your existing duration and storage settings. Leave **Save full session** off if you only want clips, then click **Apply**.

Click **Start buffer**. The time next to **Save replay** shows the length of the available clip. With a 120-second buffer, the counter stays at **02:00** while the buffer keeps rolling. Click **Save replay** after each highlight to save the latest footage to a separate file. Stopping the buffer discards unsaved footage.

Silune shows a brief [notification](docs/STUDIO-1.0.4.md#notice-en) after saving a replay or a full recording. Turn off notifications and the save sound independently in **Settings → Personalisation**.

<p align="center"><img src="media/recording-active-en.png" width="48%" alt="Recording a match with pause and stop controls"> <img src="media/recording-replay-en.png" width="48%" alt="A full two-minute buffer with the Save replay button"></p>

**One key, two clip lengths.** In **Settings → Shortcuts**, assign two **Save clip** actions to the same combination. With a 30-second buffer, try a short press for the last 15 seconds and a 600 ms hold for the full 30.

<details>
<summary>Where to set the folder, quality and automatic recording</summary>

| Task | Where to go |
| --- | --- |
| Change where new videos are saved | **Settings → Save folder** |
| Start recording when a game opens | **Settings → App rules**. Check the game path before allowing capture. |
| Choose resolution and frame rate | **Recording → Quality**. Start with 1080p at 60 FPS. |
| Choose a GPU, codec or bitrate | **Quality → Advanced** |
| Crop the frame, include the cursor or select DXGI | **Source → Advanced** |

<p align="center"><img src="media/studio-settings-en.png" width="720" alt="Settings for the recording folder, shortcuts, app rules and appearance"></p>

[How to remove the yellow border and start replay on launch](docs/STUDIO-1.0.4.md#en)

</details>

## Watch and edit clips

Open **Clips**, search by title and click a thumbnail to start muted playback. Select **Unmute** below the video to hear the recording. If a clip opens on black, Silune looks a little further ahead for a thumbnail.

Choose **Remove from library** on the clip card to keep the video in its original folder. To bring the clip back, open **Clips → Trash → Restore**.

Click the scissors below a thumbnail to open **Video editor**. Use ← and → to find a frame, click **Split** and remove the part you don't need. **Export MP4** creates a separate file.

<p align="center"><img src="media/clips-en.png" width="48%" alt="Clip library with search and filters"> <img src="media/studio-editor-en.png" width="48%" alt="Video editor with a preview frame and timeline"></p>

**To share in chat**, click the pencil below the clip and find **Compact MP4**. Set a size limit in MB, click **Copy file** and paste the result into chat. The compact copy includes only the first audio track. Check the audio before sending.

## Upgrade and recovery

1. Stop recording, wait for the MP4 to finish and exit Silune from the tray. Keep your previous MSI and a private copy of `%LOCALAPPDATA%\Pupue`. Back up your videos separately.
2. Run the verified MSI. The default installation folder is `%LOCALAPPDATA%\Programs\Silune`. Check the recording folder and shortcuts. Windows Installer reports **8.2.4** for Silune **1.0.4**.
3. To roll back, exit Silune and keep a separate copy of newer data. Uninstall the current version, install the previous MSI and restore the original profile under the same Windows account.

<details>
<summary>Inspect the automatic backup in a new folder</summary>

The backup includes preferences, shortcuts, app rules and the clip database with editing projects when present. The database limit is 512 MiB. Video files and secret keys are excluded. Exit Silune and run these commands in PowerShell with a new destination folder.

```powershell
$profileDir = "$env:LOCALAPPDATA\Pupue"
$copy = "$env:USERPROFILE\Silune-restore-1.0.4"
Start-Process "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" -Wait -ArgumentList @(
    '--restore-desktop', "`"$profileDir\upgrade-backups\before-v1.0.4`"", "`"$copy`""
)
```

[Release and installer versions](https://github.com/kyomi-ml/Silune/blob/master/docs/RELEASE-ARCHIVE.md)

</details>

## Troubleshooting

- If recording was interrupted, leave the `.mp4.partial` file in the recording folder. Silune will try to recover complete fragments into a separate file ending in `recovered.mp4`.
- For a test with no screen or microphone capture, click **Settings** ten times in quick succession. Under **Developer settings**, choose **Silune Lab → Test recording**. Choose **Test GPU** to check the encoder.
- If recording won't start, check free disk space and try 720p at 30 FPS with **H.264 · CPU**. The [1.0.1 NVIDIA and AMD report](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-GPU-101.md) covers short synthetic tests. Frame rates during gameplay depend on system load.
- If playback stays black, seek to the middle of the clip and check the original file in another player.
- If you use a board, see the [device diagnostics guide](docs/STUDIO-1.0.4.md#board-en). Recording works without a board.
- If the main window won't open, exit the current session completely and run `Silune.exe --silune`.

[Support](SUPPORT.md) · [CLI reference](docs/CLI.en.md) · [Privacy](PRIVACY.md) · [Report a bug](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Security](SECURITY.md)

## Development

<details>
<summary>Checks, Rust build and developer documentation</summary>

The Windows app requires Windows x64, PowerShell 7, stable Rust MSVC, Visual Studio C++ Build Tools and Windows SDK. Quit Silune to release the profile lock before testing. Run these commands from the repository root.

```powershell
.\scripts\test_native_desktop.ps1 -Preview
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
.\scripts\build_camera.ps1
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --version | Out-String
```

Run `build_camera.ps1` in the same PowerShell session as `cargo build`. It prepares the embedded camera component without installing it. Cargo builds `pupue.exe`. Packaging renames it to `Silune.exe`. The separate site requires Node.js and npm. Run `npm ci --prefix site`, `node site/build.mjs`, then `node --test site/test.mjs` and open `site/dist/index.html`.

Read the [contribution guide](CONTRIBUTING.md) before your first change. Include a regression test with a fix and a screenshot with sample data for visual changes. Remove serial numbers, profiles and private paths from examples.

[Architecture](docs/engineering/ARCHITECTURE.md) · [Rust desktop](https://github.com/kyomi-ml/Silune/blob/master/desktop/README.md) · [Website](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [MSI packaging](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Release workflow](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

[Test results and limits](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-TESTS.md) · [Silune 1.0.0 roadmap (in Russian)](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md)

</details>

## Licenses

Silune is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [icon license](desktop/assets/LICENSE-lucide.txt). Use `Silune.exe --licenses` for a local copy.
