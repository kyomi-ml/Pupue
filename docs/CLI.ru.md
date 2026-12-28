# Команды Silune 7.1.0

Чтобы проверить свою версию и доступные команды, откройте PowerShell в папке установки, по умолчанию `%LOCALAPPDATA%\Programs\Silune`. Выполните `.\Silune.exe --version` и `.\Silune.exe --help`. После сборки через Cargo файл называется `pupue.exe`. Для [версии 7.0.2](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.2) используйте справку `--help` из соответствующей установки.

[Руководство](GUIDE.ru.md) · [Отдельный тестовый профиль](SILUNE-6.md#ru) · [Справка версии 5.0.0](https://github.com/kyomi-ml/Silune/blob/v0.5.0/docs/CLI.ru.md)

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
Silune.exe --usb-info | --licenses | --distribution-info
Silune.exe --profile-history | --profile-diff REV | --restore-profile REV
Silune.exe --seal-config | --protect-profile | --repair-profile
Silune.exe --control-center | --silune
Silune.exe --restore-desktop BACKUP NEW_FOLDER
Silune.exe --check-update [SOURCE] | --check-release | --rollback-app VERSION NEW_FOLDER
```

Полный список ключей и их сочетаний выводит `Silune.exe --help`. Для команд, открывающих устройство или изменяющих профиль, сначала завершите сеанс в трее. Используйте `--board-status` отдельно. При сочетании с `--dry-run` программа завершится с кодом 2 до открытия платы. Перед восстановлением профиля сохраните резервную копию. Сформированный пакет поддержки проверьте перед передачей.

## Совместимость профилей

Сохраните копию папки данных перед первым запуском 7.1.0. При открытии профиля из 7.0.2 Silune проверяет печать v5 по исходным полям. При сохранении программа убирает устаревшие поля и записывает печать v6 для актуальных настроек. Версия 7.0.2 не распознаёт v6. Для возврата оставьте резервную копию. Для отдельного теста задайте `PUPUE_DATA_DIR` в новом сеансе PowerShell и укажите пустую папку.

## Восстановление профиля в 6.0.1 и новее

Завершите приложение через трей и сохраните приватную копию папки данных. Закройте другие редакторы профиля. Команда `--profile-history` выводит идентификаторы доступных ревизий. Сравните выбранную командой `--profile-diff REV`, затем используйте `--restore-profile REV`. Замените REV полным идентификатором из списка. Это восстановление основного файла. Положение окна, наборы и отчёты хранятся отдельно.

Для повреждённого файла доступна явная команда `--repair-profile`. Приложение ищет проверенную защищённую копию и сохраняет исходные байты рядом с профилем в файле с суффиксом `.damaged-…`. При ошибке чтения, превышении 4 МиБ или невозможности записать копию операция останавливается. Свободное место и права доступа нужно проверить до повтора. Для файла, защищённого другой учётной записью, используйте исходную учётную запись Windows. Автоматической перезаписи при запуске диагностики нет.
