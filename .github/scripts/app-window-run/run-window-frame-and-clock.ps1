$WindowFramePlacement = @{ X = 60; Y = 40; Width = 1000; Height = 700; Maximized = $false }
$WindowFrameTimeoutSeconds = 10.0
$WindowClockWaitSeconds = 15.0
$WindowClockIntlPath = 'HKCU:\Control Panel\International'
$WindowClockShortTimeName = 'sShortTime'
$WindowClockAnyRegex = '^\d{1,2}:\d{2}(\s+(AM|PM))?$'
$WindowClock24hRegex = '^\d{2}:\d{2}$'
$WindowClock12hRegex = '^\d{1,2}:\d{2}\s+(AM|PM)$'
$WindowSwMinimize = 6
$WindowSwRestore = 9

function Move-PointerToScreen {
    param([int]$X, [int]$Y)
    [void][AppWindowRunNative]::MoveMouseToScreen($X, $Y)
    [void][AppWindowRunNative]::SetCursorPos($X, $Y)
}

function Move-PointerOverElement {
    param([IntPtr]$Handle, $Element)
    [void](Set-AppForeground -Handle $Handle)
    $bounds = Get-ElementBounds -Element $Element
    if ($null -eq $bounds) { return $false }
    $x = [int][Math]::Round($bounds.Left + $bounds.Width / 2.0)
    $y = [int][Math]::Round($bounds.Top + $bounds.Height / 2.0)
    Move-PointerToScreen -X ($x - 2) -Y $y
    Start-Sleep -Milliseconds 60
    Move-PointerToScreen -X $x -Y $y
    Start-Sleep -Milliseconds 120
    return $true
}

