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
