# File operations shared by the ZIP installer and its uninstaller.
# An inventory is a record of what was copied, never a source of paths.
$PupueReceiptName = '.pupue-install.json'
$SiluneExeFiles = @('Silune.exe', 'Silune.exe.sha256')
$LegacyExeFiles = @('pupue.exe', 'pupue.exe.sha256')
$PupueMetadata = @('pupue.release.json', 'pupue.sbom.json')
$PupueBinaries = $SiluneExeFiles + $PupueMetadata
$PupueScripts = @('install_files.ps1', 'uninstall.ps1', 'uninstall.cmd')
$SiluneInstallerFiles = @('install.ps1', 'install.cmd') + $PupueScripts
$PupueDocs = @(
    'LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md',
    'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md', 'PRIVACY.md', 'SUPPORT.md',
    'CONTRIBUTING.md', 'PERFORMANCE.md', 'THIRD_PARTY_NOTICES.md',
    'assets\branding\silune.svg', 'desktop\assets\LICENSE-lucide.txt',
    'assets\app.png', 'assets\app.ico', 'assets\branding\banner.png',
    'assets\screenshots\board-status.png', 'assets\screenshots\capture.png', 'assets\screenshots\overview.png',
    'assets\firmware_update\LICENSE.avrdude.txt', 'assets\firmware_update\THIRD-PARTY-NOTICES.txt',
    'media\silune-short.mp4', 'media\trigger-7.png',
    'media\studio-ru.png', 'media\studio-en.png', 'docs\STUDIO.md', 'docs\STUDIO-INTEROP.md',
    'docs\STUDIO-1.0.1.md', 'docs\STUDIO-1.0.2.md', 'docs\STUDIO-1.0.3.md',
    'docs\STUDIO-1.0.4.md', 'docs\STUDIO-1.0.5.md',
    'media\studio-editor-ru.png', 'media\studio-editor-en.png',
    'media\studio-scenes-ru.png', 'media\studio-scenes-en.png',
    'media\clips-ru.png', 'media\clips-en.png',
    'media\recording-active-ru.png', 'media\recording-active-en.png',
    'media\recording-replay-ru.png', 'media\recording-replay-en.png',
    'media\studio-settings-ru.png', 'media\studio-settings-en.png',
    'media\recording-mixer-ru.png', 'media\recording-mixer-en.png',
    'media\overview-7.png', 'media\lab-7.png', 'media\profiles-7.png', 'media\settings-7.png',
    'media\pixel-7.png', 'media\pixel-window-7.png', 'media\observation-7.png',
    'docs\CLI.en.md', 'docs\CLI.ru.md', 'docs\DESKTOP.md', 'docs\DEVICES.md',
    'docs\GUIDE.ru.md', 'docs\LAB.md', 'docs\SILUNE-6.md', 'docs\SILUNE-7.md', 'docs\ULX.md', 'docs\ZOWIE.md',
    'docs\engineering\ARCHITECTURE.md', 'docs\engineering\QA-5.0.0.md', 'docs\engineering\STATUS.md'
)
$PupuePayload = $PupueBinaries + $PupueDocs + $PupueScripts
$SiluneDocFolders = @('assets', 'assets\branding', 'assets\firmware_update', 'assets\screenshots', 'docs', 'docs\engineering', 'desktop', 'desktop\assets', 'media')

# An installed 6.0.0 can have a shortcut key but no owner value. In that case
# Get-ItemPropertyValue throws even with -ErrorAction SilentlyContinue.
# Keep access denials and other provider failures visible to the caller.
function Get-SiluneRegistryValue {
    param([string]$LiteralPath, [string]$Name)
    try {
        Get-ItemPropertyValue -LiteralPath $LiteralPath -Name $Name -ErrorAction Stop
    } catch [System.Management.Automation.ItemNotFoundException] {
        return $null
    } catch [System.Management.Automation.PSArgumentException] {
        return $null
    }
}

