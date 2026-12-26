$FileDiffBaseName = 'file-diff'
$FileDiffStepLabel = 'File diff pictures'
$FileDiffPlacement = @{ X = 20; Y = 20; Width = 1400; Height = 850; Maximized = $false }
$FileDiffToolTitle = 'Update src/report.rs'
$FileDiffReportRelativePath = 'src/report.rs'
$FileDiffPromptKeys = 'Update the report file{ENTER}'
$FileDiffAgentArguments = @(
    '--turn-script', 'file-change',
    '--tool-call-title', $FileDiffToolTitle,
    '--tool-call-locations', $FileDiffReportRelativePath,
    '--models', 'model-1=Model 1,model-2=Model 2'
)
$FileDiffRunFoldPrefix = 'timeline-fold-header-fold:run:'
$FileDiffToolHeaderPrefix = 'timeline-tool-header-'
$FileDiffOpenButtonPrefix = 'timeline-tool-diff-'
$FileDiffLinesId = 'file-diff-lines'
$FileDiffLayoutId = 'file-diff-layout'
$FileDiffSplitLabel = 'Split'
$FileDiffNodeProbeTimeoutSeconds = 0.5
$FileDiffOneColumnStem = 'file-diff-one-column'
$FileDiffTwoColumnsStem = 'file-diff-two-columns'
$FileDiffFoldTimeoutSeconds = 15
$FileDiffControlTimeoutSeconds = 10
$FileDiffLinesTimeoutSeconds = 15
$FileDiffPollMilliseconds = 200
$FileDiffDpiBaseline = 96.0
$FileDiffGitUserName = 'Window Run'
$FileDiffGitUserEmail = 'run@example.com'
$FileDiffCommitMessage = 'Initial commit'

$FileDiffInitialSource = @(
    'pub struct Report {'
    '    pub title: String,'
    '    pub count: usize,'
    '    pub active: bool,'
    '}'
    ''
    'pub fn build_summary(report: &Report) -> String {'
    '    let header = report.title.trim();'
    '    let previous_status = if report.active { "open" } else { "closed" };'
    '    let previous_line = "This original report summary line stays intentionally long so that both diff layouts demonstrate horizontal wrapping and overflow handling clearly.";'
    '    let count_text = report.count.to_string();'
    '    let footer = "end-of-report";'
    '    format!("{header} [{previous_status}] {count_text} {previous_line} {footer}")'
    '}'
    ''
    'pub fn is_empty(report: &Report) -> bool {'
    '    report.count == 0'
    '}'
) -join "`n"

$FileDiffUpdatedSource = @(
    'pub struct Report {'
    '    pub title: String,'
    '    pub count: usize,'
    '    pub active: bool,'
    '}'
    ''
    'pub fn build_summary(report: &Report) -> String {'
    '    let header = report.title.trim();'
    '    let current_status = if report.active { "ready" } else { "archived" };'
    '    let current_line = "This updated report summary line replaces the older text and remains intentionally long so one column and two column diff views show clear wrapping.";'
    '    let badge = if report.count > 10 { "large" } else { "small" };'
    '    let count_text = report.count.to_string();'
    '    let footer = "end-of-report";'
    '    format!("{header} [{current_status}/{badge}] {count_text} {current_line} {footer}")'
    '}'
    ''
    'pub fn is_empty(report: &Report) -> bool {'
    '    report.count == 0'
    '}'
) -join "`n"

function Invoke-GitCommand {
    param([string]$WorkspaceRoot, [string[]]$Arguments)
    & git -C $WorkspaceRoot @Arguments | Out-Null
    if ($LASTEXITCODE -ne 0) {
        $joined = $Arguments -join ' '
        throw "git $joined failed with exit code $LASTEXITCODE."
    }
}

function Initialize-DiffWorkspaceRepo {
    param([string]$WorkspaceRoot)
    $sourceDir = Join-Path $WorkspaceRoot 'src'
    New-Item -ItemType Directory -Force -Path $sourceDir | Out-Null
    $reportPath = Join-Path $sourceDir 'report.rs'
    $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllText($reportPath, "$FileDiffInitialSource`n", $utf8NoBom)
    Invoke-GitCommand -WorkspaceRoot $WorkspaceRoot -Arguments @('init')
    Invoke-GitCommand -WorkspaceRoot $WorkspaceRoot -Arguments @('config', 'user.name', $FileDiffGitUserName)
    Invoke-GitCommand -WorkspaceRoot $WorkspaceRoot -Arguments @('config', 'user.email', $FileDiffGitUserEmail)
    Invoke-GitCommand -WorkspaceRoot $WorkspaceRoot -Arguments @('add', $FileDiffReportRelativePath)
    Invoke-GitCommand -WorkspaceRoot $WorkspaceRoot -Arguments @('commit', '-m', $FileDiffCommitMessage)
    [System.IO.File]::WriteAllText($reportPath, "$FileDiffUpdatedSource`n", $utf8NoBom)
}

