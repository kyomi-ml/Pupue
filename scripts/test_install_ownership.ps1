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

# No real processes, publisher checks, startup changes, shell folders or registry.
function Get-CimInstance { param($Filter, $ErrorAction) }
# The real MSI registry marker must never be read by these isolated tests.
$msiFolder = $null
$msiProducts = @{}
function New-Object {
    param($ComObject, $ErrorAction)
    if ($ComObject -eq 'WScript.Shell') { return Microsoft.PowerShell.Utility\New-Object -ComObject $ComObject }
    if ($ComObject -ne 'WindowsInstaller.Installer') { throw "Unexpected COM request $ComObject." }
    $fake = [pscustomobject]@{}
    $fake | Add-Member ScriptMethod RelatedProducts {
        param($Family)
        if ($Family -cne '{B97E52BE-1CD1-4628-B15D-E2CC99918075}') { throw 'Incorrect MSI upgrade code.' }
        return $msiProducts.Keys
    }
    $fake | Add-Member ScriptMethod ProductState { param($Code) return $msiProducts[$Code].State }
    $fake | Add-Member ScriptMethod ProductInfo {
        param($Code, $Property)
        if ($Property -cne 'InstallLocation') { throw 'Incorrect MSI installation property.' }
        return $msiProducts[$Code].Location
    }
    return $fake
}
# Read a unique absent value of a real, existing key. This is intentionally
# before the mocks so both editions of PowerShell exercise their provider.
$absent = 'Silune-QA-' + [guid]::NewGuid().ToString('N')
if ($null -ne (Get-SiluneRegistryValue 'HKCU:\Software' $absent) -or
    $null -ne (Get-SiluneRegistryValue "HKCU:\Software\$absent" 'InstallLocation')) {
    throw 'Missing owner marker was treated as present.'
}
& {
    function Get-ItemPropertyValue { throw [UnauthorizedAccessException]::new('Synthetic access denial') }
    $failedClosed = $false
    try { Get-SiluneRegistryValue 'HKCU:\Software' $absent }
    catch [UnauthorizedAccessException] { $failedClosed = $true }
    if (!$failedClosed) { throw 'Registry access denial must stop the installation.' }
}

function Get-ItemPropertyValue {
    param($LiteralPath, $Name, $ErrorAction)
    if ($Name -ne 'MsiInstallFolder') { throw 'Unexpected registry access.' }
    return $msiFolder
}
function Get-AuthenticodeSignature { param($FilePath) return @{ Status = 'NotSigned' } }
function Start-Process {
    param($FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru, [switch]$NoNewWindow,
          $RedirectStandardOutput, $RedirectStandardError)
    if ($FilePath -ne $srcExe -or $ArgumentList -notlike '--check-update *') {
        throw 'Unexpected process request during synthetic install.'
    }
    [IO.File]::WriteAllText($RedirectStandardOutput, '{"installed":"6.0.0","verified_version":"6.0.0"}')
    return @{ ExitCode = 0 }
}

