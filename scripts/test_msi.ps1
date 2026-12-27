[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$MsiPath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$resolved = (Resolve-Path -LiteralPath $MsiPath).Path
if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) { throw "MSI not found: $resolved" }
$shaFile = $resolved + '.sha256'
if (Test-Path -LiteralPath $shaFile -PathType Leaf) {
    $expected = ((Get-Content -LiteralPath $shaFile -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -LiteralPath $resolved -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expected -ne $actual) { throw 'MSI SHA-256 does not match its sidecar.' }
}

$install = Join-Path $env:TEMP ('pupue-msi-smoke-' + [guid]::NewGuid().ToString('N'))
$programs = [Environment]::GetFolderPath('Programs')
$startMenuLink = Join-Path $programs 'Silune\Silune.lnk'
if (Test-Path -LiteralPath $startMenuLink) { throw "Refusing to test: Start Menu shortcut already exists at $startMenuLink" }
$dataMarker = Join-Path $env:LOCALAPPDATA 'Pupue\config.json'
$dataBefore = Test-Path -LiteralPath $dataMarker
$versionOut = Join-Path $env:TEMP ('pupue-msi-version-' + [guid]::NewGuid().ToString('N') + '.txt')
$installed = $false

try {
    $installProcess = Start-Process msiexec.exe -ArgumentList @('/i', ('"' + $resolved + '"'), '/qn', '/norestart', ('INSTALLFOLDER=' + $install)) -PassThru -Wait
    if ($installProcess.ExitCode -ne 0) { throw "msiexec install failed with exit code $($installProcess.ExitCode)." }
    $installed = $true

    foreach ($relative in @('Silune.exe', 'README.md', 'LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md', 'THIRD_PARTY_NOTICES.md', 'docs\engineering\ARCHITECTURE.md', 'assets\screenshots\board-status.png')) {
        if (-not (Test-Path -LiteralPath (Join-Path $install $relative) -PathType Leaf)) { throw "MSI payload is missing $relative" }
    }
    if (-not (Test-Path -LiteralPath $startMenuLink -PathType Leaf)) { throw 'Start Menu shortcut was not created.' }
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($startMenuLink)
    $exe = Join-Path $install 'Silune.exe'
    if (-not (Test-Path -LiteralPath $shortcut.TargetPath -PathType Leaf)) { throw "Start Menu shortcut target is missing: $($shortcut.TargetPath)" }
    # Windows may store the shortcut target with the long 8.3 spelling while $install uses the short spelling (RUNNER~1); compare the actual file instead of raw path text.
    $shortcutHash = (Get-FileHash -LiteralPath $shortcut.TargetPath -Algorithm SHA256).Hash
    $exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    if ($shortcutHash -ne $exeHash) { throw "Start Menu shortcut targets a different file: $($shortcut.TargetPath)" }
    $v = Start-Process -FilePath $exe -ArgumentList '--version' -PassThru -Wait -RedirectStandardOutput $versionOut
    if ($v.ExitCode -ne 0) { throw "Installed Silune.exe --version failed with exit code $($v.ExitCode)" }
    if (((Get-Content -LiteralPath $versionOut -Raw).Trim()) -notmatch '^Silune\s+\d+\.\d+\.\d+') { throw 'Installed Silune.exe reported an unexpected version string.' }

    $uninstall = Start-Process msiexec.exe -ArgumentList @('/x', ('"' + $resolved + '"'), '/qn', '/norestart') -PassThru -Wait
    if ($uninstall.ExitCode -ne 0) { throw "msiexec uninstall failed with exit code $($uninstall.ExitCode)." }
    $installed = $false
    Start-Sleep -Seconds 1
    if (Test-Path -LiteralPath $install) { throw 'Install folder survived MSI uninstall.' }
    if (Test-Path -LiteralPath $startMenuLink) { throw 'Start Menu shortcut survived MSI uninstall.' }
    if ((Test-Path -LiteralPath $dataMarker) -ne $dataBefore) { throw 'MSI uninstall changed user data unexpectedly.' }
    Write-Host 'MSI smoke test: install, payload, shortcut, version and uninstall OK.'
} finally {
    if ($installed) {
        $cleanup = Start-Process msiexec.exe -ArgumentList @('/x', ('"' + $resolved + '"'), '/qn', '/norestart') -PassThru -Wait -ErrorAction SilentlyContinue
        if ($cleanup) { Start-Sleep -Seconds 1 }
    }
    if (Test-Path -LiteralPath $install) { Remove-Item -LiteralPath $install -Recurse -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $versionOut -Force -ErrorAction SilentlyContinue
}
