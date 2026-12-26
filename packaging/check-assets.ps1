[CmdletBinding(PositionalBinding = $false)]
param([string]$Tag)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot

function Read-PackageVersion([string]$Path) {
    # Read bytes so a byte order mark or a second line cannot disappear.
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Path))
    $number = '(0|[1-9][0-9]*)'
    $identifier = "($number|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)"
    $pattern = "\A$number\.$number\.$number(-$identifier(\.$identifier)*)?\n\z"
    if ($text -cnotmatch $pattern) {
        throw 'VERSION must contain one SemVer value with an optional prerelease and one final LF.'
    }
    return $text.TrimEnd([char]10)
}

function Assert-WorkspaceVersion([string]$Path, [string]$Version) {
    if (-not (Test-Path -LiteralPath $Path)) { return }
    $inPackage = $false
    $found = $false
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        if ($line -cmatch '^\s*\[') {
            $inPackage = $line -cmatch '^\s*\[workspace\.package\]\s*(#.*)?$'
        } elseif ($inPackage -and $line -cmatch '^\s*version\s*=') {
            if ($found -or $line -cnotmatch '^\s*version\s*=\s*(["''])([^"'']+)\1\s*(#.*)?$') {
                throw 'Expected one quoted workspace version in Cargo.toml.'
            }
            if (-not $Version.Equals($Matches[2])) {
                throw "The workspace version in Cargo.toml must match VERSION ($Version)."
            }
            $found = $true
        }
    }
    if (-not $found) { throw 'Missing version under [workspace.package] in Cargo.toml.' }
}

function Assert-Assets {
    $shared = 'windows/raktar.ico', 'linux/raktar-code.png', 'linux/raktar-code.desktop'
    $originals = Join-Path $root 'crates/raktar-app'
    foreach ($file in $shared + @('windows/raktar.rc', 'windows/make-icon.ps1')) {
        $path = Join-Path $PSScriptRoot $file
        if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or (Get-Item -LiteralPath $path).Length -eq 0) {
            throw "Missing or empty file packaging/$file."
        }
    }
    if (Test-Path -LiteralPath $originals) {
        foreach ($file in $shared) {
            $actual = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot $file))
            $expected = [IO.File]::ReadAllBytes((Join-Path $originals $file))
            if (-not [Linq.Enumerable]::SequenceEqual($actual, $expected)) {
                throw "File packaging/$file differs from crates/raktar-app/$file."
            }
        }
    }
}

function Assert-DesktopEntry([string]$Path) {
    $required = @(
        'Type=Application'
        'Version=1.5'
        'Name=Raktar Code'
        'Comment=Native control plane for coding agents'
        'Exec=raktar'
        'Icon=raktar-code'
        'Terminal=false'
        'Categories=Development;IDE;'
        'StartupWMClass=raktar-code'
    )
    $entries = @{}
    $inEntry = $false
    $found = $false
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        if ($line.StartsWith('[')) {
            $inEntry = $line.Equals('[Desktop Entry]')
            if ($inEntry -and $found) { throw 'Duplicate [Desktop Entry] group in raktar-code.desktop.' }
            if ($inEntry) { $found = $true }
        } elseif ($inEntry -and $line -cmatch '^([^#=]+)=') {
            $key = $Matches[1].Trim()
            if ($entries.ContainsKey($key)) { throw "Duplicate key $key in raktar-code.desktop." }
            $entries[$key] = $line
        }
    }
    if (-not $found) { throw 'Missing [Desktop Entry] group in raktar-code.desktop.' }
    foreach ($entry in $required) {
        $key = $entry.Split('=')[0]
        if (-not $entry.Equals($entries[$key])) { throw "Expected $entry in raktar-code.desktop." }
    }
}

function Assert-WindowsResource([string]$Path) {
    $parts = 'RAKTAR_VERSION_MAJOR,RAKTAR_VERSION_MINOR,RAKTAR_VERSION_PATCH,RAKTAR_VERSION_BUILD'
    $required = @(
        '1 ICON "raktar.ico"'
        '1 VERSIONINFO'
        "FILEVERSION $parts"
        "PRODUCTVERSION $parts"
        'VALUE "FileVersion", RAKTAR_VERSION_TEXT'
        'VALUE "OriginalFilename", "raktar.exe"'
        'VALUE "ProductName", "Raktar Code"'
        'VALUE "ProductVersion", RAKTAR_VERSION_TEXT'
    )
    $lines = [IO.File]::ReadAllLines($Path) | ForEach-Object { $_.Trim() }
    foreach ($statement in $required) {
        if ($lines -cnotcontains $statement) { throw "Expected $statement in raktar.rc." }
    }
}

$version = Read-PackageVersion (Join-Path $root 'VERSION')
Assert-WorkspaceVersion (Join-Path $root 'Cargo.toml') $version
if ($PSBoundParameters.ContainsKey('Tag') -and -not $Tag.Equals("v$version")) {
    throw "The release tag must equal v$version."
}
Assert-Assets
Assert-DesktopEntry (Join-Path $PSScriptRoot 'linux/raktar-code.desktop')
Assert-WindowsResource (Join-Path $PSScriptRoot 'windows/raktar.rc')
Write-Output "Packaging assets match version $version."
