# Privacy

Silune works locally without an account. It does not collect usage analytics or upload reports automatically.

## What is stored locally

### Silune Studio

Opening Silune with a new profile starts no capture. The window picker reads visible window titles locally. A display can include personal notifications. Application audio includes child processes. Additional inputs or system output can include calls and private conversations. Manual recording starts with sound and microphone off on a new launch. The silent Lab writes generated reference tracks without accessing or playing your audio.

The local MP4 includes all enabled audio tracks, even when your player plays only the first one. Review every track before sharing. A recording folder inside a synchronized directory follows your synchronization provider’s rules. Studio does not send recordings to a server. An interrupted recording can leave a playable partial file. Uninstalling Silune keeps the recordings. Delete unwanted copies directly in the recording folder.

Quality, pointer visibility, adapter preference, replay settings, recording shortcuts, the output folder and standard channel volume, mono, mute and delay live in `capture-v1.json`. The app does not persist window titles, selected applications, endpoint identifiers, monitoring, microphone permissions, push-to-talk keys or manual audio routes there. The mixer lists local audio sessions and device names when you open the list. Monitoring sends the permitted microphone to the headphones you select. Hiding an input from the mix can leave a separate recording of it in the same file. Device settings stay in their existing profile. The Studio worker receives tasks over inherited local pipes and has no network command listener.

A source preview reads one frame when requested. Silune discards that image when the source changes or you leave the overview. The Clips view reads local metadata and video frames for visible thumbnails. The inline player starts muted. It reads a revocable stream backed by a checked file handle, released on close or replacement.

**Local edits.** The library database keeps a project per starting clip, including source identifiers, labels, durations, file signatures, edits, title and subtitle text and the previous revision. Undo history is in memory. Treat the library database and backups as private. Removing a recording from the list does not erase the project or exported copies. Exports include visible text and the selected audio mix. A temporary render is written under the recording folder until the MP4 is ready. Review the result before sharing it.

**Session timing.** When optional device tools are running, local reports may contain aggregate frame ages, send and reply times, expired sample counts and the slowest loop stage. These measurements do not contain pixels, key history or clip titles.

**Optional app rules.** A rule saves the program's full local path and user label, quality, GPU, cursor, crop, replay and start/stop choices in `recording-rules-v1.json`. An enabled rule may start capture after a restart. While armed, Silune checks the foreground process identity. Any matching window may qualify. The optional app audio includes child processes. Automatic capture does not inherit microphone, other apps, camera, key overlay or listening devices. Disable the rule or remove it to stop future starts.

**Optional overlays and voice.** Camera selection and key display last for the selected manual recording. Camera frames and the state of four arrow keys and two mouse buttons can appear in the video and its replays. The key display checks focus and does not record typed text. Windows speech control is a separate, local microphone permission. It recognizes one user-specified phrase until paused, stopped or disabled. It does not add a recorded audio track. The phrase is not written to the profile. Local worker processes close with their session.

**Optional game events.** The CS2 setup writes a local credential to `gamestate_integration_silune.cfg` in the folder you choose. Do not share that file. Silune saves only its fingerprint, opt-in and marker choices in `capture-v1.json`. CS2 can send game state to the local computer while the file is installed. Silune listens on `127.0.0.1:38974/silune` only during an enabled recording of a CS2 window. Messages can include player identifiers and round state. The receiver checks the local player, current round and counter in memory. It does not store raw messages. Stop and disable the integration, then remove the generated file and restart CS2 to stop its posts.

The catalog stores local paths, file identities, sampled fingerprints, dates, sizes, titles, games, tags, albums, protection and trash flags. Folder scans cover one level. A folder budget moves only eligible replays to the app's trash. It does not erase their contents. Permanent deletion requires a separate confirmation and applies only to a verified replay that Silune created. An adjacent marker file may remain. Close Silune before copying or removing the catalog and its side files. Removing the catalog loses edits and folder policies. Reimported media is protected as external content.

