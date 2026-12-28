# Support

## Reporting a problem with Silune

Start with the [Silune 7 guide](docs/SILUNE-7.md#en) and [download verification](SECURITY.md#verify-silune-7). If the editor does not open, check that the Microsoft Edge WebView2 Runtime is installed. Close any running session in the tray before trying `.\Silune.exe --silune` from the application folder.

Open PowerShell in the installation folder (by default, `%LOCALAPPDATA%\Programs\Silune`). Prefix commands with `.\` to run an executable from the current folder. For a 5.0.0 package or a local Cargo build, replace `Silune.exe` with `pupue.exe`. Include your exact version when reporting a problem.

1. Run `Silune.exe --selftest --deep` and `Silune.exe --doctor --json`.
2. For runtime issues, create a local folder with `Silune.exe --support-bundle` or the tray action. Open `manifest.json` and check `files` and `skipped` for the contents and omission reasons. Review every file before sharing. The bundle contains selected numeric or Boolean settings and structured diagnostic measurements. Raw log tails, screenshots, free-form text reports and usernames are excluded.
3. Include the Windows build, architecture, scaling, monitor layout and the actual version from `Silune.exe --version`. For device issues, include firmware and protocol versions and whether the physical controller is connected. State which editor you used.

## Common issues

- **No tray icon:** Windows 11 hides new icons under `^`; pin Silune or enable it under Other system tray icons. A clean first launch opens a welcome tour. If a second copy is started, it exits 3 without a console; use the tray icon of the running instance.
- **Opening Silune.** Left-click the tray icon or choose `N` in the menu to open Silune for the current session. Right-click for quick actions. To edit without connecting to the board, exit the tray instance and run `Silune.exe --silune`. If Microsoft Edge WebView2 Runtime is unavailable, run `Silune.exe --control-center` for the original Win32 editor.
- **Saving a profile.** The 7.0.2 MSI uses v5 seals. Silune 7.1.0 reads valid v5 profiles and writes v6 on save. Back up your profile before upgrading so you can return to 7.0.2. [Profile compatibility](docs/CLI.en.md#profile-compatibility) Changes to `dry_run`, `hid_*`, `auth_key`, `expected_build` or `board_trigger` require a restart. If a field changed on disk while the editor was open, review the competing values before saving.
- **Exit code 2 with `--dry-run`.** Commands that access a board, including `--board-status`, are incompatible with `--dry-run` and `--safe-mode`. Request a hardware check separately.
- **Profile verification failed.** Back up the data folder. If you returned to 7.0.2 after saving with a newer build, use your pre-upgrade backup. For damaged files, review [profile recovery](docs/CLI.en.md#profile-recovery-from-601). Normal saves refuse to replace an invalid seal. Only use `Silune.exe --seal-config` after verifying that all changes were intentional.
- **Exit code 3.** A running instance owns the controller session. Use its tray menu to open the editor. Quit the session before `--seal-config`, `--protect-profile`, `--restore-profile` or either standalone editor.
- **No response in the pixel test.** Check the connection, activation button and capture area. Apply any pending edits. Run [Silune Lab → Pixel](docs/SILUNE-7.md#en) in the live session. If the status says **Observing**, release the button and select **Check and resume** after the board reconnects. In 7.1.0, the colour trigger is the only automation. The mouse controls pointer movement.
- **Missing firmware controls.** Silune 7 for Windows ships without a device image or programmer. Desktop updates preserve the attached device.
- **Pause / reconnect:** `P` pauses; if STOP cannot be confirmed after 3 attempts, Silune closes the HID link and reconnects unarmed. `C` (or tray «Переподключить плату») retries; `startup_failed` also retries every 2 s. `R` saves a diagnostics report. The tray action `STOP и выход` sends STOP and exits.
- **Installing Silune.** The [v0.7.3 pre-release](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.3) contains the original Windows x64 MSI for build 7.1.0. [Verify the checksum and GitHub build attestation](docs/SILUNE-7.md#verify) for the corresponding version, close Silune and run the verified installer. Uninstall using Settings → Apps. This keeps `%LOCALAPPDATA%\Pupue`.
- **Upgrading from an earlier ZIP.** Exit Silune and make a private backup of `%LOCALAPPDATA%\Pupue`. If you installed the earlier version with `install.cmd`, remove that registered copy through Settings → Apps before running the MSI. Choose the default removal without profile cleanup. Never use an old ZIP uninstaller on a directory shared with an MSI.
- **Repairing an installation.** Keep the existing folder intact. Use Windows Installer to repair an MSI installation. For a damaged installation from an earlier ZIP, restore the matching inventory and original files from a trusted backup before using its uninstaller.
- **Testing with a separate profile.** Copies of Silune use the same profile by default. To avoid changing the active profile, close Silune and set `PUPUE_DATA_DIR` to a new folder in a separate PowerShell session before launching the editor.
- **Removing a script installation.** Run `uninstall.cmd` in the installed folder. Silune stages the files listed in `.pupue-install.json` with matching hashes before removing registration or data. If a file is locked, close the app and retry. A missing inventory prevents removal. Use `uninstall.ps1 -RemoveData` only to reset the shared default profile, recovery copies, presets, verified history and standard logs for all copies. Firmware backups, reports and signing material remain. See [retention details](PRIVACY.md).
- **Updates.** Build 7.1.0 checks only stable releases through the tray action «Проверить обновления» or `--check-release`. With only pre-releases available, this check may report an error. Browse the [archive](https://github.com/kyomi-ml/Silune/releases) directly. It does not download or install updates. `--check-update DIR` verifies the signed manifest and files in a local application folder. Use the [MSI checks](docs/SILUNE-7.md#verify) for a downloaded installer.
- **SmartScreen or unknown publisher.** Windows may show a warning when a build lacks an Authenticode publisher signature. Stop if the SHA-256 or GitHub attestation check fails.
- **Where are logs?** Relative `log_file` names resolve under `%LOCALAPPDATA%\Pupue`. Absolute paths are respected. Look in the data folder for `crash.log` and in its `reports` subfolder for diagnostic reports.
- **Restore points from the Python era fail.** Old self-signed manifests are rejected. Create a new restore point from a verified package.

## Security

Do not post keys, full config files, serial numbers or private paths publicly. See [SECURITY.md](SECURITY.md), [PRIVACY.md](PRIVACY.md) and [test coverage by version](docs/engineering/STATUS.md).

Known licensing limitation: USB Host Shield 2.0 is listed as GPL-2.0-only with `Open legal review`; GPLv3/GPLv2 compatibility must be resolved before redistribution. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
