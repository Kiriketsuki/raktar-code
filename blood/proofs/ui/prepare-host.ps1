param(
    [Parameter(Mandatory)][string]$Destination
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# External package rules reject the native library declarations in this release.
# Build the same sources as workspace members and keep the compiler checks intact.
$commit = 'f3fc22cb0beab5bef698feaf274a7d472deb61af'
$versions = Select-String -LiteralPath "$PSScriptRoot/package.lock" -Pattern '^\s*commit: "([^"]+)"'
if (!$versions -or ($versions | Where-Object { $_.Matches[0].Groups[1].Value -ne $commit })) {
    throw 'Expected all packages at the Blood 0.0.23 release commit'
}
if (!$env:BLOOD_PKG_CACHE) { throw 'Set BLOOD_PKG_CACHE to an isolated package cache' }
$repos = @(Get-ChildItem -LiteralPath "$env:BLOOD_PKG_CACHE/git" -Directory -Filter '*.git')
if ($repos.Count -ne 1) { throw 'Expected one Blood repository after blood pkg fetch' }

$root = New-Item -ItemType Directory -Path $Destination
$archive = Join-Path $root.FullName 'host.tar'
git -C $repos[0].FullName archive --format=tar --output=$archive $commit -- pkg/abi pkg/image pkg/ui pkg/verify
tar -xf $archive -C $root.FullName
Copy-Item -LiteralPath "$PSScriptRoot/proof" -Destination $root.FullName -Recurse

# Blood accepts callback grants only on fetched dependencies.
$package = Join-Path $root.FullName 'proof/package.blood'
$manifest = (Get-Content -LiteralPath $package -Raw).Replace(', source: .Blood', '')
$manifest = $manifest.Replace(', allow_callbacks: ["blood_ui_live_relayout_cb"]', '')
Set-Content -LiteralPath $package -Value $manifest -NoNewline -Encoding utf8

@'
Workspace {
    members: [
        "proof", "pkg/verify", "pkg/image", "pkg/abi", "pkg/ui",
        "pkg/ui/app", "pkg/ui/authority", "pkg/ui/desktop", "pkg/ui/doc",
        "pkg/ui/handoff", "pkg/ui/inbox", "pkg/ui/render_plan", "pkg/ui/tokens",
    ]
    toolchain: "0.0.23"
}
'@ | Set-Content -LiteralPath "$($root.FullName)/workspace.blood" -Encoding utf8
Write-Host "Prepared the native UI workspace from Blood $commit"
