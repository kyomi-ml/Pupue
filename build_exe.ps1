# Build a Windows release candidate separately from the active release.
# Use the isolated, pinned Windows release environment.
[CmdletBinding()]
param([string]$Output, [string]$SignWith, [string]$TimestampUrl, [switch]$LocalSignature, [switch]$Unsigned)

$ErrorActionPreference = 'Stop'
$buildArgs = @()
if ($Unsigned) {
    $buildArgs += '--unsigned'
} elseif (-not $SignWith -and -not $env:PUPUE_LOCAL_SIGNER) {
    $now = Get-Date
    $local = @(Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object {
        $_.Subject -eq 'CN=Pupue Local Build' -and $_.Subject -eq $_.Issuer -and
        $_.HasPrivateKey -and $_.NotBefore -le $now -and $_.NotAfter -gt $now
    })
    if ($local.Count -ne 1) { throw 'Choose the certificate explicitly with -SignWith THUMBPRINT -LocalSignature.' }
    $SignWith = $local[0].Thumbprint
    $LocalSignature = $true
}
if ($Output) { $buildArgs += @('--output', $Output) }
if ($SignWith) { $buildArgs += @('--sign-with', $SignWith) }
if ($LocalSignature) { $buildArgs += '--local-signature' }
if ($TimestampUrl) { $buildArgs += @('--timestamp-url', $TimestampUrl) }
# Keep temporary files local to this build. Restore the caller's environment on exit.
$previous = @{}
$exitCode = 1
try {
    $store = Get-Item -LiteralPath (Join-Path $PSScriptRoot 'build') -Force -ErrorAction SilentlyContinue
    if ($store -and $store.LinkType) {
        $base = 'S:\Pupue'
        if ($store.LinkType -ne 'Junction' -or @($store.Target)[0] -ne "$base\build" -or
            (Get-Item -LiteralPath $base -Force).LinkType -or
            (Get-Item -LiteralPath "$base\build" -Force).LinkType -or
            (Get-Item -LiteralPath "$base\.pupue-project" -Force).LinkType -or
            (Get-Content -LiteralPath "$base\.pupue-project" -Raw -Encoding utf8).Trim() -ne $PSScriptRoot) {
            throw 'Unexpected build directory redirection.'
        }
        $cache = Join-Path $base 'cache'
        $directories = @{TEMP='tmp'; TMP='tmp'; TMPDIR='tmp'; PIP_CACHE_DIR='pip'; UV_CACHE_DIR='uv'; PYINSTALLER_CONFIG_DIR='pyinstaller'}
        foreach ($path in @($cache) + @($directories.Values | Select-Object -Unique | ForEach-Object {Join-Path $cache $_})) {
            if (-not (Test-Path -LiteralPath $path)) { New-Item -ItemType Directory -Path $path | Out-Null }
            if ((Get-Item -LiteralPath $path -Force).LinkType) { throw 'Unexpected cache directory redirection.' }
        }
        foreach ($key in $directories.Keys) {
            $previous[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
            [Environment]::SetEnvironmentVariable($key, (Join-Path $cache $directories[$key]), 'Process')
        }
    }
    $python = Join-Path $PSScriptRoot 'build\pupue-release-py312\Scripts\python.exe'
    if (Test-Path -LiteralPath $python -PathType Leaf) {
        & $python -B (Join-Path $PSScriptRoot 'tools\build_exe.py') @buildArgs
    } else {
        uv run --no-project --python 3.12.16 --with-requirements (Join-Path $PSScriptRoot 'requirements-build.txt') python -B (Join-Path $PSScriptRoot 'tools\build_exe.py') @buildArgs
    }
    $exitCode = $LASTEXITCODE
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process')
    }
}
exit $exitCode
