#Requires -Version 5.1
# Build the current firmware and flash it as soon as the Leonardo Caterina
# bootloader appears. No -Port argument: the script waits for the physical
# reset, so the only manual step is the double-tap.
[CmdletBinding()]
param(
    [ValidateSet('spoof', 'debug')]
    [string]$Env = 'spoof',
    [ValidateRange(10, 900)]
    [int]$TimeoutSec = 300
)

$ErrorActionPreference = 'Stop'

function Get-BootloaderPorts {
    $devices = @()
    try {
        $devices = @(Get-PnpDevice -Class Ports -PresentOnly -ErrorAction SilentlyContinue)
    } catch {
        $devices = @()
    }
    foreach ($device in $devices) {
        if ($device.InstanceId -notmatch '^USB\\VID_(2341|2A03)&PID_0036(?:&MI_00)?\\') { continue }
        $parameters = "HKLM:\SYSTEM\CurrentControlSet\Enum\$($device.InstanceId)\Device Parameters"
        $value = Get-ItemProperty -LiteralPath $parameters -Name PortName -ErrorAction SilentlyContinue
        if ($value -and $value.PortName) {
            [pscustomobject]@{ Port = $value.PortName; InstanceId = $device.InstanceId }
        }
    }
}

$versionMatch = Select-String -Path (Join-Path $PSScriptRoot 'src\main.cpp') -Pattern '^#define\s+FIRMWARE_VERSION\s+(\d+)' | Select-Object -First 1
$fwVersion = if ($versionMatch) { $versionMatch.Matches[0].Groups[1].Value } else { '?' }

Write-Host "[flash] building '$Env' (firmware v$fwVersion) ..."
# Run through cmd so avrdude's progress on stderr is not turned into a
# terminating NativeCommandError by $ErrorActionPreference = 'Stop'.
cmd /c "pio run --project-dir `"$PSScriptRoot`" -e $Env 2>&1"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ""
Write-Host "Press RESET on the board now (one press; a quick double-tap also works)."
Write-Host "Waiting up to $TimeoutSec s for the Caterina bootloader ..."

$stopwatch = [Diagnostics.Stopwatch]::StartNew()
while ($stopwatch.Elapsed.TotalSeconds -lt $TimeoutSec) {
    $ports = @(Get-BootloaderPorts)
    if ($ports.Count -gt 1) {
        throw "Multiple Leonardo bootloaders found: $($ports.Port -join ', '). Unplug the extra one and retry."
    }
    if ($ports.Count -eq 1) {
        $port = $ports[0].Port
        Write-Host "[flash] found $port, uploading ..."
        cmd /c "pio run --project-dir `"$PSScriptRoot`" -e $Env -t upload --upload-port $port 2>&1"
        $code = $LASTEXITCODE
        if ($code -eq 0) {
            Write-Host ""
            Write-Host "[flash] OK: firmware v$fwVersion / protocol v5 written."
            Write-Host "[flash] The board re-enumerates as its HID device; no COM port remains."
        }
        exit $code
    }
    Start-Sleep -Milliseconds 200
}

Write-Host "[flash] no Caterina bootloader appeared within $TimeoutSec s. Nothing was flashed."
Write-Host "[flash] Press RESET on the board (once) and run the same command again,"
Write-Host "[flash] or pass a longer -TimeoutSec."
exit 1
