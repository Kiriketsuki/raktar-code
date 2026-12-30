#Requires -Version 7.2
param(
    [Parameter(Mandatory)][string]$Destination,
    [string[]]$Packages = @()
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# Native declarations in Blood 0.0.23 need trusted workspace members on stock Clang.
$REVISION = 'f3fc22cb0beab5bef698feaf274a7d472deb61af'
$DIGEST = 'CBBE078B9B1B7C8CBCACFBBCF1DC6728EE8F1DF95D22E5FC0FD6A31898F1C53A'
$HOST_PACKAGES = @(
    'abi', 'image', 'verify', 'ui', 'ui.app', 'ui.authority', 'ui.desktop',
    'ui.doc', 'ui.handoff', 'ui.inbox', 'ui.render_plan', 'ui.tokens'
)
$UTF8_NO_BOM = [Text.UTF8Encoding]::new($false)

# Hash both paths and contents so renames and extra files fail the check.
function Get-UiDigest([string]$Root) {
    $pkgRoot = Join-Path $Root 'pkg'
    [string[]]$paths = foreach ($file in [IO.Directory]::EnumerateFiles($pkgRoot, '*', [IO.SearchOption]::AllDirectories)) {
        [IO.Path]::GetRelativePath($Root, $file).Replace('\', '/')
    }
    [Array]::Sort($paths, [StringComparer]::Ordinal)
    $entries = foreach ($path in $paths) {
        $bytes = [IO.File]::ReadAllBytes("$Root/$path")
        $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
        "$hash  $path"
    }
    $data = $UTF8_NO_BOM.GetBytes(($entries -join "`n"))
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($data))
}

function Convert-UiDependencies([string]$Manifest) {
    [regex]::Replace($Manifest, '\bDep\s*\{[^{}]*\}', {
        param($match)
        $dep = $match.Value
        if ($dep -notmatch '\bname:\s*"([^"]+)"' -or $Matches[1] -cnotin $HOST_PACKAGES) { return $dep }
        # Blood permits callback grants only on external dependencies.
        $dep = $dep -replace ',?\s*source:\s*\.Blood\b', ''
        $dep -replace ',?\s*allow_callbacks:\s*\["blood_ui_live_relayout_cb"\]', ''
    })
}

function Get-SelectedMembers([string[]]$AllMembers, [string[]]$Requested) {
    if (!$Requested.Count) { return $AllMembers }
    $memberSet = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($name in $AllMembers) { [void]$memberSet.Add($name) }
    $needed = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $queue = [Collections.Generic.Queue[string]]::new()
    foreach ($name in $Requested) {
        if (!$memberSet.Contains($name)) { throw "Unknown workspace member $name" }
        if ($needed.Add($name)) { $queue.Enqueue($name) }
    }
    while ($queue.Count -gt 0) {
        $current = $queue.Dequeue()
        $manifest = [IO.File]::ReadAllText((Join-Path $PSScriptRoot "$current/package.blood"))
        foreach ($depMatch in [regex]::Matches($manifest, '\bDep\s*\{[^{}]*\}')) {
            if ($depMatch.Value -match '\bsource:\s*\.Blood\b') { continue }
            if ($depMatch.Value -match '\bname:\s*"([^"]+)"') {
                $depName = $Matches[1]
                if ($memberSet.Contains($depName) -and $needed.Add($depName)) {
                    $queue.Enqueue($depName)
                }
            }
        }
    }
    return @($AllMembers | Where-Object { $needed.Contains($_) })
}

function Get-RequiredExternalDeps([string[]]$SelectedMembers, [string]$LockText) {
    $lockDeps = @{}
    foreach ($entry in [regex]::Matches($LockText, 'LockedDep\s*\{[^{}]*\}')) {
        if ($entry.Value -notmatch '\bname:\s*"([^"]+)"') { continue }
        $depName = $Matches[1]
        $children = @()
        if ($entry.Value -match '\bdeps:\s*\[([^\]]*)\]') {
            $children = @([regex]::Matches($Matches[1], '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
        }
        $lockDeps[$depName] = $children
    }
    $needed = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $queue = [Collections.Generic.Queue[string]]::new()
    foreach ($member in $SelectedMembers) {
        $manifest = [IO.File]::ReadAllText((Join-Path $PSScriptRoot "$member/package.blood"))
        foreach ($depMatch in [regex]::Matches($manifest, '\bDep\s*\{[^{}]*\}')) {
            if ($depMatch.Value -match '\bsource:\s*\.Blood\b' -and $depMatch.Value -match '\bname:\s*"([^"]+)"') {
                $ext = $Matches[1]
                if ($ext -cnotin $HOST_PACKAGES -and $needed.Add($ext)) { $queue.Enqueue($ext) }
            }
        }
    }
    foreach ($hostPkg in $HOST_PACKAGES) {
        foreach ($ext in $lockDeps[$hostPkg]) {
            if ($ext -cnotin $HOST_PACKAGES -and $needed.Add($ext)) { $queue.Enqueue($ext) }
        }
    }
    while ($queue.Count -gt 0) {
        $current = $queue.Dequeue()
        foreach ($ext in $lockDeps[$current]) {
            if ($ext -cnotin $HOST_PACKAGES -and $needed.Add($ext)) { $queue.Enqueue($ext) }
        }
    }
    return $needed
}

function Copy-DirectoryFast([string]$Source, [string]$Target) {
    [void][IO.Directory]::CreateDirectory($Target)
    foreach ($file in [IO.Directory]::EnumerateFiles($Source)) {
        [IO.File]::Copy($file, (Join-Path $Target ([IO.Path]::GetFileName($file))), $true)
    }
    foreach ($dir in [IO.Directory]::EnumerateDirectories($Source)) {
        Copy-DirectoryFast $dir (Join-Path $Target ([IO.Path]::GetFileName($dir)))
    }
}

$lock = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'package.lock'))
$versions = [regex]::Matches($lock, '\bcommit:\s*"([^"]+)"')
if (!$versions.Count -or ($versions | Where-Object { $_.Groups[1].Value -cne $REVISION })) {
    throw 'Expected the pinned Blood 0.0.23 release commit in package.lock'
}
if (!$env:BLOOD_PKG_CACHE) { throw 'Set BLOOD_PKG_CACHE before blood pkg fetch' }
$repos = @(Get-ChildItem -LiteralPath "$env:BLOOD_PKG_CACHE/git" -Directory -Filter '*.git')
if ($repos.Count -ne 1) { throw 'Expected one Blood repository after blood pkg fetch' }

$root = (New-Item -ItemType Directory -Path $Destination).FullName
$archive = Join-Path $root 'host.tar'
git -c core.autocrlf=false -c core.eol=lf -C $repos[0].FullName archive --format=tar --output=$archive $REVISION -- pkg/abi pkg/image pkg/ui pkg/verify
if ($LASTEXITCODE -ne 0) { throw 'Could not export the pinned Blood sources' }
tar -xf $archive -C $root
if ($LASTEXITCODE -ne 0) { throw 'Could not extract the pinned Blood sources' }
Remove-Item -LiteralPath $archive
if ((Get-UiDigest $root) -cne $DIGEST) { throw 'The pinned UI source digest does not match' }

$workspace = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'workspace.blood'))
if ($workspace -notmatch '\bmembers:\s*\[([^\]]*)\]') { throw 'Missing workspace members' }
$membersBlock = $Matches[1]
$allMembers = @([regex]::Matches($membersBlock, '"([a-z_][a-z_0-9]*)"') | ForEach-Object { $_.Groups[1].Value })
$selectedMembers = Get-SelectedMembers $allMembers $Packages
$requiredExternal = if ($Packages.Count) { Get-RequiredExternalDeps $selectedMembers $lock } else { $null }

