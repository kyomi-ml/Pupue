# Silune · архив выпусков / release archive

Семь архивных выпусков ниже имеют статус **Pre-release**. В Windows, именах файлов и подписанных манифестах сохранены номера исходных сборок. Например, **0.7.3** устанавливает **7.1.0**. Для записи экрана выберите [актуальную стабильную версию](https://github.com/kyomi-ml/Silune/releases/latest).

The seven archived releases below are pre-releases. The original installers, checksums and signed records retain the Windows build numbers. If you have 7.1.0, you already have the build published as 0.7.3. For screen recording, use the [latest stable release](https://github.com/kyomi-ml/Silune/releases/latest). Older in-app update checks and links in packaged guides may no longer work.

| GitHub | Windows | x64 | Source | SHA-256 · MSI |
| --- | --- | --- | --- | --- |
| [0.7.3](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.3) | 7.1.0 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.7.3/Silune-7.1.0-windows-x64.msi) | [`aa66ae6f`](https://github.com/kyomi-ml/Silune/commit/aa66ae6f44eef6379714a1b6d8027c6b83b82fc7) | `a607c369173e2f120197b58dd604cc11561b47828b3c4d44fb7e8fbd95212aa0` |
| [0.7.2](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.2) | 7.0.2 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.7.2/Silune-7.0.2-windows-x64.msi) | [`73f74d0a`](https://github.com/kyomi-ml/Silune/commit/73f74d0a0d3239d303e181b451a69d77888cf0a7) | `f0f0fbab2094dc84b29d5a72959e8f2808493f5dbd93254a930598810edbf495` |
| [0.7.1](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.1) | 7.0.1 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.7.1/Silune-7.0.1-windows-x64.msi) | [`87b6a52e`](https://github.com/kyomi-ml/Silune/commit/87b6a52e9877b871e574cb5b80c01538f471013c) | `506df5ad5179020eb0539162f8c0cd381ff2e0fc9082f05b65005250b6443bae` |
| [0.7.0](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.0) | 7.0.0 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.7.0/Silune-7.0.0-windows-x64.msi) | [`4f69e4e2`](https://github.com/kyomi-ml/Silune/commit/4f69e4e219f4f0efafc6fa2aa08b757aad92c3db) | `4d5b3b264a003e17fa7b4f0f44372596a48322e52c8432bc3cdc1463e22b18a3` |
| [0.6.0](https://github.com/kyomi-ml/Silune/releases/tag/v0.6.0) | 6.0.0 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.6.0/Silune-6.0.0-windows-x64.msi) | [`d5555fb1`](https://github.com/kyomi-ml/Silune/commit/d5555fb1106cb03a055d215cb7671ac391818521) | `bde099f0f9c6632b7d38e39c1c791c38a1495dda53d26383a7927f99cc532cb9` |
| [0.5.0](https://github.com/kyomi-ml/Silune/releases/tag/v0.5.0) | 5.0.0 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.5.0/pupue-5.0.0-windows-x64.msi) | [`6f56fd3c`](https://github.com/kyomi-ml/Silune/commit/6f56fd3c1f02084db7ac1e90fe6c7889c48f0a07) | `2f49bda9e9c2f593384a6f89589bb98b4052a8fbbfea3828b9efecee18e441cd` |
| [0.4.0](https://github.com/kyomi-ml/Silune/releases/tag/v0.4.0) | 4.0.0 | [MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.4.0/pupue-4.0.0-windows-x64.msi) | [`0e84254d`](https://github.com/kyomi-ml/Silune/commit/0e84254d8bd68efdeeb46ef30c176d4f4a1ffb9e) | `dde123b7a60e7ee3c43db03ba3fc85a49ff6261000e7a842cb703c1a7339529c` |

## Проверка загрузки / Verify a download

Для проверки файла используйте строку своей версии. Проверьте происхождение сборки 7.1.0 с её исходным идентификатором в аттестации. Установщик 7.1.0 без Authenticode. [Манифест и перечень зависимостей](releases/v7.1.0/).

Use the row for your version. GitHub attested the original build using its original tag. The historical source reference in the verification command identifies the signing workflow run. Download the file using the new link above.

```powershell
$file = ".\Silune-7.1.0-windows-x64.msi"
$expected = "a607c369173e2f120197b58dd604cc11561b47828b3c4d44fb7e8fbd95212aa0"
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) { throw "SHA-256 mismatch" }
gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v7.1.0 --source-digest aa66ae6f44eef6379714a1b6d8027c6b83b82fc7
if ($LASTEXITCODE) { throw "Provenance verification failed" }
```

[Текущий архив на GitHub / GitHub releases](https://github.com/kyomi-ml/Silune/releases) · [Руководство для Windows / Windows guide](SILUNE-7.md)
