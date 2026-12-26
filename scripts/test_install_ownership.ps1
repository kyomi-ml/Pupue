# T01. Runs on synthetic payloads in a new temporary tree only.
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'install_files.ps1')

function Assert-PupueTest {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw $Message }
}

function Assert-PupueRefusal {
    param([scriptblock]$Operation, [string]$Expected)
    try { & $Operation } catch {
        if ($_.Exception.Message -notmatch $Expected) { throw }
        return
    }
    throw "Expected a refusal for $Expected"
}

function Write-PupueFixture {
    param([string]$Path, [string]$Text = 'canary')
    [IO.Directory]::CreateDirectory((Split-Path -Parent $Path)) | Out-Null
    [IO.File]::WriteAllText($Path, $Text)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}

function Assert-PupueFile {
    param([string]$Path, [string]$Expected)
    $current = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
    Assert-PupueTest ($current -eq $Expected) "File not preserved: $Path"
}

function Install-PupueFixture {
    param([string]$Directory)
    Install-PupueFiles -Directory $Directory -Source $sourceDir -Scripts $PSScriptRoot
}

# No real processes, publisher checks, startup changes, shell or registry.
function Get-CimInstance { param($Filter, $ErrorAction) }
function Get-AuthenticodeSignature { param($FilePath) return @{ Status = 'NotSigned' } }
function Start-Process {
    param($FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru, [switch]$NoNewWindow,
          $RedirectStandardOutput, $RedirectStandardError)
    if ($FilePath -ne $srcExe -or $ArgumentList -notlike '--check-update *') {
        throw 'Unexpected process request during synthetic install.'
    }
    [IO.File]::WriteAllText($RedirectStandardOutput, '{"installed":"4.1.1","verified_version":"4.1.1"}')
    return @{ ExitCode = 0 }
}

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$id = 'pupue-T01-' + [guid]::NewGuid().ToString('N')
$sandbox = [IO.Path]::Combine($temp, $id)
$sourceDir = Join-Path $sandbox 'fake portable'
$originalAppData = $env:LOCALAPPDATA
$junction = Join-Path $sandbox 'fixture link'
try {
    $env:LOCALAPPDATA = Join-Path $sandbox 'isolated data'
    $data = Join-Path $env:LOCALAPPDATA 'Pupue'
    $profile = Join-Path $data 'config.json'
    $profileHash = Write-PupueFixture $profile 'synthetic profile'
    $protected = @{}
    foreach ($name in @('release-signing-key.hex', 'private.pfx', 'firmware-backups\recovery.json', 'other.txt')) {
        $target = Join-Path $data $name
        $protected[$target] = Write-PupueFixture $target
    }
    $log = Join-Path $data 'pupue.log.1'
    [void](Write-PupueFixture $log)
    $entry = Join-Path $data ('.config.json.history\20260101T000000000000Z-' + $profileHash.ToLowerInvariant() + '.json')
    [void](Write-PupueFixture $entry 'synthetic profile')
    $other = Join-Path $data '.config.json.history\other.json'
    $protected[$other] = Write-PupueFixture $other
    foreach ($name in ($PupueBinaries + $PupueDocs)) {
        [void](Write-PupueFixture (Join-Path $sourceDir $name) "v1-$name")
    }
    $srcExe = Join-Path $sourceDir 'pupue.exe'
    $srcHash = (Get-FileHash -LiteralPath $srcExe -Algorithm SHA256).Hash
    $sidecar = Write-PupueFixture ($srcExe + '.sha256') "$srcHash  pupue.exe"
    $manifest = @{
        product = 'Pupue'; variant = 'pupue'; platform = 'windows-x64'; schema_version = 2; version = '4.1.1'
        signature = @{ scheme = 'ed25519'; key_id = 'pupue-release-1'; value = ('0' * 128) }
        files = @{ 'pupue.exe' = $srcHash; 'pupue.exe.sha256' = $sidecar }
    }
    [void](Write-PupueFixture (Join-Path $sourceDir 'pupue.release.json') ($manifest | ConvertTo-Json -Depth 3))
    $fresh = Join-Path $sandbox 'fresh installed'
    & (Join-Path $PSScriptRoot 'install.ps1') -SourceDir $sourceDir -InstallDir $fresh -NoStartMenu -NoLaunch -NoRegistry
    Assert-PupueFile (Join-Path $fresh 'pupue.exe') $srcHash
    $hashV2 = Write-PupueFixture $srcExe 'v2'
    # Force the second replacement to fail and check that the first rolls back.
    $locked = [IO.File]::Open((Join-Path $fresh 'pupue.exe.sha256'), 'Open', 'Read', 'Read')
    $failed = $false
    try { Install-PupueFixture $fresh } catch { $failed = $true } finally { $locked.Dispose() }
    Assert-PupueTest $failed 'A locked file was replaced.'
    Assert-PupueFile (Join-Path $fresh 'pupue.exe') $srcHash
    Assert-PupueTest (-not (Get-ChildItem -LiteralPath $fresh -Force -Filter '.pupue-stage-*')) 'Staging directory leaked.'
    Install-PupueFixture $fresh
    Assert-PupueFile (Join-Path $fresh 'pupue.exe') $hashV2
    & (Join-Path $fresh 'uninstall.ps1') -NoShellIntegration -Quiet
    Assert-PupueTest (-not (Test-Path -LiteralPath $fresh)) 'Own empty directory was not removed.'
    Assert-PupueFile $profile $profileHash
    Write-Host 'PASS fresh install, rollback, upgrade, full uninstall, default data retention'

    $existing = Join-Path $sandbox 'empty before install'
    [IO.Directory]::CreateDirectory($existing) | Out-Null
    Install-PupueFixture $existing
    Remove-PupueFiles $existing
    Assert-PupueTest ([IO.Directory]::Exists($existing)) 'Existing directory was deleted.'

    $shared = Join-Path $sandbox 'shared [folder] & more'
    foreach ($name in @('README.md', 'control.txt', 'nested\other.md')) {
        $target = Join-Path $shared $name
        $protected[$target] = Write-PupueFixture $target
    }
    Install-PupueFixture $shared
    $edited = Join-Path $shared 'CHANGELOG.md'
    $protected[$edited] = Write-PupueFixture $edited 'local edits'
    Install-PupueFixture $shared
    $edited = Join-Path $shared 'LICENSE'
    $protected[$edited] = Write-PupueFixture $edited 'modified after update'
    $target = Join-Path $sandbox 'junction target'
    [IO.Directory]::CreateDirectory($target) | Out-Null
    New-Item -ItemType Junction -Path $junction -Target $target | Out-Null
    Assert-PupueRefusal { Install-PupueFixture (Join-Path $junction 'via junction') } 'through a link'
    Assert-PupueTest (-not (Test-Path -LiteralPath (Join-Path $target 'via junction'))) 'Followed a directory link.'
    $historyLink = Join-Path $data '.config.json.bak.history'
    New-Item -ItemType Junction -Path $historyLink -Target $target | Out-Null
    $linkedRevision = Join-Path $target (Split-Path -Leaf $entry)
    $protected[$linkedRevision] = Write-PupueFixture $linkedRevision 'synthetic profile'
    & (Join-Path $shared 'uninstall.ps1') -NoShellIntegration -Quiet -RemoveData
    foreach ($name in @($log, $profile, $entry, (Join-Path $shared 'pupue.exe'))) {
        Assert-PupueTest (-not (Test-Path -LiteralPath $name)) "Owned file was left behind: $name"
    }
    foreach ($name in $protected.Keys) { Assert-PupueFile $name $protected[$name] }
    Write-Host 'PASS existing folder, shared files, edits, links, explicit profile reset and retained signing material'

    $legacy = Join-Path $sandbox 'legacy'
    $legacyExe = Join-Path $legacy 'pupue.exe'
    $legacyHash = Write-PupueFixture $legacyExe
    Assert-PupueRefusal { Remove-PupueFiles $legacy } 'Missing or unsafe installation inventory'
    Assert-PupueRefusal { Install-PupueFixture $legacy } 'untracked or modified'
    Assert-PupueFile $legacyExe $legacyHash
    $invalid = Join-Path $sandbox 'bad inventory'
    Install-PupueFixture $invalid
    $receipt = Join-Path $invalid $PupueReceiptName
    $doc = Get-Content -LiteralPath $receipt -Raw -Encoding UTF8 | ConvertFrom-Json
    $doc.files | Add-Member -NotePropertyName '..\legacy\pupue.exe' -NotePropertyValue $legacyHash
    [IO.File]::WriteAllText($receipt, ($doc | ConvertTo-Json -Depth 3))
    Assert-PupueRefusal { Remove-PupueFiles $invalid } 'Unexpected installation inventory entry'
    Assert-PupueFile $legacyExe $legacyHash
    Assert-PupueFile (Join-Path $invalid 'pupue.exe') $hashV2
    Write-Host 'PASS missing inventory and malformed path rejection before first deletion'

    $owned = Join-Path $sandbox 'created then shared'
    Install-PupueFixture $owned
    $canary = Join-Path $owned 'added later.txt'
    $canaryHash = Write-PupueFixture $canary
    $exe = Join-Path $owned 'pupue.exe'
    $changed = Write-PupueFixture $exe 'user build'
    Assert-PupueRefusal { Install-PupueFixture $owned } 'untracked or modified'
    Remove-PupueFiles $owned
    Assert-PupueFile $exe $changed
    Assert-PupueFile $canary $canaryHash
    Write-Host 'PASS locally modified executable and later additions retained'
} finally {
    $env:LOCALAPPDATA = $originalAppData
    if (([IO.Path]::GetFullPath($sandbox) -cne [IO.Path]::Combine($temp, $id)) -or
        $id -cnotmatch '^pupue-T01-[0-9a-f]{32}$') { throw 'Unexpected test directory.' }
    if (Test-Path -LiteralPath $sandbox) {
        Assert-PupueDirectory $sandbox
        # Detach the two synthetic junctions without enumerating their targets.
        foreach ($link in @($junction, (Join-Path $sandbox 'isolated data\Pupue\.config.json.bak.history'))) {
            $item = Get-Item -LiteralPath $link -Force -ErrorAction SilentlyContinue
            if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                [IO.Directory]::Delete($link, $false)
            }
        }
        Remove-Item -LiteralPath $sandbox -Recurse -Force
    }
}