function Find-MatchingDescendantByPrefix {
    param($Root, [string]$AutomationIdPrefix, [string]$NameContains)
    $all = $Root.FindAll(
        [System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($element in $all) {
        try {
            $id = [string]$element.Current.AutomationId
            if (-not $id.StartsWith($AutomationIdPrefix, [System.StringComparison]::Ordinal)) {
                continue
            }
            if ($NameContains) {
                $name = [string]$element.Current.Name
                if ($name.IndexOf($NameContains, [System.StringComparison]::Ordinal) -lt 0) {
                    continue
                }
            }
            $rect = $element.Current.BoundingRectangle
            if ((-not [double]::IsInfinity($rect.Left)) -and $rect.Width -gt 0 -and $rect.Height -gt 0) {
                return $element
            }
        } catch {
            # Skip elements removed while scanning the tree.
        }
    }
    return $null
}

function Find-AppNodeByPrefix {
    param(
        [IntPtr]$Handle,
        [string]$AutomationIdPrefix,
        [string]$NameContains = '',
        [double]$TimeoutSeconds = 15
    )
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        try {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
            if ($null -ne $root) {
                $found = Find-MatchingDescendantByPrefix -Root $root -AutomationIdPrefix $AutomationIdPrefix -NameContains $NameContains
                if ($null -ne $found) {
                    return $found
                }
            }
        } catch {
            # Retry when the tree changes between reads.
        }
        Start-Sleep -Milliseconds $FileDiffPollMilliseconds
    }
    return $null
}

function Send-NodeClick {
    param([IntPtr]$Handle, $Node, [string]$Label)
    if ($null -eq $Node) {
        Add-Failure "${Label}: target node was not found."
        return $false
    }
    try {
        $rect = $Node.Current.BoundingRectangle
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / $FileDiffDpiBaseline
        $x = (($rect.Left + $rect.Width / 2.0) - $metrics.PhysicalClientX) / $scale
        $y = (($rect.Top + $rect.Height / 2.0) - $metrics.PhysicalClientY) / $scale
        $clicked = Send-LogicalClick -Handle $Handle -LogicalX $x -LogicalY $y
        if (-not $clicked) {
            Add-Failure "${Label}: could not click target node."
        }
        return $clicked
    } catch {
        Add-Failure "${Label}: click failed: $($_.Exception.Message)"
        return $false
    }
}

function Open-FileDiffFromTimeline {
    param([IntPtr]$Handle)
    $fold = Find-AppNodeByPrefix -Handle $Handle -AutomationIdPrefix $FileDiffRunFoldPrefix -TimeoutSeconds $FileDiffFoldTimeoutSeconds
    if (-not (Send-NodeClick -Handle $Handle -Node $fold -Label "$FileDiffStepLabel run fold")) {
        return $false
    }
    $header = Find-AppNodeByPrefix -Handle $Handle -AutomationIdPrefix $FileDiffToolHeaderPrefix -NameContains $FileDiffToolTitle -TimeoutSeconds $FileDiffControlTimeoutSeconds
    if (-not (Send-NodeClick -Handle $Handle -Node $header -Label "$FileDiffStepLabel tool row")) {
        return $false
    }
    $openButton = Find-AppNodeByPrefix -Handle $Handle -AutomationIdPrefix $FileDiffOpenButtonPrefix -TimeoutSeconds $FileDiffControlTimeoutSeconds
    if (-not (Send-NodeClick -Handle $Handle -Node $openButton -Label "$FileDiffStepLabel open diff button")) {
        return $false
    }
    $lines = Get-AppAccessibilityNode -Handle $Handle -AutomationId $FileDiffLinesId -TimeoutSeconds $FileDiffLinesTimeoutSeconds
    if ($null -eq $lines) {
        Add-Failure "${FileDiffStepLabel}: diff lines node $FileDiffLinesId did not appear."
        return $false
    }
    return $true
}

function Save-FileDiffPicture {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem, [string]$Description)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        $windowPath = Join-Path $ArtifactRoot "$Stem.png"
        if (-not (Test-Path -LiteralPath $windowPath)) {
            Add-Failure "${FileDiffStepLabel}: missing output file $Stem.png."
            return $false
        }
        Add-SummaryLine "- ${Description}: $Stem.png and screen-$Stem.png."
        return $true
    } catch {
        Add-Failure "${FileDiffStepLabel}: picture $Stem failed: $($_.Exception.Message)"
        return $false
    }
}

