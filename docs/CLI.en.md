# Pupue 5.0.0 commands

This page describes the 5.0.0 release. In Silune 6.0.0, installed and extracted packages use `Silune.exe`. See the [Silune 6 guide](SILUNE-6.md#en).

```text
pupue.exe --selftest [--deep] | --dry-run --seconds N | --config PATH | --stock
pupue.exe --doctor [--json] | --board-status | --support-bundle | --history | --replay [SESSION] | --recovery
pupue.exe --compare-reports BEFORE AFTER | --report-trends [REPORT...]
pupue.exe --power-compare VOLTAGE_CSV HEALTH_CSV | --hardware-lab [--voltage CSV] [--seconds N]
pupue.exe --mouse-bench direct --mouse-device N | --mouse-bench board | --list-mice
pupue.exe --compare-mouse-bench DIRECT BOARD | --mouse-check | --mouse-test
pupue.exe --mouse-buttons-direct [--mouse-device N] | --record-board-health CSV [--seconds N]
pupue.exe --usb-info | --licenses | --flash | --rollback-firmware BACKUP | --register-board
pupue.exe --profile-history | --profile-diff REV | --restore-profile REV
pupue.exe --seal-config | --protect-profile | --repair-profile
pupue.exe --enable-aim | --disable-aim | --control-center | --silune
pupue.exe --aim-bench [--seconds N] [--json] | --aim-preview PATH.bmp
pupue.exe --create-point | --list-points | --inspect-point ID | --restore-point ID NEW_FOLDER
pupue.exe --check-update [SOURCE] | --check-release | --rollback-app VERSION NEW_FOLDER
```

Run `pupue.exe --help` for the complete list and accepted combinations. Quit the tray session before using commands that open the device or modify the profile. Use `--board-status` separately. Combining it with `--dry-run` exits with code 2 before opening the device. Back up your profile before attempting recovery. Review support archives before sharing them.
