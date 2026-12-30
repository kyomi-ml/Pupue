#requires -Version 7.0
# Run from the repository root. No setup, device, capture session or GUI required.
# -Audit runs the offscreen UI checks. -Preview also saves all Russian frames
# and exercises the editor against synthetic movies using the real worker.
param([switch]$Preview, [switch]$Audit)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$tree = @(cargo tree --locked -p pupue --features desktop-only --edges normal,build --prefix none)
if (!($tree -match '^silune-desktop v')) { throw 'No native desktop in the product graph.' }
$forbidden = @($tree -match '^(webview2(-com)?|wry|tauri|cef|web-view|webkit2gtk|electron|webbrowser)(-| v)')
if ($forbidden.Count) { throw "Browser runtime in the product graph. $forbidden" }
$sources = @(Get-ChildItem -LiteralPath 'src','desktop','studio/src' -File -Recurse |
    Where-Object Extension -in '.js','.jsx','.ts','.tsx','.mjs','.html','.css')
if ($sources.Count) { throw "Unexpected desktop web sources. $sources" }
Write-Host 'PASS native Rust desktop dependency graph'
if (!$Preview -and !$Audit) { return }
$base = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$dir = Join-Path $base ('silune-render-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($dir)
$original = $env:SILUNE_TEST_SCHEMA
$originalWorker = $env:SILUNE_STAGE_FIXTURE
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
try {
    $env:SILUNE_TEST_SCHEMA = Join-Path $dir 'schema.json'
    cargo test --locked -p pupue --lib export_ui_fixture -- --ignored
    if ($LASTEXITCODE -or !(Test-Path -LiteralPath $env:SILUNE_TEST_SCHEMA -PathType Leaf)) { throw 'Missing Rust test fixture.' }
    cargo test --locked -p silune-desktop --lib -- desktop_matrix access::tests:: language_scale_sheets_and_focusable_controls --test-threads=1
    if ($LASTEXITCODE) { throw 'Keyboard, accessibility or reduced motion test failed.' }
    cargo build --locked -p silune-desktop --example preview
    if ($LASTEXITCODE) { throw 'Failed to build the renderer.' }
    $renderer = (Resolve-Path -LiteralPath (Join-Path $target 'debug\examples\preview.exe')).Path
    if ($Preview) {
        cargo build --locked -p pupue --bin pupue
        if ($LASTEXITCODE) { throw 'Failed to build the editor test worker.' }
        $env:SILUNE_STAGE_FIXTURE = (Resolve-Path -LiteralPath (Join-Path $target 'debug\pupue.exe')).Path
        cargo test --locked -p silune-studio --lib library::editor:: -- --include-ignored --test-threads=1
        if ($LASTEXITCODE) { throw 'Synthetic editor test failed.' }
        & $renderer $dir ru 888 all
        if ($LASTEXITCODE) { throw 'Direct2D preview failed.' }
    }

    $requiredViews = @(
        'home','recent','record','active','settings','developer','optional','library','lab','ClipCopy',
        'Keys','Mixer','Rules','Rule','Moments','Overlays','Quality','Replay','Languages','Search',
        'Editor','EditOutput','EditPart','EditMix','EditLook','EditCrop','EditCaptions',
        'scenes','SceneIdle','SceneAdd','SceneGrid','SceneLayer','SceneLayers','SceneEffects',
        'Live','LiveBar','LiveOptions','LiveReview','LiveStatus',
        'CastBar','CastInstall','CastOnly','CastPanel','CastReview','CastSetup','CastStop')
    # Physical width, height and DPI are independent, including compact and wide windows.
    $cases = @(
        'ru 710 460 96', 'en 888 576 96', 'de 1110 720 120', 'es 1332 864 144', 'fr 1554 1008 168',
        'pt 1776 1152 192', 'tr 832 520 96', 'zh 1200 800 144', 'ko 1366 768 120', 'ja 1920 1080 192')
    foreach ($case in $cases) {
        $lang,$w,$h,$dpi = $case.Split(' ')
        & $renderer $dir $lang $w audit $dpi $h
        if ($LASTEXITCODE) { throw "Direct2D control audit failed for $case" }
        $index = Join-Path $dir "controls-$lang-$($w)x$h-$dpi.json"
        $views = Get-Content -LiteralPath $index -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
        foreach ($view in $requiredViews) {
            if (!$views.ContainsKey($view)) { throw "Missing $view for $case" }
        }
        if ($views.scenes -cnotcontains 'sc.list' -or
            $views.SceneLayers -cnotcontains 'sc.layer.8' -or $views['Keys'] -cnotcontains 'key.duration' -or
            $views.EditCaptions -cnotcontains 'cut.auto.0' -or $views.Languages -cnotcontains $lang) {
            throw "Missing views or controls for $case"
        }
        if ($Preview -and $lang -eq 'ru') {
            foreach ($view in $views.get_Keys()) {
                $frame = Get-Item -LiteralPath (Join-Path $dir "$view-ru-888.bgra")
                if ($frame.Length -ne 888*576*4) { throw "Incomplete frame $view" }
            }
            Write-Host 'PASS Direct2D desktop frame set, 888 x 576'
        }
    }
    foreach ($case in 'ru 888', 'de 1332', 'ru 1776') {
        $lang,$w = $case.Split(' ')
        & $renderer $dir $lang $w motion
        if ($LASTEXITCODE) { throw "Direct2D motion test failed for $case" }
    }
    Write-Host 'PASS Direct2D controls, motion, keyboard input and reduced motion'
} finally {
    $env:SILUNE_TEST_SCHEMA = $original
    $env:SILUNE_STAGE_FIXTURE = $originalWorker
    # Keep the render set on a developer machine for visual inspection.
    Write-Host "Synthetic render output $dir"
}
