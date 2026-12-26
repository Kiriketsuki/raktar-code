[CmdletBinding(PositionalBinding = $false)]
param([string]$Tag)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$python = Get-Command python, python3 -CommandType Application -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $python) {
    throw 'The packaging checks require Python 3.11 or later.'
}

$arguments = @()
if ($PSBoundParameters.ContainsKey('Tag')) {
    # Windows PowerShell can drop embedded quotes when it starts a native process.
    if ($Tag -cnotmatch '\Av[0-9a-zA-Z.-]+\z') {
        throw 'Use a release tag in the form v<VERSION>.'
    }
    $arguments = @('--tag', $Tag)
}
& $python.Source -I -B (Join-Path $PSScriptRoot 'check_assets.py') @arguments
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
