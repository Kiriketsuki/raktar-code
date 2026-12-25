$TopBarDragDeltaXLogical = 80.0
$TopBarDragDeltaYLogical = 50.0
$TopBarDragSteps = 10
$TopBarDragSettleMilliseconds = 400
$SidebarToggleCenterXLogical = 23.0

function Send-TopBarDrag {
    param(
        [IntPtr]$Handle,
        [int]$StartX,
        [int]$StartY,
        [int]$EndX,
        [int]$EndY
    )
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        return [AppWindowRunNative]::SendMouseDrag($StartX, $StartY, $EndX, $EndY, $TopBarDragSteps)
    } catch {
        return $false
    }
}

function Get-SidebarToggleScreenPoint {
    param([IntPtr]$Handle, $Metrics)
    $toggle = Find-WindowElementById -Handle $Handle -AutomationId 'sidebar-toggle'
    if ($null -eq $toggle) {
        $found = @(Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Button' -NameContains 'sidebar')
        if ($found.Count -gt 0) {
            $toggle = $found[0]
        }
    }
    if ($null -ne $toggle) {
        $bounds = Get-ElementBounds -Element $toggle
        if ($null -ne $bounds) {
            return [pscustomobject]@{
                X = [int][Math]::Round($bounds.Left + $bounds.Width / 2.0)
                Y = [int][Math]::Round($bounds.Top + $bounds.Height / 2.0)
                Source = 'uia'
            }
        }
    }
    $scale = $Metrics.Dpi / 96.0
    return [pscustomobject]@{
        X = [int][Math]::Round($Metrics.PhysicalClientX + $SidebarToggleCenterXLogical * $scale)
        Y = [int][Math]::Round($Metrics.PhysicalClientY + ($TopBarHeightLogical / 2.0) * $scale)
        Source = 'layout'
    }
}

function Invoke-TopBarDragRun {
    param($Successful, [string]$ArtifactRoot)
    $dragRoot = Join-Path $RunRoot 'drag-run'
    $localAppData = Join-Path $dragRoot 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $stateHome | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $RestorePlacement

    $run = Start-AppRun -Tag 'drag-run' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Top bar drag (08 B11, A5)'
        return
    }
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-SummaryLine '- Top bar drag (08 B11, A5): skipped because the runner did not leave the welcome gate.'
        Update-ServerProcesses -Run $run
        Report-ServerBeforeClose -Run $run -Label 'Top bar drag close'
        [void](Invoke-CloseAndReport -Run $run -Label 'Top bar drag close')
        return
    }
    [void](Wait-ClickableAppNode -Handle $run.Handle -AutomationId 'sidebar-toggle' -TimeoutSeconds 10.0)

    $before = Get-WindowMetrics -Handle $run.Handle
    $scale = $before.Dpi / 96.0
    $freeX = [int][Math]::Round($before.PhysicalClientX + ($before.LogicalWidth / 2.0) * $scale)
    $freeY = [int][Math]::Round($before.PhysicalClientY + ($TopBarHeightLogical / 2.0) * $scale)
    $dx = [int][Math]::Round($TopBarDragDeltaXLogical * $scale)
    $dy = [int][Math]::Round($TopBarDragDeltaYLogical * $scale)

    $sentFree = Send-TopBarDrag -Handle $run.Handle -StartX $freeX -StartY $freeY -EndX ($freeX + $dx) -EndY ($freeY + $dy)
    Start-Sleep -Milliseconds $TopBarDragSettleMilliseconds
    $afterFree = Get-WindowMetrics -Handle $run.Handle
    $freeMoved = ($afterFree.Left -ne $before.Left) -or ($afterFree.Top -ne $before.Top)

    if (-not $sentFree -or -not $freeMoved) {
        Add-SummaryLine "- Top bar drag (08 B11, A5): runner could not move the window with synthetic top-bar drag (sent=$sentFree, stayed at ($($before.Left), $($before.Top))). Continuing."
    } else {
        Add-SummaryLine "- Top bar drag (08 B11, A5): free top bar drag moved window from ($($before.Left), $($before.Top)) to ($($afterFree.Left), $($afterFree.Top))."
        $ctrlPt = Get-SidebarToggleScreenPoint -Handle $run.Handle -Metrics $afterFree
        $sentCtrl = Send-TopBarDrag -Handle $run.Handle -StartX $ctrlPt.X -StartY $ctrlPt.Y -EndX ($ctrlPt.X + $dx) -EndY ($ctrlPt.Y + $dy)
        Start-Sleep -Milliseconds $TopBarDragSettleMilliseconds
        $afterCtrl = Get-WindowMetrics -Handle $run.Handle
        $ctrlMoved = ($afterCtrl.Left -ne $afterFree.Left) -or ($afterCtrl.Top -ne $afterFree.Top)
        if (-not $sentCtrl) {
            Add-SummaryLine "- Top bar control drag (08 B11, A5): runner did not send the drag at sidebar-toggle ($($ctrlPt.Source)). Continuing."
        } elseif ($ctrlMoved) {
            Add-SummaryLine "- Top bar control drag (08 B11, A5): drag at sidebar-toggle ($($ctrlPt.Source)) moved window from ($($afterFree.Left), $($afterFree.Top)) to ($($afterCtrl.Left), $($afterCtrl.Top))."
            Add-Failure "Top bar drag (08 B11, A5): drag starting on sidebar-toggle moved the window from ($($afterFree.Left), $($afterFree.Top)) to ($($afterCtrl.Left), $($afterCtrl.Top))."
        } else {
            Add-SummaryLine "- Top bar control drag (08 B11, A5): drag at sidebar-toggle ($($ctrlPt.Source)) kept window at ($($afterCtrl.Left), $($afterCtrl.Top))."
        }
    }

    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Top bar drag close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Top bar drag close')
}
