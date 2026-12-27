param([Parameter(Mandatory=$true)][string]$Path)

# Optional Authenticode step. Set PUPUE_WINDOWS_PFX_BASE64 and
# PUPUE_WINDOWS_PFX_PASSWORD (GitHub secrets WINDOWS_CERT_PFX_BASE64 /
# WINDOWS_CERT_PFX_PASSWORD, mapped by the release workflow) to enable it.
# When GitHub Actions provides GITHUB_ENV, this script records PUPUE_SIGNED=1
# after a successful signature (PUPUE_SIGNED=0 when signing was skipped) so
# later workflow steps can enforce the resulting signature state.
$b64 = $env:PUPUE_WINDOWS_PFX_BASE64
$pwd = $env:PUPUE_WINDOWS_PFX_PASSWORD
$hasB64 = -not [string]::IsNullOrWhiteSpace($b64)
$hasPwd = -not [string]::IsNullOrWhiteSpace($pwd)

function Set-SigningFlag([string]$Value) {
    if ($env:GITHUB_ENV) {
        [IO.File]::AppendAllText($env:GITHUB_ENV, "PUPUE_SIGNED=$Value`n")
    }
}

if (-not $hasB64 -and -not $hasPwd) {
    Write-Host 'Authenticode certificate secrets not set; skipping signing.'
    Set-SigningFlag '0'
    exit 0
}
if ($hasB64 -ne $hasPwd) {
    throw 'Set both PUPUE_WINDOWS_PFX_BASE64 and PUPUE_WINDOWS_PFX_PASSWORD, or neither.'
}
if (-not (Test-Path -LiteralPath $Path)) { throw "sign target not found: $Path" }
$pfx = Join-Path ([IO.Path]::GetTempPath()) ('pupue-codesign-' + [guid]::NewGuid().ToString('N') + '.pfx')
try {
    [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($b64))
    $secure = ConvertTo-SecureString $pwd -AsPlainText -Force
    $cert = Import-PfxCertificate -FilePath $pfx -CertStoreLocation Cert:\CurrentUser\My -Password $secure
    $signtool = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin' -Recurse -Filter 'signtool.exe' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $signtool) { $signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue }
    if (-not $signtool) { throw 'signtool.exe not found (install the Windows SDK)' }
    $exe = if ($signtool.FullName) { $signtool.FullName } else { $signtool.Source }
    & $exe sign /fd SHA256 /sha1 $cert.Thumbprint /tr 'http://timestamp.digicert.com' /td SHA256 /d 'Silune' $Path
    if ($LASTEXITCODE -ne 0) { throw "signtool failed with exit code $LASTEXITCODE" }
    Set-SigningFlag '1'
    Write-Host ('Signed ' + $Path + ' with ' + $cert.Subject)
} finally {
    Remove-Item -LiteralPath $pfx -Force -ErrorAction SilentlyContinue
}
