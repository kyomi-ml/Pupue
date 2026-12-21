#Requires -Version 5.1
# Enter Caterina with two presses of RESET when the upload script prompts.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^COM[1-9][0-9]*$')]
    [string]$Port,
    [ValidateSet('spoof', 'debug')]
    [string]$Environment = 'spoof',
    [ValidateRange(1, 600)]
    [int]$TimeoutSeconds = 30
)

$flash = Join-Path (Split-Path -Parent $PSScriptRoot) 'firmware\flash.ps1'
& $flash -Port $Port -Env $Environment -TimeoutSec $TimeoutSeconds
exit $LASTEXITCODE
