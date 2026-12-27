# Команды Silune 6.0.0

Откройте PowerShell в папке установленной или распакованной версии. Для запуска из текущей папки ставьте `.\` перед именем файла, например `.\Silune.exe --version`. Версия 6.0.0 выводит `Silune 6.0.0`. После сборки через Cargo файл называется `pupue.exe`.

[Руководство](GUIDE.ru.md) · [Отдельный тестовый профиль](SILUNE-6.md#ru) · [Справка версии 5.0.0](https://github.com/kyomi-ml/Silune/blob/v5.0.0/docs/CLI.ru.md)

```text
Silune.exe --selftest [--deep] | --dry-run --seconds N | --config PATH | --stock
Silune.exe --doctor [--json] | --board-status | --support-bundle | --history | --replay [SESSION] | --recovery
Silune.exe --compare-reports BEFORE AFTER | --report-trends [REPORT...]
Silune.exe --power-compare VOLTAGE_CSV HEALTH_CSV
Silune.exe --hardware-lab [--voltage CSV] [--seconds N]
Silune.exe --mouse-bench direct --mouse-device N | --mouse-bench board | --list-mice
Silune.exe --compare-mouse-bench DIRECT BOARD | --mouse-check | --mouse-test
Silune.exe --mouse-buttons-direct [--mouse-device N]
Silune.exe --record-board-health CSV [--seconds N]
Silune.exe --usb-info | --licenses | --flash | --rollback-firmware BACKUP
Silune.exe --register-board
Silune.exe --profile-history | --profile-diff REV | --restore-profile REV
Silune.exe --seal-config | --protect-profile | --repair-profile
Silune.exe --enable-aim | --disable-aim | --control-center | --silune
Silune.exe --aim-bench [--seconds N] [--json] | --aim-preview PATH.bmp
Silune.exe --create-point | --list-points | --inspect-point ID | --restore-point ID NEW_FOLDER
Silune.exe --check-update [SOURCE] | --check-release | --rollback-app VERSION NEW_FOLDER
```

Полный список ключей и их сочетаний выводит `Silune.exe --help`. Для команд, открывающих устройство или изменяющих профиль, сначала завершите сеанс в трее. Используйте `--board-status` отдельно. При сочетании с `--dry-run` программа завершится с кодом 2 до открытия платы. Перед восстановлением профиля или прошивки сохраните резервную копию. Сформированный пакет поддержки проверьте перед передачей.
