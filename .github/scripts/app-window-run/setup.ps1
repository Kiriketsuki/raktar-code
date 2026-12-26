$ExpectedTitle = 'Raktar Code'
$WindowWaitSeconds = 60
$SettleSeconds = 5
$CloseWaitSeconds = 15
$PollMilliseconds = 250
$ClosePollMilliseconds = 200
$KillWaitMilliseconds = 5000
# GPUI splits the Windows invisible window border symmetrically, so the Win32 client origin can differ by 4 pixels on the vertical axis. Allow 8 pixels on each axis.
$PlacementOriginToleranceLogicalPixels = 8
$ServerName = 'raktar-server.exe'
$AppRelativePath = 'target\debug\raktar.exe'
$ServerRelativePath = 'target\debug\raktar-server.exe'
$FakeAgentRelativePath = 'target\debug\raktar-fake-agent.exe'
$FakeAgentReleaseRelativePath = 'target\release\raktar-fake-agent.exe'
$WindowPictureCheckRelativePath = 'target\debug\examples\window_picture_check.exe'
$WindowPictureCheckReleaseRelativePath = 'target\release\examples\window_picture_check.exe'
$ConsoleWindowWatchRelativePath = 'target\debug\examples\console_window_watch.exe'
$ConsoleWindowWatchReleaseRelativePath = 'target\release\examples\console_window_watch.exe'
$QuietWaitSeconds = 305
$QuietWaitSampleSeconds = 5
$QuietWaitStableSeconds = 10
$SecretPattern = '[0-9a-fA-F]{64}'
$RestorePlacement = @{ X = 60; Y = 40; Width = 800; Height = 600; Maximized = $false }
$OffDisplayPlacement = @{ X = 5000; Y = 5000; Width = 800; Height = 600; Maximized = $false }
$NarrowPlacement = @{ X = 60; Y = 40; Width = 700; Height = 600; Maximized = $false }
$ProvidersPlacement = @{ X = 0; Y = 0; Width = 1000; Height = 740; Maximized = $false }
$ProvidersNarrowPlacement = @{ X = 0; Y = 0; Width = 700; Height = 740; Maximized = $false }
$WelcomeGateReadyExtraSeconds = 10
$KeyPressSettleMilliseconds = 1000
$DraftTypeSettleMilliseconds = 500
$DraftThreeLinesKeys = 'Line one{ENTER}Line two{ENTER}Line three'
$TopBarHeightLogical = 36.0
$WindowControlWidthLogical = 46.0
$WindowControlCount = 3
$DarkPanelLimit = 80
$DarkButtonBrightLimit = 160
$DarkPreferencesJson = "{`n  `"appearance_mode`": `"dark`"`n}`n"
$Attempts = @(
    @{ Name = 'default'; Env = @{} },
    @{ Name = 'GPUI_DISABLE_DIRECT_COMPOSITION=1'; Env = @{ GPUI_DISABLE_DIRECT_COMPOSITION = '1' } }
)

$RepoRoot = $env:GITHUB_WORKSPACE
if (-not $RepoRoot) {
    $RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
}
$RunRoot = Join-Path $env:RUNNER_TEMP 'app-window-run'
if (Test-Path -LiteralPath $RunRoot) {
    Remove-Item -LiteralPath $RunRoot -Recurse -Force
}
$ArtifactDir = Join-Path $RunRoot 'artifact'
$LogDir = Join-Path $ArtifactDir 'logs'
$ProgramDir = Join-Path $ArtifactDir 'programs'
New-Item -ItemType Directory -Force -Path $ArtifactDir, $LogDir, $ProgramDir | Out-Null

$script:SummaryLines = [System.Collections.Generic.List[string]]::new()
$script:Failures = [System.Collections.Generic.List[string]]::new()
$script:LiveRuns = [System.Collections.Generic.List[object]]::new()
$script:CurrentPlacementPath = $null
