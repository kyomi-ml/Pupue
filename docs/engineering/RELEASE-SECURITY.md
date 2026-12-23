# Подпись и проверка релиза Pupue 4.0.0

## Схема

- `dist/pupue.release.json` содержит хеши SHA-256 (`files`) и подпись **Ed25519** (`signature.scheme = "ed25519"`, `key_id = "pupue-release-1"`).
- Публичный ключ зашит в `src/release.rs` (`RELEASE_PUBLIC_KEY_HEX`, `RELEASE_KEY_ID`). Приватный seed в репозиторий не попадает: он лежит в `%LOCALAPPDATA%\Pupue\release-signing-key.hex` с ограниченным ACL. Этот путь — локальный секрет владельца сборки; не копируй его в git/архивы.
- Подписывается канонический JSON манифеста **без поля `signature`**: `sort_keys=True`, `ensure_ascii=True`, разделители `, ` / `: ` (тот же `integrity::canonical_json`, что используется печатями профиля).
- `release::verify_release()` сначала проверяет подпись, затем метаданные и SHA-256 каждого файла. Она используется в `--check-update`, `--rollback-app`, restore points и `--selftest --deep`.
- Единственный билд — `pupue.exe`; в `files` входят `pupue.exe` и `pupue.exe.sha256` (sidecar обязан содержать `<sha256(pupue.exe)>  pupue.exe`). Старое опциональное имя `pupue-tray.exe` ещё принимается верификатором для совместимости, но в поставку больше не входит.

## Сборка и подпись

```powershell
cargo build --release --bins
python -B scripts\stage_firmware_update.py   # assets/firmware_update + MANIFEST_SHA256
node scripts\package_release.mjs              # dist/pupue.exe + метаданные + подпись
pwsh -NoProfile -File scripts\package_portable.ps1   # dist/pupue-4.0.0-windows-x64.zip + .sha256
.\dist\pupue.exe --check-update dist
.\dist\pupue.exe --selftest --deep
```

Кэши `target/`, `.cargo-home/` и `firmware/.pio/`, а также старый `legacy/dist-3.1.11/` в репозиторий не входят (gitignored); при следующей сборке Cargo/PlatformIO заново скачают зависимости. Готовый `dist/` самодостаточен: `pupue.exe` — один файл, внутри него дефолтный профиль и firmware bundle; в `dist/` рядом лежат только `pupue.exe.sha256`, `pupue.release.json`, `pupue.sbom.json` и (после portable-упаковки) ZIP с `.sha256`.

`scripts/package_release.mjs` копирует только `target/release/pupue.exe` в `dist/` (удаляя старые `pupue-tray.exe`, `config.json`, `firmware_update/`), генерирует CycloneDX SBOM (`dist/pupue.sbom.json` из `Cargo.lock`, 151 компонент), пересчитывает sidecar/хеши, проверяет, что seed соответствует зашитому публичному ключу, и записывает подписанный манифест. `scripts/package_portable.ps1` после этого собирает `dist/pupue-4.0.0-windows-x64.zip` и `.sha256`: exe, метаданные, корневые документы и `install.*`/`uninstall.*`. ZIP не входит в подписанный `pupue.release.json`, но содержит подписанные exe и манифест; release workflow проверяет хеш ZIP и обязательные файлы внутри. В `build_inputs` входят хеши SBOM, `assets/app.ico`, `assets/default-config.json`, firmware-манифеста, `leonardo.hex` и notices; они покрыты подписью. SHA-256 firmware-манифеста отдельно зашит в `src/firmware_update.rs` (`MANIFEST_SHA256 = 35edbc5790e06d6f8f581602b6c296e7f97eb5cc642c1589889a1fbbf5588d56`) и обновляется staging-скриптом.

## Что именно защищено

- Подмена `pupue.exe`, sidecar или полей манифеста (версия, files, build_inputs) ломает подпись/хеш; без приватного ключа злоумышленник не может переподписать изменённый набор. Вшитые ресурсы защищены только подписью внешнего манифеста/хешем; сам exe при этом не подписан Authenticode.
- Отсутствующий или старый формат подписи (`state: self-signed` из Python-релизов) теперь **отклоняется**: старые self-signed архивы не считаются доверенными. Это осознанное ужесточение.
- `--selftest --deep` дополнительно проверяет DPAPI round-trip, подпись текущего release-манифеста (если он есть рядом; у одиночного exe без метаданных — пропускает с пометкой portable), вшитый firmware bundle и его распаковку в AppData.
- Дефолтный профиль внутри exe: портируемая копия `builds\config.json` с штатным ключом `0xE21D217E` и пересчитанной печатью; DPAPI-токен исходного профиля в exe не вшивается. При первом запуске на чистом `%LOCALAPPDATA%` создаётся `config.json`, существующий профиль не перезаписывается.

## Ограничения и ротация

- PE-файлы **не подписаны Authenticode**; Ed25519 защищает манифест и файлы, но не заменяет доверенную подпись Windows/SmartScreen. Для распространения стоит добавить Authenticode или MSIX-подпись отдельным этапом.
- Встроен один ключ `pupue-release-1`. При компрометации/ротации нужно добавить новый `key_id` и публичный ключ в бинарник, пересобрать его и только потом подписывать новые релизы новым seed. Старые релизы со старым ключом перестанут проходить после удаления старого ключа.
- Приватный seed — локальный файл, а не HSM/смарт-карта. Для production-релиза лучше перенести его в аппаратный/CI-секрет и не хранить на рабочей машине.
- Воспроизводимость байт-в-байт не гарантируется (время/пути/линковка MSVC); `Cargo.lock` зафиксирован, `package_release.mjs` всегда хеширует фактически собранные файлы.
