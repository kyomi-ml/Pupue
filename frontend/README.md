# Silune on Windows

Run these commands from the repository root in PowerShell.

```powershell
npm ci --prefix frontend
node --test (Get-ChildItem -Path frontend -Filter *.test.mjs -File).FullName
npm run build --prefix frontend
cargo build --release --locked --bin pupue --features desktop-only
pwsh -NoProfile -File scripts/test_silune.ps1
```

The installer packages the Cargo binary as Silune.exe. The Windows executable embeds `frontend/silune.html`, `frontend/LICENSES.txt` and the images under `assets/silune`. Regenerate the HTML and notices after source changes. The UI runs locally in WebView2. An up-to-date WebView2 Runtime is required for the new window. Use `Silune.exe --control-center` for the older Win32 editor.

Use `Silune.exe --silune` to edit the normal local profile without a controller. Use «Подключение» in the title bar for an optional one-time read-only check. Settings stores the editor scale independently of the profile. The profile path follows the existing Silune rules. Set `PUPUE_DATA_DIR` to an empty temporary directory for isolated QA. The UI Automation test creates a unique test directory and uses a separate process. Run it on an interactive Windows desktop with Silune closed. The test checks the four native corner masks at the active DPI, full-screen restoration, mini mode, navigation and profile and display preference writes, restart after a move and fallback from a simulated unavailable monitor.

## Offline design preview

```powershell
$env:SILUNE_TEST_SCHEMA = Join-Path $env:TEMP 'silune-fixture.json'
cargo test --locked --lib export_ui_fixture -- --ignored
node frontend/build.mjs $env:SILUNE_TEST_SCHEMA (Join-Path $env:TEMP 'Silune-preview.html')
```

The HTML preview uses sample values. The native app reads state and display modes from Rust. The mouse and monitor artwork uses static images. Windows supplies the active refresh rate.

With the same exported fixture and an existing Playwright installation, run `node frontend/browser-test.mjs $env:SILUNE_TEST_SCHEMA` after rebuilding the editor. Set `SILUNE_CHROME` to an installed Chromium executable and `SILUNE_PLAYWRIGHT` to the Playwright package directory if needed. The test uses an offline browser with a simulated WebView bridge. It covers the welcome screen and diagnostics across ten languages, desktop-only navigation, search, appearance preferences, paging, preset and revision comparisons, duplicate import names, undo after an external update, slow replies and conflict resolution. The browser test leaves the Windows profile and device settings untouched.

Run `node frontend/motion-test.mjs (Join-Path $env:TEMP 'Silune-preview.html')` with that preview to measure rapid navigation, tab reversals, a drag and one second after the highlight settles. The script reports frame callback intervals and the delay from pointer down to the next animation callback at 888 × 575 (DPR 1) and 1100 × 740 (DPR 1.5). These measurements describe the local Chromium run. For WebView2 timings use **Diagnostics → Interface performance → Measure** in the application, switch sections for three seconds and return to Diagnostics. Neither test measures the physical display’s response time.

Run `node frontend/session-browser-test.mjs $env:SILUNE_TEST_SCHEMA` to check the observation banner, rejected and successful recovery, and Lab pixel results in all ten languages. The browser test uses a mock host. The Rust tests in `cargo test --locked --lib runner::` use a simulated board, a hidden HWND and offscreen GDI buffers. No test in that group requires mouse input, changes the installed profile or plays a beep. See [the Lab guide](../docs/LAB.md) for a separate, interactive run with an active session.

## Components and input

- `src/silune.rs` validates commands and exposes only editable profile fields. The runner owns live controller operations.
- `src/silune/native.rs` handles window shape, sizing, WebView2 and the command queue. The window region clips WebView2 once. The CSS frame shares the same radius. A standalone HTML preview clips the surface in CSS. The WebView2 instance requests CPU rasterization to reduce first-use GPU raster stalls while retaining compositor animations. Recheck timings on new runtimes and high-DPI displays.
- `app.jsx` owns navigation, drafts, conflict decisions and the controller snapshot. `controls.jsx` and `tools.jsx` render the individual views.
- `diff.jsx` renders typed field changes. In pair comparisons, the columns show the current draft and both sources. Choose a different source on the right to reverse the transfer. Applying the selected fields edits the draft. Saving a full imported preset writes a separate named preset.
- Ctrl+K searches built-in commands, fields, local preset metadata and Lab reports. Only built-in command IDs are retained in recent commands. Folder labels and last-use counters stay in the local library. Preset archives omit the labels, notes and usage history.
- Desktop-only builds hide the firmware wizard and its shortcuts. `vault.jsx` creates desktop checkpoints, previews collections and restores verified checkpoints into new folders. Restored settings use the regular draft review path.
- [Editor performance](../docs/PERFORMANCE-7.md) describes the repeatable 6.0.0 comparison and the input and opening timings available in Diagnostics.
- `glass/` contains the MIT [Liquid Glass source](https://github.com/bilalgursen/liquid-glass/tree/2107a389cc0afecacc98e94c3ebb935123eea4d9). The local `compact` option in GlassTabs and GlassLens selects a single movable highlight behind live text in zoomed windows. `compact-lens.jsx` uses layout coordinates, including when dragging. Reduced motion keeps a static highlight.
- The ULX illustration is an original generated asset based on the [top](https://ecommerce.datablitz.com.ph/products/finalmouse-ultralightx-wireless-gaming-mouse-guardian-lion-m) and [side](https://stockx.com/finalmouse-ultralightx-phantom-wireless-mouse-126-x-59mm-black-blue) views. It uses silver trim to match the interface.

## Visual comparison

Use an existing Playwright installation with Chromium available to Node. Set `NODE_PATH` for an external installation and `SILUNE_CHROME` to a local Chromium executable if needed. The report embeds both references and the offline interface with synthetic values. It includes a comparison slider, a difference view and the 26 geometry checks in the design specification. A deviation above one pixel sets a failing exit status after writing the report.

```powershell
node scripts/compare_silune.mjs (Join-Path $env:TEMP 'Silune-preview.html') (Join-Path $env:TEMP 'Silune-compare.html')
```

## Physical XButton 2 acceptance check

Close Silune first. This opt-in test expects a board and mouse, uses the bundled configuration and requests STOP. The helper does not start capture, change the gate policy, send clicks or flash firmware. Use an interactive Windows desktop.

```powershell
cargo build --locked --example xbutton2
pwsh -NoProfile -STA -File scripts/test_xbutton2.ps1
```

If using a custom Cargo target directory, pass `-Probe (Join-Path $env:CARGO_TARGET_DIR 'debug/examples/xbutton2.exe')` to the script. Release the button initially. Hold it when prompted, then release on the next prompt. The probe requires fresh samples, a hold of at least 800 ms and a stable release for 250 ms. A timeout, active trigger, changed click or disconnect counters, missing USB mouse or unconfirmed STOP fails the check. This covers the trigger idle state and physical button telemetry only.