foreach ($name in $selectedMembers) {
    $targetDir = Join-Path $root $name
    Copy-DirectoryFast (Join-Path $PSScriptRoot $name) $targetDir
    $manifestPath = Join-Path $targetDir 'package.blood'
    $original = [IO.File]::ReadAllText($manifestPath)
    $local = Convert-UiDependencies $original
    if ($local -cne $original) { [IO.File]::WriteAllText($manifestPath, $local, $UTF8_NO_BOM) }
}

$stagedMembers = @($selectedMembers | ForEach-Object { '"' + $_ + '"' }) +
    @($HOST_PACKAGES | ForEach-Object { '"pkg/' + $_.Replace('.', '/') + '"' })
$stagedWorkspace = $workspace.Replace($membersBlock, ($stagedMembers -join ', '))
if ($requiredExternal) {
    $stagedWorkspace = [regex]::Replace($stagedWorkspace, '\s*Grant\s*\{[^{}]*\}', {
        param($match)
        if ($match.Value -match '\bvia:\s*\[([^\]]*)\]') {
            $via = @([regex]::Matches($Matches[1], '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
            if (($via | Where-Object { !$requiredExternal.Contains($_) }).Count -gt 0) { return '' }
        }
        $match.Value
    })
}
[IO.File]::WriteAllText((Join-Path $root 'workspace.blood'), $stagedWorkspace, $UTF8_NO_BOM)

$external = [regex]::Replace($lock, '\s*LockedDep\s*\{[^{}]*\}', {
    param($match)
    if ($match.Value -match '\bname:\s*"([^"]+)"') {
        $depName = $Matches[1]
        if ($depName -cin $HOST_PACKAGES) { return '' }
        if ($requiredExternal -and !$requiredExternal.Contains($depName)) { return '' }
    }
    $match.Value
})
[IO.File]::WriteAllText((Join-Path $root 'package.lock'), $external, $UTF8_NO_BOM)
Write-Host "Prepared the native UI workspace ($($selectedMembers.Count) local packages) from Blood $REVISION"
