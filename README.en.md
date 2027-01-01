<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Game recording, instant replay and live streaming for Windows</strong></p>

<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v1.0.1/Silune-1.0.1-windows-x64.msi"><strong>Download MSI 1.0.1 · Windows x64</strong></a>　·　<a href="README.md">Русский</a></p>

<p align="center"><a href="#quick-start">Quick start</a>　·　<a href="docs/STUDIO.md#en">Recording guide</a>　·　<a href="https://kyomi-ml.github.io/Silune/en/">Website</a>　·　<a href="CHANGELOG.md">Changelog</a></p>

**Silune** captures a game, an app window or your full screen to MP4. Record the whole match or save the last 30 seconds with one key. Build a scene, separate game audio from chat, edit a clip and start a live stream in the same window.

<p align="center"><a href="docs/STUDIO.md#en"><img src="media/studio-en.png" width="832" alt="Silune overview with source, timer, recent clips and audio"></a></p>

Local recording works offline without an account. The native Rust interface uses Direct2D and DirectWrite. This guide covers **Silune 1.0.1**. The download button shows the available installer version. Screenshots use sample data.

**[New in 1.0.1](docs/STUDIO-1.0.1.md#en)** · Choose a borderless display capture method, start replay with Silune or set up rules for Steam and Epic games. Open Clips to copy an MP4 with a size limit or extract all audio tracks into one M4A.

[Test results and limits](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-TESTS.md#candidate-101) · [Silune 1.0.0 roadmap (in Russian)](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md) · [Release and installer versions](https://github.com/kyomi-ml/Silune/blob/master/docs/RELEASE-ARCHIVE.md)

<!-- downloads -->
## Download MSI 1.0.1

[**Download the Windows x64 MSI**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.1/Silune-1.0.1-windows-x64.msi) to install or upgrade Silune. Open Silune from Start.

**Upgrading from Pupue?** Save your changes, quit through **STOP и выход** in the tray menu and make a private backup of `%LOCALAPPDATA%\Pupue`. Keep your previous installer. [Upgrade and recovery](#upgrade-and-recovery)

<a id="verify"></a>
<details>
<summary>Verify a download before you run it</summary>

The MSI has no Authenticode publisher signature. Open PowerShell in your download folder and check the file before running it.

```powershell
$file = ".\Silune-1.0.1-windows-x64.msi"
$expected = 'b1c39a782cd43bed907cc32ab2956294281d157dd42867eb58a5f64cb7cba4b4'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Checksum mismatch. Do not run this file." }
"SHA-256 matches"
```

To verify the build with GitHub CLI, run `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v1.0.1`. The [release records](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v1.0.1) include the signed build manifest, dependency inventory and MSI checksum.

</details>
<!-- /downloads -->

## Quick start

1. Open **Silune** from Start. Choose **Silune Lab → Test recording** to make a six-second video without capturing your desktop or microphone. The file contains test sounds. They stay silent during creation.
2. Choose a source. Select an application window for a single program or a display for the whole desktop. Check for private notifications before starting.
3. Choose a profile in **Recording → Quality**. Start with GPU 1080p60 and test the encoder in Lab. If it fails, try another adapter or select the CPU 720p30 profile.
4. Enable only the audio you want. Click **Start recording**. After stopping, wait for the MP4 to appear in **Clips**.

**[Codecs and HDR](docs/STUDIO.md#formats-en)**. Start with H.264. HEVC and AV1 require a successful encode and playback test on the selected GPU. Standard profiles convert HDR input to SDR. To preserve HDR, enable it in Windows and select **Recording → Quality → HEVC HDR**. Use one display or one window with Windows Graphics Capture. Turn off scenes, overlays, live streaming and the virtual camera.

## Capture the right moment

| Goal | Steps |
| --- | --- |
| Keep game audio and chat separate | Under **Recording → Mixer**, choose application audio and add chat and an optional microphone. Automatic routing keeps up to five inputs and a full mix. |
| Save the last 30 seconds | Set **Instant replay** to 30 seconds and start capture. Press **Save clip** after the event. The buffer supports 15 seconds to 20 minutes. |
| Use one key for two lengths | In [Shortcuts](docs/STUDIO.md#keys-en), assign two actions to one combination. With a 90-second buffer, try a press for 15 seconds and a 600 ms hold for the full buffer. |
| Record a chosen game | Choose its window in **Recording**, then set a delay in **App rules** and enable automatic recording. Choose app audio separately. |
| Save clips from markers | Enable **Instant replay**, then opt in under **Highlights and clips**. |
| Find a clip in a large collection | Paste a folder path in **Clips → Add**. Add games, tags and albums in the clip details. Search by title and filter by date. |
| Make a lossless copy | In **Clips → Details**, choose **Save MP4** or **Save MKV**. MKV keeps the original Silune video and all AAC tracks without re-encoding. Markers become chapters. |

<p align="center"><img src="media/clips-en.png" width="832" alt="Clip library with search and sample videos"></p>

Originals stay on disk. Moving a clip to Silune's **Trash** hides it from the list. Freeing space requires a separate confirmation to delete a replay file. Check every audio track before sharing. A conversation may still have its own track even when you removed it from the mix.

## Make a video from your clips

Choose a clip and open **Video editor**. Use ← and → to find a cut, press **Split** and remove the part you don't need. Add another clip, adjust the audio mix and choose 9:16 under **Format** for a vertical video. **Export MP4** creates a separate video in your recording folder. [Follow the walkthrough](docs/STUDIO.md#edit-en).

- **Subtitles**. Choose an audio track in a segment of up to three minutes and select **Transcribe**. You need a local Windows SAPI speech recognizer. The test PC lacked one, so transcription of an actual recording remains untested. You can also type captions manually.
- **Export**. The editor keeps one job in a local SQLite queue. After a crash, Silune can restart the export from the saved project snapshot. Canceling removes the job.

<p align="center"><img src="media/studio-editor-en.png" width="832" alt="Silune editor with three segments, subtitles and a timeline"></p>

## Scenes, streaming and virtual camera

<p align="center"><a href="docs/STUDIO.md#scenes-en"><img src="media/studio-scenes-en.png" width="832" alt="Silune scene preview and layers"></a></p>

- **[Scenes](docs/STUDIO.md#scenes-en)**. Add a game window, camera and caption. Prepare a break screen in the draft. During recording, choose **Take to program** and select a transition.
- **[Live streaming](docs/STUDIO.md#stream-en)**. Choose Twitch, YouTube, RTMP(S) or SRT. Review the picture and main mix before going live. By default, stream keys stay in memory. Twitch and YouTube presets offer optional per-user storage with Windows DPAPI. Protocol tests used local receivers. Twitch and YouTube account broadcasts remain untested.
- **[Virtual camera · experimental](docs/STUDIO.md#camera-en)**. Requires Windows 11 build 22000 or newer. Installation and direct COM frame delivery passed on Windows Server in GitHub Actions. Windows denied the system session at `IMFVirtualCamera::Start` (`0x80070005`). Video delivery to calling apps remains unverified. The main MSI installs without administrator access. Installing the bundled camera component requires a separate UAC confirmation. Start sharing manually.
- **[Moving from OBS](docs/STUDIO-INTEROP.md#obs)**. Review the report before importing a collection or profile. To control Silune on this computer, enable [local WebSocket control](docs/STUDIO-INTEROP.md#ws) and choose the client permissions.

## Upgrade and recovery

1. Stop recording, wait for the MP4 to finish and exit Silune completely. Keep the previous MSI and a private copy of `%LOCALAPPDATA%\Pupue`. Back up videos separately if stored elsewhere.
2. Run the verified MSI. The default installation folder is `%LOCALAPPDATA%\Programs\Silune`. Open Silune and check your output folder, shortcuts and a Lab test recording.
3. To roll back, exit Silune and keep a separate copy of the newer data. Uninstall the current version, install the older MSI and restore the original data under the same Windows account.

To inspect the automatic checkpoint, quit Silune and run the following in PowerShell. Use a new destination folder. This restores a copy of preferences, scenes, recording rules, shortcuts and the clip database with edits and queued exports when present. The database limit is 512 MiB. Keep a separate private backup of the full profile, video files and scene assets. The checkpoint omits connection and streaming keys.

```powershell
$profileDir = "$env:LOCALAPPDATA\Pupue"
$copy = "$env:USERPROFILE\Silune-restore-1.0"
Start-Process "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" -Wait -ArgumentList @(
    '--restore-desktop', "`"$profileDir\upgrade-backups\before-v1.0.1`"", "`"$copy`""
)
```

## Troubleshooting

- **Interrupted recording**. Leave the `.mp4.partial` file in the recording folder. Silune automatically tries to recover complete fragments of your last recording. Look in **Clips** for a separate file ending in `recovered.mp4`. Unsaved replay history cannot be recovered.
- **Choosing a GPU**. The RTX 5060 Ti passed [1080p tests](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-GPU-101.md) for H.264, HEVC, HEVC Main 10 and AV1 at 60, 120 and 144 FPS. Integrated AMD Radeon passed the same tests except AV1. The RX 580 failed the hardware check. These were short synthetic samples. Sustained 144 FPS game recording and capture from an HDR display remain unverified.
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
.\scripts\build_camera.ps1
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --version | Out-String
```

Run `build_camera.ps1` in the same PowerShell session as `cargo build`. It prepares the embedded camera component without installing it. Cargo builds `pupue.exe`. Packaging renames it to `Silune.exe`. The separate site requires Node.js and npm. Run `npm ci --prefix site`, `node site/build.mjs`, then `node --test site/test.mjs` and open `site/dist/index.html`.

Read the [contribution guide](CONTRIBUTING.md) before your first change. Include a regression test with a fix and a screenshot with sample data for visual changes. Remove serial numbers, profiles and private paths from examples.

[Architecture](docs/engineering/ARCHITECTURE.md) · [Rust desktop](https://github.com/kyomi-ml/Silune/blob/master/desktop/README.md) · [Website](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [MSI packaging](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Release workflow](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

## Licenses

Silune is distributed under [GPL-3.0-or-later](LICENSE). See the [original MIT license](LICENSE-MIT-PUPUE.txt), [Unibot attribution](NOTICE-UNIBOT.md), [third-party notices](THIRD_PARTY_NOTICES.md) and [icon license](desktop/assets/LICENSE-lucide.txt). Use `Silune.exe --licenses` for a local copy.
