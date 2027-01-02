# Support

## Reporting a problem with Silune

See the [recording guide](docs/STUDIO-1.0.5.md#en) and [download verification](SECURITY.md). Close a running session in the tray before trying `.\Silune.exe --silune` from the application folder.

Open PowerShell in the installation folder (by default, `%LOCALAPPDATA%\Programs\Silune`). Prefix commands with `.\` to run an executable from the current folder. For a 5.0.0 package or a local Cargo build, replace `Silune.exe` with `pupue.exe`. Include your exact version when reporting a problem.

1. Run `Silune.exe --selftest --deep` and `Silune.exe --doctor --json`.
2. For runtime issues, create a local folder with `Silune.exe --support-bundle`. Open `manifest.json` and check `files` and `skipped` for the contents and omission reasons. Review every file before sharing. The bundle contains selected numeric or Boolean settings and structured diagnostic measurements. Raw log tails, screenshots, free-form text reports and usernames are excluded.
3. Include the Windows build, architecture, scaling, monitor layout and the actual version from `Silune.exe --version`. For device issues, include firmware and protocol versions and whether the physical controller is connected. State which editor you used.

## Common issues

- **Black thumbnail or video.** Open the clip and seek to the middle. If the screen stays black, try the same file in another player. Report whether the original file shows video, the selected capture source and the codec. Keep private recordings off public issue threads.
- **Missing clip.** Clear any filters and check **Clips → Trash → Restore**. Removing a clip from the library leaves its file in place.
- **No tray icon.** Expand the hidden icons near the clock. In Windows 11 you can pin Silune under **Other system tray icons** in the taskbar settings.
- **Light tray menu.** The [tray menu in 1.0.5](docs/STUDIO-1.0.5.md#tray-en) uses Windows system colors when high contrast is on or the dark menu style is unavailable. The same commands are available in either palette.
- **Save replay is missing from the tray.** Start the replay buffer and wait for it to capture some footage. If a replay is already saving, let it finish and right-click the Silune icon again.
- **The buffer stays at 02:00.** With the default 120-second buffer, the latest two minutes are available. New frames keep replacing older ones. You can save another clip after each highlight.
- **My SSD setting is missing.** Silune 1.0.5 keeps replay history in RAM. It reads legacy SSD profiles automatically. For clips only, keep **Also save the full session** off. Full recordings and saved clips still use disk space.
- **The replay is shorter than expected.** Check the counter before saving. With little memory available, Silune releases older frames. Lower the bitrate in **Recording → Quality** or shorten the replay. If a clip cannot be written, check free space and folder permissions while the buffer is still running.
- **No save notification or sound.** Check **Clips** first. An exclusive fullscreen game can hide a notification. In [Settings → Personalisation](docs/STUDIO-1.0.5.md#notice-en), check **Save notifications** and the separate **Save sound, %** setting. A volume of 0 mutes the sound.
- **Opening Silune**. Launch the app from Start. If an optional controller session is already running, left-click its tray icon to reopen the same window. Exit the session before launching `Silune.exe --silune` offline.
- **Saving a profile.** The 7.0.2 MSI uses v5 seals. Silune 7.1.0 reads valid v5 profiles and writes v6 on save. Back up your profile before upgrading so you can return to 7.0.2. [Profile compatibility](docs/CLI.en.md#profile-compatibility) Changes to `dry_run`, `hid_*`, `auth_key`, `expected_build` or `board_trigger` require a restart. If a field changed on disk while the editor was open, review the competing values before saving.
- **Exit code 2 with `--dry-run`.** Commands that access a board, including `--board-status`, are incompatible with `--dry-run` and `--safe-mode`. Request a hardware check separately.
- **Profile verification failed.** Back up the data folder. If you returned to 7.0.2 after saving with a newer build, use your pre-upgrade backup. For damaged files, review [profile recovery](docs/CLI.en.md#profile-recovery-from-601). Normal saves refuse to replace an invalid seal. Only use `Silune.exe --seal-config` after verifying that all changes were intentional.
- **Exit code 3.** A running instance owns the controller session. Use its tray menu to open the editor. Quit the session before `--seal-config`, `--protect-profile`, `--restore-profile` or either standalone editor.
- **No response in the pixel test.** Check the connection and apply or discard any pending edits. Open [Trigger → Test trigger](docs/STUDIO-1.0.5.md#board-en) in the active session. Checking the connection alone does not start a session.
- **No image under Reflash board.** Silune 1.0.5 for Windows includes neither a board image nor a programmer. **Trigger → Diagnostics → Reflash board** checks package contents. Desktop updates preserve the attached device.
- **Check the board connection.** Left-click the Silune tray icon, then open **Trigger → Test trigger → Check connection**. To end the session, save your work and choose **Stop and exit** in the tray menu.
- **Installing Silune.** The [v0.7.3 pre-release](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.3) contains the original Windows x64 MSI for build 7.1.0. [Verify the checksum and GitHub build attestation](docs/SILUNE-7.md#verify) for the corresponding version, close Silune and run the verified installer. Uninstall using Settings → Apps. This keeps `%LOCALAPPDATA%\Pupue`.
- **Upgrading from an earlier ZIP.** Exit Silune and make a private backup of `%LOCALAPPDATA%\Pupue`. If you installed the earlier version with `install.cmd`, remove that registered copy through Settings → Apps before running the MSI. Choose the default removal without profile cleanup. Never use an old ZIP uninstaller on a directory shared with an MSI.
- **Repairing an installation.** Keep the existing folder intact. Use Windows Installer to repair an MSI installation. For a damaged installation from an earlier ZIP, restore the matching inventory and original files from a trusted backup before using its uninstaller.
- **Testing with a separate profile.** Copies of Silune use the same profile by default. To avoid changing the active profile, close Silune and set `PUPUE_DATA_DIR` to a new folder in a separate PowerShell session before launching the editor.
- **Removing a script installation.** Run `uninstall.cmd` in the installed folder. Silune stages the files listed in `.pupue-install.json` with matching hashes before removing registration or data. If a file is locked, close the app and retry. A missing inventory prevents removal. Use `uninstall.ps1 -RemoveData` only to reset the shared default profile, recovery copies, presets, verified history and standard logs for all copies. Firmware backups, reports and signing material remain. See [retention details](PRIVACY.md).
- **Updates.** Run `Silune.exe --check-release` or browse [GitHub Releases](https://github.com/kyomi-ml/Silune/releases). The command checks for a newer stable release without downloading or installing it. Use [the MSI checks](README.en.md#verify) for the current installer. To verify the signed manifest and files in a local application folder, run `Silune.exe --check-update DIR`.
- **SmartScreen or unknown publisher.** Windows may show a warning when a build lacks an Authenticode publisher signature. Stop if the SHA-256 or GitHub attestation check fails.
- **Where are logs?** Relative `log_file` names resolve under `%LOCALAPPDATA%\Pupue`. Absolute paths are respected. Look in the data folder for `crash.log` and in its `reports` subfolder for diagnostic reports.
- **Restore points from the Python era fail.** Old self-signed manifests are rejected. Create a new restore point from a verified package.

## Security

Do not post keys, full config files, serial numbers or private paths publicly. See [SECURITY.md](SECURITY.md), [PRIVACY.md](PRIVACY.md) and [test coverage by version](docs/engineering/STATUS.md).

Known licensing limitation: USB Host Shield 2.0 is listed as GPL-2.0-only with `Open legal review`; GPLv3/GPLv2 compatibility must be resolved before redistribution. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
