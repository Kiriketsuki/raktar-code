function Leave-WelcomeGate {
    param([IntPtr]$Handle)
    $sent = Send-DraftLines -Handle $Handle -Keys '{ENTER}'
    if ($sent) {
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    }
    return $sent
}

function Invoke-WelcomeGateSmallDarkRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'welcome-gate-small-dark'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    [void](Write-DarkPreferences -StateHome $stateHome)
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $WelcomeGateSmallPlacement
    $run = Start-AppRun -Tag 'run-welcome-gate-small-dark' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Welcome gate small dark start'
        return
    }
    Add-SummaryLine "- Welcome gate small dark start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-welcome-gate-small-dark.png' -WindowName 'window-welcome-gate-small-dark.png'
        Add-SummaryLine '- Welcome gate small dark pictures: welcome-gate-small-dark.png and screen-welcome-gate-small-dark.png.'
    } catch {
        Add-Failure "Welcome gate small dark pictures failed: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Welcome gate small dark close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Welcome gate small dark close')
}
