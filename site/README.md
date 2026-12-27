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

The build uses React, esbuild, the glass tabs and Inter from the desktop frontend. Generated pages include local styles, scripts, artwork, fonts, video and licenses. No hosting account, controller, tracking service or API key is required. The build never publishes files. Pages use relative social preview paths until a public host is chosen.

## What to check

- On the home page, drag the mouse or monitor image left or right to zoom, adjust the lighting, switch tabs with the arrow keys and reset the demo. These changes affect the illustration on this page only.
- Open **Watch 5.0**. Playback starts on request. Press Escape and check that sound stops and focus returns. This film shows 5.0.0 with sample values. The download link opens the [current stable release](https://github.com/kyomi-ml/Silune/releases/latest). The development version has no public download button.
- On the Features page, open **Preview 6.0** to play the [48-second film](../media/silune-6.mp4) with sound. Use `site/dist/features/index.html` or `site/dist/ru/features/index.html` locally. The [device catalogue](../docs/DEVICES.md) explains the distinction between the static artwork and hardware tests.
- Start the browser test. Move, press and scroll inside the grid. Pause and resume, then clear the result. The grid retains up to 720 trace points in memory. Counts measure browser events and cannot establish USB polling rate. Hiding the tab pauses collection.
- Filter the device catalogue by model and evidence type. Follow a result, change language and check its source. See [device guidance](../docs/DEVICES.md) for the distinction between bench tests, reference hardware and illustrations.
- Prepare a community report with synthetic data. The form creates a local draft and checks for common privacy mistakes. Review it before copying it into the [GitHub device form](../.github/ISSUE_TEMPLATE/device.yml). The website never submits a report. GitHub serves the template once it is on the default branch.

## Optional browser tests

With Playwright and its Chromium runtime already available, run `node site/browser-test.mjs`. Set `SILUNE_PLAYWRIGHT` to an absolute path to the Playwright package if module resolution cannot find it. Set `SILUNE_CHROME` to an installed Chrome executable to use that browser. Set `SILUNE_SHOTS=site/shots` to capture optional screenshots.

The script uses a new, offline browser context. It checks interaction, keyboard navigation, video, the input grid, filters, language switching, report drafting and responsive layouts at 320, 390, 768, 1024 and 1440 pixels. Static tests verify the local link graph, release target, video bytes and evidence fields. They do not check the availability of remote pages.

## Editing the site

| File | Responsibility |
| --- | --- |
| [catalog.mjs](catalog.mjs) | Localized routes, evidence sources, device records and search |
| [details.mjs](details.mjs) | Guides, release notes, roadmap and public policies |
| [render.jsx](render.jsx) | Static page structure, navigation, downloads, preview and results |
| [showcase.jsx](showcase.jsx) · [trace.jsx](trace.jsx) · [directory.jsx](directory.jsx) | Interactive controls, pointer test, search and report draft |
| [client.jsx](client.jsx) · [style.css](style.css) | Hydration, dialogs, motion, layout and accessibility |
| [build.mjs](build.mjs) | Assets, licenses, frontend dependencies and export |

Keep English and Russian strings together. For a new release, review the film, its text description, the version and signature notices, evidence links and [tests](test.mjs) together. Only link to a release after its packages are available.

## Для локальной проверки

Выполните команды из раздела **Build and preview** в корне репозитория и откройте `site/dist/ru/index.html`. Для передачи сайта скопируйте весь каталог `site/dist` после чистой сборки. Главная страница меняет только иллюстрацию. Тест мыши учитывает события в границах сетки, не обращается к плате и не сохраняет траекторию на диске. Форму на странице сообщества заполняйте тестовыми данными. Она готовит черновик, который вы сами проверяете и переносите в GitHub. [Как добавить устройство](../docs/DEVICES.md).
