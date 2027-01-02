# Decode the exact EXE under test. The pinned Windows decoder exists only
# in the disposable test environment. It never ships in the application.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:GITHUB_ACTIONS -ceq 'true') {
    $tools = Join-Path $env:RUNNER_TEMP ('silune-decoder-' + [guid]::NewGuid().ToString('N'))
    [void](New-Item -ItemType Directory -Path $tools)
    $req = Join-Path $tools 'requirements.txt'
    'imageio-ffmpeg==0.8.1 --hash=sha256:f27ca4cb85e2d4946deedbce1a81245dfd942a2bcf94b53676fb3956aa95bf1b' | Set-Content -LiteralPath $req -Encoding ascii
    python -m pip install --disable-pip-version-check --require-hashes --only-binary=:all: --no-deps --target $tools -r $req
    $decoder = @(Get-ChildItem -LiteralPath (Join-Path $tools 'imageio_ffmpeg/binaries') -Filter 'ffmpeg*.exe')
    if ($decoder.Count -ne 1) { throw 'Expected one pinned FFmpeg test decoder.' }
    $env:FFMPEG = $decoder[0].FullName
}
python -X utf8 (Join-Path $PSScriptRoot 'test_studio_media.py') --worker $Exe
$version = (Get-Item -LiteralPath $Exe).VersionInfo
if ([version]$version.FileVersion -ge [version]'8.2.5.0') {
    python -X utf8 (Join-Path $PSScriptRoot 'test_studio_media.py') --worker $Exe --replay
}