function Test-LayoutNodeIsSplit {
    param($Node)
    if ($null -eq $Node) {
        return $false
    }
    try {
        $pattern = $null
        if ($Node.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
            if ($pattern.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) {
                return $true
            }
        }
        $name = [string]$Node.Current.Name
        if ($name -and $name.IndexOf($FileDiffSplitLabel, [System.StringComparison]::Ordinal) -ge 0) {
            return $true
        }
    } catch {
        # Retry when the node updates between reads.
    }
    return $false
}

function Wait-FileDiffSplitLayout {
    param([IntPtr]$Handle, [double]$TimeoutSeconds)
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $node = Get-AppAccessibilityNode -Handle $Handle -AutomationId $FileDiffLayoutId -TimeoutSeconds $FileDiffNodeProbeTimeoutSeconds
        if (Test-LayoutNodeIsSplit -Node $node) {
            return $true
        }
        Start-Sleep -Milliseconds $FileDiffPollMilliseconds
    }
    return $false
}

function Capture-FileDiffViews {
    param([IntPtr]$Handle, [string]$ArtifactRoot)
    if (-not (Open-FileDiffFromTimeline -Handle $Handle)) {
        return
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    [void](Save-FileDiffPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem $FileDiffOneColumnStem -Description 'File diff one column pictures')
    $layoutButton = Get-AppAccessibilityNode -Handle $Handle -AutomationId $FileDiffLayoutId -TimeoutSeconds $FileDiffControlTimeoutSeconds
    if (-not (Send-NodeClick -Handle $Handle -Node $layoutButton -Label "$FileDiffStepLabel layout toggle")) {
        return
    }
    if (-not (Wait-FileDiffSplitLayout -Handle $Handle -TimeoutSeconds $FileDiffControlTimeoutSeconds)) {
        Add-Failure "${FileDiffStepLabel}: layout toggle $FileDiffLayoutId did not enter $FileDiffSplitLabel state."
        return
    }
    $linesAfter = Get-AppAccessibilityNode -Handle $Handle -AutomationId $FileDiffLinesId -TimeoutSeconds $FileDiffControlTimeoutSeconds
    if ($null -eq $linesAfter) {
        Add-Failure "${FileDiffStepLabel}: diff lines node $FileDiffLinesId disappeared after layout toggle."
        return
    }
    [void](Save-FileDiffPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem $FileDiffTwoColumnsStem -Description 'File diff two columns pictures')
}

function Invoke-FileDiffPicturesRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot $FileDiffBaseName
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    try {
        Initialize-DiffWorkspaceRepo -WorkspaceRoot $workspace
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace -AgentExe $FakeAgentProgramPath -AgentArguments $FileDiffAgentArguments
    } catch {
        Add-Failure "${FileDiffStepLabel}: setup failed: $($_.Exception.Message)"
        return
    }
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $FileDiffPlacement
    $appIsGui = Test-ExecutableIsGuiSubsystem -ExecutablePath $AppProgramPath
    $watcher = $null
    $run = $null
    try {
        $preConsoles = Get-VisibleConsoleHandleList
        $watcher = Start-ConsoleWindowListener -Tag $FileDiffBaseName
        $run = Start-AppRun -Tag "run-$FileDiffBaseName" -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
        if (-not $appIsGui) {
            $postConsoles = Get-VisibleConsoleHandleList
            $added = @($postConsoles | Where-Object { $preConsoles -notcontains $_ })
            Add-IgnoredConsoleHandles -Watcher $watcher -Handles $added
        }
        if (-not $run.Visible) {
            Complete-FailedStart -Run $run -Heading $FileDiffStepLabel
            return
        }
        Add-SummaryLine "- $FileDiffStepLabel start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
        Start-Sleep -Seconds $SettleSeconds
        if (-not (Send-DraftLines -Handle $run.Handle -Keys $FileDiffPromptKeys)) {
            Add-Failure "${FileDiffStepLabel}: could not send the prompt."
            return
        }
        Capture-FileDiffViews -Handle $run.Handle -ArtifactRoot $ArtifactRoot
    } finally {
        if ($null -ne $run -and $run.Visible) {
            Update-ServerProcesses -Run $run
            Report-ServerBeforeClose -Run $run -Label "$FileDiffStepLabel close"
            [void](Invoke-CloseAndReport -Run $run -Label "$FileDiffStepLabel close")
        }
        Start-Sleep -Milliseconds $ConsoleWatchDrainMilliseconds
        Stop-ConsoleWindowListener -Watcher $watcher
        if ($null -ne $watcher) {
            $check = Test-ConsoleWatcherSightings -Watcher $watcher
            if (-not $check.Passed) {
                Add-Failure "${FileDiffStepLabel}: console window seen ($($check.Sightings -join ', '))."
                Add-SummaryLine "- File diff console window check: FAIL ($($check.Sightings -join ', '))."
            } else {
                Add-SummaryLine '- File diff console window check: PASS (0 unexpected console windows seen from app start to close, event listener).'
            }
        }
    }
}
