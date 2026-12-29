# Windows GUI check. Invoke only the silent built-in Lab on a disposable
# runner using the installed EXE, without requesting a desktop or endpoint.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Only run the native Studio UI check on disposable Windows.'
}
$info=(Get-Item -LiteralPath $Exe).VersionInfo
if ([version]$info.FileVersion -ge [version]'8.0.1') {
    & (Join-Path $PSScriptRoot 'test_silune.ps1') -Exe $Exe -Recording
    return
}
# The archived 0.8.0 package predates the single menu.
if (!('StudioFixture' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class StudioFixture {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindowW(string cls, string name);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr handle, out int pid);
    [DllImport("user32.dll")]
    public static extern IntPtr GetDlgItem(IntPtr parent, int id);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern IntPtr SendMessageTimeoutW(IntPtr handle, uint message, UIntPtr count,
        System.Text.StringBuilder text, uint flags, uint timeout, out UIntPtr copied);
    public static bool IsLab(IntPtr handle) {
        var label = new System.Text.StringBuilder(256);
        UIntPtr copied;
        return SendMessageTimeoutW(handle, 0x000D, (UIntPtr)256, label, 2, 1000, out copied) != IntPtr.Zero
            && copied.ToUInt64() > 0 && label.ToString().Contains("Lab");
    }
    [DllImport("user32.dll")]
    public static extern bool PostMessageW(IntPtr handle, uint message, IntPtr wp, IntPtr lp);
}
'@
}
$old = $env:PUPUE_DATA_DIR
$p = $null
$work = Join-Path $env:RUNNER_TEMP ('silune-panel-' + [guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $work)
try {
    $env:PUPUE_DATA_DIR = $work
    @{ directory = $work } | ConvertTo-Json -Compress | Set-Content -LiteralPath (Join-Path $work 'capture-v1.json') -Encoding utf8NoBOM
    $p = Start-Process -FilePath $Exe -ArgumentList '--studio' -PassThru -WindowStyle Hidden
    $window = [IntPtr]::Zero
    $lab = [IntPtr]::Zero
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($p.HasExited) { throw "Studio did not open ($($p.ExitCode))." }
        Start-Sleep -Milliseconds 100
        # PowerShell coerces $null to an empty .NET string. Search for the real
        # title so FindWindowW does not filter for windows with an empty caption.
        $candidate = [StudioFixture]::FindWindowW('Silune.Capture.Panel', 'Silune Studio')
        $owner = 0
        if ($candidate -ne [IntPtr]::Zero -and [StudioFixture]::GetWindowThreadProcessId($candidate, [ref]$owner) -and $owner -eq $p.Id) {
            $lab = [StudioFixture]::GetDlgItem($candidate, 109)
            if ($lab -ne [IntPtr]::Zero -and [StudioFixture]::IsLab($lab)) { $window = $candidate }
        }
    } while ($window -eq [IntPtr]::Zero -and $watch.Elapsed.TotalSeconds -lt 20)
    if ($window -eq [IntPtr]::Zero) {
        throw "Missing native Studio Lab control. Panel found=$($candidate -ne [IntPtr]::Zero), process matches=$($owner -eq $p.Id), button found=$($lab -ne [IntPtr]::Zero)."
    }
    if (![StudioFixture]::PostMessageW($lab, 0x00F5, 0, 0)) { throw 'Could not invoke the Lab button.' }
    $watch.Restart()
    do {
        Start-Sleep -Milliseconds 150
        $outputs = @(Get-ChildItem -LiteralPath $work -Filter 'Lab *.mp4' -File)
    } while (!$outputs.Count -and !$p.HasExited -and $watch.Elapsed.TotalSeconds -lt 45)
    if ($outputs.Count -ne 1 -or $outputs[0].Length -lt 4096) { throw 'Lab produced no recording.' }
    if (![StudioFixture]::PostMessageW($window, 0x0010, 0, 0)) { throw 'Could not close the panel.' }
    if (!$p.WaitForExit(15000) -or $p.ExitCode -ne 0) { throw 'Studio did not exit cleanly.' }
    if ((Test-Path -LiteralPath (Join-Path $work 'config.json')) -or
        @(Get-ChildItem -LiteralPath $work -Filter '*.partial').Count) { throw 'Unexpected device profile or partial recording.' }
    Write-Host 'PASS installed Studio, silent Lab, bounded worker exit, no controller state'
} finally {
    if ($p -and !$p.HasExited) { $p.Kill() }
    $env:PUPUE_DATA_DIR = $old
}
