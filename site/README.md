# Silune website

The English and Russian editions are static exports. Each locale has a home page, downloads, features, a browser input test, a searchable device catalogue, device pages, benchmarks, guides, release notes, a roadmap, privacy, security and community pages. The language switch keeps the current page.

## Build and preview

Run these commands from the repository root with Node.js and npm.

```powershell
npm ci --prefix site
node site/build.mjs
node --test site/test.mjs
```

Open `site/dist/index.html` or `site/dist/ru/index.html` in a browser. To share a build with a tester, copy the **whole** `site/dist` directory from a clean build. It works at a subpath and over `file:`. For local HTTP testing with Python installed, run `python -m http.server 8080 --bind 127.0.0.1 --directory site/dist` and open [localhost](http://127.0.0.1:8080/).

The build uses React, esbuild, the glass tabs and Inter from this directory. Generated pages include local styles, scripts, artwork, fonts, video and licenses. No hosting account, controller, tracking service or API key is required. Local builds only write files. The [Pages workflow](../.github/workflows/pages.yml) publishes the tested site from master at [kyomi-ml.github.io/Silune](https://kyomi-ml.github.io/Silune/). Canonical and social links point there. The visible resources also work offline. To rebuild the social card and screenshots run `node scripts/build_site_media.mjs` with Playwright, Chrome and FFmpeg available. Optional environment variables are `SILUNE_PLAYWRIGHT`, `SILUNE_CHROME` and `FFMPEG`.

## What to check

- On the home and Features pages, follow **Quick start** and check the recording, replay and clip instructions. Open each language and compare the screenshots with the native Windows UI.
- In the changelog, open **Watch demo** under 1.0.0 to play the [15-second archive film](../media/silune-short.mp4) with sound. Press Escape and check that sound stops and focus returns. The changelog also links to the 0.5.0 tour.
- Check the single MSI asset for the version in [release.json](release.json). Compare its filename, size and SHA-256 with both download pages. Try copying the link and SHA-256 on a phone. If the browser denies clipboard access, the site selects the text for manual copying.
- On the Lab page, drag the mouse or monitor image left or right to zoom, adjust the lighting, switch tabs with the arrow keys and reset the demo. These changes affect the illustration on this page only.
- Start the browser test. Move, press and scroll inside the grid. Pause and resume, then clear the result. The grid retains up to 720 trace points in memory. Counts measure browser events and cannot establish USB polling rate. Hiding the tab pauses collection.
- Filter the device catalogue by model and evidence type. Follow a result, change language and check its source. See [device guidance](../docs/DEVICES.md) for the distinction between bench tests, reference hardware and illustrations.
- Prepare a community report with synthetic data. The form creates a local draft and checks for common privacy mistakes. Review it before copying it into the [GitHub device form](../.github/ISSUE_TEMPLATE/device.yml). The website never submits a report. GitHub serves the template once it is on the default branch.

## Optional browser tests

With Playwright and its Chromium runtime already available, run `node site/browser-test.mjs`. Set `SILUNE_PLAYWRIGHT` to an absolute path to the Playwright package if module resolution cannot find it. Set `SILUNE_CHROME` to an installed Chrome executable to use that browser. Set `SILUNE_SHOTS=site/shots` to capture optional screenshots.

The script uses a new, offline browser context. It checks interaction, keyboard navigation, video, the input grid, filters, language switching, report drafting and responsive layouts at 320, 390, 768, 1024 and 1440 pixels. At 390 and 1440 pixels it sums the uncompressed local files requested by the Russian home page before interaction, including HTML, and checks the total against a 1 MB budget. This is a byte count. Real network timings depend on the host. Static tests verify the local link graph, release target, video bytes and evidence fields. They do not check the availability of remote pages. The optional media test uses `FFMPEG` and the local Git tag `v1.0.0` to compare all five archived shots with the original screenshots. Run that check in a checkout with the tag available.

## Editing the site

| File | Responsibility |
| --- | --- |
| [catalog.mjs](catalog.mjs) | Localized routes, evidence sources, device records and search |
| [details.mjs](details.mjs) | Guides, release notes, roadmap and public policies |
| [render.jsx](render.jsx) | Static page structure, navigation, downloads, preview and results |
| [showcase.jsx](showcase.jsx) · [trace.jsx](trace.jsx) · [directory.jsx](directory.jsx) | Interactive controls, pointer test, search and report draft |
| [client.jsx](client.jsx) · [style.css](style.css) | Hydration, dialogs, motion, layout and accessibility |
| [build.mjs](build.mjs) | Assets, licenses, website dependencies and export |
| [artwork.jsx](artwork.jsx) · [illustrations.mjs](illustrations.mjs) | Responsive, transparent WebP with the original PNG fallback |
| [release.json](release.json) · [sync-release.mjs](sync-release.mjs) | Publication date in UTC, installer filename, size, SHA-256 and publisher status |

Keep English and Russian strings together. If a source PNG changes, check its dimensions in `illustrations.mjs`, run `node site/encode-artwork.mjs` with the same Playwright and Chrome configuration, inspect the result at multiple widths and include the updated files from `site/artwork/`. The browser requests the selected illustration only. To refresh the native screenshots and social card, run the following in the repository root with the desktop toolchain, Playwright, Chrome and FFmpeg configured. Inspect the new PNGs and WebPs together. This keeps the original film intact. Its [generator and source assets](https://github.com/kyomi-ml/Silune/tree/v1.0.0) live at the 1.0.0 tag.

```powershell
./scripts/render_silune.ps1 -PublishMedia
node scripts/build_site_media.mjs
node site/build.mjs
node --test site/test.mjs
node site/browser-test.mjs
```

## Archived pre-releases

The archive uses `archiveTag` for GitHub release pages and downloads. The 0.7.3 pre-release keeps the original build number in `version` because Windows reports 7.1.0 and the asset remains `Silune-7.1.0-windows-x64.msi`. Verify it against the [original manifest](../docs/releases/v7.1.0/pupue.release.json) and the original source ref `refs/tags/v7.1.0` in the build attestation. Keep the installer links and screenshots aligned with the verified release.

## Refresh verified downloads

Run the sync after verifying a published Studio installer. It accepts a Preview for 0.8.x and 0.9.x and a stable release for 1.0.x. The version map defines the Windows Installer build. A successful sync replaces the archive metadata and removes `archiveTag`.

For a manual retry from `master`, confirm that only the permitted release files differ from the tag. Pin the verified workflow revision in `verificationSource` in [catalog.mjs](catalog.mjs) before syncing. The website and both public READMEs use that revision for the GitHub CLI check. Regular tag builds use their original tag automatically.

Verify the published MSI, its SHA-256, GitHub build provenance and publisher status. Check that the signed manifest is available at `docs/releases/vX.Y.Z/pupue.release.json` in the repository. Run these PowerShell commands from the repository root with the published version. Only add `--authenticode` after the version in the sync command when the installer has a verified Windows publisher signature.

```powershell
$version = Read-Host 'Published Studio version without the v prefix'
gh api "repos/kyomi-ml/Silune/releases/tags/v$version" | node site/sync-release.mjs $version
node scripts/sync_downloads.mjs --write
node scripts/sync_downloads.mjs --check
node site/build.mjs
node --test site/test.mjs
node site/browser-test.mjs
```

`sync-release.mjs` reads the MSI digest from the GitHub release API and writes local metadata only. It verifies the Ed25519 signature against the pinned public key, then checks the channel, Windows version and SHA-256. It rejects drafts, unexpected or extra assets, incorrect download URLs and mismatched records. The two READMEs and site use the same release metadata. Review the download and security pages in both languages before publishing. Keep archive video links pinned to the edition they show.

## Для локальной проверки

Выполните команды из раздела **Build and preview** в корне репозитория и откройте `site/dist/ru/index.html`. Для передачи сайта скопируйте весь каталог `site/dist` после чистой сборки. На главной странице проверьте снимки окна записи, повтора и клипов. Архивный ролик находится в истории версии 1.0.0. Тест мыши учитывает события в границах сетки, не обращается к плате и не сохраняет траекторию на диске. Форму на странице сообщества заполняйте тестовыми данными. Она готовит черновик, который вы сами проверяете и переносите в GitHub. [Как добавить устройство](../docs/DEVICES.md).
