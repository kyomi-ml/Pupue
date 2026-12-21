[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Path,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][uri]$TimestampUrl,
    [switch]$LocalOnly
)

$ErrorActionPreference = 'Stop'
Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1"
if (-not $TimestampUrl.IsAbsoluteUri -or $TimestampUrl.Scheme -notin @('https', 'http')) {
    throw 'The timestamp service must have an absolute HTTP or HTTPS address.'
}
$exe = Get-Item -LiteralPath $Path
if ($exe.PSIsContainer -or $exe.Extension -ne '.exe' -or $exe.VersionInfo.ProductName -ne 'Pupue') {
    throw 'Select a Pupue Windows executable.'
}
$cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$Thumbprint" -ErrorAction SilentlyContinue
$storeFlags = @()
if (-not $cert) {
    $cert = Get-Item -LiteralPath "Cert:\LocalMachine\My\$Thumbprint" -ErrorAction SilentlyContinue
    $storeFlags = @('/sm')
}
$now = Get-Date
if (-not $cert -or -not $cert.HasPrivateKey -or $cert.NotBefore -gt $now -or $cert.NotAfter -lt $now -or
    $cert.EnhancedKeyUsageList.ObjectId -notcontains '1.3.6.1.5.5.7.3.3') {
    throw 'The selected certificate must be valid and provide a private code-signing key.'
}
$signTool = Get-Command signtool.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $signTool) {
    $signTool = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe' |
        Sort-Object FullName -Descending | Select-Object -First 1
}
if ($signTool) {
    $tool = if ($signTool.Source) { $signTool.Source } else { $signTool.FullName }
    $prefix = @()
} else {
    $winapp = Get-Command winapp.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $winapp) { throw 'Install Windows SDK SignTool or winapp before signing.' }
    $tool = $winapp.Source
    $prefix = @('tool', 'signtool.exe')
}

if ($LocalOnly) {
    if ($storeFlags.Count -or $cert.Subject -ne $cert.Issuer) { throw 'Expected a local self-signed certificate.' }
    & $tool @prefix sign /sha1 $Thumbprint /s My /fd SHA256 $exe.FullName
    if ($LASTEXITCODE -ne 0) { throw 'Local signing failed.' }
    & "$PSScriptRoot\verify_local_signature.ps1" -Path $exe.FullName -Thumbprint $Thumbprint
    return
}
& $tool @prefix sign /sha1 $Thumbprint /s My @storeFlags /fd SHA256 /tr $TimestampUrl.AbsoluteUri /td SHA256 $exe.FullName
if ($LASTEXITCODE -ne 0) { throw "SignTool could not sign and timestamp Pupue (exit code $LASTEXITCODE)." }
& $tool @prefix verify /pa /tw $exe.FullName
if ($LASTEXITCODE -ne 0) { throw "SignTool could not verify the package signature (exit code $LASTEXITCODE)." }
$signature = Get-AuthenticodeSignature -LiteralPath $exe.FullName
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Thumbprint -or
    -not $signature.TimeStamperCertificate) {
    throw 'The release signature did not match the selected trusted publisher and timestamp.'
}
