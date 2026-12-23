# Подпись и проверка релиза Pupue 4.0.0

## Схема

- `dist/pupue.release.json` содержит хеши SHA-256 (`files`) и подпись **Ed25519** (`signature.scheme = "ed25519"`, `key_id = "pupue-release-1"`).
- Публичный ключ зашит в `src/release.rs` (`RELEASE_PUBLIC_KEY_HEX`, `RELEASE_KEY_ID`). Приватный seed в репозиторий не попадает: он лежит в `%LOCALAPPDATA%\Pupue\release-signing-key.hex` с ограниченным ACL. Этот путь — локальный секрет владельца сборки; не копируй его в git/архивы.
- Подписывается канонический JSON манифеста **без поля `signature`**: `sort_keys=True`, `ensure_ascii=True`, разделители `, ` / `: ` (тот же `integrity::canonical_json`, что используется печатями профиля).
- `release::verify_release()` сначала проверяет подпись, затем метаданные и SHA-256 каждого файла. Она используется в `--check-update`, `--rollback-app`, restore points и `--selftest --deep`.
- Разрешённые имена файлов: `pupue.exe`, `pupue.exe.sha256`, опционально `pupue-tray.exe`. Обязательны первые два; sidecar обязан содержать `<sha256(pupue.exe)>  pupue.exe`.

## Сборка и подпись

```powershell
cargo build --release --bins
python -B scripts\stage_firmware_update.py   # build/ + build/firmware_update
node scripts\package_release.mjs              # dist/ + подпись
.\dist\pupue.exe --check-update dist
.\dist\pupue.exe --selftest --deep
```

Кэши `target/`, `.cargo-home/` и `firmware/.pio/`, старый `legacy/dist-3.1.11/` и staging `build/` после финальной сборки удалены; при следующей сборке Cargo/PlatformIO заново скачают зависимости. Готовый `dist/` самодостаточен (включая `dist/firmware_update`).

`scripts/package_release.mjs` копирует оба exe, `config.json`, уведомления и проверенный `build/firmware_update` в `dist/`, генерирует CycloneDX SBOM (`dist/pupue.sbom.json` из `Cargo.lock`, 151 компонент), пересчитывает sidecar/хеши, проверяет, что seed соответствует зашитому публичному ключу, и записывает подписанный манифест. Хеши SBOM и firmware-манифеста входят в `build_inputs` и покрыты подписью; SHA-256 самого firmware-манифеста отдельно зашит в `src/firmware_update.rs` (`MANIFEST_SHA256 = ec1d5984c6157dcda8d98aadf8b2b494fdced1df6adce3ef576efb4edef06c42`).

## Что именно защищено

- Подмена `pupue.exe`, `pupue-tray.exe`, sidecar или полей манифеста (версия, files, build_inputs) ломает подпись/хеш; без приватного ключа злоумышленник не может переподписать изменённый набор.
- Отсутствующий или старый формат подписи (`state: self-signed` из Python-релизов) теперь **отклоняется**: старые self-signed архивы не считаются доверенными. Это осознанное ужесточение.
- `--selftest --deep` дополнительно проверяет DPAPI round-trip, подпись текущего release-манифеста (если он есть рядом) и статус firmware bundle.

## Ограничения и ротация

- PE-файлы **не подписаны Authenticode**; Ed25519 защищает манифест и файлы, но не заменяет доверенную подпись Windows/SmartScreen. Для распространения стоит добавить Authenticode или MSIX-подпись отдельным этапом.
- Встроен один ключ `pupue-release-1`. При компрометации/ротации нужно добавить новый `key_id` и публичный ключ в бинарник, пересобрать его и только потом подписывать новые релизы новым seed. Старые релизы со старым ключом перестанут проходить после удаления старого ключа.
- Приватный seed — локальный файл, а не HSM/смарт-карта. Для production-релиза лучше перенести его в аппаратный/CI-секрет и не хранить на рабочей машине.
- Воспроизводимость байт-в-байт не гарантируется (время/пути/линковка MSVC); `Cargo.lock` зафиксирован, `package_release.mjs` всегда хеширует фактически собранные файлы.
