#Requires -Version 7.2

param([scriptblock]$BeforeBuild = {})

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-ProofCommand {
    & $BeforeBuild
    & blood @args
    if ($LASTEXITCODE -ne 0) { throw "Blood failed with exit code $LASTEXITCODE" }
}

function Confirm-ProofResults($Report) {
    $expected = [ordered]@{
        sys = 6
        git = 4
        jsonrpc = 4
        mcp_stdio = 2
        mcp_http = 2
        md = 3
        diff = 4
        json = 4
        crypto = 3
        uuid = 1
        jwt = 3
        tls = 1
    }
    $expectedTests = ($expected.Values | Measure-Object -Sum).Sum
    $executed = $Report.executed
    Write-Host "target=$($Report.target) executed=$executed passed=$($Report.passed) failed=$($Report.failed) cached=$($Report.cached) expected_tests=$expectedTests"
    $passed = @()
    foreach ($test in $Report.choices) {
        $obs = $test.observation
        if ($test.cached -or !$obs -or $obs.engine -ne 'native' -or $obs.stop -ne 'Complete' -or $obs.ran -lt 1) {
            Write-Host "Incomplete test $($test.name)"
            if ($obs) { Write-Host $obs.detail $obs.stderr }
            continue
        }
        Write-Host "PASS $($test.name)"
        if ($obs.stderr -match 'post_exit_drain_ns=\d+') { Write-Host $Matches[0] }
        $passed += $test.name
    }
    if (!$Report.ok -or $Report.failed -or $Report.refused -or $Report.cached -or
        $executed -lt $expectedTests -or $passed.Count -ne $executed -or $Report.passed -ne $executed) {
        throw 'The native proof did not finish all required tests'
    }
    foreach ($package in $expected.Keys) {
        $count = @($passed -like "*.$($package)_*").Count
        Write-Host "$package executed=$count passed=$count failed=0"
        if ($count -lt $expected[$package]) { throw "Missing tests for $package" }
    }
}

function Remove-ProofDirectory([string]$Directory, [string]$TempRoot) {
    $item = Get-Item -LiteralPath $Directory
    if ($item.Parent.FullName -ne $TempRoot -or $item.Name -notmatch '^blood-host-[0-9a-f]{32}$' -or $item.LinkType) {
        throw 'Unexpected proof directory'
    }
    Remove-Item -LiteralPath $item.FullName -Recurse -Force
}

$base = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName.TrimEnd([IO.Path]::DirectorySeparatorChar)
$leaf = 'blood-host-' + [guid]::NewGuid().ToString('N')
$dir = (New-Item -Path (Join-Path $base $leaf) -ItemType Directory).FullName
$oldDirectory = $env:HOST_PROTO_DIR
$oldCache = $env:BLOOD_NO_VERDICT_CACHE
Push-Location $PSScriptRoot
try {
    $env:HOST_PROTO_DIR = $dir
    $env:BLOOD_NO_VERDICT_CACHE = '1'
    $binary = if ($IsWindows) { 'peer.exe' } else { 'peer' }
    $version = & blood --version
    if ($LASTEXITCODE -ne 0 -or $version -notmatch '^blood 0\.0\.23\b') { throw 'Expected Blood 0.0.23' }
    Write-Host $version
    Invoke-ProofCommand pkg fetch
    Invoke-ProofCommand check
    Invoke-ProofCommand lint --frozen
    Invoke-ProofCommand build peer.main -o (Join-Path $dir $binary) --frozen
    & $BeforeBuild
    $output = & blood test --engine native --frozen --show-output --json
    $code = $LASTEXITCODE
    if (!$output) { throw "No Blood result. Exit code $code" }
    Confirm-ProofResults ($output | ConvertFrom-Json)
    if ($code -ne 0) { throw "Blood test failed with exit code $code" }
} finally {
    Pop-Location
    $env:HOST_PROTO_DIR = $oldDirectory
    $env:BLOOD_NO_VERDICT_CACHE = $oldCache
    Remove-ProofDirectory $dir $base
}
