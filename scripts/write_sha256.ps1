[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Path
)

# Single source of truth for '<sha256>  <file>' sidecars. Use it after every
# byte-changing step (Authenticode signing included), not only right after build.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$full = [IO.Path]::GetFullPath($Path)
if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { throw "Cannot hash missing artifact: $full" }
$hash = (Get-FileHash -LiteralPath $full -Algorithm SHA256).Hash.ToLowerInvariant()
$name = Split-Path -Leaf $full
$sidecar = $full + '.sha256'
Set-Content -LiteralPath $sidecar -Value ($hash + '  ' + $name) -Encoding ASCII
Write-Host "SHA-256: $hash"
Write-Host "Sidecar: $sidecar"
