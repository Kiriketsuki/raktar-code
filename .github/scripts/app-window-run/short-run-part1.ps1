$ShortRunPart1BaseDpi = 96.0
$ShortRunPart1TopBarMaxLogicalY = 45.0
$ShortRunPart1SidebarWidthLogicalPx = 256.0
$ShortRunPart1ComposerBottomMarginLogicalPx = 200.0
$ShortRunPart1MinTileSpread = 15
$ShortRunPart1WelcomeTimeoutSeconds = 30.0
$ShortRunPart1ControlTimeoutSeconds = 15.0
$ShortRunPart1ArgumentFieldTimeoutSeconds = 10.0
$ShortRunPart1FocusTimeoutSeconds = 5.0
$ShortRunPart1CheckingAppearTimeoutSeconds = 2.0
$ShortRunPart1AgentReadyTimeoutSeconds = 55.0
$ShortRunPart1AgentReadyLimitSeconds = 60.0
$ShortRunPart1MessageValueTimeoutSeconds = 5.0
$ShortRunPart1SentTextTimeoutSeconds = 10.0
$ShortRunPart1StatusSettleTimeoutSeconds = 5.0
$ShortRunPart1SessionTag = 'short-run-session-1'
$ShortRunPart1WelcomeOpenProvidersId = 'welcome-open-providers'
$ShortRunPart1WelcomeStartPrimaryId = 'welcome-start-primary'
$ShortRunPart1WelcomeAgentStatusId = 'welcome-agent-status'
$ShortRunPart1HomeAddProjectId = 'home-add-project'
$ShortRunPart1AddStepPanelId = 'add-step-panel'
$ShortRunPart1AddStepFolderDialogId = 'add-step-folder-dialog'
$ShortRunPart1DraftHeadingId = 'draft-heading'
$ShortRunPart1RecoveryIds = @('welcome-recovery', 'welcome-recovery-reload', 'welcome-recovery-retry')
$ShortRunPart1ErrorHeadings = @('The app could not start', 'The app stopped because of an error')
$ShortRunPart1StateReadyText = 'State: Ready'
$ShortRunPart1StateCheckingText = 'State: Checking'
$ShortRunPart1StatusReadyText = 'Status: Ready'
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
}

