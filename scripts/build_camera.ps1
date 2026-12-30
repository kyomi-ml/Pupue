# Run in the same PowerShell step as cargo build. No registration or install.
[CmdletBinding()]
param(
    [string]$WixDir = (Join-Path $env:TEMP 'pupue-wix314'),
    [switch]$Offline,
    [switch]$Sign
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
$dir = Join-Path $target 'camera-package'
New-Item -ItemType Directory -Path $dir -Force | Out-Null
$env:SILUNE_CAMERA_MSI = $null
. (Join-Path $PSScriptRoot 'wix_tools.ps1') -WixDir $WixDir
$extra = @()
if ($Offline) { $extra += '--offline' }
& cargo build --manifest-path (Join-Path $root 'Cargo.toml') -p silune-camera --release --lib --locked @extra
if ($LASTEXITCODE -ne 0) { throw 'Camera library build failed' }
$dll = Join-Path $dir 'silune_camera.dll'
Copy-Item -LiteralPath (Join-Path $target 'release\silune_camera.dll') -Destination $dll -Force
if ($Sign) { & (Join-Path $PSScriptRoot 'sign_pe.ps1') -Path $dll }
$wxs = Join-Path $root 'packaging\msi\SiluneCamera.wxs'
$obj = Join-Path $dir 'SiluneCamera.wixobj'
$package = Join-Path $dir 'SiluneCamera.msi'
& $candle -nologo -arch x64 ('-dCameraDll=' + $dll) -out $obj $wxs
if ($LASTEXITCODE -ne 0) { throw 'Camera MSI compilation failed' }
& $light -nologo -out $package $obj
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $package -PathType Leaf)) { throw 'Camera MSI link failed' }
if ($Sign) { & (Join-Path $PSScriptRoot 'sign_pe.ps1') -Path $package }
$env:SILUNE_CAMERA_MSI = $package
Write-Host "Built embedded camera component, SHA-256 $((Get-FileHash -LiteralPath $package).Hash)"