function Get-SiluneMsiLocations {
    # 6.0.0 predates MsiInstallFolder. Enumerate the same family as MajorUpgrade
    # without invoking Win32_Product (which can trigger installer repairs).
    $installer = New-Object -ComObject WindowsInstaller.Installer -ErrorAction Stop
    try {
        foreach ($code in $installer.RelatedProducts('{B97E52BE-1CD1-4628-B15D-E2CC99918075}')) {
            if ($installer.ProductState($code) -ne 5) { continue } # advertised only
            $location = $installer.ProductInfo($code, 'InstallLocation')
            if ([string]::IsNullOrWhiteSpace($location)) {
                throw 'Cannot determine the Silune MSI folder. Extract the ZIP separately and run Silune.exe directly.'
            }
            $location
        }
    } finally {
        if ([Runtime.InteropServices.Marshal]::IsComObject($installer)) {
            [void][Runtime.InteropServices.Marshal]::ReleaseComObject($installer)
        }
    }
}

function Assert-SiluneZipOwner {
    param([string]$Directory, [switch]$Register)
    # The MSI marker is managed by Windows Installer, independently of whether
    # the app executable or a stale ZIP inventory happens to exist on disk.
    $folder = Get-SiluneRegistryValue -LiteralPath 'HKCU:\Software\Kyomi-ml\Silune' -Name MsiInstallFolder
    $locations = if ($folder) { $folder } else { Get-SiluneMsiLocations }
    foreach ($location in $locations) {
        if ($Register -or $location.TrimEnd('\') -ieq $Directory.TrimEnd('\')) {
            throw 'A Silune MSI installation owns this location or registration. Uninstall it first or extract the ZIP in a separate folder and run Silune.exe there.'
        }
    }
}

function Assert-PupueDirectory {
    param([string]$Path)
    $dir = [IO.DirectoryInfo]::new($Path)
    if (-not $dir.Parent) { throw 'Choose a subdirectory, not the root of a drive.' }
    for (; $dir; $dir = $dir.Parent) {
        $entry = Get-Item -LiteralPath $dir.FullName -Force -ErrorAction SilentlyContinue
        if ($entry -and (-not $entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint))) {
            throw "Refusing an installation or data path through a link or file: $($dir.FullName)"
        }
    }
}

function Test-PupueRegularFile {
    param([string]$Path)
    $entry = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    return ($null -ne $entry -and -not $entry.PSIsContainer -and
        -not ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint))
}

function Set-SiluneShortcut {
    param(
        [string]$Base, [ValidateSet('Silune.lnk', 'Silune\Silune.lnk')][string]$RelativePath,
        [string]$DestExe, [string]$OldPath, [bool]$Requested
    )
    if (-not $Requested -and -not $OldPath) { return }
    if (-not $Base) { throw 'Windows did not provide the shortcut directory.' }
    Assert-PupueDirectory $Base
    $path = Join-Path $Base $RelativePath
    $legacy = Join-Path $Base 'Pupue.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $owned = $null
    if ($OldPath -and (Test-PupueRegularFile $legacy)) {
        $candidate = $shell.CreateShortcut($legacy)
        if ($candidate.TargetPath -ieq $OldPath) { $owned = $candidate }
    }
    if (-not $Requested -and -not $owned) { return }
    $parent = Split-Path -Parent $path
    Assert-PupueDirectory $parent
    [void][IO.Directory]::CreateDirectory($parent)
    $existing = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    if ($existing -and (-not (Test-PupueRegularFile $path) -or
        $shell.CreateShortcut($path).TargetPath -ine $DestExe)) {
        Write-Warning "Keeping an unrelated shortcut at $path."
        return
    }
    $link = $shell.CreateShortcut($path)
    $link.TargetPath = $DestExe
    if ($owned -and -not $existing) { $link.Arguments = $owned.Arguments }
    $link.WorkingDirectory = [IO.Path]::GetDirectoryName($DestExe)
    $link.Description = 'Silune - Device Studio'
    $link.IconLocation = "$DestExe,0"
    $link.Save()
    if ($owned -and (Test-PupueRegularFile $legacy) -and $shell.CreateShortcut($legacy).TargetPath -ieq $OldPath) {
        [IO.File]::Delete($legacy)
    }
}