function Invoke-ShortRunStep1 {
    param($Context)
    $issues = [System.Collections.Generic.List[string]]::new()
    [AppWindowRunNative]::StartConsoleWatcher()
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
    if ($run.Title -ne $ExpectedTitle) { $issues.Add("window title was '$($run.Title)'") }
    $metrics = Get-WindowMetrics -Handle $run.Handle
    if ($metrics.OuterWidth -le 0 -or $metrics.OuterHeight -le 0) {
        $issues.Add("invalid window bounds $($metrics.OuterWidth)x$($metrics.OuterHeight)")
    }
    Test-ShortRunWelcomeContent -Handle $run.Handle -Issues $issues
    $consoleNote = ''
    if ($Context.AppIsGuiSubsystem) {
        $sightings = @([AppWindowRunNative]::GetConsoleSightings())
        if ($sightings.Count -gt 0) { $issues.Add("console windows seen: $($sightings -join ', ')") }
    } else {
        # Debug builds use the console subsystem; re-baseline so child console windows still fail.
        [AppWindowRunNative]::StartConsoleWatcher()
        $consoleNote = ' Debug build uses console subsystem, child watcher armed.'
    }
    $pic = Save-ShortRunPicture -Handle $run.Handle -Context $Context -Stem 'step01-welcome'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 1 `
        -ExpectedLine $ShortRunPart1Step1Expected -Issues $issues `
        -PassNote "Welcome window ready.$consoleNote ($pic)." -IncludeTreeDumpOnFail
    return $true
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
        $required = @(
            @{ Name = $ShortRunPart1SettingsLabel; Type = '' },
            @{ Name = $ShortRunPart1EnabledLabel; Type = '' },
            @{ Name = $ShortRunPart1DisplayNameLabel; Type = 'Edit' },
            @{ Name = $ShortRunPart1ExecutableLabel; Type = 'Edit' },
            @{ Name = $ShortRunPart1ArgumentsLabel; Type = '' },
            @{ Name = $ShortRunPart1AddArgumentLabel; Type = 'Button' }
        )
        foreach ($item in $required) {
            $node = Wait-WindowElementByName -Handle $h -Name $item.Name `
                -ControlTypeName $item.Type -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds
            if ($null -eq $node) { $issues.Add("missing control '$($item.Name)'") }
        }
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

function Wait-ShortRunArgumentReady {
    param([IntPtr]$Handle, [string]$ExpectedValue)
    [void](Wait-WindowCondition -TimeoutSeconds $ShortRunPart1CheckingAppearTimeoutSeconds -Condition {
        return (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1StateCheckingText)
    })
    $settled = Wait-WindowCondition -TimeoutSeconds $ShortRunPart1AgentReadyTimeoutSeconds -Condition {
        $readyNode = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1StateReadyText
        $checkingNode = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1StateCheckingText
        $fieldNode = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart1ArgumentOneLabel -ControlTypeName 'Edit'
        if ($null -ne $readyNode -and $null -eq $checkingNode -and $null -ne $fieldNode) {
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
        } elseif (-not (Set-AppFieldText -Handle $h -Element $argField -Text $argValue -PressEnter)) {
            $issues.Add("could not enter '$ShortRunPart1ArgumentOneLabel' value")
        } elseif (-not (Wait-ShortRunArgumentReady -Handle $h -ExpectedValue $argValue)) {
            $issues.Add('argument value or ready state did not settle')
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step07-argument-ready'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 7 `
        -ExpectedLine $ShortRunPart1Step7Expected -Issues $issues `
        -PassNote "Argument saved and agent ready ($pic)."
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
        -TimeoutSeconds $ShortRunPart1ControlTimeoutSeconds)) {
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
            $front = Test-FolderDialogInFront -AppHandle $h -DialogHandle $dialogHandle
            if (-not $front.InFront) {
                $issues.Add("folder dialog not in front (owned=$($front.IsOwned), foreground=$($front.IsForeground))")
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
        return
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / $ShortRunPart1BaseDpi
    $msgBounds = Get-ElementBounds -Element $msgCleared
    if ($null -eq $msgBounds) {
        $Issues.Add('could not read message field bounds')
        return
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
        return
    }
    $ansBounds = Get-ElementBounds -Element $answerEl
    if ($null -eq $ansBounds) {
        $Issues.Add('could not read sent message bounds')
        return
    }
    $ansCenter = ($ansBounds.Left + $ansBounds.Right) / 2.0
    $midpoint = ($metrics.PhysicalClientX + $ShortRunPart1SidebarWidthLogicalPx * $scale + $metrics.PhysicalClientX + $metrics.ClientWidth) / 2.0
    if ($ansCenter -le $midpoint) {
        $Issues.Add("sent message center $ansCenter is not right of midpoint $midpoint")
    }
}

function Invoke-ShortRunStep14 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    if (-not (Send-AppVirtualKey -Handle $h -Vk $UiVkReturn)) {
        $issues.Add('could not send Return key')
    } else {
        Test-ShortRunStep14State -Handle $h -Context $Context -Issues $issues
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step14-sent-answer'
    Complete-ShortRunPart1Step -Context $Context -StepNumber 14 `
        -ExpectedLine $ShortRunPart1Step14Expected -Issues $issues `
        -PassNote "Sent message right-aligned and composer at lower end ($pic)."
}

function Invoke-ShortRunPart1 {
    param($Context)
    if (-not (Invoke-ShortRunStep1 -Context $Context)) { return $false }
    Invoke-ShortRunStep4 -Context $Context
    Invoke-ShortRunStep6 -Context $Context
    Invoke-ShortRunStep7 -Context $Context
    Invoke-ShortRunStep8 -Context $Context
    Invoke-ShortRunStep9 -Context $Context
    Invoke-ShortRunStep10 -Context $Context
    $dialogHandle = Invoke-ShortRunStep11 -Context $Context
    Invoke-ShortRunStep12 -Context $Context -DialogHandle $dialogHandle
    Invoke-ShortRunStep13 -Context $Context
    Invoke-ShortRunStep14 -Context $Context
    if ($null -eq $Context.Run) { return $false }
    if (Test-ProcessEnded -Process $Context.Run.Process) { return $false }
    return [AppWindowRunNative]::IsWindow($Context.Run.Handle)
}
