#Requires -Version 5.1
# Build and upload only to an explicitly selected Leonardo Caterina bootloader.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^COM[1-9][0-9]*$')]
    [string]$Port,
    [ValidateSet('spoof', 'debug')]
    [string]$Env = 'spoof',
    [ValidateRange(1, 600)]
    [int]$TimeoutSec = 180
)

$ErrorActionPreference = 'Stop'
$Port = $Port.ToUpperInvariant()

function Get-LeonardoBootloader {
    param([string]$PortName)

    Get-PnpDevice -Class Ports -PresentOnly -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -match '^USB\\VID_(2341|2A03)&PID_0036(?:&MI_00)?\\' } |
        Where-Object {
            $parameters = "HKLM:\SYSTEM\CurrentControlSet\Enum\$($_.InstanceId)\Device Parameters"
            $portValue = Get-ItemProperty -LiteralPath $parameters -Name PortName -ErrorAction SilentlyContinue
            $portValue.PortName -eq $PortName
        }
}

cmd /c "pio run --project-dir `"$PSScriptRoot`" -e $Env 2>&1"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Press RESET on the Leonardo now. Waiting for its Caterina bootloader on $Port."
$deadline = [Diagnostics.Stopwatch]::StartNew()
while ($deadline.Elapsed.TotalSeconds -lt $TimeoutSec) {
    if ([System.IO.Ports.SerialPort]::GetPortNames() -contains $Port) {
        $bootloader = @(Get-LeonardoBootloader -PortName $Port)
        if ($bootloader.Count -gt 1) { throw "Multiple bootloaders matched $Port. Upload cancelled." }
        if ($bootloader.Count -eq 1) {
            cmd /c "pio run --project-dir `"$PSScriptRoot`" -e $Env -t upload --upload-port $Port 2>&1"
            exit $LASTEXITCODE
        }
    }
    Start-Sleep -Milliseconds 100
}

throw "No Leonardo Caterina bootloader appeared on $Port. Nothing was flashed."
