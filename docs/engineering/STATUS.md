# Silune для Windows

Для Windows 7.0.0 выбран пакет без образа и мастера прошивки. [Руководство](../SILUNE-7.md#ru) · [История разработки](../../CHANGELOG.md) · [Выпуски на GitHub](https://github.com/kyomi-ml/Silune/releases) · [Проверка поставки](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/DESKTOP-DISTRIBUTION-REVIEW.md)

## Проверки Silune 6.0.0

На [одноразовой машине Windows](https://github.com/kyomi-ml/Silune/actions/runs/52084350866) проверены первый запуск, повторное открытие профиля, навигация, компактный режим и сохранение настроек редактора. [Проверка обновлений MSI](https://github.com/kyomi-ml/Silune/blob/master/scripts/test_msi_upgrade.ps1) охватывает переходы с 4.0.0 и 5.0.0 на 6.0.0, повторный запуск, удаление и возврат. Для проверки использовались отдельные тестовые профили. Физическое устройство в этих сценариях не участвовало.

[Установка и возврат](../GUIDE.ru.md#обновление-и-возврат) · [Команды и параметры](../CLI.ru.md) · [Границы аппаратных проверок](../DEVICES.md)

## Архив Pupue 5.0.0

Silune — редактор профилей и устройства. Команды, имя исполняемого файла `pupue.exe`, каталог данных и схема профиля сохранены для перехода с 4.x. На Windows доступны версия с установщиком и портативный архив.

| Материал | Где посмотреть |
| --- | --- |
| Замечания к выпуску | [5.0.0](https://github.com/kyomi-ml/Silune/blob/v5.0.0/RELEASE_NOTES.md) |
| Проверки и границы поддержки | [QA](QA-5.0.0.md) |
| Установка, обновление, возврат | [Руководство 5.0.0](https://github.com/kyomi-ml/Silune/blob/v5.0.0/docs/GUIDE.ru.md) |
| Исходный план и исполнение | [Прогресс](https://github.com/kyomi-ml/Silune/blob/v5.0.0/planning/pupue-5/PROGRESS.md) |
| Архив 4.1.0 | [Статус](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STATUS-4.1.0.md) и [проверки](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/QA-4.1.0.md) |

Тест мыши на Leonardo v8 показал прохождение XButton 2 при подтверждённом STOP. Приоритет дальнейшей проверки — физическое отключение и восстановление связи с несколькими платами, подтверждение остановки программных движений, перенос между мониторами и доступность с экранным диктором.
