$TopBarDragSteps = 10
$TopBarDragSettleMilliseconds = 400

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

function Find-SidebarToggleElement {
    param([IntPtr]$Handle)
    $toggle = Find-WindowElementById -Handle $Handle -AutomationId 'sidebar-toggle'
    if ($null -ne $toggle -and (Test-ElementHasValidBounds -Element $toggle)) {
        return $toggle
    }
    $found = @(Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Button' -NameContains 'sidebar')
    foreach ($candidate in $found) {
        if (Test-ElementHasValidBounds -Element $candidate) {
            return $candidate
        }
    }
    return $null
}

function Wait-SidebarToggleElement {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 10.0)
    Initialize-UiAutomationTypes
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        return (Find-SidebarToggleElement -Handle $Handle)
    }
}

function Get-ElementCenterPoint {
    param($Element)
    $bounds = Get-ElementBounds -Element $Element
    if ($null -eq $bounds) { return $null }
    return [pscustomobject]@{
        X = [int][Math]::Round($bounds.Left + $bounds.Width / 2.0)
        Y = [int][Math]::Round($bounds.Top + $bounds.Height / 2.0)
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
    try {
        if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
            Add-SummaryLine '- Top bar drag (08 B11, A5): runner did not leave the welcome gate.'
            Add-Failure 'Top bar drag (08 B11, A5): Leave-WelcomeGate failed.'
            return
        }
        $toggleInitial = Wait-SidebarToggleElement -Handle $run.Handle -TimeoutSeconds 10.0
        if ($null -eq $toggleInitial) {
            Add-SummaryLine '- Top bar drag (08 B11, A5): sidebar-toggle control was not found via UI Automation.'
            Add-Failure 'Top bar drag (08 B11, A5): sidebar-toggle control was not found.'
            return
        }

        $before = Get-WindowMetrics -Handle $run.Handle
        $pointsResult = Invoke-WindowPictureCheck -Arguments @(
            'drag-points',
            [string]$before.PhysicalClientX,
            [string]$before.PhysicalClientY,
            [string]$before.ClientWidth,
            [string]$before.ClientHeight,
            [string]$before.Dpi
        )
        if ($pointsResult.ExitCode -ne 0) {
            Add-Failure "Top bar drag (08 B11, A5): drag-points failed ($($pointsResult.Output))."
            return
        }
        $parts = $pointsResult.Output -split '\s+'
        $freeX = [int]$parts[0]
        $freeY = [int]$parts[1]
        $dx = [int]$parts[4]
        $dy = [int]$parts[5]

        $sentFree = Send-TopBarDrag -Handle $run.Handle -StartX $freeX -StartY $freeY -EndX ($freeX + $dx) -EndY ($freeY + $dy)
        if (-not $sentFree) {
            Add-SummaryLine '- Top bar drag (08 B11, A5): runner could not send synthetic pointer input. Continuing.'
            return
        }
        Start-Sleep -Milliseconds $TopBarDragSettleMilliseconds
        $afterFree = Get-WindowMetrics -Handle $run.Handle
        $freeVerdict = Invoke-WindowPictureCheck -Arguments @(
            'drag-verdict',
            'moved',
            [string]$before.Left,
            [string]$before.Top,
            [string]$afterFree.Left,
            [string]$afterFree.Top
        )
        Add-SummaryLine "- Top bar drag (08 B11, A5): free top bar drag $($freeVerdict.Output)."
        if ($freeVerdict.ExitCode -ne 0) {
            Add-Failure "Top bar drag (08 B11, A5): sent free top bar drag did not move the window ($($freeVerdict.Output))."
            return
        }

        $toggleAfter = Wait-SidebarToggleElement -Handle $run.Handle -TimeoutSeconds 5.0
        $ctrlPt = if ($null -ne $toggleAfter) { Get-ElementCenterPoint -Element $toggleAfter } else { $null }
        if ($null -eq $ctrlPt) {
            Add-Failure 'Top bar drag (08 B11, A5): sidebar-toggle control was not found after move.'
            return
        }
        $sentCtrl = Send-TopBarDrag -Handle $run.Handle -StartX $ctrlPt.X -StartY $ctrlPt.Y -EndX ($ctrlPt.X + $dx) -EndY ($ctrlPt.Y + $dy)
        if (-not $sentCtrl) {
            Add-Failure 'Top bar drag (08 B11, A5): runner did not send the drag starting on sidebar-toggle.'
            return
        }
        Start-Sleep -Milliseconds $TopBarDragSettleMilliseconds
        $afterCtrl = Get-WindowMetrics -Handle $run.Handle
        $ctrlVerdict = Invoke-WindowPictureCheck -Arguments @(
            'drag-verdict',
            'stayed',
            [string]$afterFree.Left,
            [string]$afterFree.Top,
            [string]$afterCtrl.Left,
            [string]$afterCtrl.Top
        )
        Add-SummaryLine "- Top bar control drag (08 B11, A5): drag at sidebar-toggle (uia) $($ctrlVerdict.Output)."
        if ($ctrlVerdict.ExitCode -ne 0) {
            Add-Failure "Top bar drag (08 B11, A5): drag starting on sidebar-toggle moved the window ($($ctrlVerdict.Output))."
        }
    } finally {
        Update-ServerProcesses -Run $run
        Report-ServerBeforeClose -Run $run -Label 'Top bar drag close'
        [void](Invoke-CloseAndReport -Run $run -Label 'Top bar drag close')
    }
}
