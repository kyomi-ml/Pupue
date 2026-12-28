# Both channels start from the same explicit set of documents and media.
. (Join-Path $PSScriptRoot 'install_files.ps1')
. (Join-Path $PSScriptRoot 'windows_version.ps1')
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Get-SilunePackageFiles {
    param([string]$Root, [string]$Dist, [switch]$QA, [switch]$Zip)
    $files = @{}
    foreach ($name in $PupueDocs) {
        $files.Add($name.Replace('\', '/'), (Join-Path $Root $name))
    }
    $binaries = if ($QA) { $SiluneExeFiles } else { $PupueBinaries }
    foreach ($name in $binaries) { $files.Add($name, (Join-Path $Dist $name)) }
    if (!$QA) {
        foreach ($name in $SiluneInstallerFiles) {
            $src = Join-Path $Root "scripts/$name"
            $files.Add("scripts/$name", $src)
            if ($Zip) { $files.Add($name, $src) }
        }
    }
    foreach ($name in $files.Keys) {
        if ($name -cnotmatch '^[a-zA-Z0-9._-]+(/[a-zA-Z0-9._-]+)*$' -or $name.Contains('..')) {
            throw "Unsafe package entry: $name"
        }
        Assert-PupueDirectory ([IO.Path]::GetDirectoryName($files[$name]))
        if (!(Test-PupueRegularFile $files[$name])) { throw "Required package file missing or linked: $name" }
    }
    return $files
}

# Read MSI tables without executing the installer or any custom actions.
function Assert-SiluneMsiPayload {
    param([string]$File, [hashtable]$Files, [string]$Version, [switch]$QA)
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $database = $installer.OpenDatabase($File, 0)
    try {
        $view = $database.OpenView('SELECT `Property`, `Value` FROM `Property`')
        $view.Execute()
        $props = @{}
        while ($null -ne ($row = $view.Fetch())) { $props[$row.StringData(1)] = $row.StringData(2) }
        $view.Close()
        $expectedName = if ($QA) { 'Silune QA' } else { 'Silune' }
        if ($props.ProductName -cne $expectedName -or $props.ProductVersion -cne (Get-SiluneWindowsVersion $Version) -or
            $props.UpgradeCode -cne '{B97E52BE-1CD1-4628-B15D-E2CC99918075}') { throw 'Incorrect MSI product metadata.' }
        if ($QA) {
            $view = $database.OpenView("SELECT ``Text`` FROM ``Control`` WHERE ``Dialog_`` = 'WelcomeDlg' AND ``Control`` = 'Description'")
            $view.Execute()
            $row = $view.Fetch()
            if (!$row -or $row.StringData(1) -notlike '*replaces the installed version*') { throw 'Missing QA upgrade warning.' }
            $view.Close()
        }
        # A file in the wrong directory breaks a local link even when its
        # basename and length match. Resolve Windows Installer target names.
        $directories = @{}
        $view = $database.OpenView('SELECT `Directory`, `Directory_Parent`, `DefaultDir` FROM `Directory`')
        $view.Execute()
        while ($null -ne ($row = $view.Fetch())) {
            $leaf = (($row.StringData(3) -split ':')[0] -split '\|')[-1]
            $directories[$row.StringData(1)] = @{ Parent = $row.StringData(2); Name = $leaf }
        }
        $view.Close()
        $components = @{}
        $view = $database.OpenView('SELECT `Component`, `Directory_` FROM `Component`')
        $view.Execute()
        while ($null -ne ($row = $view.Fetch())) { $components[$row.StringData(1)] = $row.StringData(2) }
        $view.Close()
        $view = $database.OpenView('SELECT `FileName`, `FileSize`, `Component_` FROM `File`')
        $view.Execute()
        $seen = @{}
        while ($null -ne ($row = $view.Fetch())) {
            $name = ($row.StringData(1) -split '\|')[-1]
            $folder = $components[$row.StringData(3)]
            $depth = 0
            while ($folder -ne 'INSTALLFOLDER') {
                if (-not $folder -or -not $directories.ContainsKey($folder) -or $depth++ -ge $directories.Count) {
                    throw "Unexpected MSI directory for $name"
                }
                $entry = $directories[$folder]
                if ($entry.Name -ne '.') { $name = "$($entry.Name)/$name" }
                $folder = $entry.Parent
            }
            if ($seen.ContainsKey($name) -or -not $Files.ContainsKey($name) -or
                ([IO.FileInfo]$Files[$name]).Length -ne $row.IntegerData(2)) { throw "Unexpected MSI payload: $name" }
            $seen[$name] = $true
        }
        $view.Close()
        if ($seen.Count -ne $Files.Count) { throw "MSI payload is incomplete ($($seen.Count) of $($Files.Count))." }
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
    }
}

# Write only the named files. Never enumerate a release folder, the current
# user's data directory, or arbitrary new files added under docs or assets.
function Write-SilunePackageZip([string]$Path, [hashtable]$Files) {
    $expected = @{}
    $zip = [IO.Compression.ZipFile]::Open($Path, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in ($Files.Keys | Sort-Object)) {
            $expected[$name] = (Get-FileHash -LiteralPath $Files[$name] -Algorithm SHA256).Hash
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $Files[$name], $name, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $zip.Dispose() }

    $zip = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName
            if (-not $expected.ContainsKey($name)) { throw "Unexpected ZIP entry: $name" }
            $stream = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne $expected[$name]) { throw "ZIP content mismatch: $name" }
            $expected.Remove($name)
        }
        if ($expected.Count) { throw "Missing ZIP entries: $($expected.Keys -join ', ')" }
    } finally { $zip.Dispose() }
}
