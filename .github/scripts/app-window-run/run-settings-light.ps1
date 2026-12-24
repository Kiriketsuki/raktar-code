function Invoke-SettingsLightRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'settings-light'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $placement = @{ X = 60; Y = 40; Width = 800; Height = 380; Maximized = $false }
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $placement
    $run = Start-AppRun -Tag 'run-settings-light' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Settings light start'
        return
    }
    Add-SummaryLine "- Settings light start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-Failure 'Settings light start: the runner did not leave the welcome gate.'
    }
    Save-SettingsScreenshots -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'settings-basic-light' -Points @(40, ($placement.Height - 20))
    if (Send-Keys -Handle $run.Handle -Keys '{TAB}') {
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-focus-mark-light.png' -WindowName 'window-focus-mark-light.png'
            Add-SummaryLine '- Focus mark light pictures: screen-focus-mark-light.png and window-focus-mark-light.png.'
        } catch {
            Add-Failure "Focus mark light pictures failed: $($_.Exception.Message)"
        }
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Settings light close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Settings light close')
}
