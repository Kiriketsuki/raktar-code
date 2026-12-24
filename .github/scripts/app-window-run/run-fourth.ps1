function Invoke-FourthRun {
    param($Successful, $FirstResult, [string]$ArtifactRoot)
    $localAppData = $FirstResult.LocalAppData
    $placementPath = $FirstResult.PlacementPath
    Write-PlacementFile -Path $placementPath -Values $NarrowPlacement
    Add-SummaryLine "- Placement set before fourth start: x=$($NarrowPlacement.X), y=$($NarrowPlacement.Y), width=$($NarrowPlacement.Width), height=$($NarrowPlacement.Height), maximized=$($NarrowPlacement.Maximized) (700 logical pixels wide)."
    $run = Start-AppRun -Tag 'run4' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Fourth start'
        return
    }
    Add-SummaryLine "- Fourth start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        $sizeMatches = ($metrics.LogicalWidth -eq $NarrowPlacement.Width) -and ($metrics.LogicalHeight -eq $NarrowPlacement.Height)
        Add-SummaryLine "- Narrow window size: $($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (client physical $($metrics.ClientWidth) x $($metrics.ClientHeight), dpi $($metrics.Dpi)). Expected: $($NarrowPlacement.Width) x $($NarrowPlacement.Height). Matches: $sizeMatches."
        if (-not $sizeMatches) {
            Add-Failure "Fourth start: window size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) does not equal the narrow placement $($NarrowPlacement.Width) x $($NarrowPlacement.Height)."
        }
    } catch {
        Add-Failure "Fourth start: could not measure the window: $($_.Exception.Message)"
    }
    try {
        if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
            Add-Failure 'Fourth start: the runner did not leave the welcome gate.'
        }
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-narrow.png' -WindowName 'window-narrow.png'
        Add-SummaryLine '- Narrow pictures: screen-narrow.png and window-narrow.png.'
    } catch {
        Add-Failure "Narrow pictures failed: $($_.Exception.Message)"
    }
    $sent = Send-OverlayToggleKey -Handle $run.Handle
    if ($sent) {
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-narrow-open.png' -WindowName 'window-narrow-open.png'
            Add-SummaryLine '- Narrow open overlay pictures: screen-narrow-open.png and window-narrow-open.png.'
            Save-SettingsScreenshots -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'settings-strip-narrow' -Points @(40, ($NarrowPlacement.Height - 20))
        } catch {
            Add-Failure "Narrow open overlay pictures failed: $($_.Exception.Message)"
        }
    } else {
        Add-SummaryLine '- Narrow open overlay picture: skipped because the runner did not send the key press.'
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Fourth close'
    $close = Invoke-CloseAndReport -Run $run -Label 'Fourth close'
    Test-SecondPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot -ArtifactName 'window-placement-after-narrow-run.json' -Heading 'Placement file after narrow close' -Expected $NarrowPlacement
    return ($close.AppEnded -and $close.ServersEnded)
}
