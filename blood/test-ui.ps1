#Requires -Version 7.2
param(
    [Parameter(Mandatory, ParameterSetName = 'Selected')][hashtable]$Expected,
    [Parameter(Mandatory, ParameterSetName = 'CI')][switch]$CI
)

$ErrorActionPreference = 'Stop'
if ($CI) {
    $Expected = @{
        raktar_app = 564
        raktar_ui_base = 122
        raktar_shell = if ($IsWindows) { 127 } else { 128 }
        raktar_ui_welcome = 74
        raktar_ui_sidebar = 112
        raktar_ui_requests = 120
        raktar_ui_operations = 106
        raktar_ui_settings = 906
        raktar_ui_timeline = 179
        raktar_ui_files = 88
        raktar_ui_access = 257
        raktar_ui_composer = 367
    }
    $declared = ($env:UI_PACKAGES -split '\s+' | Where-Object { $_ } | Sort-Object) -join ','
    $listed = ($Expected.Keys | Sort-Object) -join ','
    if ($declared -cne $listed) { throw "UI_PACKAGES mismatch: $declared vs $listed" }
}

function Test-DesktopBinary([string]$Root) {
    $program = if ($IsWindows) { 'raktar.exe' } else { 'raktar' }
    $binary = Join-Path $Root $program
    blood build raktar_app.main -o $binary
    if ($LASTEXITCODE -ne 0) { throw 'Desktop build failed' }
    $python = if ($IsWindows) { 'python' } else { 'python3' }
    # The Linux check also runs check-linux-elf.sh and linux-package-ldd.sh.
    & $python "$PSScriptRoot/raktar_crypto/bootstrap.py" --check-binary $binary
    if ($LASTEXITCODE -ne 0) { throw 'Desktop dependency check failed' }
    if ($IsWindows) {
        dumpbin /dependents $binary
        if ($LASTEXITCODE -ne 0) { throw 'Desktop dependency report failed' }
    }
}

function Test-UiPackage([string]$Name, [int]$Floor) {
    Write-Host "Testing $Name (expected >= $Floor)"
    blood test $Name --engine native --frozen 2>&1 | Tee-Object -Variable lines
    if ($LASTEXITCODE -ne 0) { throw "Native UI tests failed for $Name" }
    $summary = $lines | Where-Object { $_ -match '^ok ' } | Select-Object -Last 1
    if (!$summary -or $summary -notmatch '\bexecuted=(\d+)\b' -or [int]$Matches[1] -lt $Floor) {
        throw "Expected at least $Floor executed tests for $Name"
    }
    if ($Name -ceq 'raktar_app' -and
        $summary -notmatch '\bexecuted=(\d+) passed=\1 failed=0 skipped=0 refused=0\b') {
        throw 'Every desktop test must run and pass'
    }
}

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
$server = $env:RAKTAR_SERVER_BIN
$agent = $env:RAKTAR_ONBOARDING_PEER
try {
    if ('raktar_app' -cin $names) {
        $peer = if ($IsWindows) { 'raktar-server.exe' } else { 'raktar-server' }
        $env:RAKTAR_SERVER_BIN = Join-Path $root $peer
        blood build raktar_server.main -o $env:RAKTAR_SERVER_BIN
        if ($LASTEXITCODE -ne 0) { throw 'Could not build the desktop test server' }
        $fixture = if ($IsWindows) { 'raktar-fake-agent.exe' } else { 'raktar-fake-agent' }
        $env:RAKTAR_ONBOARDING_PEER = Join-Path $root $fixture
        blood build raktar_fake_agent.main -o $env:RAKTAR_ONBOARDING_PEER
        if ($LASTEXITCODE -ne 0) { throw 'Could not build the desktop test peer' }
    }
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
        if ('raktar_app' -cin $names) { Test-DesktopBinary $root }
        foreach ($name in $names) { Test-UiPackage $name $Expected[$name] }
    } finally {
        Pop-Location
    }
} finally {
    $env:BLOOD_DB = $db
    $env:BLOOD_CACHE_DIR = $cache
    $env:BLOOD_OBJ_CACHE = $objects
    $env:RAKTAR_SERVER_BIN = $server
    $env:RAKTAR_ONBOARDING_PEER = $agent
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ([IO.Path]::GetRelativePath($parent, $resolved) -cnotmatch '^raktar-ui-[a-f0-9]{32}$') {
        throw 'Unexpected UI workspace path'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
