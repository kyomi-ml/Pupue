# Silune website

The English and Russian editions are static exports. Each locale has a home page, downloads, features, a browser input test, a searchable device catalogue, device pages, benchmarks, guides, release notes, a roadmap, privacy, security and community pages. The language switch keeps the current page.

## Build and preview

Run these commands from the repository root with Node.js and npm.

```powershell
npm ci --prefix frontend
node site/build.mjs
node --test site/test.mjs
```

Open `site/dist/index.html` or `site/dist/ru/index.html` in a browser. To share a build with a tester, copy the **whole** `site/dist` directory from a clean build. It works at a subpath and over `file:`. For local HTTP testing with Python installed, run `python -m http.server 8080 --bind 127.0.0.1 --directory site/dist` and open [localhost](http://127.0.0.1:8080/).

The build uses React, esbuild, the glass tabs and Inter from the desktop frontend. Generated pages include local styles, scripts, artwork, fonts, video and licenses. No hosting account, controller, tracking service or API key is required. Local builds only write files. The [Pages workflow](../.github/workflows/pages.yml) publishes the tested site from master at [kyomi-ml.github.io/Silune](https://kyomi-ml.github.io/Silune/). Canonical and social links point there. The visible resources also work offline. To rebuild the social card and short film run `node scripts/build_site_media.mjs` with Playwright, Chrome and FFmpeg available. Optional environment variables are `SILUNE_PLAYWRIGHT`, `SILUNE_CHROME` and `FFMPEG`.

## What to check

- On the home page, drag the mouse or monitor image left or right to zoom, adjust the lighting, switch tabs with the arrow keys and reset the demo. These changes affect the illustration on this page only.
- On the home and Features pages, open **Watch 6.0** to play the [48-second film](../media/silune-6.mp4) with sound. Playback starts on request. Press Escape and check that sound stops and focus returns. The film uses sample values. An archive link on the changelog page opens the 5.0 tour.
- Compare the MSI, ZIP and EXE names, sizes and checksums with the [latest stable release](https://github.com/kyomi-ml/Silune/releases/latest). Try copying a link and SHA-256 on a phone. If the browser denies clipboard access, the site selects the text for manual copying.
- Start the browser test. Move, press and scroll inside the grid. Pause and resume, then clear the result. The grid retains up to 720 trace points in memory. Counts measure browser events and cannot establish USB polling rate. Hiding the tab pauses collection.
- Filter the device catalogue by model and evidence type. Follow a result, change language and check its source. See [device guidance](../docs/DEVICES.md) for the distinction between bench tests, reference hardware and illustrations.
- Prepare a community report with synthetic data. The form creates a local draft and checks for common privacy mistakes. Review it before copying it into the [GitHub device form](../.github/ISSUE_TEMPLATE/device.yml). The website never submits a report. GitHub serves the template once it is on the default branch.

## Optional browser tests

With Playwright and its Chromium runtime already available, run `node site/browser-test.mjs`. Set `SILUNE_PLAYWRIGHT` to an absolute path to the Playwright package if module resolution cannot find it. Set `SILUNE_CHROME` to an installed Chrome executable to use that browser. Set `SILUNE_SHOTS=site/shots` to capture optional screenshots.

The script uses a new, offline browser context. It checks interaction, keyboard navigation, video, the input grid, filters, language switching, report drafting and responsive layouts at 320, 390, 768, 1024 and 1440 pixels. At 390 and 1440 pixels it sums the uncompressed local files requested by the Russian home page before interaction, including HTML, and checks the total against a 1 MB budget. This is a byte count. Real network timings depend on the host. Static tests verify the local link graph, release target, video bytes and evidence fields. They do not check the availability of remote pages.

## Editing the site

| File | Responsibility |
| --- | --- |
| [catalog.mjs](catalog.mjs) | Localized routes, evidence sources, device records and search |
| [details.mjs](details.mjs) | Guides, release notes, roadmap and public policies |
| [render.jsx](render.jsx) | Static page structure, navigation, downloads, preview and results |
| [showcase.jsx](showcase.jsx) · [trace.jsx](trace.jsx) · [directory.jsx](directory.jsx) | Interactive controls, pointer test, search and report draft |
| [client.jsx](client.jsx) · [style.css](style.css) | Hydration, dialogs, motion, layout and accessibility |
| [build.mjs](build.mjs) | Assets, licenses, frontend dependencies and export |
| [artwork.jsx](artwork.jsx) · [illustrations.mjs](illustrations.mjs) | Responsive, transparent WebP with the original PNG fallback |
| [release.json](release.json) · [sync-release.mjs](sync-release.mjs) | Publication date in UTC, stable package filenames, sizes, digests and publisher status |

Keep English and Russian strings together. If a source PNG changes, check its dimensions in `illustrations.mjs`, run `node site/encode-artwork.mjs` with the same Playwright and Chrome configuration, inspect the result at multiple widths and include the updated files from `site/artwork/`. The browser requests the selected illustration only.

For a new release, first verify the published files, SHA-256 sidecars, build provenance and publisher status. Then run the following in PowerShell from the repository root with the verified stable version in place of `X.Y.Z`.

```powershell
$version = 'X.Y.Z'
gh api "repos/kyomi-ml/Silune/releases/tags/v$version" | node site/sync-release.mjs $version
node site/build.mjs
node --test site/test.mjs
node site/browser-test.mjs
```

Add `--authenticode` after the version argument to `sync-release.mjs` only when the Windows installer and executable have a verified publisher signature. GitHub asset metadata alone cannot establish that status. The script refuses drafts, prereleases, unexpected filenames, missing digests and missing sidecars. It changes local site metadata only. Review the release notes, film and its caption, evidence links, download page and security guide together before publishing.

## Refresh stable downloads

After verifying all public downloads for the new version, use GitHub CLI in the repository root. Set the version to the published tag without the leading v. Only add the optional `--authenticode` argument to the sync command for a verified Windows publisher signature.

```powershell
$version = '7.0.0'
gh api "repos/kyomi-ml/Silune/releases/tags/v$version" | node site/sync-release.mjs $version
node scripts/sync_downloads.mjs --write
node scripts/sync_downloads.mjs --check
node site/build.mjs
node --test site/test.mjs
```

The two READMEs and site use the same release metadata. Keep archive video links pinned to the edition they show.

## Для локальной проверки

Выполните команды из раздела **Build and preview** в корне репозитория и откройте `site/dist/ru/index.html`. Для передачи сайта скопируйте весь каталог `site/dist` после чистой сборки. Главная страница меняет только иллюстрацию. Тест мыши учитывает события в границах сетки, не обращается к плате и не сохраняет траекторию на диске. Форму на странице сообщества заполняйте тестовыми данными. Она готовит черновик, который вы сами проверяете и переносите в GitHub. [Как добавить устройство](../docs/DEVICES.md).
