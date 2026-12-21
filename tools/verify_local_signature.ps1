[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Path,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$Thumbprint,
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')][string]$Version
)
$ErrorActionPreference = 'Stop'
Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1"
Add-Type -AssemblyName System.Security
$file = (Get-Item -LiteralPath $Path).FullName
if ($Version) {
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($file)
    if ($info.ProductName -ne 'Pupue' -or $info.ProductVersion -ne $Version) {
        throw 'Signed product or version does not match the manifest.'
    }
}
$signature = Get-AuthenticodeSignature -LiteralPath $file
if ($signature.SignerCertificate.Thumbprint -ne $Thumbprint -or
    $signature.Status -notin @('Valid', 'UnknownError', 'NotTrusted') -or
    $signature.SignerCertificate.Subject -ne $signature.SignerCertificate.Issuer) {
    throw 'Local Authenticode integrity or signer check failed.'
}
# The signed PE digest excludes CheckSum, the security directory entry and
# the WIN_CERTIFICATE at EOF. This checks our contiguous x64 PyInstaller image.
$bytes = [IO.File]::ReadAllBytes($file)
$pe = [BitConverter]::ToInt32($bytes, 60)
$opt = $pe + 24
if ([BitConverter]::ToUInt16($bytes, $opt) -ne 0x20b) { throw 'Expected PE32+.' }
$checksum = $opt + 64
$security = $opt + 144
$certOffset = [BitConverter]::ToInt32($bytes, $security)
$certSize = [BitConverter]::ToInt32($bytes, $security + 4)
if ($certOffset + $certSize -ne $bytes.Length -or $certSize -lt 9 -or
    [BitConverter]::ToInt16($bytes, $certOffset + 6) -ne 2) { throw 'Unexpected certificate table.' }
$cms = New-Object System.Security.Cryptography.Pkcs.SignedCms
$cms.Decode([byte[]]$bytes[($certOffset + 8)..($bytes.Length - 1)])
$cms.CheckSignature($true)
if ($cms.SignerInfos.Count -ne 1 -or $cms.SignerInfos[0].Certificate.Thumbprint -ne $Thumbprint) {
    throw 'Incorrect embedded signer.'
}
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $null = $sha.TransformBlock($bytes, 0, $checksum, $bytes, 0)
    $null = $sha.TransformBlock($bytes, $checksum+4, $security-$checksum-4, $bytes, $checksum+4)
    $null = $sha.TransformFinalBlock($bytes, $security+8, $certOffset-$security-8)
    $signed = $cms.ContentInfo.Content
    if ($signed.Length -lt 34 -or [BitConverter]::ToString($signed, $signed.Length - 32) -ne
        [BitConverter]::ToString($sha.Hash)) { throw 'Embedded file digest is incorrect.' }
} finally {
    $sha.Dispose()
}
Write-Output "Verified local SHA-256 signature for $Thumbprint. Publisher trust was not requested."
