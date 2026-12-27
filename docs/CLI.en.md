# Silune 6.0.0 commands

Open PowerShell in the installation or extracted ZIP folder. Prefix the filename with `.\` when running commands from the current folder. For example, `.\Silune.exe --version` prints `Silune 6.0.0`. The local Cargo build uses `pupue.exe`.

[Silune 6 guide](SILUNE-6.md#en) · [5.0.0 command reference](https://github.com/kyomi-ml/Silune/blob/v5.0.0/docs/CLI.en.md)

```text
Silune.exe --selftest [--deep] | --dry-run --seconds N | --config PATH | --stock
Silune.exe --doctor [--json] | --board-status | --support-bundle | --history | --replay [SESSION] | --recovery
Silune.exe --compare-reports BEFORE AFTER | --report-trends [REPORT...]
Silune.exe --power-compare VOLTAGE_CSV HEALTH_CSV | --hardware-lab [--voltage CSV] [--seconds N]
Silune.exe --mouse-bench direct --mouse-device N | --mouse-bench board | --list-mice
Silune.exe --compare-mouse-bench DIRECT BOARD | --mouse-check | --mouse-test
Silune.exe --mouse-buttons-direct [--mouse-device N] | --record-board-health CSV [--seconds N]
Silune.exe --usb-info | --licenses | --flash | --rollback-firmware BACKUP | --register-board
Silune.exe --profile-history | --profile-diff REV | --restore-profile REV
Silune.exe --seal-config | --protect-profile | --repair-profile
Silune.exe --enable-aim | --disable-aim | --control-center | --silune
Silune.exe --aim-bench [--seconds N] [--json] | --aim-preview PATH.bmp
Silune.exe --create-point | --list-points | --inspect-point ID | --restore-point ID NEW_FOLDER
Silune.exe --check-update [SOURCE] | --check-release | --rollback-app VERSION NEW_FOLDER
```

Run `Silune.exe --help` for the complete list and accepted combinations. Quit the tray session before using commands that open the device or modify the profile. Use `--board-status` separately. Combining it with `--dry-run` exits with code 2 before opening the device. Back up your profile before attempting recovery. Review support archives before sharing them.

## Profile recovery from 6.0.1

Exit the tray session and back up the data folder privately. Use `--profile-history` to find the full revision ID, review it with `--profile-diff REV` and restore with `--restore-profile REV`. Window placement, presets and reports are separate files. The editor history shows a subset of 36 fields.

Explicit `--repair-profile` requires a verified protected recovery copy. Damaged bytes are saved alongside the original under a unique `.damaged-…` name. If reading fails, the file exceeds 4 MiB or a copy cannot be written, recovery stops. Check permissions and disk space before retrying. Use the original Windows account for a protected profile.