function Wait-TimelineTextMatching {
    param([IntPtr]$Handle, [string]$NameRegex, [double]$TimeoutSeconds = 10.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $items = @(Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Text' -NameRegex $NameRegex)
        foreach ($item in $items) {
            if (Test-ElementHasValidBounds -Element $item) { return $item }
        }
        return $null
    }
}

function Wait-TimelineMessageText {
    param([IntPtr]$Handle, [string]$Text, [double]$TimeoutSeconds = 15.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $items = @(Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Text' -NameContains $Text)
        foreach ($item in $items) {
            if (Test-ElementHasValidBounds -Element $item) { return $item }
        }
        return $null
    }
}

function Test-NoSystemTitleBar {
    param([IntPtr]$Handle)
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $topInset = $metrics.PhysicalClientY - $metrics.Top
    $maxInset = [int][Math]::Round(16.0 * $scale)
    Add-SummaryLine "- Window frame (08 A5, B9): topInset=${topInset}px (limit < ${maxInset}px, dpi=$($metrics.Dpi))."
    if ($topInset -ge $maxInset) {
        Add-Failure "Window frame (08 A5, B9): top inset ${topInset}px indicates a system title bar (limit < ${maxInset}px)."
    }
    $minTop = $metrics.PhysicalClientY - 2
    $maxBottom = $metrics.PhysicalClientY + [int][Math]::Ceiling(44.0 * $scale)
    foreach ($label in @('Minimize window', 'Maximize window', 'Close window')) {
        $btn = Wait-WindowElementByName -Handle $Handle -Name $label -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
        if ($null -eq $btn) {
            Add-Failure "Window frame (08 A5, B9): button '$label' was not found."
            continue
        }
        $bounds = Get-ElementBounds -Element $btn
        if ($null -eq $bounds) {
            Add-Failure "Window frame (08 A5, B9): button '$label' has invalid bounds."
            continue
        }
        if ($bounds.Top -lt $minTop -or $bounds.Bottom -gt $maxBottom) {
            Add-Failure "Window frame (08 A5, B9): button '$label' bounds top=$($bounds.Top) bottom=$($bounds.Bottom) outside top bar [$minTop, $maxBottom]."
        }
    }
}

function Test-SettingsMinimizeMaximize {
    param([IntPtr]$Handle)
    $settingsBtn = Wait-WindowElementByName -Handle $Handle -Name 'Settings' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
    if ($null -eq $settingsBtn -or -not (Send-AppElementClick -Handle $Handle -Element $settingsBtn)) {
        Add-Failure 'Settings min/max (15 A63, B214): could not open Settings.'
        return
    }
    $closeSettings = Wait-WindowElementByName -Handle $Handle -Name 'Close settings' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
    if ($null -eq $closeSettings) {
        Add-Failure 'Settings min/max (15 A63, B214): Close settings button did not appear.'
        return
    }
    foreach ($label in @('Minimize window', 'Maximize window')) {
        $ctrl = Wait-WindowElementByName -Handle $Handle -Name $label -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
        if ($null -eq $ctrl) {
            Add-Failure "Settings min/max (15 A63, B214): '$label' missing with Settings open."
            return
        }
    }
    $maxBtn = Wait-WindowElementByName -Handle $Handle -Name 'Maximize window' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
    if (-not (Send-AppElementClick -Handle $Handle -Element $maxBtn)) {
        Add-Failure 'Settings min/max (15 A63, B214): could not click Maximize window.'
        return
    }
    $zoomed = Wait-WindowCondition -TimeoutSeconds $WindowFrameTimeoutSeconds -Condition { [AppWindowRunNative]::IsZoomed($Handle) }
    if ($true -ne $zoomed) {
        Add-Failure 'Settings min/max (15 A63, B214): window did not maximize.'
        return
    }
    if ($null -eq (Wait-WindowElementByName -Handle $Handle -Name 'Close settings' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds)) {
        Add-Failure 'Settings min/max (15 A63, B214): Close settings missing after maximize.'
        return
    }
    $maxBtnAgain = Wait-WindowElementByName -Handle $Handle -Name 'Maximize window' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
    if ($null -eq $maxBtnAgain -or -not (Send-AppElementClick -Handle $Handle -Element $maxBtnAgain)) {
        Add-Failure 'Settings min/max (15 A63, B214): could not click Maximize window to restore.'
        return
    }
    $unzoomed = Wait-WindowCondition -TimeoutSeconds $WindowFrameTimeoutSeconds -Condition { -not [AppWindowRunNative]::IsZoomed($Handle) }
    if ($true -ne $unzoomed) {
        Add-Failure 'Settings min/max (15 A63, B214): window did not restore from maximize.'
        return
    }
    $minBtn = Wait-WindowElementByName -Handle $Handle -Name 'Minimize window' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
    if ($null -eq $minBtn -or -not (Send-AppElementClick -Handle $Handle -Element $minBtn)) {
        Add-Failure 'Settings min/max (15 A63, B214): could not click Minimize window.'
        return
    }
    $minimized = Wait-WindowCondition -TimeoutSeconds $WindowFrameTimeoutSeconds -Condition { [AppWindowRunNative]::IsIconic($Handle) }
    if ($true -ne $minimized) {
        Add-Failure 'Settings min/max (15 A63, B214): window did not minimize.'
        return
    }
    [void][AppWindowRunNative]::ShowWindow($Handle, $WindowSwRestore)
    $restored = Wait-WindowCondition -TimeoutSeconds $WindowFrameTimeoutSeconds -Condition { -not [AppWindowRunNative]::IsIconic($Handle) }
    if ($true -ne $restored) {
        Add-Failure 'Settings min/max (15 A63, B214): window did not restore from minimize.'
        return
    }
    [void](Set-AppForeground -Handle $Handle)
    $closeAfter = Wait-WindowElementByName -Handle $Handle -Name 'Close settings' -ControlTypeName 'Button' -TimeoutSeconds $WindowFrameTimeoutSeconds
    if ($null -eq $closeAfter) {
        Add-Failure 'Settings min/max (15 A63, B214): Close settings missing after restore.'
        return
    }
    [void](Send-AppElementClick -Handle $Handle -Element $closeAfter)
    Add-SummaryLine '- Settings min/max (15 A63, B214): maximize, unmaximize, minimize, and restore passed with Settings open.'
}

function Invoke-WindowFrameChecks {
    param($Successful)
    $base = Join-Path $RunRoot 'window-frame-check'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $WindowFramePlacement
    $run = Start-AppRun -Tag 'window-frame-check' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Window frame check'
        return
    }
    Start-Sleep -Seconds $SettleSeconds
    try {
        if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
            Add-Failure 'Window frame check: Leave-WelcomeGate failed.'
            return
        }
        Test-NoSystemTitleBar -Handle $run.Handle
        Test-SettingsMinimizeMaximize -Handle $run.Handle
    } finally {
        Update-ServerProcesses -Run $run
        Report-ServerBeforeClose -Run $run -Label 'Window frame check close'
        [void](Invoke-CloseAndReport -Run $run -Label 'Window frame check close')
    }
}

function Read-ShortTimeRegistry {
    $key = Get-Item -Path $WindowClockIntlPath -ErrorAction SilentlyContinue
    if ($null -eq $key) {
        return [pscustomobject]@{ Present = $false; Value = $null }
    }
    $val = $key.GetValue($WindowClockShortTimeName, $null)
    if ($null -eq $val) {
        return [pscustomobject]@{ Present = $false; Value = $null }
    }
    return [pscustomobject]@{ Present = $true; Value = [string]$val }
}

function Restore-ShortTimeRegistry {
    param($Original)
    if ($Original.Present) {
        Set-ItemProperty -Path $WindowClockIntlPath -Name $WindowClockShortTimeName -Value $Original.Value -Type String
    } else {
        Remove-ItemProperty -Path $WindowClockIntlPath -Name $WindowClockShortTimeName -ErrorAction SilentlyContinue
    }
}

