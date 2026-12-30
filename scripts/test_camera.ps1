#requires -Version 7.0
if (-not ($env:GITHUB_ACTIONS -ceq 'true' -and
          $env:RUNNER_ENVIRONMENT -ceq 'github-hosted' -and
          $env:RUNNER_OS -ceq 'Windows')) {
    throw 'The camera installation test requires a disposable GitHub-hosted Windows runner.'
}
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Use 64-bit PowerShell on Windows.' }

$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
$exe = Join-Path $target 'release\pupue.exe'
$reader = Join-Path $target 'debug\examples\reader.exe'
$dll = Join-Path $target 'camera-package\silune_camera.dll'
$msi = Join-Path $target 'camera-package\SiluneCamera.msi'
if (!$env:SILUNE_CAMERA_MSI -or [IO.Path]::GetFullPath($env:SILUNE_CAMERA_MSI) -ine $msi) {
    throw 'Run this check in the same step as the camera and application builds.'
}
$product = '{8456E342-43C5-4242-84D5-3D9CAD149FFE}'
$class = 'SOFTWARE\Classes\CLSID\{5F69DA1D-132A-4ED9-8A70-981951D9CCC5}'
$uninstallKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$product"
$directory = Join-Path $env:ProgramFiles 'Silune Camera'
$installedDll = Join-Path $directory 'silune_camera.dll'
$msiexec = Join-Path $env:SystemRoot 'System32\msiexec.exe'

function Assert-CameraAbsent {
    # INSTALLSTATE_UNKNOWN is -1. Refuse even a partially registered product.
    if ($installer.ProductState($product) -ne -1) { throw 'Silune Camera is already registered with Windows Installer.' }
    foreach ($path in @("HKLM:\$class", "HKCU:\$class", $uninstallKey, $directory)) {
        if (Test-Path -LiteralPath $path) { throw "Unexpected Silune Camera installation path: $path" }
    }
}

function Invoke-CameraReader([string]$Library) {
    $process = Start-Process -FilePath $reader -ArgumentList ('"' + $Library + '"') -WindowStyle Hidden -PassThru
    try {
        if (!$process.WaitForExit(60000)) {
            $process.Kill()
            $process.WaitForExit()
            throw 'The synthetic camera reader timed out.'
        }
        if ($process.ExitCode -ne 0) { throw "Camera reader failed for $Library (exit $($process.ExitCode))." }
    } finally { $process.Dispose() }
}

Push-Location -LiteralPath $root
try {
    $dllHash = (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash
    $msiHash = (Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash
    # Reuse the pre-signing byte comparison. A standalone DLL test alone
    # would still pass if the release executable omitted the camera MSI.
    $check = "import {assertEmbeddedCamera} from './scripts/release_manifest.mjs'; assertEmbeddedCamera(process.argv[1], process.argv[2]);"
    & node --input-type=module --eval $check $exe $msi
    if ($LASTEXITCODE) { throw 'Embedded camera package verification failed.' }
    Write-Host "Verified embedded camera MSI SHA-256 $msiHash"

    $installer = New-Object -ComObject WindowsInstaller.Installer
    Assert-CameraAbsent
    & cargo build --locked -p silune-camera --example reader
    if ($LASTEXITCODE) { throw 'Camera reader build failed.' }
    Invoke-CameraReader $dll
    Assert-CameraAbsent
    if ((Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash -cne $msiHash) {
        throw 'The camera package changed before installation.'
    }

    $previousMode = $env:SILUNE_HOSTED_CAMERA
    $previousType = $env:SILUNE_CAMERA_PRODUCT_TYPE
    try {
        $install = Start-Process -FilePath $msiexec -ArgumentList @('/i', ('"' + $msi + '"'), '/qn', '/norestart') -WindowStyle Hidden -Wait -PassThru
        if ($install.ExitCode -ne 0) { throw "Camera MSI installation failed (exit $($install.ExitCode))." }
        if ($installer.ProductState($product) -ne 5 -or !(Test-Path -LiteralPath $uninstallKey)) {
            throw 'The installed camera product is missing.'
        }
        $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($class)
        $server = $null
        try {
            if (!$key) { throw 'The Silune Camera CLSID is missing.' }
            $server = $key.OpenSubKey('InprocServer32')
            if (!$server -or $key.GetValue('') -cne 'Silune Camera' -or $server.GetValue('') -ine $installedDll -or
                $server.GetValue('ThreadingModel') -cne 'Both' -or (Test-Path -LiteralPath "HKCU:\$class")) {
                throw 'The machine-wide camera registration does not match SiluneCamera.wxs.'
            }
        } finally {
            if ($server) { $server.Dispose() }
            if ($key) { $key.Dispose() }
        }
        if ((Get-FileHash -LiteralPath $installedDll -Algorithm SHA256).Hash -cne $dllHash) {
            throw 'The installed camera DLL differs from the verified build.'
        }
        Invoke-CameraReader $installedDll

        # A Windows Server image may lack FrameServer. Never change its startup
        # policy, and report which part of the Windows integration was exercised.
        $service = Get-Service -Name FrameServer -ErrorAction SilentlyContinue
        $env:SILUNE_HOSTED_CAMERA = if ($service -and $service.StartType -ne 'Disabled') { 'session' } else { 'com' }
        $env:SILUNE_CAMERA_PRODUCT_TYPE = [string](Get-CimInstance Win32_OperatingSystem -Property ProductType).ProductType
        Write-Host "Testing registered Silune Camera ($env:SILUNE_HOSTED_CAMERA), OS product type $env:SILUNE_CAMERA_PRODUCT_TYPE"
        $result = @(& cargo test --locked -p silune-studio --lib virtual_camera::hosted::registered_component -- --exact --ignored --nocapture)
        $result | Write-Host
        if ($result -match 'EXPERIMENTAL: Windows Server denied IMFVirtualCamera::Start') {
            $note = 'Experimental camera. Windows Server denied IMFVirtualCamera::Start (0x80070005). System delivery unverified.'
            Write-Host "::warning::$note"
            Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $note
        }
        if ($LASTEXITCODE -ne 0 -or !($result -cmatch '^test result: ok\. 1 passed; 0 failed;')) {
            throw 'Expected exactly one successful registered camera test.'
        }
    } finally {
        $env:SILUNE_HOSTED_CAMERA = $previousMode
        $env:SILUNE_CAMERA_PRODUCT_TYPE = $previousType
        if ($installer.ProductState($product) -ne -1) {
            $remove = Start-Process -FilePath $msiexec -ArgumentList @('/x', $product, '/qn', '/norestart') -WindowStyle Hidden -Wait -PassThru
            if ($remove.ExitCode -ne 0) { throw "Camera MSI removal failed (exit $($remove.ExitCode))." }
        }
        Assert-CameraAbsent
    }
    Write-Host 'PASS camera reader, registration, installed DLL and removal'
} finally {
    Pop-Location
}
