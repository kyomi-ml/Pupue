param([Parameter(ValueFromRemainingArguments = $true)][string[]]$CargoArgs)
# Local build helper for environments where MSVC is not on PATH or ~/.cargo is redirected.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$vcvars = $null
$candidates = @(
    "C:\Program Files\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat",
    "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat",
    "C:\Program Files (x86)\Microsoft Visual Studio\2019\Community\VC\Auxiliary\Build\vcvars64.bat",
    "C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
)
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    foreach ($candidate in $candidates) { if (Test-Path $candidate) { $vcvars = $candidate; break } }
}
$env:CARGO_HOME = if ($env:PUPUE_CARGO_HOME) { $env:PUPUE_CARGO_HOME } else { Join-Path $root ".cargo-home" }
if (-not (Test-Path $env:CARGO_HOME)) { New-Item -ItemType Directory -Path $env:CARGO_HOME | Out-Null }
$argText = ($CargoArgs | ForEach-Object { if ($_ -match '[\s"]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ } }) -join " "
if ($vcvars) {
    cmd /d /s /c "call `"$vcvars`" >nul 2>&1 && cargo $argText 2>&1"
} else {
    & cargo @CargoArgs
}
exit $LASTEXITCODE
