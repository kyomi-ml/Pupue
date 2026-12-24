[CmdletBinding()]
param(
    [switch]$Quiet,
    [switch]$RemoveData,
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$installDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = Join-Path $installDir 'pupue.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw 'uninstall.ps1 must be run from the folder where Pupue was installed (next to pupue.exe).'
}

$running = @(Get-CimInstance Win32_Process -Filter "Name = 'pupue.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -and $_.ExecutablePath -ieq $exe
})
if ($running.Count -gt 0) {
    if (-not $Force -and -not $Quiet) {
        $answer = Read-Host 'Pupue is running. Stop it and continue? [y/N]'
        if ($answer -notmatch '^(?i:y|yes|д|да)$') { throw 'Uninstall cancelled.' }
    }
    foreach ($proc in $running) { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
}

function Remove-PupueShortcut {
    param([string]$LinkPath)
    if (-not (Test-Path -LiteralPath $LinkPath)) { return }
    $shell = New-Object -ComObject WScript.Shell
    try {
        $link = $shell.CreateShortcut($LinkPath)
        $target = $link.TargetPath
        if ($target -and $target -ieq $exe) { Remove-Item -LiteralPath $LinkPath -Force }
    } catch {
        # Leave a shortcut we cannot identify rather than deleting an unrelated file.
    }
}

Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'Pupue.lnk')
Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Pupue.lnk')
Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Startup')) 'Pupue.lnk')
Remove-Item -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pupue' -Recurse -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Pupue' -ErrorAction SilentlyContinue

$files = @(
    'pupue.exe', 'pupue.exe.sha256', 'pupue.release.json', 'pupue.sbom.json',
    'LICENSE', 'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md',
    'PRIVACY.md', 'SUPPORT.md', 'CONTRIBUTING.md', 'PERFORMANCE.md',
    'THIRD_PARTY_NOTICES.md'
)
foreach ($name in $files) {
    $path = Join-Path $installDir $name
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue }
}

if ($RemoveData) {
    $data = Join-Path $env:LOCALAPPDATA 'Pupue'
    if (Test-Path -LiteralPath $data) {
        if (-not $Quiet) { Write-Host "Removing profile, logs, firmware backups and the local signing key: $data" }
        Remove-Item -LiteralPath $data -Recurse -Force
    }
}

Set-Location $env:TEMP
# Keep uninstall.cmd/uninstall.ps1 on disk until cmd.exe has read the wrapper's
# last line; a short-lived helper then removes the remaining folder. Deleting
# the running .cmd immediately makes cmd.exe report "path not found" (exit 1).
$cleanup = 'ping -n 3 127.0.0.1 >nul & rmdir /s /q "' + $installDir + '"'
try {
    Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\cmd.exe') -ArgumentList @('/d', '/c', $cleanup) -WindowStyle Hidden -WorkingDirectory $env:TEMP | Out-Null
} catch {
    if (-not $Quiet) { Write-Warning "Could not schedule directory cleanup; remove $installDir manually." }
}

if (-not $Quiet) {
    Write-Host 'Pupue uninstalled.'
    if (-not $RemoveData) { Write-Host "Profile and firmware backups in $env:LOCALAPPDATA\Pupue were kept. Use -RemoveData to delete them." }
}
exit 0
