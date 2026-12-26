$ShortRunPart1BaseDpi = 96.0
$ShortRunPart1TopBarMaxLogicalY = 45.0
$ShortRunPart1SidebarWidthLogicalPx = 256.0
$ShortRunPart1ComposerBottomMarginLogicalPx = 200.0
$ShortRunPart1MinTileSpread = 15
$ShortRunPart1WelcomeTimeoutSeconds = 30.0
$ShortRunPart1ControlTimeoutSeconds = 15.0
$ShortRunPart1ArgumentFieldTimeoutSeconds = 10.0
$ShortRunPart1FocusTimeoutSeconds = 5.0
$ShortRunPart1CheckAgeTimeoutSeconds = 12.0
$ShortRunPart1NewCheckTimeoutSeconds = 15.0
$ShortRunPart1CheckPollMilliseconds = 25
$ShortRunPart1AgentReadyTimeoutSeconds = 60.0
$ShortRunPart1AgentReadyLimitSeconds = 60.0
$ShortRunPart1DialogEditTimeoutSeconds = 10.0
$ShortRunPart1MessageValueTimeoutSeconds = 5.0
$ShortRunPart1SentTextTimeoutSeconds = 10.0
$ShortRunPart1StatusSettleTimeoutSeconds = 5.0
$ShortRunPart1BoxCheckTimeoutSeconds = 5.0
$ShortRunPart1BoxCheckPollMilliseconds = 100
$ShortRunPart1BoxStableTolerancePx = 1.0
$ShortRunPart1SentAnswerStem = 'step14-sent-answer'
$ShortRunPart1ExpectedWindowCount = 1
$ShortRunPart1SessionTag = 'short-run-session-1'
$ShortRunPart1WelcomeOpenProvidersId = 'welcome-open-providers'
$ShortRunPart1WelcomeStartPrimaryId = 'welcome-start-primary'
$ShortRunPart1WelcomeAgentStatusId = 'welcome-agent-status'
$ShortRunPart1HomeAddProjectId = 'home-add-project'
$ShortRunPart1AddStepPanelId = 'add-step-panel'
$ShortRunPart1AddStepFolderDialogId = 'add-step-folder-dialog'
$ShortRunPart1DraftHeadingId = 'draft-heading'
$ShortRunPart1RecoveryIds = @('welcome-recovery', 'welcome-recovery-reload', 'welcome-recovery-retry')
$ShortRunPart1NoticeIds = @('standing-notice', 'notice-item-0')
$ShortRunPart1ErrorHeadings = @('The app could not start', 'The app stopped because of an error')
$ShortRunPart1ErrorTextPattern = '(?i)\b(could not start|stopped because of an error|connection lost)\b'
$ShortRunPart1WindowsPathPattern = '^[A-Za-z]:\\'
$ShortRunPart1StateReadyText = 'State: Ready'
$ShortRunPart1StateCheckingText = 'State: Checking'
$ShortRunPart1CheckingButtonLabel = 'Checking'
$ShortRunPart1CheckedPrefix = 'Checked '
$ShortRunPart1CheckedJustNowText = 'Checked just now'
$ShortRunPart1NotCheckedText = 'Not checked yet'
$ShortRunPart1StatusReadyText = 'Status: Ready'
$ShortRunPart1StatusErrorText = 'Status: Error'
$ShortRunPart1SettingsLabel = 'Settings'
$ShortRunPart1EnabledLabel = 'Enabled'
$ShortRunPart1DisplayNameLabel = 'Display name'
$ShortRunPart1ExecutableLabel = 'Executable'
$ShortRunPart1ArgumentsLabel = 'Arguments'
$ShortRunPart1AddArgumentLabel = 'Add argument'
$ShortRunPart1ArgumentOneLabel = 'Argument 1'
$ShortRunPart1CloseSettingsLabel = 'Close settings'
$ShortRunPart1AddProjectLabel = 'Add a project'
$ShortRunPart1ProjectFolderLabel = 'Project folder'
$ShortRunPart1MessageLabel = 'Message'
$ShortRunPart1ProjectName = 'project'
$ShortRunPart1AnswerWord = 'answer'
$ShortRunPart1Step1Expected = 'One window opens, and no black command window. It shows the sign of the app first and then a welcome page. It is never empty, and no error shows.'
$ShortRunPart1Step4Expected = 'The settings open with a form. It has a switch and fields for the name, the program and its arguments.'
$ShortRunPart1Step6Expected = 'In less than one minute the page says that the agent is ready.'
$ShortRunPart1Step7Expected = 'The form shows the new argument. The agent is ready again after a short check.'
$ShortRunPart1Step8Expected = 'The welcome page shows the ready agent. Its main button, the last one on the page, is not grey any more.'
$ShortRunPart1Step9Expected = 'The page asks you to add a project.'
$ShortRunPart1Step10Expected = 'A field with a path opens, and the text cursor stands in it.'
$ShortRunPart1Step11Expected = 'The folder dialog of Windows opens in front of the app.'
$ShortRunPart1Step12Expected = 'A new empty thread opens. The top bar shows a coloured tile with the letters PT and the name project.'
$ShortRunPart1Step13Expected = 'The word stands in the message field.'
$ShortRunPart1Step14Expected = 'Your message stands at the right side in a box. The message field is empty, and it stands at the lower end now.'

