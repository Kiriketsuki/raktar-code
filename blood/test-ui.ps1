#Requires -Version 7.2
param(
    [Parameter(Mandatory)][hashtable]$Expected
)

$ErrorActionPreference = 'Stop'
if (!$Expected.Count) { throw 'Provide at least one UI package and test count' }
$names = @($Expected.Keys | Sort-Object)
foreach ($name in $names) {
    if ($name -cnotmatch '^raktar_[a-z_0-9]+$' -or [int]$Expected[$name] -le 0) {
        throw 'Each UI package needs a positive test count'
    }
}

$parent = [IO.Path]::GetTempPath()
$root = (New-Item -ItemType Directory -Path (Join-Path $parent "raktar-ui-$([guid]::NewGuid().ToString('N'))")).FullName
$db = $env:BLOOD_DB
$cache = $env:BLOOD_CACHE_DIR
$objects = $env:BLOOD_OBJ_CACHE
try {
    $stage = Join-Path $root 'workspace'
    & "$PSScriptRoot/prepare-ui.ps1" -Destination $stage -Packages $names
    $env:BLOOD_DB = Join-Path $root 'db'
    $env:BLOOD_CACHE_DIR = Join-Path $root 'cache'
    $env:BLOOD_OBJ_CACHE = Join-Path $root 'objects'
    Push-Location -LiteralPath $stage
    try {
        blood pkg fetch
        if ($LASTEXITCODE -ne 0) { throw 'Staged dependency verification failed' }
        blood check
        if ($LASTEXITCODE -ne 0) { throw 'Staged workspace check failed' }
        foreach ($name in $names) {
            Write-Host "Testing $name (expected >= $($Expected[$name]))"
            blood test $name --engine native --frozen 2>&1 | Tee-Object -Variable lines
            if ($LASTEXITCODE -ne 0) { throw "Native UI tests failed for $name" }
            $summary = $lines | Where-Object { $_ -match '^ok ' } | Select-Object -Last 1
            if ($summary -notmatch '\bexecuted=(\d+)\b' -or [int]$Matches[1] -lt [int]$Expected[$name]) {
                throw "Expected at least $($Expected[$name]) executed tests for $name"
            }
        }
    } finally {
        Pop-Location
    }
} finally {
    $env:BLOOD_DB = $db
    $env:BLOOD_CACHE_DIR = $cache
    $env:BLOOD_OBJ_CACHE = $objects
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ([IO.Path]::GetRelativePath($parent, $resolved) -cnotmatch '^raktar-ui-[a-f0-9]{32}$') {
        throw 'Unexpected UI workspace path'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