function Invoke-ReactivateWindow {
    param([IntPtr]$Handle)
    [void][AppWindowRunNative]::ShowWindow($Handle, $WindowSwMinimize)
    $minimized = Wait-WindowCondition -TimeoutSeconds $WindowFrameTimeoutSeconds -Condition { [AppWindowRunNative]::IsIconic($Handle) }
    if ($true -ne $minimized) {
        Add-Failure 'Clock format (15 A8, B19): window did not minimize for reactivation.'
        return $false
    }
    [void][AppWindowRunNative]::ShowWindow($Handle, $WindowSwRestore)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    $restored = Wait-WindowCondition -TimeoutSeconds $WindowFrameTimeoutSeconds -Condition { -not [AppWindowRunNative]::IsIconic($Handle) }
    if ($true -ne $restored) {
        Add-Failure 'Clock format (15 A8, B19): window did not restore for reactivation.'
        return $false
    }
    [void](Set-AppForeground -Handle $Handle)
    return $true
}

function Invoke-SystemClockChangeCheck {
    param($Successful)
    $original = Read-ShortTimeRegistry
    try {
        Set-ItemProperty -Path $WindowClockIntlPath -Name $WindowClockShortTimeName -Value 'HH:mm' -Type String
        $base = Join-Path $RunRoot 'system-clock-check'
        $localAppData = Join-Path $base 'localappdata'
        $stateHome = Join-Path $localAppData 'raktar-code'
        $workspace = Join-Path $base 'workspace'
        try {
            Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace -AgentExe $FakeAgentProgramPath
        } catch {
            Add-Failure "Clock format (15 A8, B19) seed: $($_.Exception.Message)"
            return
        }
        Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $WindowFramePlacement
        $run = Start-AppRun -Tag 'system-clock-check' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
        if (-not $run.Visible) {
            Complete-FailedStart -Run $run -Heading 'Clock format check'
            return
        }
        Start-Sleep -Seconds $SettleSeconds
        try {
            $composer = Wait-WindowElementByName -Handle $run.Handle -Name 'Message' -ControlTypeName 'Edit' -TimeoutSeconds $WindowClockWaitSeconds
            if ($null -eq $composer -or -not (Set-AppFieldText -Handle $run.Handle -Element $composer -Text 'first send' -PressEnter)) {
                Add-Failure 'Clock format (15 A8, B19): could not send first message.'
                return
            }
            $msgEl = Wait-TimelineMessageText -Handle $run.Handle -Text 'first send' -TimeoutSeconds $WindowClockWaitSeconds
            if ($null -eq $msgEl -or -not (Move-PointerOverElement -Handle $run.Handle -Element $msgEl)) {
                Add-Failure 'Clock format (15 A8, B19): timeline message did not appear for 24h hover.'
                return
            }
            $time24El = Wait-TimelineTextMatching -Handle $run.Handle -NameRegex $WindowClockAnyRegex -TimeoutSeconds $WindowFrameTimeoutSeconds
            if ($null -eq $time24El) {
                Add-Failure 'Clock format (15 A8, B19): 24h hover timestamp did not appear.'
                return
            }
            $time24Text = [string]$time24El.Current.Name
            Add-SummaryLine "- Clock format (15 A8, B19) 24h timestamp: '$time24Text'."
            if ($time24Text -notmatch $WindowClock24hRegex) {
                Add-Failure "Clock format (15 A8, B19): expected 24h timestamp matching $WindowClock24hRegex, got '$time24Text'."
                return
            }
            Set-ItemProperty -Path $WindowClockIntlPath -Name $WindowClockShortTimeName -Value 'h:mm tt' -Type String
            if (-not (Invoke-ReactivateWindow -Handle $run.Handle)) {
                return
            }
            $metrics = Get-WindowMetrics -Handle $run.Handle
            Move-PointerToScreen -X ($metrics.PhysicalClientX + 20) -Y ($metrics.PhysicalClientY + 60)
            Start-Sleep -Milliseconds 250
            $msgElAfter = Wait-TimelineMessageText -Handle $run.Handle -Text 'first send' -TimeoutSeconds $WindowFrameTimeoutSeconds
            if ($null -eq $msgElAfter -or -not (Move-PointerOverElement -Handle $run.Handle -Element $msgElAfter)) {
                Add-Failure 'Clock format (15 A8, B19): timeline message did not appear for 12h hover.'
                return
            }
            $time12El = Wait-TimelineTextMatching -Handle $run.Handle -NameRegex $WindowClock12hRegex -TimeoutSeconds $WindowFrameTimeoutSeconds
            if ($null -eq $time12El) {
                Add-Failure 'Clock format (15 A8, B19): 12h hover timestamp did not appear after registry change.'
                return
            }
            $time12Text = [string]$time12El.Current.Name
            Add-SummaryLine "- Clock format (15 A8, B19) 12h timestamp: '$time12Text'."
        } finally {
            Update-ServerProcesses -Run $run
            Report-ServerBeforeClose -Run $run -Label 'Clock format check close'
            [void](Invoke-CloseAndReport -Run $run -Label 'Clock format check close')
        }
    } finally {
        Restore-ShortTimeRegistry -Original $original
    }
}

function Invoke-WindowFrameAndClockRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-WindowFrameChecks -Successful $Successful
    Invoke-SystemClockChangeCheck -Successful $Successful
}
