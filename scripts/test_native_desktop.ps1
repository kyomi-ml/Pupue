#requires -Version 7.0
# Run from the repository root. No setup, device, capture session or GUI required.
param([switch]$Preview)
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
if (!$Preview) { return }
$base = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$dir = Join-Path $base ('silune-render-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($dir)
$original = $env:SILUNE_TEST_SCHEMA
try {
    $env:SILUNE_TEST_SCHEMA = Join-Path $dir 'schema.json'
    cargo test --locked -p pupue --lib export_ui_fixture -- --ignored
    if (!(Test-Path -LiteralPath $env:SILUNE_TEST_SCHEMA -PathType Leaf)) { throw 'Missing Rust test fixture.' }
    cargo test --locked -p silune-studio --lib library::editor:: -- --include-ignored --test-threads=1
    cargo run --locked -p silune-desktop --example preview -- $dir ru 888 all
    foreach ($view in 'home','record','active','settings','developer','optional','library','lab','Keys','Mixer','Rules','Rule','Moments','Overlays','Editor','EditOutput','EditPart','EditMix','EditLook','EditCrop','EditCaptions') {
        $frame = Get-Item -LiteralPath (Join-Path $dir "$view-ru-888.bgra")
        if ($frame.Length -ne 888*576*4) { throw "Incomplete frame $view" }
    }
    Write-Host 'PASS Direct2D desktop frame set, 888 x 576'
} finally {
    $env:SILUNE_TEST_SCHEMA = $original
    # Keep the render set on a developer machine for visual inspection.
    Write-Host "Synthetic render output $dir"
}
