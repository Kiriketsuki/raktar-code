# Package mode: run the window check with the programs of an unpacked package.
$script:PackageProgramsDir = $env:APP_WINDOW_RUN_PROGRAMS_DIR
if ($script:PackageProgramsDir) {
    $AppProgramPath = Join-Path $script:PackageProgramsDir 'raktar.exe'
    $ServerProgramPath = Join-Path $script:PackageProgramsDir 'raktar-server.exe'
    $FakeAgentProgramPath = Join-Path $RepoRoot $FakeAgentReleaseRelativePath
    $WindowPictureCheckPath = Join-Path $RepoRoot $WindowPictureCheckReleaseRelativePath
    $ConsoleWindowWatchPath = Join-Path $RepoRoot $ConsoleWindowWatchReleaseRelativePath
} else {
    $AppProgramPath = Join-Path $RepoRoot $AppRelativePath
    $ServerProgramPath = Join-Path $RepoRoot $ServerRelativePath
    $FakeAgentProgramPath = Join-Path $RepoRoot $FakeAgentRelativePath
    $WindowPictureCheckPath = Join-Path $RepoRoot $WindowPictureCheckRelativePath
    $ConsoleWindowWatchPath = Join-Path $RepoRoot $ConsoleWindowWatchRelativePath
}
