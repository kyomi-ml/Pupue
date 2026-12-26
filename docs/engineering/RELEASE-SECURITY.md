# Подпись и проверка релиза Pupue 4.1.0

## Схема

- `dist/pupue.release.json` — **финальный manifest schema 2**, подписанный Ed25519 (`key_id = "pupue-release-1"`). Он покрывает 7 файлов: `pupue.exe`, `pupue.exe.sha256`, `pupue.sbom.json`, `pupue-4.1.0-windows-x64.msi`, `.msi.sha256`, `.zip`, `.zip.sha256`.
- Внутри MSI и ZIP лежит **payload-манифест** schema 2, который покрывает только `pupue.exe`, `pupue.exe.sha256` и SBOM. Контейнер не может содержать хеш самого себя; финальный manifest лежит рядом с артефактами в `dist/` и публикуется отдельным asset. `--check-update` в распакованной установленной папке допускает отсутствие MSI/ZIP, но проверяет все присутствующие перечисленные файлы; exe и его sidecar обязательны.
- Публичный ключ зашит в `src/release.rs` (`RELEASE_PUBLIC_KEY_HEX`, `RELEASE_KEY_ID`). Приватный seed — 64 hex-символа, передается через `PUPUE_RELEASE_SIGNING_KEY` (рекомендуется CI secret) или локальный `%LOCALAPPDATA%\Pupue\release-signing-key.hex`. Он не входит в git/релиз.
- Подписывается канонический JSON без поля `signature`: сортировка ключей, `ensure_ascii`, разделители `, ` / `: ` — тот же `integrity::canonical_json`. `release::verify_release()` сначала проверяет подпись, затем версию/имена/типы и SHA-256 каждого файла; `--check-update`, `--rollback-app`, restore points и `--selftest --deep` используют этот верификатор.
- Имена контейнеров привязаны к подписанной версии. Неизвестные имена, sidecar с чужим именем, неверный хеш или присутствующий, но не покрытый манифестом SBOM/MSI/ZIP отклоняются. Schema 1 (только exe + sidecar) поддерживается для старых установок; схема 2 — для 4.1.0.

## Сборка и подпись

```powershell
cargo build --release
node scripts\package_release.mjs           # exe + sidecar + SBOM + payload manifest (Ed25519)
powershell -File scripts\build_msi.ps1     # MSI + .msi.sha256
# powershell -File scripts\sign_pe.ps1 -Path .\dist\pupue-4.1.0-windows-x64.msi
powershell -File scripts\write_sha256.ps1 -Path .\dist\pupue-4.1.0-windows-x64.msi
powershell -File scripts\package_portable.ps1  # ZIP + .zip.sha256
node scripts\finalize_release.mjs          # 7-file schema-2 manifest, Ed25519
.\dist\pupue.exe --check-update dist
.\dist\pupue.exe --selftest --deep
```

`scripts/release_manifest.mjs` — общие функции (версия из `Cargo.toml`, canonical JSON, seed/key pin, sidecar assertion). `package_release.mjs` готовит payload и очищает старые контейнеры; `finalize_release.mjs` запускается только после MSI и ZIP, проверяет sidecar'ы и подписывает финальный manifest. `.msi.sha256` пересчитывается `scripts/write_sha256.ps1` **после** Authenticode; release workflow делает это отдельным шагом. Оба скрипта читают версию из Cargo.toml; ручного `4.0.0` больше нет.

Release workflow (`.github/workflows/release.yml`): preflight tag `v4.1.0` == версия Cargo.toml и тег на HEAD → build firmware → stage/verify → test → build exe → optional Authenticode exe → prepare → MSI → optional Authenticode MSI → rehash MSI → ZIP → finalize → `--selftest --deep` + `--check-update dist` → проверка всех хэшей/имен/GPL-файлов → attestation → publish. CI (`.github/workflows/ci.yml`) запускается на push всех веток и PR, выполняет fmt/clippy/tests, MSI-smoke и firmware job.

В `build_inputs` подписанного manifest входят хеши SBOM, `app.ico`, `default-config.json`, firmware-манифеста, `leonardo.hex` и firmware notices; verifier сейчас не перечитывает `build_inputs` отдельно — это известное ограничение. SBOM минимальный (name/version/checksum, без license/purl/графа). SHA-256 firmware-манифеста зашит в `src/firmware_update.rs` и обновляется `scripts/stage_firmware_update.py`.

## Что защищено и как проверять

- Подмена exe, sidecar, SBOM, MSI, ZIP или полей manifest ломает подпись/хеш. Без приватного seed злоумышленник не может переподписать изменённый набор. Без Authenticode сертификата это доказывает целостность относительно вшитого ключа, но не публичную личность издателя.
- `install.ps1` требует `pupue.exe.sha256` и `pupue.release.json`; сверяет exe с sidecar и manifest, sidecar — с manifest; проверяет форму Ed25519-подписи; запускает `pupue.exe --check-update <папка>` как дополнительную проверку (PowerShell сам Ed25519 не реализует); проверяет Authenticode: `Valid` — OK, `NotSigned` — предупреждение (development), иная ошибка — отказ. Без sidecar/манифеста установка не идёт.
- `--selftest --deep` проверяет DPAPI round-trip, manifest (если рядом), вшитый firmware bundle и его распаковку. `--check-update dist` проверяет финальный manifest и все присутствующие артефакты; после публикации проверяйте `.sha256`, manifest и Authenticode.
- Release workflow дополнительно проверяет GPL/MIT notices в ZIP/MSI payload, portable install smoke и MSI install/uninstall smoke. Тесты `tests/release_manifest.rs` (9) покрывают все 7 файлов, подмену exe/SBOM/MSI/ZIP/sidecar, отсутствие MSI/ZIP в установленной папке, непокрытые артефакты, неизвестные имена, неверную версию, legacy schema 1.

## Ограничения и ротация

- Локальная сборка 4.1.0 — `NotSigned` (сертификата нет). Signed-ветка workflow с реальным PFX не проверялась в этой среде. Без публичного сертификата Windows покажет неизвестного издателя; Authenticode — основной якорь издателя.
- Seed — локальный файл/CI secret, не HSM. При утечке: новый `key_id` + публичный ключ в бинарнике, пересборка и только потом новые релизы; старые перестанут проходить после удаления старого ключа.
- Байт-в-байт воспроизводимость MSI/ZIP/exe не гарантируется (время/пути/линковка). `Cargo.lock` зафиксирован; сценарий опирается на checksum, подпись и attestation, а не на reproducible build.
- Минимальный SBOM; `build_inputs` не перепроверяются верификатором; USB Host Shield GPL-2.0 legal review не решён (см. `THIRD_PARTY_NOTICES.md`).