# Keep a single active entry. The app uses Run, while legacy installs and
# installs explicitly opting out of registry changes use a Startup shortcut.
function Set-SiluneStartup {
    param([string]$Base, [string]$DestExe, [string]$OldPath, [bool]$Requested, [bool]$NoRegistry)
    if ($NoRegistry) {
        if ($Requested) { Set-SiluneShortcut $Base 'Silune.lnk' $DestExe $OldPath $true }
        return
    }
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $current = Get-SiluneRegistryValue -LiteralPath $runKey -Name 'Silune'
    $legacy = Get-SiluneRegistryValue -LiteralPath $runKey -Name 'Pupue'
    $wasEnabled = $OldPath -and ($legacy -ieq $OldPath -or $legacy -ieq ('"' + $OldPath + '"'))
    $command = '"' + $DestExe + '"'
    if ($OldPath) { Set-SiluneShortcut $Base 'Silune.lnk' $DestExe $OldPath $false }
    if (-not $Requested -and -not $wasEnabled) { return }
    Assert-PupueDirectory $Base
    $path = Join-Path $Base 'Silune.lnk'
    $hasShortcut = (Test-PupueRegularFile $path) -and
        (New-Object -ComObject WScript.Shell).CreateShortcut($path).TargetPath -ieq $DestExe
    if (-not $hasShortcut) {
        if ($null -ne $current -and $current -ine $command -and $current -ine $DestExe) {
            Write-Warning 'Keeping an unrelated Silune startup entry. Enable startup manually from the app.'
            return
        }
        if ($null -eq $current) {
            if (-not (Test-Path -LiteralPath $runKey)) { New-Item -Path $runKey | Out-Null }
            Set-ItemProperty -LiteralPath $runKey -Name 'Silune' -Value $command
        }
    }
    if ($wasEnabled) { Remove-ItemProperty -LiteralPath $runKey -Name 'Pupue' }
}

function Read-PupueInventory {
    param([string]$Directory)
    Assert-PupueDirectory $Directory
    $file = Join-Path $Directory $PupueReceiptName
    if (-not (Test-PupueRegularFile $file) -or ([IO.FileInfo]::new($file)).Length -gt 16384) {
        throw 'Missing or unsafe installation inventory. Leave this folder intact and install in a new directory.'
    }
    $doc = Get-Content -LiteralPath $file -Encoding UTF8 -Raw | ConvertFrom-Json
    if ($doc.schema -ne 1 -or $doc.directory -isnot [string] -or
        $doc.directory -ine $Directory -or $doc.created_directory -isnot [bool] -or
        $doc.files -isnot [PSCustomObject]) {
        throw 'The installation inventory does not match this directory.'
    }
    $hashes = @{}
    foreach ($entry in $doc.files.PSObject.Properties) {
        if ($entry.Name -cnotin ($PupuePayload + $LegacyExeFiles) -or $entry.Value -isnot [string] -or
            $entry.Value -notmatch '\A[0-9a-f]{64}\z') {
            throw 'Unexpected installation inventory entry.'
        }
        $hashes.Add($entry.Name, $entry.Value)
    }
    # A receipt owns one complete executable pair. Never accept hybrids.
    $legacy = $hashes.ContainsKey('pupue.exe') -or $hashes.ContainsKey('pupue.exe.sha256')
    if ($legacy -and ($hashes.ContainsKey('Silune.exe') -or $hashes.ContainsKey('Silune.exe.sha256'))) {
        throw 'Mixed executable names in installation inventory.'
    }
    $pair = if ($legacy) { $LegacyExeFiles } else { $SiluneExeFiles }
    foreach ($name in ($pair + $PupueMetadata + $PupueScripts)) {
        if (-not $hashes.ContainsKey($name)) { throw "Incomplete installation inventory: $name" }
    }
    $folders = @()
    if ($doc.PSObject.Properties['created_folders']) {
        foreach ($name in $doc.created_folders) {
            if ($name -isnot [string] -or $name -cnotin $SiluneDocFolders -or $name -in $folders) {
                throw 'Unexpected inventory folder.'
            }
            $folders += $name
        }
    }
    return @{ CreatedDirectory = $doc.created_directory; Files = $hashes; Exe = $pair[0]; Folders = $folders }
}

