[CmdletBinding()]
param(
    [switch]$Quiet,
    [switch]$RemoveData,
    [switch]$NoShellIntegration,
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$installDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = Join-Path $installDir 'pupue.exe'
. (Join-Path $installDir 'install_files.ps1')
# Validate before stopping a process or modifying any shell integration.
$inventory = Read-PupueInventory $installDir
$knownExe = (Test-PupueRegularFile $exe) -and
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -eq $inventory.Files['pupue.exe']

$running = @(Get-CimInstance Win32_Process -Filter "Name = 'pupue.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $knownExe -and $_.ExecutablePath -and $_.ExecutablePath -ieq $exe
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
    if (-not (Test-PupueRegularFile $LinkPath)) { return }
    $shell = New-Object -ComObject WScript.Shell
    try {
        $link = $shell.CreateShortcut($LinkPath)
        $target = $link.TargetPath
        if ($target -and $target -ieq $exe) { Remove-Item -LiteralPath $LinkPath -Force }
    } catch {
        # Leave a shortcut we cannot identify rather than deleting an unrelated file.
    }
}

if (-not $NoShellIntegration) {
    Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'Pupue.lnk')
    Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Pupue.lnk')
    Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Startup')) 'Pupue.lnk')
    $unkey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pupue'
    if ((Get-ItemPropertyValue -LiteralPath $unkey -Name InstallLocation -ErrorAction SilentlyContinue) -ieq $installDir) {
        Remove-Item -LiteralPath $unkey -ErrorAction SilentlyContinue
    }
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $run = Get-ItemPropertyValue -LiteralPath $runKey -Name 'Pupue' -ErrorAction SilentlyContinue
    if ($run -ieq $exe -or $run -ieq ('"' + $exe + '"')) {
        Remove-ItemProperty -LiteralPath $runKey -Name 'Pupue'
    }
}

if ($RemoveData) { Remove-PupueProfileData -LocalAppData $env:LOCALAPPDATA }
Remove-PupueFiles -Directory $installDir

if (-not $Quiet) {
    Write-Host 'Pupue uninstalled.'
    if (-not $RemoveData) { Write-Host 'Profile and logs were kept. Use -RemoveData to reset these during uninstall.' }
    Write-Host 'Firmware backups, signing material and unrelated files were kept.'
}
exit 0