# A hosted runner's TEMP can use an 8.3 alias while WScript returns a long
# shortcut target. Use the runner's canonical work directory for the fixtures.
$temp = if ($env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_TEMP) {
    [IO.Path]::GetFullPath($env:RUNNER_TEMP)
} else {
    [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
}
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
    $srcExe = Join-Path $sourceDir 'Silune.exe'
    $srcHash = (Get-FileHash -LiteralPath $srcExe -Algorithm SHA256).Hash
    $sidecar = Write-PupueFixture ($srcExe + '.sha256') "$srcHash  Silune.exe"
    $manifest = @{
        product = 'Pupue'; variant = 'pupue'; platform = 'windows-x64'; schema_version = 2; version = '6.0.0'
        signature = @{ scheme = 'ed25519'; key_id = 'pupue-release-1'; value = ('0' * 128) }
        files = @{ 'Silune.exe' = $srcHash; 'Silune.exe.sha256' = $sidecar }
    }
    [void](Write-PupueFixture (Join-Path $sourceDir 'pupue.release.json') ($manifest | ConvertTo-Json -Depth 3))
    $fresh = Join-Path $sandbox 'fresh installed'
    & (Join-Path $PSScriptRoot 'install.ps1') -SourceDir $sourceDir -InstallDir $fresh -NoStartMenu -NoLaunch -NoRegistry
    Assert-PupueFile (Join-Path $fresh 'Silune.exe') $srcHash
    foreach ($name in $PupueDocs) {
        Assert-PupueFile (Join-Path $fresh $name) (Get-FileHash -LiteralPath (Join-Path $sourceDir $name)).Hash
    }
    $msiFolder = $fresh + '\'
    Assert-PupueRefusal {
        & (Join-Path $PSScriptRoot 'install.ps1') -SourceDir $sourceDir -InstallDir $fresh -NoStartMenu -NoLaunch -NoRegistry
    } 'MSI installation owns'
    Assert-PupueRefusal {
        & (Join-Path $fresh 'uninstall.ps1') -NoShellIntegration -Quiet -RemoveData
    } 'MSI installation owns'
    Assert-PupueRefusal { Assert-SiluneZipOwner $sourceDir -Register } 'MSI installation owns'
    Assert-SiluneZipOwner $sourceDir
    $msiFolder = $null
    $msiProducts['6.0.0'] = @{ State = 5; Location = $fresh + '\' }
    $other = Join-Path $sandbox 'other registration'
    Assert-PupueRefusal {
        & (Join-Path $PSScriptRoot 'install.ps1') -SourceDir $sourceDir -InstallDir $other -NoStartMenu -NoLaunch
    } 'MSI installation owns'
    Assert-PupueTest (-not (Test-Path -LiteralPath $other)) 'Registered ZIP wrote files alongside MSI 6.0.0.'
    Assert-PupueRefusal { Assert-SiluneZipOwner $fresh } 'MSI installation owns'
    Assert-SiluneZipOwner $other
    $msiProducts['6.0.0'].State = 1
    Assert-SiluneZipOwner $other -Register
    $msiProducts.Clear()
    Assert-PupueFile (Join-Path $fresh 'Silune.exe') $srcHash
    Assert-PupueFile $profile $profileHash
    Write-Host 'PASS MSI owner prevents ZIP takeover and stale uninstaller, separate extraction allowed'

    foreach ($file in @('Silune.exe', 'media\settings-6.png', $PupueReceiptName)) {
        $inventory = Read-PupueInventory $fresh
        $lock = [IO.File]::Open((Join-Path $fresh $file), 'Open', 'Read', 'Read')
        $failed = $false
        try {
            & (Join-Path $fresh 'uninstall.ps1') -NoShellIntegration -Quiet -RemoveData
        } catch { $failed = $true }
        finally { $lock.Dispose() }
        Assert-PupueTest $failed "Uninstall did not stop at locked $file"
        Assert-PupueFile $profile $profileHash
        foreach ($name in $inventory.Files.Keys) {
            Assert-PupueFile (Join-Path $fresh $name) $inventory.Files[$name]
        }
        Assert-PupueTest (-not (Get-ChildItem -LiteralPath $fresh -Force -Filter '.silune-remove-*')) 'Removal left staged files.'
    }
    $readOnly = Join-Path $fresh $PupueReceiptName
    $attributes = [IO.File]::GetAttributes($readOnly)
    [IO.File]::SetAttributes($readOnly, ($attributes -bor [IO.FileAttributes]::ReadOnly))
    try {
        Assert-PupueRefusal { & (Join-Path $fresh 'uninstall.ps1') -NoShellIntegration -Quiet -RemoveData } 'read-only file'
        Assert-PupueFile $profile $profileHash
        Assert-PupueFile (Join-Path $fresh 'Silune.exe') $srcHash
    } finally { [IO.File]::SetAttributes($readOnly, $attributes) }
    Write-Host 'PASS uninstall rollback at EXE, nested file and receipt preserves entire payload and profile'
    # Reconstruct a real schema-1 receipt for an installed pre-rebrand ZIP.
    $upgrading = Join-Path $sandbox 'old portable'
    Install-PupueFixture $upgrading
    $receipt = Join-Path $upgrading $PupueReceiptName
    $oldFiles = (Get-Content -LiteralPath $receipt -Raw -Encoding UTF8 | ConvertFrom-Json).files
    $doc = [ordered]@{ schema = 1; directory = $upgrading; created_directory = $true; files = $oldFiles }
    foreach ($suffix in @('', '.sha256')) {
        $currentFile = 'Silune.exe' + $suffix
        $oldFile = 'pupue.exe' + $suffix
        $oldFiles.PSObject.Properties.Remove($currentFile)
        [IO.File]::Delete((Join-Path $upgrading $currentFile))
        $legacyHash = Write-PupueFixture (Join-Path $upgrading $oldFile) "legacy-$oldFile"
        $oldFiles | Add-Member -NotePropertyName $oldFile -NotePropertyValue $legacyHash
    }
    [IO.File]::WriteAllText($receipt, ($doc | ConvertTo-Json -Depth 3))
    $legacyReceipt = Read-PupueInventory $upgrading
    Assert-PupueTest ($legacyReceipt.Exe -ceq 'pupue.exe') 'Legacy receipt was not recognized.'
    $locked = [IO.File]::Open((Join-Path $upgrading 'pupue.exe.sha256'), 'Open', 'Read', 'Read')
    $failed = $false
    try { Install-PupueFixture $upgrading } catch { $failed = $true } finally { $locked.Dispose() }
    Assert-PupueTest $failed 'A locked legacy pair was retired.'
    foreach ($name in $legacyReceipt.Files.Keys) {
        Assert-PupueFile (Join-Path $upgrading $name) $legacyReceipt.Files[$name]
    }
    Assert-PupueTest (-not (Test-Path -LiteralPath (Join-Path $upgrading 'Silune.exe'))) 'Partial migration after a rollback.'
    & (Join-Path $PSScriptRoot 'install.ps1') -SourceDir $sourceDir -InstallDir $upgrading -NoStartMenu -NoLaunch -NoRegistry
    Assert-PupueFile (Join-Path $upgrading 'Silune.exe') $srcHash
    foreach ($name in $LegacyExeFiles) {
        Assert-PupueTest (-not (Test-Path -LiteralPath (Join-Path $upgrading $name))) "Legacy file survived migration: $name"
    }
    $newReceipt = Read-PupueInventory $upgrading
    Assert-PupueTest ($newReceipt.Exe -ceq 'Silune.exe') 'Migration did not commit the new receipt.'
    $menu = Join-Path $sandbox 'mock menu'
    [void][IO.Directory]::CreateDirectory($menu)
    $legacyExe = Join-Path $upgrading 'pupue.exe'
    $newExe = Join-Path $upgrading 'Silune.exe'
    $oldShortcut = Join-Path $menu 'Pupue.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($oldShortcut)
    $link.TargetPath = $legacyExe
    $link.Arguments = '--silune'
    $link.Save()
    Set-SiluneShortcut $menu 'Silune\Silune.lnk' $newExe $legacyExe $true
    $link = $shell.CreateShortcut((Join-Path $menu 'Silune\Silune.lnk'))
    Assert-PupueTest ($link.TargetPath -ieq $newExe -and $link.Arguments -ceq '--silune' -and
        -not (Test-Path -LiteralPath $oldShortcut)) 'Owned Start menu shortcut was not migrated.'
    $otherLink = Join-Path $menu 'Silune.lnk'
    $foreign = $shell.CreateShortcut($otherLink)
    $foreign.TargetPath = $srcExe
    $foreign.Save()
    $otherLinkHash = (Get-FileHash -LiteralPath $otherLink -Algorithm SHA256).Hash
    Set-SiluneShortcut $menu 'Silune.lnk' $newExe $legacyExe $true
    Assert-PupueFile $otherLink $otherLinkHash
    & {
        # The registry is an in-memory table scoped to this test.
        . (Join-Path $PSScriptRoot 'install_files.ps1')
        $values = @{ Pupue = ('"' + $legacyExe + '"') }
        function Get-ItemPropertyValue { param($LiteralPath, $Name, $ErrorAction) return $values[$Name] }
        function Set-ItemProperty { param($LiteralPath, $Name, $Value) $values[$Name] = $Value }
        function Remove-ItemProperty { param($LiteralPath, $Name) $values.Remove($Name) }
        function Test-Path { param($LiteralPath) return $true }
        function New-Item { param($Path) throw 'Unexpected registry key creation.' }
        $startup = Join-Path $sandbox 'mock startup'
        Set-SiluneStartup $startup $newExe $legacyExe $false $false
        Assert-PupueTest ($values['Silune'] -ieq ('"' + $newExe + '"') -and -not $values.ContainsKey('Pupue')) 'Legacy Run entry was not migrated.'
        $values['Silune'] = $srcExe
        $values['Pupue'] = $srcExe
        Set-SiluneStartup $startup $newExe $legacyExe $true $false
        Assert-PupueTest ($values['Silune'] -ieq $srcExe -and $values['Pupue'] -ieq $srcExe) 'Foreign Run entry modified.'
        $values.Clear()
        Set-SiluneStartup $startup $newExe '' $true $true
        Set-SiluneStartup $startup $newExe '' $true $false
        $startupTarget = $shell.CreateShortcut((Join-Path $startup 'Silune.lnk')).TargetPath
        Assert-PupueTest ($startupTarget -ieq $newExe -and $values.Count -eq 0) 'Duplicate or missing startup entry.'
    }
    Write-Host 'PASS isolated Start menu, startup migration, foreign entries and duplicate prevention'

    $mixed = Get-Content -LiteralPath $receipt -Raw -Encoding UTF8 | ConvertFrom-Json
    $mixed.files | Add-Member -NotePropertyName 'pupue.exe' -NotePropertyValue $srcHash
    [IO.File]::WriteAllText($receipt, ($mixed | ConvertTo-Json -Depth 3))
    Assert-PupueRefusal { Remove-PupueFiles $upgrading } 'Mixed executable names'
    Assert-PupueFile (Join-Path $upgrading 'Silune.exe') $srcHash
    Assert-PupueFile $profile $profileHash
    Write-Host 'PASS legacy portable migration, rollback after a lock, and mixed-inventory refusal'

    $hashV2 = Write-PupueFixture $srcExe 'v2'
    # Force the second replacement to fail and check that the first rolls back.
    $locked = [IO.File]::Open((Join-Path $fresh 'Silune.exe.sha256'), 'Open', 'Read', 'Read')
    $failed = $false
    try { Install-PupueFixture $fresh } catch { $failed = $true } finally { $locked.Dispose() }
    Assert-PupueTest $failed 'A locked file was replaced.'
    Assert-PupueFile (Join-Path $fresh 'Silune.exe') $srcHash
    Assert-PupueTest (-not (Get-ChildItem -LiteralPath $fresh -Force -Filter '.pupue-stage-*')) 'Staging directory leaked.'
    Install-PupueFixture $fresh
    Assert-PupueFile (Join-Path $fresh 'Silune.exe') $hashV2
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
    foreach ($name in @('README.md', 'control.txt', 'nested\other.md', 'docs\LAB.md', 'media\other.png')) {
        $target = Join-Path $shared $name
        $protected[$target] = Write-PupueFixture $target
    }
    Install-PupueFixture $shared
    $localArt = Join-Path $shared 'media\overview-6.png'
    $protected[$localArt] = Write-PupueFixture $localArt 'local screenshot'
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
    $linkedDocs = Join-Path $sandbox 'linked docs\docs'
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $linkedDocs))
    New-Item -ItemType Junction -Path $linkedDocs -Target $target | Out-Null
    try {
        Assert-PupueRefusal { Install-PupueFixture (Split-Path -Parent $linkedDocs) } 'through a link'
        Assert-PupueTest (-not (Test-Path -LiteralPath (Join-Path $target 'LAB.md'))) 'Followed a nested documentation link.'
    } finally { [IO.Directory]::Delete($linkedDocs, $false) }
    $historyLink = Join-Path $data '.config.json.bak.history'
    New-Item -ItemType Junction -Path $historyLink -Target $target | Out-Null
    $linkedRevision = Join-Path $target (Split-Path -Leaf $entry)
    $protected[$linkedRevision] = Write-PupueFixture $linkedRevision 'synthetic profile'
    & (Join-Path $shared 'uninstall.ps1') -NoShellIntegration -Quiet -RemoveData
    foreach ($name in @($log, $profile, $entry, (Join-Path $shared 'Silune.exe'))) {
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
    Assert-PupueFile (Join-Path $invalid 'Silune.exe') $hashV2
    Write-Host 'PASS missing inventory and malformed path rejection before first deletion'

    $owned = Join-Path $sandbox 'created then shared'
    Install-PupueFixture $owned
    $canary = Join-Path $owned 'added later.txt'
    $canaryHash = Write-PupueFixture $canary
    $exe = Join-Path $owned 'Silune.exe'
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