function Remove-SiluneEmptyFolders {
    param([string]$Directory, [string[]]$Folders)
    foreach ($name in ($SiluneDocFolders | Sort-Object -Descending)) {
        if ($name -notin $Folders) { continue }
        $path = Join-Path $Directory $name
        Assert-PupueDirectory $path
        if ([IO.Directory]::Exists($path)) {
            try { [IO.Directory]::Delete($path, $false) }
            catch [IO.IOException] { } # user-added files keep their directories
        }
    }
}

function Install-PupueFiles {
    param([string]$Directory, [string]$Source, [string]$Scripts)
    Assert-PupueDirectory $Directory
    $receipt = Join-Path $Directory $PupueReceiptName
    $created = -not [IO.Directory]::Exists($Directory)
    $folders = @()
    $old = @{}
    if (Get-Item -LiteralPath $receipt -Force -ErrorAction SilentlyContinue) {
        $prior = Read-PupueInventory $Directory
        $created = $prior.CreatedDirectory
        $old = $prior.Files
        $folders = @($prior.Folders)
    }

    # An explicit in-place upgrade of a legacy ZIP can retire only files
    # tracked by that installation and still identical to its receipt.
    $retire = @()
    foreach ($name in $LegacyExeFiles) {
        $path = Join-Path $Directory $name
        if (-not (Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue)) { continue }
        if (-not $old.ContainsKey($name) -or -not (Test-PupueRegularFile $path) -or
            (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $old[$name]) {
            throw "Refusing to replace an untracked or modified legacy file: $path"
        }
        $retire += $name
    }

    # Check every collision before writing anything. Retain the user's copies of
    # optional documents, even if they happen to match the distributed files.
    $plan = @()
    foreach ($name in $PupuePayload) {
        $src = if ($name -in $PupueScripts) { Join-Path $Scripts $name } else { Join-Path $Source $name }
        if ($name.Contains('\')) { Assert-PupueDirectory ([IO.Path]::GetDirectoryName($src)) }
        if (-not (Test-PupueRegularFile $src)) {
            if ($name -in $PupueDocs) { continue }
            throw "Missing or unsafe installation source: $src"
        }
        $dst = Join-Path $Directory $name
        if ($name.Contains('\')) { Assert-PupueDirectory ([IO.Path]::GetDirectoryName($dst)) }
        $exists = $null -ne (Get-Item -LiteralPath $dst -Force -ErrorAction SilentlyContinue)
        if ($exists -and (-not $old.ContainsKey($name) -or -not (Test-PupueRegularFile $dst) -or
            (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash -ne $old[$name])) {
            if ($name -in $PupueDocs) {
                Write-Warning "Keeping existing document: $dst"
                continue
            }
            throw "Refusing to overwrite an untracked or modified file: $dst. Choose a new installation directory."
        }
        $plan += @{ Name = $name; Source = $src; Target = $dst; Replace = $exists; Slot = "file-$($plan.Count)" }
    }

    [IO.Directory]::CreateDirectory($Directory) | Out-Null
    Assert-PupueDirectory $Directory
    $hashes = [ordered]@{}
    # Stage beside the destination, then replace each file atomically. Keep a
    # rollback copy of owned files until the new inventory has been committed.
    $changes = @()
    $tmp = Join-Path $Directory ('.pupue-stage-' + [guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($tmp) | Out-Null
    $committed = $false
    $added = @()
    $next = Join-Path $tmp $PupueReceiptName
    try {
        foreach ($item in $plan) {
            $stage = Join-Path $tmp $item.Slot
            [IO.File]::Copy($item.Source, $stage)
            Unblock-File -LiteralPath $stage -ErrorAction SilentlyContinue
            $hashes[$item.Name] = (Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash
        }
        foreach ($folder in $SiluneDocFolders) {
            $prefix = $folder + '\'
            if (-not ($plan | Where-Object { $_.Name.StartsWith($prefix) })) { continue }
            $path = Join-Path $Directory $folder
            Assert-PupueDirectory $path
            if (-not [IO.Directory]::Exists($path)) {
                [void][IO.Directory]::CreateDirectory($path)
                $added += $folder
                if ($folder -notin $folders) { $folders += $folder }
            }
        }
        $doc = [ordered]@{ schema = 1; directory = $Directory; created_directory = $created; created_folders = $folders; files = $hashes }
        [IO.File]::WriteAllText($next, ($doc | ConvertTo-Json -Depth 3))
        foreach ($item in $plan) {
            $stage = Join-Path $tmp $item.Slot
            if ($item.Name.Contains('\')) { Assert-PupueDirectory ([IO.Path]::GetDirectoryName($item.Target)) }
            if ($item.Replace) {
                if (-not (Test-PupueRegularFile $item.Target) -or
                    (Get-FileHash -LiteralPath $item.Target -Algorithm SHA256).Hash -ne $old[$item.Name]) {
                    throw "File changed during installation: $($item.Target)"
                }
                [IO.File]::Replace($stage, $item.Target, ($stage + '.previous'))
            } else {
                [IO.File]::Move($stage, $item.Target)
            }
            $changes += $item
        }
        foreach ($name in $retire) {
            $path = Join-Path $Directory $name
            if (-not (Test-PupueRegularFile $path) -or
                (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $old[$name]) {
                throw "Legacy file changed during installation: $path"
            }
            [IO.File]::Move($path, (Join-Path $tmp ($name + '.previous')))
        }
        if ($old.Count) {
            [IO.File]::Replace($next, $receipt, ($next + '.previous'))
        } else {
            [IO.File]::Move($next, $receipt)
        }
        $committed = $true
    } catch {
        foreach ($name in $retire) {
            $path = Join-Path $Directory $name
            $backup = Join-Path $tmp ($name + '.previous')
            if ((Test-PupueRegularFile $backup) -and -not (Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue)) {
                [IO.File]::Move($backup, $path)
            }
        }
        foreach ($item in $changes) {
            $backup = (Join-Path $tmp $item.Slot) + '.previous'
            if ((Test-PupueRegularFile $item.Target) -and
                (Get-FileHash -LiteralPath $item.Target -Algorithm SHA256).Hash -eq $hashes[$item.Name]) {
                if ($item.Replace) {
                    [IO.File]::Replace($backup, $item.Target, (Join-Path $tmp $item.Slot))
                } else {
                    [IO.File]::Delete($item.Target)
                }
            }
        }
        throw
    } finally {
        # A failed rollback keeps its .previous copies for recovery.
        if (-not $committed -and $added.Count) { Remove-SiluneEmptyFolders $Directory $added }
        foreach ($name in (@($plan | ForEach-Object { $_.Slot }) + $retire + $PupueReceiptName)) {
            $stage = Join-Path $tmp $name
            [IO.File]::Delete($stage)
            if ($committed) { [IO.File]::Delete($stage + '.previous') }
        }
        if ([IO.Directory]::GetFileSystemEntries($tmp).Length) {
            Write-Warning "Some original files need manual recovery in $tmp"
        } else {
            [IO.Directory]::Delete($tmp, $false)
        }
    }
}

function Remove-PupueFiles {
    param([string]$Directory)
    $inventory = Read-PupueInventory $Directory
    # Keep every file recoverable until even the last rename succeeds. A
    # failure while preparing the plan must not change earlier files.
    $plan = @()
    foreach ($name in ($PupuePayload + $LegacyExeFiles)) {
        if (-not $inventory.Files.ContainsKey($name)) { continue }
        $path = Join-Path $Directory $name
        if ($name.Contains('\')) { Assert-PupueDirectory ([IO.Path]::GetDirectoryName($path)) }
        if (-not (Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue)) { continue }
        if (-not (Test-PupueRegularFile $path) -or
            (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $inventory.Files[$name]) {
            Write-Warning "Keeping modified or linked entry: $path"
            continue
        }
        $plan += @{ Path = $path; Hash = $inventory.Files[$name] }
    }
    $receipt = Join-Path $Directory $PupueReceiptName
    $plan += @{ Path = $receipt; Hash = (Get-FileHash -LiteralPath $receipt -Algorithm SHA256).Hash }
    $tmp = Join-Path $Directory ('.silune-remove-' + [guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($tmp)
    $moved = @()
    try {
        foreach ($item in $plan) {
            Assert-PupueDirectory ([IO.Path]::GetDirectoryName($item.Path))
            if ([IO.File]::GetAttributes($item.Path) -band [IO.FileAttributes]::ReadOnly) {
                throw "Cannot remove a read-only file: $($item.Path)"
            }
            $item.Stage = Join-Path $tmp "item-$($moved.Count)"
            [IO.File]::Move($item.Path, $item.Stage)
            $moved += $item
            if (-not (Test-PupueRegularFile $item.Stage) -or
                (Get-FileHash -LiteralPath $item.Stage -Algorithm SHA256).Hash -ne $item.Hash) {
                throw 'An installed file changed during removal. Please try again.'
            }
        }
    } catch {
        foreach ($item in $moved) {
            try { [IO.File]::Move($item.Stage, $item.Path) }
            catch { Write-Warning "Recover $($item.Path) from $($item.Stage)" }
        }
        if (-not [IO.Directory]::GetFileSystemEntries($tmp).Length) { [IO.Directory]::Delete($tmp, $false) }
        throw
    }
    foreach ($item in $moved) {
        try { [IO.File]::Delete($item.Stage) }
        catch { Write-Warning "A staged file could not be deleted: $($item.Stage)" }
    }
    if (-not [IO.Directory]::GetFileSystemEntries($tmp).Length) { [IO.Directory]::Delete($tmp, $false) }
    Remove-SiluneEmptyFolders $Directory $inventory.Folders
    if ($inventory.CreatedDirectory) {
        # Delete(false) checks emptiness a second time in the filesystem.
        if (-not [IO.Directory]::GetFileSystemEntries($Directory).Length) {
            try { [IO.Directory]::Delete($Directory, $false) }
            catch [IO.IOException] { Write-Warning "Keeping in-use directory: $Directory" }
        }
    }
}

function Remove-PupueProfileData {
    param([string]$LocalAppData)
    if (-not [IO.Path]::IsPathRooted($LocalAppData)) { throw 'Missing absolute LocalAppData directory.' }
    $data = Join-Path $LocalAppData 'Pupue'
    Assert-PupueDirectory $data
    # No directory-wide reset. The same directory can contain a developer's
    # signing material, firmware recovery files, exports and arbitrary data.
    foreach ($name in @('config.json', 'config.json.bak', 'config.json.last-good', '.config.json.profiles.json',
                         'pupue.log', 'pupue.log.1', 'pupue.log.2', 'flash.log', 'crash.log')) {
        $path = Join-Path $data $name
        if (Test-PupueRegularFile $path) { [IO.File]::Delete($path) }
    }
    foreach ($name in @('.config.json.history', '.config.json.bak.history')) {
        $folder = Join-Path $data $name
        if (-not [IO.Directory]::Exists($folder)) { continue }
        $dir = Get-Item -LiteralPath $folder -Force
        if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
        foreach ($entry in (Get-ChildItem -LiteralPath $folder -Force -File)) {
            if (($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                $entry.Name -cnotmatch '\A\d{8}T\d{12}Z-([0-9a-f]{64})\.json\z') { continue }
            if ((Get-FileHash -LiteralPath $entry.FullName -Algorithm SHA256).Hash -eq $Matches[1]) {
                [IO.File]::Delete($entry.FullName)
            }
        }
    }
}
