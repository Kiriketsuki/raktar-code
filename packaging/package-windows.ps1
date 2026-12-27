[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)][string]$ProgramsDir,
    [Parameter(Mandatory)][string]$ThirdPartyLicenses,
    [Parameter(Mandatory)][string]$OutDir,
    [ValidateSet('1', '2')][string]$Slice = '1',
    [ValidateSet('candidate', 'release')][string]$Prefix = 'candidate',
    [string]$Tag,
    [ValidateNotNullOrEmpty()][string]$WorkDir,
    [switch]$CompileResource,
    [ValidateNotNullOrEmpty()][string]$RcPath,
    [ValidateNotNullOrEmpty()][string]$ResourceOut
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-PackageDirectoryArgument([string]$Path) {
    # A final backslash can escape the closing quote in Windows PowerShell.
    $root = [System.IO.Path]::GetPathRoot($Path)
    $trimmed = $Path.TrimEnd([char[]]'\/')
    if ($trimmed.Length -lt $root.Length) { return $root }
    return $trimmed
}

$assets = @{}
if ($PSBoundParameters.ContainsKey('Tag')) { $assets.Tag = $Tag }
& (Join-Path $PSScriptRoot 'check-assets.ps1') @assets
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$python = Get-Command python, python3 -CommandType Application -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $python) { throw 'The package command requires Python 3.11 or later.' }

$arguments = @(
    'windows', '--programs-dir', (Get-PackageDirectoryArgument $ProgramsDir),
    '--third-party-licenses', $ThirdPartyLicenses, '--out-dir', (Get-PackageDirectoryArgument $OutDir),
    '--slice', $Slice, '--prefix', $Prefix
)
if ($assets.ContainsKey('Tag')) { $arguments += @('--tag', $Tag) }
if ($WorkDir) { $arguments += @('--work-dir', (Get-PackageDirectoryArgument $WorkDir)) }
if ($CompileResource) { $arguments += '--compile-resource' }
if ($RcPath) { $arguments += @('--rc-path', $RcPath) }
if ($ResourceOut) { $arguments += @('--resource-out', $ResourceOut) }

& $python.Source -E -s -B (Join-Path $PSScriptRoot 'package_archive.py') @arguments
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
