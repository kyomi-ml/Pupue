#requires -Version 7.0
# Render the same Rust scene and Direct2D compositor as the EXE, offline.
# Run from the repository root. Explicit -PublishMedia replaces tracked images.
param([switch]$PublishMedia)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$ffmpeg = if ($env:FFMPEG) { $env:FFMPEG } else { (Get-Command ffmpeg).Source }
$preview = Join-Path ([IO.Path]::GetTempPath()) ('silune-render-'+[guid]::NewGuid().ToString('N'))
$names = @{
    recent='studio'
    library='clips'
    settings='studio-settings'
    active='recording-active'
    buffer='recording-replay'
    Editor='studio-editor'
}
$schema = $env:SILUNE_TEST_SCHEMA
try {
    $env:SILUNE_TEST_SCHEMA = $null
    foreach ($lang in 'ru','en') {
        cargo run --locked -p silune-desktop --example preview -- $preview $lang 1332 all
        foreach ($view in $names.Keys) {
            $inputFile = Join-Path $preview "$view-$lang-1332.bgra"
            $target = Join-Path $preview "$($names[$view])-$lang.png"
            & $ffmpeg -nostdin -v error -f rawvideo -video_size 1332x864 -pixel_format bgra -i $inputFile -frames:v 1 -pix_fmt rgb24 $target
        }
    }
    if ($PublishMedia) {
        foreach ($lang in 'ru','en') {
            foreach ($name in $names.Values) {
                Copy-Item -LiteralPath (Join-Path $preview "$name-$lang.png") -Destination "media/$name-$lang.png"
            }
        }
    }
    Write-Host "Private synthetic preview folder $preview"
} finally {
    $env:SILUNE_TEST_SCHEMA = $schema
}
