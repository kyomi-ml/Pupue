# Launch the offline editor with isolated data and no installer registration.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Exe)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$file = (Resolve-Path -LiteralPath $Exe).ProviderPath
if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw 'Expected an existing Silune executable.' }
$dir = Join-Path ([IO.Path]::GetTempPath()) ('silune-preview-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($dir)
$info = [Diagnostics.ProcessStartInfo]::new()
$info.FileName = $file
$info.WorkingDirectory = $dir
$info.Arguments = '--silune'
$info.UseShellExecute = $false
foreach ($key in @('LOCALAPPDATA', 'APPDATA', 'PUPUE_APP_DIR', 'PUPUE_DATA_DIR', 'PUPUE_BUNDLE_DIR')) {
    $info.EnvironmentVariables[$key] = $dir
}
Write-Host "Temporary Silune profile: $dir"
$process = [Diagnostics.Process]::Start($info)
try {
    $process.WaitForExit()
    if ($process.ExitCode) { throw "Preview failed ($($process.ExitCode)). Close any other running Silune session first." }
} finally {
    $process.Dispose()
}
