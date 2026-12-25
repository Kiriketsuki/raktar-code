function Wait-UntilCondition {
    param([scriptblock]$Condition, [double]$TimeoutSeconds, [int]$PollMilliseconds = 80)
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (& $Condition) {
            return $true
        }
        Start-Sleep -Milliseconds $PollMilliseconds
    }
    return (& $Condition)
}

function Send-ScreenClick {
    param([IntPtr]$Handle, [int]$X, [int]$Y)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    [void](Wait-UntilCondition -Condition { [AppWindowRunNative]::GetForegroundWindow().ToInt64() -eq $Handle.ToInt64() } -TimeoutSeconds 1.5 -PollMilliseconds 40)
    [void][AppWindowRunNative]::SetCursorPos($X - 1, $Y)
    Start-Sleep -Milliseconds 40
    [void][AppWindowRunNative]::SetCursorPos($X, $Y)
    Start-Sleep -Milliseconds 60
    [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 30
    [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
}

function Send-ScreenHover {
    param([IntPtr]$Handle, [int]$X, [int]$Y, [int]$MinWaitMilliseconds)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    [void](Wait-UntilCondition -Condition { [AppWindowRunNative]::GetForegroundWindow().ToInt64() -eq $Handle.ToInt64() } -TimeoutSeconds 1.5 -PollMilliseconds 40)
    [void][AppWindowRunNative]::SetCursorPos($X - 2, $Y)
    Start-Sleep -Milliseconds 50
    [void][AppWindowRunNative]::SetCursorPos($X, $Y)
    $deadline = [DateTime]::UtcNow.AddMilliseconds($MinWaitMilliseconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 50
    }
}

function Send-LogicalDoubleClick {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    $focused = Wait-UntilCondition -Condition { [AppWindowRunNative]::GetForegroundWindow().ToInt64() -eq $Handle.ToInt64() } -TimeoutSeconds 2.0 -PollMilliseconds 50
    if (-not $focused) {
        return $false
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
    $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
    [void][AppWindowRunNative]::SetCursorPos($x, $y)
    Start-Sleep -Milliseconds 80
    [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 25
    [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 50
    [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 25
    [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    return $true
}

function Get-ElementCenter {
    param($Element)
    $rect = $Element.Current.BoundingRectangle
    if ($rect.IsEmpty -or $rect.Width -le 0 -or $rect.Height -le 0) {
        return $null
    }
    return [pscustomobject]@{
        X = [int][Math]::Round($rect.Left + ($rect.Width / 2.0))
        Y = [int][Math]::Round($rect.Top + ($rect.Height / 2.0))
    }
}

function Initialize-HintsWindowUia {
    param([IntPtr]$Handle)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    [void](Wait-UntilCondition -Condition { [AppWindowRunNative]::GetForegroundWindow().ToInt64() -eq $Handle.ToInt64() } -TimeoutSeconds 2.0 -PollMilliseconds 50)
    $rootEl = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
    if ($null -ne $rootEl) {
        [void]$rootEl.Current.Name
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $midX = $metrics.PhysicalClientX + [int]([Math]::Round($metrics.ClientWidth * 0.5))
    $midY = $metrics.PhysicalClientY + [int]([Math]::Round($metrics.ClientHeight * 0.5))
    Send-ScreenHover -Handle $Handle -X $midX -Y $midY -MinWaitMilliseconds 200
}

function Save-NoticeCopyPictures {
    param([IntPtr]$Handle, [string]$Palette, [string]$ArtifactRoot)
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-notice-copy-before-$Palette.png" -WindowName "notice-copy-before-$Palette.png"
    Add-SummaryLine "- Notice copy before ($Palette): saved notice-copy-before-$Palette.png."
    $copyEl = Wait-WindowElementByName -Handle $Handle -Name 'Copy failure reason' -ControlTypeName 'Button' -TimeoutSeconds 5.0
    if ($null -eq $copyEl) {
        Add-Failure "Hints and notices ($Palette): copy button was not found."
        return
    }
    $center = Get-ElementCenter -Element $copyEl
    if ($null -eq $center) {
        return
    }
    $expected = 'Agent error: The agent stopped before the turn ended.'
    Set-Clipboard -Value 'before-notice-copy'
    Send-ScreenClick -Handle $Handle -X $center.X -Y $center.Y
    $matched = Wait-UntilCondition -Condition {
        (Get-Clipboard -Raw -ErrorAction SilentlyContinue) -eq $expected
    } -TimeoutSeconds 2.0 -PollMilliseconds 60
    [void](Wait-WindowElementByName -Handle $Handle -Name 'Copied' -ControlTypeName 'Button' -TimeoutSeconds 2.0)
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-notice-copy-after-$Palette.png" -WindowName "notice-copy-after-$Palette.png"
    Add-SummaryLine "- Notice copy after ($Palette): saved notice-copy-after-$Palette.png."
    if (-not $matched) {
        $clip = Get-Clipboard -Raw -ErrorAction SilentlyContinue
        Add-Failure "Hints and notices ($Palette): clipboard was '$clip', expected '$expected'."
    }
}

function Save-HintPictures {
    param([IntPtr]$Handle, [int]$ProcessId, [string]$Palette, [string]$ArtifactRoot)
    $toggleEl = Wait-WindowElementByName -Handle $Handle -Name 'Hide sidebar' -ControlTypeName 'Button' -TimeoutSeconds 5.0
    if ($null -eq $toggleEl) {
        Add-Failure "Hints and notices ($Palette): Hide sidebar button was not found."
    } else {
        $center = Get-ElementCenter -Element $toggleEl
        if ($null -ne $center) {
            Send-ScreenHover -Handle $Handle -X $center.X -Y $center.Y -MinWaitMilliseconds 1100
            Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-hint-pointer-$Palette.png" -WindowName "hint-pointer-$Palette.png"
            Add-SummaryLine "- Hint by pointer ($Palette): saved hint-pointer-$Palette.png."
        }
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $awayX = $metrics.PhysicalClientX + [int]([Math]::Round($metrics.ClientWidth / 2.0))
    $awayY = $metrics.PhysicalClientY + [int]([Math]::Round($metrics.ClientHeight / 2.0))
    Send-ScreenHover -Handle $Handle -X $awayX -Y $awayY -MinWaitMilliseconds 200
    $focusedHint = $false
    for ($step = 1; $step -le 24; $step++) {
        [void](Send-Keys -Handle $Handle -Keys '{TAB}')
        $hit = Wait-UntilCondition -Condition {
            $focused = Get-RealFocusedElement -ProcessId $ProcessId
            $null -ne $focused -and ($focused.Name -eq 'Hide sidebar' -or $focused.Name -eq 'Show work panel' -or $focused.Name -eq 'Minimize window')
        } -TimeoutSeconds 0.4 -PollMilliseconds 50
        if ($hit) {
            $focusedHint = $true
            break
        }
    }
    if (-not $focusedHint) {
        Add-Failure "Hints and notices ($Palette): Tab did not focus a sign-only control."
    }
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-hint-key-$Palette.png" -WindowName "hint-key-$Palette.png"
    Add-SummaryLine "- Hint by key ($Palette): saved hint-key-$Palette.png."
}

function Save-HintsAndNoticeThemeRun {
    param([string]$Palette, [string]$ArtifactRoot, [bool]$CheckDoubleClick)
    $exe = Join-Path $RepoRoot $TimelinePictureRelativePath
    $data = Join-Path $RepoRoot $TimelineFailedRunLightDataRelativePath
    if (-not (Test-Path -LiteralPath $exe) -or -not (Test-Path -LiteralPath $data)) {
        Add-Failure "Hints and notices ($Palette): missing example or data file."
        return
    }
    $localAppData = Join-Path $RunRoot "hints-notices-$Palette\localappdata"
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $run = Start-AppRun -Tag "hints-notices-$Palette" -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, $Palette) -WindowTitle 'Harbor / Release plan'
    if (-not $run.Visible) {
        Add-Failure "Hints and notices ($Palette): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Hints and notices $Palette"
        return
    }
    Start-Sleep -Seconds $SettleSeconds
    Initialize-UiAutomationApi
    try {
        Initialize-HintsWindowUia -Handle $run.Handle
        Save-NoticeCopyPictures -Handle $run.Handle -Palette $Palette -ArtifactRoot $ArtifactRoot
        Save-HintPictures -Handle $run.Handle -ProcessId $run.Process.Id -Palette $Palette -ArtifactRoot $ArtifactRoot
        if ($CheckDoubleClick) {
            Invoke-TopBarDoubleClickCheck -Handle $run.Handle -ArtifactRoot $ArtifactRoot
        }
    } catch {
        Add-Failure "Hints and notices ($Palette): $($_.Exception.Message)"
    } finally {
        [void](Invoke-CloseAndReport -Run $run -Label "Hints and notices $Palette")
    }
}

function Invoke-TopBarDoubleClickCheck {
    param([IntPtr]$Handle, [string]$ArtifactRoot)
    [void][AppWindowRunNative]::MoveAndResizeWindow($Handle, 80, 60, 760, 520)
    [void](Wait-UntilCondition -Condition {
        $m = Get-WindowMetrics -Handle $Handle
        (-not [AppWindowRunNative]::IsZoomed($Handle)) -and ($m.LogicalWidth -le 780)
    } -TimeoutSeconds 2.0 -PollMilliseconds 60)
    $before = Get-WindowMetrics -Handle $Handle
    if ([AppWindowRunNative]::IsZoomed($Handle)) {
        Add-Failure 'Top bar double click: window started already maximized.'
        return
    }
    $freeX = [Math]::Max(360.0, [Math]::Round($before.LogicalWidth * 0.55))
    $freeY = 18.0
    if (-not (Send-LogicalDoubleClick -Handle $Handle -LogicalX $freeX -LogicalY $freeY)) {
        Add-Failure 'Top bar double click: runner did not send the first double click.'
        return
    }
    $maximized = Wait-UntilCondition -Condition {
        $m = Get-WindowMetrics -Handle $Handle
        [AppWindowRunNative]::IsZoomed($Handle) -and ($m.LogicalWidth -gt $before.LogicalWidth) -and ($m.LogicalHeight -gt $before.LogicalHeight)
    } -TimeoutSeconds 3.0 -PollMilliseconds 80
    $afterMax = Get-WindowMetrics -Handle $Handle
    $zoomedAfterMax = [AppWindowRunNative]::IsZoomed($Handle)
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName 'screen-top-bar-maximized.png' -WindowName 'top-bar-maximized.png'
    if (-not $maximized) {
        Add-Failure "Top bar double click: window did not maximize (zoomed=$zoomedAfterMax, before=$($before.LogicalWidth)x$($before.LogicalHeight), after=$($afterMax.LogicalWidth)x$($afterMax.LogicalHeight))."
        return
    }
    Add-SummaryLine "- Top bar double click maximize: zoomed=$zoomedAfterMax ($($before.LogicalWidth)x$($before.LogicalHeight) -> $($afterMax.LogicalWidth)x$($afterMax.LogicalHeight))."
    $restoreX = [Math]::Max(360.0, [Math]::Round($afterMax.LogicalWidth * 0.55))
    if (-not (Send-LogicalDoubleClick -Handle $Handle -LogicalX $restoreX -LogicalY $freeY)) {
        Add-Failure 'Top bar double click: runner did not send the second double click.'
        return
    }
    $tolerance = 4
    $restored = Wait-UntilCondition -Condition {
        $m = Get-WindowMetrics -Handle $Handle
        (-not [AppWindowRunNative]::IsZoomed($Handle)) -and
            ([Math]::Abs($m.LogicalWidth - $before.LogicalWidth) -le $tolerance) -and
            ([Math]::Abs($m.LogicalHeight - $before.LogicalHeight) -le $tolerance) -and
            ([Math]::Abs($m.BoundsX - $before.BoundsX) -le $tolerance) -and
            ([Math]::Abs($m.BoundsY - $before.BoundsY) -le $tolerance)
    } -TimeoutSeconds 3.0 -PollMilliseconds 80
    $afterRestore = Get-WindowMetrics -Handle $Handle
    $zoomedAfterRestore = [AppWindowRunNative]::IsZoomed($Handle)
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName 'screen-top-bar-restored.png' -WindowName 'top-bar-restored.png'
    if (-not $restored) {
        Add-Failure "Top bar double click: window did not restore (zoomed=$zoomedAfterRestore, before=$($before.BoundsX),$($before.BoundsY) $($before.LogicalWidth)x$($before.LogicalHeight), after=$($afterRestore.BoundsX),$($afterRestore.BoundsY) $($afterRestore.LogicalWidth)x$($afterRestore.LogicalHeight))."
        return
    }
    Add-SummaryLine "- Top bar double click restore: restored to $($afterRestore.BoundsX),$($afterRestore.BoundsY) $($afterRestore.LogicalWidth)x$($afterRestore.LogicalHeight)."
}

function Invoke-HintsAndNoticesPictures {
    param([string]$ArtifactRoot)
    Add-SummaryLine ''
    Add-SummaryLine '## Hints, notices and top bar double click'
    Add-SummaryLine ''
    Save-HintsAndNoticeThemeRun -Palette 'light' -ArtifactRoot $ArtifactRoot -CheckDoubleClick $true
    Save-HintsAndNoticeThemeRun -Palette 'dark' -ArtifactRoot $ArtifactRoot -CheckDoubleClick $false
}