| Location | Purpose |
|---|---|
| `%LOCALAPPDATA%\Pupue\clips-v1.sqlite3`, `-wal`, `-shm` | Local clip index and SQLite transaction files. Keep them out of support bundles. |
| `%LOCALAPPDATA%\Pupue\config.json` | Effective profile. Contains settings; `auth_key` is protected with Windows DPAPI when the profile is protected. |
| `%LOCALAPPDATA%\Pupue\config.json.bak`, `.last-good` | Recovery copies; same protections/ACL as config. |
| `%LOCALAPPDATA%\Pupue\.config.json.history\` | Optional profile history. |
| `%LOCALAPPDATA%\Pupue\onboarding-v1`, `onboarding-v2` | Local markers indicating that the introductory tray notification appeared. |
| `%LOCALAPPDATA%\Pupue\firmware_update\` | Embedded firmware bundle unpacked for verification/flashing. |
| `%LOCALAPPDATA%\Pupue\firmware-backups\` | Application/EEPROM readbacks saved before flashing (contain old firmware). |
| `%LOCALAPPDATA%\Pupue\reports\` | Requested TXT and JSON diagnostic reports and history. Earlier versions could save screenshots to this folder. Review older files for screen content before sharing them. |
| `%LOCALAPPDATA%\Pupue\flash.log`, `pupue.log` and its `.1` and `.2` rotations | Diagnostic logs. Relative `log_file` names resolve in the data directory. An absolute path is respected. |
| `%LOCALAPPDATA%\Pupue\crash.log` | Local panic records can include paths, timestamps and stack symbols. Support bundles omit the file and its contents. |
| `%LOCALAPPDATA%\Pupue\restore-points\` | Optional local restore-point sets. |
| `%LOCALAPPDATA%\Pupue\support\silune-support-*\` | A support folder created on request. Check the inventory and contents before sharing. |
| `%LOCALAPPDATA%\Programs\Silune\` | Default installation folder for the MSI and for `install.ps1`. The ZIP installer writes `.pupue-install.json` with the absolute installation path, a flag for directory creation and hashes of copied files. Keep this inventory local. |
| Start Menu / optional Desktop and Startup shortcuts, Windows Installer registration, `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Silune`, and optionally `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Silune` when the tray Autostart toggle is enabled | Current-user shortcuts and the Settings → Apps entry written by the MSI, and by `install.ps1` (unless `-NoStartMenu`/`-NoRegistry` is used). |
| `%LOCALAPPDATA%\Pupue\release-signing-key.hex` | Developer signing seed only, if the release builder stored one locally. **Users should never have this file; it is not part of a release.** |

The installation directory changed in Silune 6. Existing profiles, reports and backups remain in the original data directory. Previous releases may have created `pupue-support-*` folders there. The app also stores editor state in this directory. The profile path can be isolated with `PUPUE_DATA_DIR`.

| File or directory | Purpose |
| --- | --- |
| `silune-library.json` | Local preset notes, tags, icons, favourites and archive flags. |
| `silune-draft.json` | Unsaved editor fields and their original values, for crash recovery. Applying or discarding a draft clears the record. |
| `lab-reports.json` | Up to twelve explicitly saved tests, including their time and a sampled trace within the test pad. Lab exports contain aggregate measurements. |
| `upgrade-backups/` | Local copies of supported profile fields and editor records for major upgrades. |
| `updates/` | Input files for local verification and separate copies of verified packages prepared on request. |

## Reviewing a support bundle

Run `Silune.exe --support-bundle` or use the tray action to save a local folder. The export contains structured diagnostics in `doctor.json` and selected numeric or Boolean settings in `config.redacted.json`. When available, it includes measurements from the latest session and up to two recent structured reports. Exports retain diagnostic details such as timestamps, performance metrics and capture dimensions.

The exporter skips raw logs and their tails, screenshots, free-form text reports, usernames, serial numbers, keys and private file paths. It builds new JSON objects from approved fields. Local data such as `crash.log`, `flash.log`, `pupue.log`, full profiles and raw reports can contain identifying details. Keep those originals private.

Open `manifest.json` first. The `files` list names the files in the exported folder, including its manifest. The `skipped` list explains omissions such as unavailable data or unsupported formats. Review each included file before you choose what to share. Exporting does not transmit the folder.

Silune keeps scale, motion, optional sound and transparency preferences in `silune-ui.json`. Moving or resizing the window saves its bounds and DPI in `silune-window.json`. From 0.8.4 the interface and the clip player run natively. Old installations may leave a `SiluneWebView` cache. The native application does not open it. The optional device section and connecting on launch require separate opt-ins. Recording and library use do not require a board.

The trigger in Silune 7.1.0 checks the selected screen region in memory. Pixel test results record counts and timing. When you save a valid v5 profile in this build, Silune writes a v6 seal and omits retired fields. Existing backups and history may still include the older settings.

## Controlling data

Use **Settings → Apps → Silune** (Pupue for older installations) to remove an MSI installation. MSI removal keeps the user data directory. For a script installation, use `uninstall.cmd` or `uninstall.ps1` in the installed folder. Version 4.1.1 checks the inventory and hashes before removing recorded files. A missing or invalid inventory prevents removal. If an older installation has no inventory, use a new installation directory to preserve it. Avoid running older uninstall scripts in a shared folder.

The ZIP uninstaller keeps data by default. Passing `-RemoveData` also clears the following entries from the standard `%LOCALAPPDATA%\Pupue` directory.

- `config.json`, `config.json.bak`, `config.json.last-good` and `.config.json.profiles.json`.
- Recognized revisions in `.config.json.history` and `.config.json.bak.history` whose contents still match their recorded hashes.
- `pupue.log`, `pupue.log.1`, `pupue.log.2`, `flash.log` and `crash.log`.

Firmware backups, signing material, exported bundles, reports, onboarding markers, custom log names and unrelated files remain. The reset does not follow directory links or traverse an arbitrary `PUPUE_DATA_DIR`. Check the remaining files individually before removing any local copies.

## Network

The 6.x and 7.x editors check for updates only on request. While the archive contains only pre-releases, the stable endpoint can return 404. Use the versioned download on the [releases page](https://github.com/kyomi-ml/Silune/releases). Stable uses `https://api.github.com/repos/kyomi-ml/Silune/releases/latest`. Preview reads up to 20 releases from `https://api.github.com/repos/kyomi-ml/Silune/releases?per_page=20`. The tray command «Проверить обновления» and `--check-release` use the Stable endpoint. These requests use Windows `curl.exe` with the HTTP User-Agent `Silune/<version>`. They send no profile or device identifiers. The app does not store the response or download or install packages during a check. «Открыть GitHub Releases» opens GitHub in the default browser.

The Rust menu uses local resources. The player reads a revocable stream from a checked file handle. It does not expose a server or a file URL. Offline verification and staging use local files. `--check-update [DIR]` checks the given folder or `updates\` next to the executable. The installer scripts and MSI install from local files and make no network requests.
