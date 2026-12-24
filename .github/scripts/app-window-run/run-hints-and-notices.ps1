function Send-ScreenClick {
    param([IntPtr]$Handle, [int]$X, [int]$Y)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    Start-Sleep -Milliseconds 120
    [void][AppWindowRunNative]::SetCursorPos($X - 1, $Y)
    Start-Sleep -Milliseconds 60
    [void][AppWindowRunNative]::SetCursorPos($X, $Y)
    Start-Sleep -Milliseconds 80
    [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 120
}

function Send-ScreenHover {
    param([IntPtr]$Handle, [int]$X, [int]$Y, [int]$WaitMilliseconds)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    Start-Sleep -Milliseconds 120
    [void][AppWindowRunNative]::SetCursorPos($X - 2, $Y)
    Start-Sleep -Milliseconds 60
    [void][AppWindowRunNative]::SetCursorPos($X, $Y)
    Start-Sleep -Milliseconds $WaitMilliseconds
}

function Send-LogicalDoubleClick {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    Start-Sleep -Milliseconds 150
    if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
        return $false
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
    $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
    [void][AppWindowRunNative]::SetCursorPos($x, $y)
    Start-Sleep -Milliseconds 120
    [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 25
    [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 50
    [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 25
    [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 450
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
    $windowTitle = 'Harbor / Release plan'
    $run = Start-AppRun -Tag "hints-notices-$Palette" -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, $Palette) -WindowTitle $windowTitle
    if (-not $run.Visible) {
        Add-Failure "Hints and notices ($Palette): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Hints and notices $Palette"
        return
    }
    Start-Sleep -Seconds $SettleSeconds
    Initialize-UiAutomationApi
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($run.Handle)
        Start-Sleep -Milliseconds 200
        $rootEl = [System.Windows.Automation.AutomationElement]::FromHandle($run.Handle)
        if ($null -ne $rootEl) {
            [void]$rootEl.Current.Name
        }
        # Move pointer in the middle of the window so GPUI paints one frame with UIA active.
        $initMetrics = Get-WindowMetrics -Handle $run.Handle
        $midX = $initMetrics.PhysicalClientX + [int]([Math]::Round($initMetrics.ClientWidth * 0.5))
        $midY = $initMetrics.PhysicalClientY + [int]([Math]::Round($initMetrics.ClientHeight * 0.5))
        Send-ScreenHover -Handle $run.Handle -X $midX -Y $midY -WaitMilliseconds 350

        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-notice-copy-before-$Palette.png" -WindowName "notice-copy-before-$Palette.png"
        Add-SummaryLine "- Notice copy before ($Palette): saved notice-copy-before-$Palette.png."

        $copyEl = Wait-WindowElementByName -Handle $run.Handle -Name 'Copy failure reason' -ControlTypeName 'Button' -TimeoutSeconds 5.0
        if ($null -eq $copyEl) {
            Add-Failure "Hints and notices ($Palette): copy button was not found."
        } else {
            $center = Get-ElementCenter -Element $copyEl
            if ($null -ne $center) {
                Send-ScreenClick -Handle $run.Handle -X $center.X -Y $center.Y
                Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-notice-copy-after-$Palette.png" -WindowName "notice-copy-after-$Palette.png"
                Add-SummaryLine "- Notice copy after ($Palette): saved notice-copy-after-$Palette.png."
                $clip = Get-Clipboard -Raw -ErrorAction SilentlyContinue
                $expected = 'Agent error: The agent stopped before the turn ended.'
                if ($clip -ne $expected) {
                    Add-Failure "Hints and notices ($Palette): clipboard was '$clip', expected '$expected'."
                }
            }
        }

        $toggleEl = Wait-WindowElementByName -Handle $run.Handle -Name 'Hide sidebar' -ControlTypeName 'Button' -TimeoutSeconds 5.0
        if ($null -eq $toggleEl) {
            Add-Failure "Hints and notices ($Palette): Hide sidebar button was not found."
        } else {
            $center = Get-ElementCenter -Element $toggleEl
            if ($null -ne $center) {
                Send-ScreenHover -Handle $run.Handle -X $center.X -Y $center.Y -WaitMilliseconds 900
                Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-hint-pointer-$Palette.png" -WindowName "hint-pointer-$Palette.png"
                Add-SummaryLine "- Hint by pointer ($Palette): saved hint-pointer-$Palette.png."
            }
        }

        $metrics = Get-WindowMetrics -Handle $run.Handle
        $awayX = $metrics.PhysicalClientX + [int]([Math]::Round($metrics.ClientWidth / 2.0))
        $awayY = $metrics.PhysicalClientY + [int]([Math]::Round($metrics.ClientHeight / 2.0))
        Send-ScreenHover -Handle $run.Handle -X $awayX -Y $awayY -WaitMilliseconds 200
        $focusedHint = $false
        for ($step = 1; $step -le 24; $step++) {
            [void](Send-Keys -Handle $run.Handle -Keys '{TAB}')
            Start-Sleep -Milliseconds 180
            $focused = Get-RealFocusedElement -ProcessId $run.Process.Id
            if ($null -ne $focused -and ($focused.Name -eq 'Hide sidebar' -or $focused.Name -eq 'Show work panel' -or $focused.Name -eq 'Minimize window')) {
                $focusedHint = $true
                break
            }
        }
        if (-not $focusedHint) {
            Add-Failure "Hints and notices ($Palette): Tab did not focus a sign-only control."
        }
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-hint-key-$Palette.png" -WindowName "hint-key-$Palette.png"
        Add-SummaryLine "- Hint by key ($Palette): saved hint-key-$Palette.png."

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
    Start-Sleep -Milliseconds 350
    $before = Get-WindowMetrics -Handle $Handle
    $zoomedBefore = [AppWindowRunNative]::IsZoomed($Handle)
    if ($zoomedBefore) {
        Add-Failure 'Top bar double click: window started already maximized.'
        return
    }
    $freeX = [Math]::Max(360.0, [Math]::Round($before.LogicalWidth * 0.55))
    $freeY = 18.0
    if (-not (Send-LogicalDoubleClick -Handle $Handle -LogicalX $freeX -LogicalY $freeY)) {
        Add-Failure 'Top bar double click: runner did not send the first double click.'
        return
    }
    $afterMax = Get-WindowMetrics -Handle $Handle
    $zoomedAfterMax = [AppWindowRunNative]::IsZoomed($Handle)
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName 'screen-top-bar-maximized.png' -WindowName 'top-bar-maximized.png'
    if (-not $zoomedAfterMax -or $afterMax.LogicalWidth -le $before.LogicalWidth -or $afterMax.LogicalHeight -le $before.LogicalHeight) {
        Add-Failure "Top bar double click: window did not maximize (zoomed=$zoomedAfterMax, before=$($before.LogicalWidth)x$($before.LogicalHeight), after=$($afterMax.LogicalWidth)x$($afterMax.LogicalHeight))."
        return
    }
    Add-SummaryLine "- Top bar double click maximize: zoomed=$zoomedAfterMax ($($before.LogicalWidth)x$($before.LogicalHeight) -> $($afterMax.LogicalWidth)x$($afterMax.LogicalHeight))."
    $restoreX = [Math]::Max(360.0, [Math]::Round($afterMax.LogicalWidth * 0.55))
    if (-not (Send-LogicalDoubleClick -Handle $Handle -LogicalX $restoreX -LogicalY $freeY)) {
        Add-Failure 'Top bar double click: runner did not send the second double click.'
        return
    }
    $afterRestore = Get-WindowMetrics -Handle $Handle
    $zoomedAfterRestore = [AppWindowRunNative]::IsZoomed($Handle)
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName 'screen-top-bar-restored.png' -WindowName 'top-bar-restored.png'
    $tolerance = 4
    $sameWidth = [Math]::Abs($afterRestore.LogicalWidth - $before.LogicalWidth) -le $tolerance
    $sameHeight = [Math]::Abs($afterRestore.LogicalHeight - $before.LogicalHeight) -le $tolerance
    $sameX = [Math]::Abs($afterRestore.BoundsX - $before.BoundsX) -le $tolerance
    $sameY = [Math]::Abs($afterRestore.BoundsY - $before.BoundsY) -le $tolerance
    if ($zoomedAfterRestore -or -not ($sameWidth -and $sameHeight -and $sameX -and $sameY)) {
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
