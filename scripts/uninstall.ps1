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
. (Join-Path $installDir 'install_files.ps1')
# Validate before stopping a process or modifying any shell integration.
$inventory = Read-PupueInventory $installDir
Assert-SiluneZipOwner -Directory $installDir
$exe = Join-Path $installDir $inventory.Exe
$appName = [IO.Path]::GetFileNameWithoutExtension($inventory.Exe)
$knownExe = (Test-PupueRegularFile $exe) -and
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -eq $inventory.Files[$inventory.Exe]

$running = @(Get-CimInstance Win32_Process -Filter "Name = 'Silune.exe' OR Name = 'pupue.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $knownExe -and $_.ExecutablePath -and $_.ExecutablePath -ieq $exe
})
if ($running.Count -gt 0) {
    if (-not $Force -and -not $Quiet) {
        $answer = Read-Host 'Silune is running. Stop it and continue? [y/N]'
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

# Do not unregister a working copy or discard its data if a file is locked.
# The function rolls back all successful renames on an interrupted removal.
Remove-PupueFiles -Directory $installDir
if (-not $NoShellIntegration) {
    $programs = [Environment]::GetFolderPath('Programs')
    if ($appName -ieq 'Silune') {
        $folder = Join-Path $programs 'Silune'
        Assert-PupueDirectory $folder
        Remove-PupueShortcut (Join-Path $folder 'Silune.lnk')
    } else {
        Remove-PupueShortcut (Join-Path $programs 'Pupue.lnk')
    }
    Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) "$appName.lnk")
    Remove-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Startup')) "$appName.lnk")
    $unkey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$appName"
    if ((Get-ItemPropertyValue -LiteralPath $unkey -Name InstallLocation -ErrorAction SilentlyContinue) -ieq $installDir) {
        Remove-Item -LiteralPath $unkey -ErrorAction SilentlyContinue
    }
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $run = Get-ItemPropertyValue -LiteralPath $runKey -Name $appName -ErrorAction SilentlyContinue
    if ($run -ieq $exe -or $run -ieq ('"' + $exe + '"')) {
        Remove-ItemProperty -LiteralPath $runKey -Name $appName
    }
}

if ($RemoveData) { Remove-PupueProfileData -LocalAppData $env:LOCALAPPDATA }

if (-not $Quiet) {
    Write-Host 'Silune uninstalled.'
    if (-not $RemoveData) { Write-Host 'Profile and logs were kept. Use -RemoveData to reset these during uninstall.' }
    Write-Host 'Firmware backups, signing material and unrelated files were kept.'
}
exit 0
