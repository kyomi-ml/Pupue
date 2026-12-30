# Shared, pinned WiX toolchain for application and camera payloads.
param([Parameter(Mandatory=$true)][string]$WixDir)
$wixSha = '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31'
$wixUrl = 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip'
$candle = Join-Path $WixDir 'candle.exe'
$light = Join-Path $WixDir 'light.exe'
$heat = Join-Path $WixDir 'heat.exe'
if (-not (Test-Path -LiteralPath $candle -PathType Leaf) -or -not (Test-Path -LiteralPath $light -PathType Leaf)) {
    $zip = Join-Path $env:TEMP 'wix314-binaries.zip'
    $haveZip = $false
    if (Test-Path -LiteralPath $zip) {
        $haveZip = ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -eq $wixSha)
        if (-not $haveZip) { Remove-Item -LiteralPath $zip -Force }
    }
    if (-not $haveZip) {
        for ($attempt = 1; $attempt -le 4; $attempt++) {
            & curl.exe -L --fail --silent --show-error --connect-timeout 15 --max-time 120 --retry 2 --retry-max-time 180 --retry-delay 2 -o $zip $wixUrl
            if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $zip)) {
                if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -eq $wixSha) { $haveZip = $true; break }
            }
            Start-Sleep -Seconds (2 * $attempt)
        }
    }
    if (-not $haveZip) { throw 'Could not download WiX 3.14.1 binaries (or checksum mismatch).' }
    New-Item -ItemType Directory -Path $WixDir -Force | Out-Null
    Expand-Archive -LiteralPath $zip -DestinationPath $WixDir -Force
}
if (-not (Test-Path -LiteralPath $candle -PathType Leaf)) { throw "candle.exe missing in $WixDir" }
if (-not (Test-Path -LiteralPath $light -PathType Leaf)) { throw "light.exe missing in $WixDir" }
if (-not (Test-Path -LiteralPath $heat -PathType Leaf)) { throw "heat.exe missing in $WixDir" }