function Complete-ShortRunPart1Step {
    param(
        $Context,
        [int]$StepNumber,
        [string]$ExpectedLine,
        $Issues,
        [string]$PassNote = '',
        [string]$PassStatus = 'passed',
        [switch]$IncludeTreeDumpOnFail
    )
    if ($Issues.Count -eq 0) {
        Add-ShortRunStepResult -Context $Context -StepNumber $StepNumber `
            -ExpectedLine $ExpectedLine -Status $PassStatus -Note $PassNote
        return
    }
    $note = ($Issues -join ' | ')
    if ($null -ne $Context.Run -and $Context.Run.Handle -ne [IntPtr]::Zero) {
        $dump = Get-WindowTreeDump -Handle $Context.Run.Handle
        if ($dump) { $note = "$note | tree: $dump" }
    }
    Add-ShortRunStepResult -Context $Context -StepNumber $StepNumber `
        -ExpectedLine $ExpectedLine -Status 'failed' -Note $note
}

function Find-ShortRunTopBarProjectLabel {
    param([IntPtr]$Handle, $Metrics, [double]$Scale)
    $candidates = Get-WindowElements -Handle $Handle -ControlTypeName 'Text'
    foreach ($el in $candidates) {
        try {
            if ([string]$el.Current.Name -ne $ShortRunPart1ProjectName) { continue }
            $bounds = Get-ElementBounds -Element $el
            if ($null -eq $bounds) { continue }
            $logicalY = ($bounds.Top - $Metrics.PhysicalClientY) / $Scale
            if ($logicalY -le $ShortRunPart1TopBarMaxLogicalY) { return $el }
        } catch {
            # Ignore transient elements while scanning the top bar.
        }
    }
    return $null
}

function Find-ShortRunSentAnswerElement {
    param([IntPtr]$Handle, [double]$MinTop, [double]$MaxBottom)
    $candidates = Get-WindowElements -Handle $Handle -ControlTypeName 'Text'
    foreach ($el in $candidates) {
        try {
            if ([string]$el.Current.Name -ne $ShortRunPart1AnswerWord) { continue }
            $bounds = Get-ElementBounds -Element $el
            if ($null -eq $bounds) { continue }
            if ($bounds.Top -gt $MinTop -and $bounds.Bottom -le $MaxBottom) { return $el }
        } catch {
            # Ignore transient elements while scanning the timeline.
        }
    }
    return $null
}

function Test-ShortRunWelcomeErrors {
    param([IntPtr]$Handle, $Issues)
    foreach ($heading in $ShortRunPart1ErrorHeadings) {
        if ($null -ne (Find-WindowElementByName -Handle $Handle -Name $heading)) {
            $Issues.Add("error heading shown: $heading")
        }
    }
    foreach ($recoveryId in $ShortRunPart1RecoveryIds) {
        if ($null -ne (Find-WindowElementById -Handle $Handle -AutomationId $recoveryId)) {
            $Issues.Add("recovery element shown: $recoveryId")
        }
    }
    $statusNode = Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart1WelcomeAgentStatusId
    if ($null -ne $statusNode) {
        try {
            if ([string]$statusNode.Current.Name -eq $ShortRunPart1StatusErrorText) {
                $Issues.Add("agent status shown: $ShortRunPart1StatusErrorText")
            }
        } catch {
            # Ignore transient element while reading agent status.
        }
    }
    foreach ($noticeId in $ShortRunPart1NoticeIds) {
        if ($null -ne (Find-WindowElementById -Handle $Handle -AutomationId $noticeId)) {
            $Issues.Add("notice element shown: $noticeId")
        }
    }
    $seen = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($el in (Find-WindowElementsMatching -Handle $Handle -NameRegex $ShortRunPart1ErrorTextPattern)) {
        try {
            $text = [string]$el.Current.Name
            if ($text -and $seen.Add($text)) { $Issues.Add("error text shown: $text") }
        } catch {
            # Ignore transient element while scanning for error text.
        }
    }
}

function Test-ShortRunWelcomeContent {
    param([IntPtr]$Handle, $Issues)
    $providersBtn = Wait-ClickableAppNode -Handle $Handle `
        -AutomationId $ShortRunPart1WelcomeOpenProvidersId `
        -TimeoutSeconds $ShortRunPart1WelcomeTimeoutSeconds
    $startBtn = Wait-ClickableAppNode -Handle $Handle `
        -AutomationId $ShortRunPart1WelcomeStartPrimaryId `
        -TimeoutSeconds $ShortRunPart1WelcomeTimeoutSeconds
    if ($null -eq $providersBtn) { $Issues.Add("$ShortRunPart1WelcomeOpenProvidersId did not appear") }
    if ($null -eq $startBtn) { $Issues.Add("$ShortRunPart1WelcomeStartPrimaryId did not appear") }
    Test-ShortRunWelcomeErrors -Handle $Handle -Issues $Issues
}

function Invoke-ShortRunStep1 {
    param($Context)
    $issues = [System.Collections.Generic.List[string]]::new()
    try {
        $run = Start-AppViaShortcut -Context $Context -Tag $ShortRunPart1SessionTag
    } catch {
        $issues.Add("launch failed: $($_.Exception.Message)")
        Complete-ShortRunPart1Step -Context $Context -StepNumber 1 `
            -ExpectedLine $ShortRunPart1Step1Expected -Issues $issues
        return $false
    }
    if (-not $run.Visible -or $run.Handle -eq [IntPtr]::Zero) {
        $issues.Add("window did not become visible (title '$($run.Title)')")
        Complete-ShortRunPart1Step -Context $Context -StepNumber 1 `
            -ExpectedLine $ShortRunPart1Step1Expected -Issues $issues
        return $false
    }
    $earlyPic = Save-ShortRunPicture -Handle $run.Handle -Context $Context -Stem 'step01-early'
    if ($run.Title -ne $ExpectedTitle) { $issues.Add("window title was '$($run.Title)'") }
    $metrics = Get-WindowMetrics -Handle $run.Handle
    if ($metrics.OuterWidth -le 0 -or $metrics.OuterHeight -le 0) {
        $issues.Add("invalid window bounds $($metrics.OuterWidth)x$($metrics.OuterHeight)")
    }
    Test-ShortRunWelcomeContent -Handle $run.Handle -Issues $issues
    $windowCount = [AppWindowRunNative]::CountVisibleTopWindowsForProcess([uint32]$run.Process.Id)
    if ($windowCount -ne $ShortRunPart1ExpectedWindowCount) {
        $issues.Add("expected $ShortRunPart1ExpectedWindowCount visible top window, found $windowCount")
    }
    if ($Context.AppIsGuiSubsystem) {
        $watchCheck = Test-ConsoleWatcherSightings -Watcher $Context.ConsoleWatcher
        if (-not $watchCheck.Passed) { $issues.Add("console windows seen: $($watchCheck.Sightings -join ', ')") }
    }
    $pic = Save-ShortRunPicture -Handle $run.Handle -Context $Context -Stem 'step01-welcome'
    $passNote = if ($Context.AppIsGuiSubsystem) {
        "1 window, 0 console windows seen. Startup sign and non-empty frames need an eye ($earlyPic, $pic)."
    } else {
        "Debug build uses console subsystem, so no-console-at-start is not proven here. Startup sign and non-empty frames need an eye ($earlyPic, $pic)."
    }
    Complete-ShortRunPart1Step -Context $Context -StepNumber 1 `
        -ExpectedLine $ShortRunPart1Step1Expected -Issues $issues `
        -PassNote $passNote -PassStatus 'picture only' -IncludeTreeDumpOnFail
    return $true
}

function Test-ShortRunSettingsControls {
    param([IntPtr]$Handle, $Issues)
    $required = @(
        @{ Name = $ShortRunPart1SettingsLabel; Type = 'Window' },
        @{ Name = $ShortRunPart1CloseSettingsLabel; Type = 'Button' },
        @{ Name = $ShortRunPart1EnabledLabel; Type = 'Button' },
        @{ Name = $ShortRunPart1DisplayNameLabel; Type = 'Edit' },
        @{ Name = $ShortRunPart1ExecutableLabel; Type = 'Edit' },
        @{ Name = $ShortRunPart1ArgumentsLabel; Type = '' },
        @{ Name = $ShortRunPart1AddArgumentLabel; Type = 'Button' }
    )
    foreach ($item in $required) {
        $node = Wait-WindowElementByName -Handle $Handle -Name $item.Name `
            -ControlTypeName $item.Type -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        if ($null -eq $node) {
            $Issues.Add("missing control '$($item.Name)'")
            continue
        }
        if ($item.Name -eq $ShortRunPart1EnabledLabel -and (-not (Test-ElementIsSwitch -Element $node))) {
            $Issues.Add("control '$ShortRunPart1EnabledLabel' is not a switch")
        }
    }
}

function Invoke-ShortRunStep4 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $openBtn = Wait-ClickableAppNode -Handle $h `
        -AutomationId $ShortRunPart1WelcomeOpenProvidersId `
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $openBtn -or -not (Send-AppElementClick -Handle $h -Element $openBtn)) {
        $issues.Add("could not click $ShortRunPart1WelcomeOpenProvidersId")
    } else {
        Test-ShortRunSettingsControls -Handle $h -Issues $issues
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step04-settings'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 4 `
        -ExpectedLine $ShortRunPart1Step4Expected -Issues $issues `
        -PassNote "Settings form controls present ($pic)."
}

function Invoke-ShortRunStep6 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $execField = Wait-WindowElementByName -Handle $h -Name $ShortRunPart1ExecutableLabel `
        -ControlTypeName 'Edit' -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    $passNote = ''
    if ($null -eq $execField) {
        $issues.Add("field '$ShortRunPart1ExecutableLabel' not found")
    } elseif (-not (Set-AppFieldText -Handle $h -Element $execField -Text $Context.FakeAgentPath -PressEnter)) {
        $issues.Add('could not enter test agent path')
    } else {
        $timer = [System.Diagnostics.Stopwatch]::StartNew()
        $readyNode = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1AgentReadyTimeoutSeconds -Condition {
            return (Find-WindowElementByName -Handle $h -Name $ShortRunPart1StateReadyText)
        }
        $timer.Stop()
        $secs = $timer.Elapsed.TotalSeconds
        if ($null -eq $readyNode) {
            $issues.Add("'$ShortRunPart1StateReadyText' did not appear within $ShortRunPart1AgentReadyTimeoutSeconds seconds")
        } elseif ($secs -ge $ShortRunPart1AgentReadyLimitSeconds) {
            $issues.Add("agent ready took $(Format-Seconds $secs) seconds")
        } else {
            $passNote = "Agent ready in $(Format-Seconds $secs) seconds"
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step06-agent-ready'
    if ($passNote) { $passNote = "$passNote ($pic)." }
    Complete-ShortRunPart1Step -Context $Context -StepNumber 6 `
        -ExpectedLine $ShortRunPart1Step6Expected -Issues $issues -PassNote $passNote
}

function Get-ShortRunCheckedTimeText {
    param([IntPtr]$Handle)
    $nodes = Get-WindowElements -Handle $Handle -ControlTypeName 'Text'
    foreach ($el in $nodes) {
        try {
            $name = [string]$el.Current.Name
            if ($name.StartsWith($ShortRunPart1CheckedPrefix) -or $name -eq $ShortRunPart1NotCheckedText) {
                return $name
            }
        } catch {
            # Ignore transient elements while reading checked time.
        }
    }
    return $null
}

function Wait-ShortRunCheckedOlderThanNow {
    param([IntPtr]$Handle)
    return Wait-WindowCondition -TimeoutSeconds $ShortRunPart1CheckAgeTimeoutSeconds -Condition {
        $text = Get-ShortRunCheckedTimeText -Handle $Handle
        if ($text -and $text -ne $ShortRunPart1CheckedJustNowText) { return $text }
        return $null
    }
}

function Test-ShortRunCheckedResetToNow {
    param([string]$BeforeCheckedText, [string]$CurrentCheckedText)
    if (-not $CurrentCheckedText) { return $false }
    return ($BeforeCheckedText -ne $ShortRunPart1CheckedJustNowText -and $CurrentCheckedText -eq $ShortRunPart1CheckedJustNowText)
}

function Wait-ShortRunNewCheckSignal {
    param([IntPtr]$Handle, [string]$BeforeCheckedText)
    $deadline = [DateTime]::UtcNow.AddSeconds($ShortRunPart1NewCheckTimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($null -ne (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1StateCheckingText -ControlTypeName 'Text')) {
            return $true
        }
        if ($null -ne (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1CheckingButtonLabel -ControlTypeName 'Button')) {
            return $true
        }
        $currentChecked = Get-ShortRunCheckedTimeText -Handle $Handle
        if (Test-ShortRunCheckedResetToNow -BeforeCheckedText $BeforeCheckedText -CurrentCheckedText $currentChecked) {
            return $true
        }
        Start-Sleep -Milliseconds $ShortRunPart1CheckPollMilliseconds
    }
    return $false
}

function Wait-ShortRunArgumentSettled {
    param([IntPtr]$Handle, [string]$ExpectedValue)
    $settled = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1AgentReadyTimeoutSeconds -Condition {
        $readyNode = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1StateReadyText
        $checkingText = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1StateCheckingText -ControlTypeName 'Text'
        $checkingBtn = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1CheckingButtonLabel -ControlTypeName 'Button'
        $fieldNode = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1ArgumentOneLabel -ControlTypeName 'Edit'
        if ($null -ne $readyNode -and $null -eq $checkingText -and $null -eq $checkingBtn -and $null -ne $fieldNode) {
            if ((Get-ElementValueText -Element $fieldNode) -eq $ExpectedValue) { return $true }
        }
        return $null
    }
    return ($true -eq $settled)
}

function Invoke-ShortRunStep7 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $addBtn = Wait-WindowElementByName -Handle $h -Name $ShortRunPart1AddArgumentLabel `
        -ControlTypeName 'Button' -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $addBtn -or -not (Send-AppElementClick -Handle $h -Element $addBtn)) {
        $issues.Add("could not click '$ShortRunPart1AddArgumentLabel'")
    } else {
        $argField = Wait-WindowElementByName -Handle $h -Name $ShortRunPart1ArgumentOneLabel `
            -ControlTypeName 'Edit' -TimeoutSeconds $ShortRunPart1ArgumentFieldTimeoutSeconds
        $argValue = "--by-hand=$($Context.SessionsDir)"
        if ($null -eq $argField) {
            $issues.Add("field '$ShortRunPart1ArgumentOneLabel' did not appear")
        } else {
            $beforeChecked = Wait-ShortRunCheckedOlderThanNow -Handle $h
            if (-not $beforeChecked) {
                $issues.Add('checked time did not age beyond Checked just now before Enter')
            } elseif (-not (Set-AppFieldText -Handle $h -Element $argField -Text $argValue -PressEnter)) {
                $issues.Add("could not enter '$ShortRunPart1ArgumentOneLabel' value")
            } else {
                $sawNewCheck = Wait-ShortRunNewCheckSignal -Handle $h -BeforeCheckedText $beforeChecked
                if (-not $sawNewCheck) {
                    $issues.Add('no new agent check was observed after saving the argument')
                }
                if (-not (Wait-ShortRunArgumentSettled -Handle $h -ExpectedValue $argValue)) {
                    $issues.Add('argument value or ready state did not settle')
                }
            }
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step07-argument-ready'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 7 `
        -ExpectedLine $ShortRunPart1Step7Expected -Issues $issues `
        -PassNote "Argument saved and agent ready after new check ($pic)."
}

function Test-ShortRunWelcomeReadyState {
    param([IntPtr]$Handle, $Issues)
    $startBtn = Wait-WelcomeGateReady -Handle $Handle -TimeoutSeconds $ShortRunPart1WelcomeTimeoutSeconds
    if ($null -eq $startBtn) {
        $Issues.Add("$ShortRunPart1WelcomeStartPrimaryId did not become ready")
        return
    }
    $statusReady = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1StatusSettleTimeoutSeconds -Condition {
        $statusNode = Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart1WelcomeAgentStatusId
        if ($null -ne $statusNode) {
            try {
                if ([string]$statusNode.Current.Name -eq $ShortRunPart1StatusReadyText) { return $true }
            } catch {
                # Retry when tree refreshes.
            }
        }
        return $null
    }
    if ($true -ne $statusReady) { $Issues.Add("$ShortRunPart1WelcomeAgentStatusId was not '$ShortRunPart1StatusReadyText'") }
    $startBounds = Get-ElementBounds -Element $startBtn
    if ($null -eq $startBounds) {
        $Issues.Add("could not read bounds of $ShortRunPart1WelcomeStartPrimaryId")
        return
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $topBarBottom = $metrics.PhysicalClientY + ($ShortRunPart1TopBarMaxLogicalY * ($metrics.Dpi / $ShortRunPart1BaseDpi))
    foreach ($btn in (Get-WindowElements -Handle $Handle -ControlTypeName 'Button')) {
        $b = Get-ElementBounds -Element $btn
        if ($null -ne $b -and $b.Top -gt $topBarBottom -and $b.Top -gt $startBounds.Top) {
            $Issues.Add("$ShortRunPart1WelcomeStartPrimaryId is not the last button on the welcome page")
            break
        }
    }
}

function Invoke-ShortRunStep8 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $closeBtn = Wait-WindowElementByName -Handle $h -Name $ShortRunPart1CloseSettingsLabel `
        -ControlTypeName 'Button' -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $closeBtn -or -not (Send-AppElementClick -Handle $h -Element $closeBtn)) {
        $issues.Add("could not click '$ShortRunPart1CloseSettingsLabel'")
    } elseif (-not (Wait-WindowElementGoneByName -Handle $h -Name $ShortRunPart1SettingsLabel `
        -ControlTypeName 'Window' -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds)) {
        $issues.Add("'$ShortRunPart1SettingsLabel' did not close")
    } else {
        Test-ShortRunWelcomeReadyState -Handle $h -Issues $issues
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step08-welcome-ready'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 8 `
        -ExpectedLine $ShortRunPart1Step8Expected -Issues $issues `
        -PassNote "Welcome gate ready and button active ($pic)."
}

function Invoke-ShortRunStep9 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $startBtn = Wait-ClickableAppNode -Handle $h -AutomationId $ShortRunPart1WelcomeStartPrimaryId `
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $startBtn -or -not (Send-AppElementClick -Handle $h -Element $startBtn)) {
        $issues.Add("could not click $ShortRunPart1WelcomeStartPrimaryId")
    } else {
        $addNode = Wait-ClickableAppNode -Handle $h -AutomationId $ShortRunPart1HomeAddProjectId `
            -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        $promptNode = Wait-WindowElementByName -Handle $h -Name $ShortRunPart1AddProjectLabel `
            -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        $welcomeGone = Wait-WindowElementGoneById -Handle $h -AutomationId $ShortRunPart1WelcomeStartPrimaryId `
            -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        if ($null -eq $addNode) { $issues.Add("$ShortRunPart1HomeAddProjectId did not appear") }
        if ($null -eq $promptNode) { $issues.Add("'$ShortRunPart1AddProjectLabel' did not appear") }
        if (-not $welcomeGone) { $issues.Add("$ShortRunPart1WelcomeStartPrimaryId remained visible") }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step09-home-add'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 9 `
        -ExpectedLine $ShortRunPart1Step9Expected -Issues $issues `
        -PassNote "Add project screen shown ($pic)."
}

function Invoke-ShortRunStep10 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $addBtn = Wait-ClickableAppNode -Handle $h -AutomationId $ShortRunPart1HomeAddProjectId `
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $addBtn -or -not (Send-AppElementClick -Handle $h -Element $addBtn)) {
        $issues.Add("could not click $ShortRunPart1HomeAddProjectId")
    } else {
        $panel = Wait-ClickableAppNode -Handle $h -AutomationId $ShortRunPart1AddStepPanelId `
            -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        $folderField = Wait-WindowElementByName -Handle $h -Name $ShortRunPart1ProjectFolderLabel `
            -ControlTypeName 'Edit' -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        if ($null -eq $panel) { $issues.Add("$ShortRunPart1AddStepPanelId did not appear") }
        if ($null -eq $folderField) {
            $issues.Add("field '$ShortRunPart1ProjectFolderLabel' did not appear")
        } else {
            $val = Get-ElementValueText -Element $folderField
            $trimmedVal = if ($null -eq $val) { '' } else { $val.Trim() }
            $looksLikePath = ($trimmedVal.Length -gt 0 -and ($trimmedVal -eq '~' -or $trimmedVal.StartsWith('~') -or $trimmedVal -match $ShortRunPart1WindowsPathPattern))
            if (-not $looksLikePath) {
                $issues.Add("field '$ShortRunPart1ProjectFolderLabel' did not hold a path (got '$trimmedVal')")
            }
            $focused = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1FocusTimeoutSeconds -Condition {
                $el = Find-WindowElementByName -Handle $h -Name $ShortRunPart1ProjectFolderLabel -ControlTypeName 'Edit'
                return (Test-ElementHasFocus -Element $el)
            }
            if ($true -ne $focused) { $issues.Add("field '$ShortRunPart1ProjectFolderLabel' did not have focus") }
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step10-add-panel'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 10 `
        -ExpectedLine $ShortRunPart1Step10Expected -Issues $issues `
        -PassNote "Project folder field focused ($pic)."
}

function Invoke-ShortRunStep11 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $dialogHandle = [IntPtr]::Zero
    $folderBtn = Wait-ClickableAppNode -Handle $h -AutomationId $ShortRunPart1AddStepFolderDialogId `
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $folderBtn -or -not (Send-AppElementClick -Handle $h -Element $folderBtn)) {
        $issues.Add("could not click $ShortRunPart1AddStepFolderDialogId")
    } else {
        $dialogHandle = Wait-ProcessDialogWindow -ProcessId $Context.Run.Process.Id `
            -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
        if ($dialogHandle -eq [IntPtr]::Zero) {
            $issues.Add('folder dialog did not open')
        } else {
            Register-ShortRunDialog -Context $Context -DialogHandle $dialogHandle
            $front = Test-FolderDialogInFront -AppHandle $h -DialogHandle $dialogHandle
            if (-not $front.InFront) {
                $issues.Add("folder dialog not in front (owned=$($front.IsOwned), foreground=$($front.IsForeground))")
            }
            $editCtrl = Wait-DialogFolderEditControl -DialogHandle $dialogHandle `
                -TimeoutSeconds $ShortRunPart1DialogEditTimeoutSeconds
            if ($editCtrl -eq [IntPtr]::Zero) {
                $issues.Add('folder dialog edit field did not appear')
            }
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step11-folder-dialog'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 11 `
        -ExpectedLine $ShortRunPart1Step11Expected -Issues $issues `
        -PassNote "Folder dialog opened in front ($pic)."
    if ($issues.Count -gt 0 -and $dialogHandle -ne [IntPtr]::Zero) {
        Close-LingeringFolderDialog -DialogHandle $dialogHandle
        return [IntPtr]::Zero
    }
    return $dialogHandle
}

function Test-ShortRunStep12WindowState {
    param([IntPtr]$Handle, $Context, $Issues)
    $panelGone = Wait-WindowElementGoneById -Handle $Handle -AutomationId $ShortRunPart1AddStepPanelId `
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if (-not $panelGone) { $Issues.Add("$ShortRunPart1AddStepPanelId did not close") }
    $headingOk = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds -Condition {
        $heading = Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart1DraftHeadingId
        if ($null -ne $heading) {
            try {
                if ([string]$heading.Current.Name -eq $ShortRunPart1ProjectName) { return $true }
            } catch {
                # Retry when tree refreshes.
            }
        }
        return $null
    }
    if ($true -ne $headingOk) { $Issues.Add("$ShortRunPart1DraftHeadingId was not '$ShortRunPart1ProjectName'") }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / $ShortRunPart1BaseDpi
    $topLabel = Find-ShortRunTopBarProjectLabel -Handle $Handle -Metrics $metrics -Scale $scale
    if ($null -eq $topLabel) { $Issues.Add("top-bar label '$ShortRunPart1ProjectName' not found") }
    $msgField = Wait-WindowElementByName -Handle $Handle -Name $ShortRunPart1MessageLabel `
        -ControlTypeName 'Edit' -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if ($null -eq $msgField) {
        $Issues.Add("field '$ShortRunPart1MessageLabel' not found")
    } else {
        $emptyOk = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1MessageValueTimeoutSeconds -Condition {
            $el = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1MessageLabel -ControlTypeName 'Edit'
            return ($null -ne $el -and (Get-ElementValueText -Element $el) -eq '')
        }
        if ($true -ne $emptyOk) {
            $msgVal = Get-ElementValueText -Element $msgField
            $Issues.Add("message field was '$msgVal' instead of empty")
        }
        $msgBounds = Get-ElementBounds -Element $msgField
        if ($null -ne $msgBounds) { $Context.DraftComposerTop = $msgBounds.Top }
    }
    return $topLabel
}

function Invoke-ShortRunStep12 {
    param($Context, [IntPtr]$DialogHandle)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $topLabel = $null
    if ($DialogHandle -eq [IntPtr]::Zero) {
        $issues.Add('folder dialog handle unavailable from step 11')
    } else {
        $dialogError = Set-FolderDialogPathAndAccept -DialogHandle $DialogHandle `
            -TargetFolder $Context.ProjectDir -StepLabel 'Step 12'
        if ($null -ne $dialogError) {
            Close-LingeringFolderDialog -DialogHandle $DialogHandle
            $issues.Add($dialogError)
        } else {
            $topLabel = Test-ShortRunStep12WindowState -Handle $h -Context $Context -Issues $issues
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step12-new-thread'
    $passNote = ''
    if ($null -ne $topLabel -and $pic) {
        $imagePath = Join-Path $Context.ArtifactRoot $pic
        $tileColor = Sample-TopBarTileColor -Handle $h -WindowImagePath $imagePath -ProjectLabelElement $topLabel
        $Context.TileColor = $tileColor
        if ($null -eq $tileColor -or $tileColor.Spread -le $ShortRunPart1MinTileSpread) {
            $spreadText = if ($null -eq $tileColor) { 'none' } else { [string]$tileColor.Spread }
            $issues.Add("top-bar tile spread was $spreadText")
        } else {
            $passNote = "Checks passed (RGB $($tileColor.R),$($tileColor.G),$($tileColor.B) spread=$($tileColor.Spread)), eye check needed for PT and colour ($pic)."
        }
    } elseif ($issues.Count -eq 0) {
        $issues.Add('could not sample top-bar tile colour')
    }
    Complete-ShortRunPart1Step -Context $Context -StepNumber 12 `
        -ExpectedLine $ShortRunPart1Step12Expected -Issues $issues `
        -PassNote $passNote -PassStatus 'picture only'
}

function Invoke-ShortRunStep13 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    if (-not (Send-AppUnicodeText -Handle $h -Text $ShortRunPart1AnswerWord)) {
        $issues.Add("could not send text '$ShortRunPart1AnswerWord'")
    } else {
        $matched = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1MessageValueTimeoutSeconds -Condition {
            $msgField = Find-WindowElementByName -Handle $h -Name $ShortRunPart1MessageLabel -ControlTypeName 'Edit'
            if ($null -ne $msgField -and (Get-ElementValueText -Element $msgField) -eq $ShortRunPart1AnswerWord) {
                return $true
            }
            return $null
        }
        if ($true -ne $matched) { $issues.Add("message field did not show '$ShortRunPart1AnswerWord'") }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step13-typed-answer'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 13 `
        -ExpectedLine $ShortRunPart1Step13Expected -Issues $issues `
        -PassNote "Typed word appeared without clicking ($pic)."
}

function Test-ShortRunStep14State {
    param([IntPtr]$Handle, $Context, $Issues)
    $headingGone = Wait-WindowElementGoneById -Handle $Handle -AutomationId $ShortRunPart1DraftHeadingId `
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
    if (-not $headingGone) { $Issues.Add("$ShortRunPart1DraftHeadingId did not clear") }
    $msgCleared = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds -Condition {
        $el = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1MessageLabel -ControlTypeName 'Edit'
        if ($null -ne $el -and (Get-ElementValueText -Element $el) -eq '') { return $el }
        return $null
    }
    if ($null -eq $msgCleared) {
        $Issues.Add('message field did not clear after Enter')
        return $null
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / $ShortRunPart1BaseDpi
    $msgBounds = Get-ElementBounds -Element $msgCleared
    if ($null -eq $msgBounds) {
        $Issues.Add('could not read message field bounds')
        return $null
    }
    if ($null -eq $Context.DraftComposerTop -or $msgBounds.Top -le $Context.DraftComposerTop) {
        $Issues.Add("composer top $($msgBounds.Top) did not move below draft top $($Context.DraftComposerTop)")
    }
    $bottomLimit = $metrics.Bottom - ($ShortRunPart1ComposerBottomMarginLogicalPx * $scale)
    if ($msgBounds.Bottom -lt $bottomLimit) {
        $Issues.Add("composer bottom $($msgBounds.Bottom) is above lower limit $bottomLimit")
    }
    $topBarBottom = $metrics.PhysicalClientY + ($ShortRunPart1TopBarMaxLogicalY * $scale)
    $answerEl = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1SentTextTimeoutSeconds -Condition {
        return (Find-ShortRunSentAnswerElement -Handle $Handle -MinTop $topBarBottom -MaxBottom $msgBounds.Top)
    }
    if ($null -eq $answerEl) {
        $Issues.Add("sent text '$ShortRunPart1AnswerWord' not found in timeline")
        return $null
    }
    $ansBounds = Get-ElementBounds -Element $answerEl
    if ($null -eq $ansBounds) {
        $Issues.Add('could not read sent message bounds')
        return $null
    }
    $ansCenter = ($ansBounds.Left + $ansBounds.Right) / 2.0
    $midpoint = ($metrics.PhysicalClientX + $ShortRunPart1SidebarWidthLogicalPx * $scale + $metrics.PhysicalClientX + $metrics.ClientWidth) / 2.0
    if ($ansCenter -le $midpoint) {
        $Issues.Add("sent message center $ansCenter is not right of midpoint $midpoint")
    }
    return $answerEl
}

function Format-ShortRunBounds { param($Bounds)
    if ($null -eq $Bounds) { return 'missing' }
    return "($([Math]::Round($Bounds.Left,1)),$([Math]::Round($Bounds.Top,1)),$([Math]::Round($Bounds.Right,1)),$([Math]::Round($Bounds.Bottom,1)))"
}

function Test-ShortRunBoundsMatch { param($Before, $After)
    if ($null -eq $Before -or $null -eq $After) { return $false }
    $t = $ShortRunPart1BoxStableTolerancePx
    return ([Math]::Abs($After.Left - $Before.Left) -le $t -and [Math]::Abs($After.Top - $Before.Top) -le $t -and
        [Math]::Abs($After.Right - $Before.Right) -le $t -and [Math]::Abs($After.Bottom - $Before.Bottom) -le $t)
}

function Get-ShortRunLiveSentAnswerBounds {
    param([IntPtr]$Handle)
    $m = Get-WindowMetrics -Handle $Handle
    $msgField = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1MessageLabel -ControlTypeName 'Edit'
    $msgBounds = if ($null -ne $msgField) { Get-ElementBounds -Element $msgField } else { $null }
    if ($null -eq $msgBounds) { return $null }
    $minTop = $m.PhysicalClientY + ($ShortRunPart1TopBarMaxLogicalY * ($m.Dpi / $ShortRunPart1BaseDpi))
    $el = Find-ShortRunSentAnswerElement -Handle $Handle -MinTop $minTop -MaxBottom $msgBounds.Top
    if ($null -eq $el) { return $null }
    return (Get-ElementBounds -Element $el)
}

function Wait-ShortRunMessageBoxMatch {
    param([IntPtr]$Handle, $Context)
    $deadline = [DateTime]::UtcNow.AddSeconds($ShortRunPart1BoxCheckTimeoutSeconds)
    $tries = 0; $lastBox = $null; $lastPic = ''; $issue = 'sent message is not shown in a box (no try ran)'
    do {
        $tries++
        $lastNote = if ($null -ne $lastBox) { ", last fill=$($lastBox.FillDelta) border=$($lastBox.BorderDelta)" } else { '' }
        $before = Get-ShortRunLiveSentAnswerBounds -Handle $Handle
        if ($null -eq $before) {
            $issue = "sent message is not shown in a box (bounds missing before=missing after=missing$lastNote, tries=$tries)"
        } else {
            $pic = Save-ShortRunPicture -Handle $Handle -Context $Context -Stem $ShortRunPart1SentAnswerStem
            if (-not $pic) { return [pscustomobject]@{ Passed = $false; Pic = ''; BoxCheck = $lastBox; Issue = 'could not check sent message box pixels without screenshot' } }
            $lastPic = $pic
            $after = Get-ShortRunLiveSentAnswerBounds -Handle $Handle
            if ($null -eq $after -or -not (Test-ShortRunBoundsMatch -Before $before -After $after)) {
                $state = if ($null -eq $after) { 'bounds missing' } else { 'bounds moved' }
                $issue = "sent message is not shown in a box ($state before=$(Format-ShortRunBounds $before) after=$(Format-ShortRunBounds $after)$lastNote, tries=$tries)"
            } else {
                $bc = Test-ShortRunMessageBoxPixels -Handle $Handle -WindowImagePath (Join-Path $Context.ArtifactRoot $pic) -AnswerBounds $before
                if ($null -eq $bc) { $issue = "could not read sent message box pixels (bounds=$(Format-ShortRunBounds $before)$lastNote, tries=$tries)" }
                elseif ($bc.HasBox) { return [pscustomobject]@{ Passed = $true; Pic = $pic; BoxCheck = $bc; Issue = '' } }
                else { $lastBox = $bc; $issue = "sent message is not shown in a box (fill=$($bc.FillDelta) border=$($bc.BorderDelta), tries=$tries)" }
            }
        }
        if ([DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds $ShortRunPart1BoxCheckPollMilliseconds }
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $lastPic) { $lastPic = Save-ShortRunPicture -Handle $Handle -Context $Context -Stem $ShortRunPart1SentAnswerStem }
    return [pscustomobject]@{ Passed = $false; Pic = $lastPic; BoxCheck = $lastBox; Issue = $issue }
}

function Invoke-ShortRunStep14 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $answerEl = $null
    if (-not (Send-AppVirtualKey -Handle $h -Vk $UiVkReturn)) { $issues.Add('could not send Return key') }
    else { $answerEl = Test-ShortRunStep14State -Handle $h -Context $Context -Issues $issues }
    $passNote = ''
    if ($null -ne $answerEl) {
        $boxResult = Wait-ShortRunMessageBoxMatch -Handle $h -Context $Context
        if (-not $boxResult.Passed) { $issues.Add($boxResult.Issue) }
        else { $passNote = "Sent message right-aligned in a box (fill=$($boxResult.BoxCheck.FillDelta) border=$($boxResult.BoxCheck.BorderDelta)) and composer at lower end ($($boxResult.Pic))." }
    } else {
        [void](Save-ShortRunPicture -Handle $h -Context $Context -Stem $ShortRunPart1SentAnswerStem)
    }
    Complete-ShortRunPart1Step -Context $Context -StepNumber 14 -ExpectedLine $ShortRunPart1Step14Expected -Issues $issues -PassNote $passNote
}

function Invoke-ShortRunPart1 {
    param($Context)
    if (-not (Invoke-ShortRunStep1 -Context $Context)) { return $false }
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 4')) { return $false }
    Invoke-ShortRunStep4 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 6')) { return $false }
    Invoke-ShortRunStep6 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 7')) { return $false }
    Invoke-ShortRunStep7 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 8')) { return $false }
    Invoke-ShortRunStep8 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 9')) { return $false }
    Invoke-ShortRunStep9 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 10')) { return $false }
    Invoke-ShortRunStep10 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 11')) { return $false }
    $dialogHandle = Invoke-ShortRunStep11 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 12')) { return $false }
    Invoke-ShortRunStep12 -Context $Context -DialogHandle $dialogHandle
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 13')) { return $false }
    Invoke-ShortRunStep13 -Context $Context
    if (-not (Assert-ShortRunAppAlive -Context $Context -BeforeStep 'Step 14')) { return $false }
    Invoke-ShortRunStep14 -Context $Context
    if ($null -eq $Context.Run) { return $false }
    if (Test-ProcessEnded -Process $Context.Run.Process) { return $false }
    return [AppWindowRunNative]::IsWindow($Context.Run.Handle)
}
