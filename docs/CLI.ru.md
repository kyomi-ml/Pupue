# Команды Pupue 5.0.0

Справка относится к выпуску 5.0.0. В установленной и распакованной версии Silune 6.0.0 файл называется `Silune.exe`. См. [руководство Silune 6](SILUNE-6.md#ru).

```text
pupue.exe --selftest [--deep] | --dry-run --seconds N | --config PATH | --stock
pupue.exe --doctor [--json] | --board-status | --support-bundle | --history | --replay [SESSION] | --recovery
pupue.exe --compare-reports BEFORE AFTER | --report-trends [REPORT...]
pupue.exe --power-compare VOLTAGE_CSV HEALTH_CSV
pupue.exe --hardware-lab [--voltage CSV] [--seconds N]
pupue.exe --mouse-bench direct --mouse-device N | --mouse-bench board | --list-mice
pupue.exe --compare-mouse-bench DIRECT BOARD | --mouse-check | --mouse-test
pupue.exe --mouse-buttons-direct [--mouse-device N]
pupue.exe --record-board-health CSV [--seconds N]
pupue.exe --usb-info | --licenses | --flash | --rollback-firmware BACKUP
pupue.exe --register-board
pupue.exe --profile-history | --profile-diff REV | --restore-profile REV
pupue.exe --seal-config | --protect-profile | --repair-profile
pupue.exe --enable-aim | --disable-aim | --control-center | --silune
pupue.exe --aim-bench [--seconds N] [--json] | --aim-preview PATH.bmp
pupue.exe --create-point | --list-points | --inspect-point ID | --restore-point ID NEW_FOLDER
pupue.exe --check-update [SOURCE] | --check-release | --rollback-app VERSION NEW_FOLDER
```

Полный список ключей и их сочетаний выводит `pupue.exe --help`. Для команд, открывающих устройство или изменяющих профиль, сначала завершите сеанс в трее. Используйте `--board-status` отдельно. При сочетании с `--dry-run` программа завершится с кодом 2 до открытия платы. Перед восстановлением профиля или прошивки сохраните резервную копию. Сформированный пакет поддержки проверьте перед передачей.
