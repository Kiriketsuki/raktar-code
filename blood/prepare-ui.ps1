#Requires -Version 7.2
param(
    [Parameter(Mandatory)][string]$Destination
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# Native declarations in Blood 0.0.23 need trusted workspace members on stock Clang.
$revision = 'f3fc22cb0beab5bef698feaf274a7d472deb61af'
$digest = 'CBBE078B9B1B7C8CBCACFBBCF1DC6728EE8F1DF95D22E5FC0FD6A31898F1C53A'
$packages = @(
    'abi', 'image', 'verify', 'ui', 'ui.app', 'ui.authority', 'ui.desktop',
    'ui.doc', 'ui.handoff', 'ui.inbox', 'ui.render_plan', 'ui.tokens'
)

# Hash both paths and contents so that renames and additional files also fail the check.
function Get-UiDigest([string]$Root) {
    [string[]]$paths = Get-ChildItem -LiteralPath "$Root/pkg" -File -Recurse -Force |
        ForEach-Object { [IO.Path]::GetRelativePath($Root, $_.FullName).Replace('\', '/') }
    [Array]::Sort($paths, [StringComparer]::Ordinal)
    $entries = foreach ($path in $paths) {
        $bytes = [IO.File]::ReadAllBytes("$Root/$path")
        $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
        "$hash  $path"
    }
    $data = [Text.Encoding]::UTF8.GetBytes(($entries -join "`n"))
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($data))
}

function Convert-UiDependencies([string]$Manifest) {
    [regex]::Replace($Manifest, '\bDep\s*\{[^{}]*\}', {
        param($match)
        $dep = $match.Value
        if ($dep -notmatch '\bname:\s*"([^"]+)"' -or $Matches[1] -cnotin $packages) { return $dep }
        # Blood permits callback grants only on external dependencies.
        $dep = $dep -replace ',?\s*source:\s*\.Blood\b', ''
        $dep -replace ',?\s*allow_callbacks:\s*\["blood_ui_live_relayout_cb"\]', ''
    })
}

$lock = Get-Content -LiteralPath "$PSScriptRoot/package.lock" -Raw
$versions = [regex]::Matches($lock, '\bcommit:\s*"([^"]+)"')
if (!$versions.Count -or ($versions | Where-Object { $_.Groups[1].Value -cne $revision })) {
    throw 'Expected the pinned Blood 0.0.23 release commit in package.lock'
}
if (!$env:BLOOD_PKG_CACHE) { throw 'Set BLOOD_PKG_CACHE before blood pkg fetch' }
$repos = @(Get-ChildItem -LiteralPath "$env:BLOOD_PKG_CACHE/git" -Directory -Filter '*.git')
if ($repos.Count -ne 1) { throw 'Expected one Blood repository after blood pkg fetch' }
$root = (New-Item -ItemType Directory -Path $Destination).FullName
$archive = Join-Path $root 'host.tar'
git -c core.autocrlf=false -c core.eol=lf -C $repos[0].FullName archive --format=tar --output=$archive $revision -- pkg/abi pkg/image pkg/ui pkg/verify
if ($LASTEXITCODE -ne 0) { throw 'Could not export the pinned Blood sources' }
tar -xf $archive -C $root
if ($LASTEXITCODE -ne 0) { throw 'Could not extract the pinned Blood sources' }
Remove-Item -LiteralPath $archive
if ((Get-UiDigest $root) -cne $digest) { throw 'The pinned UI source digest does not match' }

$workspace = Get-Content -LiteralPath "$PSScriptRoot/workspace.blood" -Raw
if ($workspace -notmatch '\bmembers:\s*\[([^\]]*)\]') { throw 'Missing workspace members' }
$members = $Matches[1]
foreach ($member in [regex]::Matches($members, '"([a-z_][a-z_0-9]*)"')) {
    $name = $member.Groups[1].Value
    Copy-Item -LiteralPath "$PSScriptRoot/$name" -Recurse -Destination $root
    $path = Join-Path $root "$name/package.blood"
    $original = Get-Content -LiteralPath $path -Raw
    $local = Convert-UiDependencies $original
    if ($local -cne $original) { Set-Content -LiteralPath $path -Value $local -NoNewline -Encoding utf8 }
}

$paths = $packages | ForEach-Object { '"pkg/' + $_.Replace('.', '/') + '"' }
$staged = $workspace.Replace($members, $members.TrimEnd().TrimEnd(',') + ', ' + ($paths -join ', '))
Set-Content -LiteralPath "$root/workspace.blood" -Value $staged -NoNewline -Encoding utf8
$external = [regex]::Replace($lock, '\s*LockedDep\s*\{[^{}]*\}', {
    param($match)
    if ($match.Value -match '\bname:\s*"([^"]+)"' -and $Matches[1] -cin $packages) { return '' }
    $match.Value
})
Set-Content -LiteralPath "$root/package.lock" -Value $external -NoNewline -Encoding utf8
Write-Host "Prepared the native UI workspace from Blood $revision"
