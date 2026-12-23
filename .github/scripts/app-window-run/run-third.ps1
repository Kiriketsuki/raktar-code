function Invoke-ThirdRun {
    param($Successful, $FirstResult, [string]$ArtifactRoot)
    $localAppData = $FirstResult.LocalAppData
    $placementPath = $FirstResult.PlacementPath
    Write-PlacementFile -Path $placementPath -Values $OffDisplayPlacement
    Add-SummaryLine "- Placement set before third start: x=$($OffDisplayPlacement.X), y=$($OffDisplayPlacement.Y), width=$($OffDisplayPlacement.Width), height=$($OffDisplayPlacement.Height), maximized=$($OffDisplayPlacement.Maximized) (outside every display)."
    $run = Start-AppRun -Tag 'run3' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Third start'
        if (Test-Path -LiteralPath $placementPath) {
            Copy-Item -LiteralPath $placementPath -Destination (Join-Path $ArtifactRoot 'window-placement.json') -Force
        }
        return
    }
    Add-SummaryLine "- Third start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        $defaultMatches = ($metrics.LogicalWidth -eq $FirstResult.DefaultWidth) -and ($metrics.LogicalHeight -eq $FirstResult.DefaultHeight)
        Add-SummaryLine "- Third window size: $($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (client physical $($metrics.ClientWidth) x $($metrics.ClientHeight), outer physical $($metrics.OuterWidth) x $($metrics.OuterHeight), dpi $($metrics.Dpi)). Default size from first start: $($FirstResult.DefaultWidth) x $($FirstResult.DefaultHeight). Matches: $defaultMatches."
        if (-not $defaultMatches) {
            Add-Failure "Third start: window size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) does not match the default size $($FirstResult.DefaultWidth) x $($FirstResult.DefaultHeight)."
        }
    } catch {
        Add-Failure "Third start: could not measure the window: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Third close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Third close')
    [void](Save-RunPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot -ArtifactName 'window-placement.json' -Heading 'Placement file after third close')
}
