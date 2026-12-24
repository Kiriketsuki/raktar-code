function Invoke-FirstRun {
    param($Successful, [string]$ArtifactRoot)
    $run = $Successful.Run
    $localAppData = $Successful.LocalAppData
    $placementPath = Join-Path (Join-Path $localAppData 'raktar-code') 'window-placement.json'
    $script:CurrentPlacementPath = $placementPath
    Add-SummaryLine "- Title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    Add-SummaryLine "- Waited $SettleSeconds seconds after the window became visible."
    $defaultMetrics = $null
    try {
        $defaultMetrics = Get-WindowMetrics -Handle $run.Handle
        Add-SummaryLine "- Window size: $($defaultMetrics.LogicalWidth) x $($defaultMetrics.LogicalHeight) logical pixels (client physical $($defaultMetrics.ClientWidth) x $($defaultMetrics.ClientHeight), outer physical $($defaultMetrics.OuterWidth) x $($defaultMetrics.OuterHeight), dpi $($defaultMetrics.Dpi))."
    } catch {
        Add-Failure "First start: could not measure the window: $($_.Exception.Message)"
    }
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen.png' -WindowName 'window.png'
        Add-SummaryLine '- Pictures: screen.png and window.png.'
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-home-empty.png' -WindowName 'home-empty.png'
        Add-SummaryLine '- Empty home pictures: home-empty.png and screen-home-empty.png.'
        if (Send-HomeAddClick -Handle $run.Handle) {
            Start-Sleep -Milliseconds 500
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-add-step-empty.png' -WindowName 'add-step-empty.png'
            Add-SummaryLine '- Add step pictures: add-step-empty.png and screen-add-step-empty.png.'
        } else {
            Add-Failure 'Add step picture: the runner did not click the home add control.'
        }
    } catch {
        Add-Failure "Pictures failed: $($_.Exception.Message)"
        Add-SummaryLine "- Pictures: not saved. $($_.Exception.Message)"
    }
    $secondStartPassed = Invoke-SecondStartCheck -Run $run -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -RepoRootPath $RepoRoot
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'First close'
    $close = Invoke-CloseAndReport -Run $run -Label 'First close'
    $placement = Save-RunPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot -ArtifactName 'window-placement-first-run.json' -Heading 'Placement file after first close'
    $passed = $close.AppEnded -and $close.ServersEnded -and ($close.ExitCode -eq 0) -and ($null -ne $placement) -and ($null -ne $defaultMetrics) -and $secondStartPassed
    return [pscustomobject]@{
        Passed = $passed
        LocalAppData = $localAppData
        PlacementPath = $placementPath
        Placement = $placement
        DefaultWidth = $defaultMetrics.LogicalWidth
        DefaultHeight = $defaultMetrics.LogicalHeight
    }
}

function Send-HomeAddClick {
    param([IntPtr]$Handle)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $sidebarWidth = 256.0
        $topBarHeight = 36.0
        $controlOffsetY = 27.0
        $logicalX = $sidebarWidth + (($metrics.LogicalWidth - $sidebarWidth) / 2.0)
        $logicalY = $topBarHeight + (($metrics.LogicalHeight - $topBarHeight) / 2.0) + $controlOffsetY
        $origin = [AppWindowRunNative+WindowPoint]::new()
        if (-not [AppWindowRunNative]::ClientToScreen($Handle, [ref]$origin)) {
            return $false
        }
        $x = $origin.X + [int][Math]::Round($logicalX * $scale)
        $y = $origin.Y + [int][Math]::Round($logicalY * $scale)
        if (-not [AppWindowRunNative]::SetCursorPos($x, $y)) {
            return $false
        }
        Start-Sleep -Milliseconds 100
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 50
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        return $true
    } catch {
        return $false
    }
}
