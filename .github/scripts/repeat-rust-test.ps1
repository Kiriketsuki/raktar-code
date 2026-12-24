param(
    [Parameter(Mandatory = $true)]
    [string]$Crate,

    [Parameter(Mandatory = $true)]
    [string]$TestTarget,

    [Parameter(Mandatory = $true)]
    [string]$RepeatCount
)

$ErrorActionPreference = 'Stop'

if ($Crate -notmatch '^[A-Za-z0-9_-]+$') {
    throw "Invalid crate name: $Crate"
}

$count = 0
if (-not [int]::TryParse($RepeatCount, [ref]$count) -or $count -lt 1) {
    throw "Invalid repeat count: $RepeatCount"
}

$targetName = $TestTarget
$filter = ''
$colonIndex = $TestTarget.IndexOf(':')
if ($colonIndex -ge 0) {
    $targetName = $TestTarget.Substring(0, $colonIndex)
    $filter = $TestTarget.Substring($colonIndex + 1)
    if ([string]::IsNullOrEmpty($filter) -or $filter -notmatch '^[A-Za-z0-9_:-]+$') {
        throw "Invalid test filter: $filter"
    }
}

if ($targetName -notmatch '^[A-Za-z0-9_-]+$') {
    throw "Invalid test target name: $targetName"
}

$cargoArgs = @('test', '--no-run', '-p', $Crate)
if ($targetName -eq 'lib') {
    $cargoArgs += '--lib'
} else {
    $cargoArgs += @('--test', $targetName)
}
$cargoArgs += '--message-format=json'

Write-Host "Building once: cargo $($cargoArgs -join ' ')"
$jsonLines = & cargo @cargoArgs
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

$executable = $null
foreach ($line in $jsonLines) {
    if ([string]::IsNullOrWhiteSpace($line)) {
        continue
    }
    try {
        $msg = $line | ConvertFrom-Json
    } catch {
        continue
    }
    if ($msg.reason -ne 'compiler-artifact') {
        continue
    }
    if (-not $msg.profile -or -not $msg.profile.test -or [string]::IsNullOrEmpty($msg.executable)) {
        continue
    }
    if ($targetName -eq 'lib') {
        if ($msg.target.kind -contains 'lib') {
            $executable = [string]$msg.executable
        }
    } elseif ($msg.target.name -eq $targetName) {
        $executable = [string]$msg.executable
    }
}

if ([string]::IsNullOrEmpty($executable) -or -not (Test-Path -LiteralPath $executable -PathType Leaf)) {
    throw "Test executable not found for crate $Crate target $targetName"
}

$runArgs = @()
if (-not [string]::IsNullOrEmpty($filter)) {
    $runArgs += $filter
}

$listArgs = $runArgs + @('--list')
$listLines = & $executable @listArgs
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}
$matched = @($listLines | Where-Object { $_ -match ': test$' }).Count
if ($matched -lt 1) {
    throw "No tests matched target $TestTarget in crate $Crate"
}
Write-Host "Matched $matched test(s) in $executable"

for ($i = 1; $i -le $count; $i++) {
    Write-Host "=== Run $i/$count ($Crate $TestTarget) ==="
    & $executable @runArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Run $i/$count failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
}

Write-Host "Passed $count/$count runs of $Crate $TestTarget"
