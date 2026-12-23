function Invoke-PreparedHomeRun {
    param($Successful, [string]$ArtifactRoot)
    $prepareExe = Join-Path $RepoRoot $PrepareHomeRelativePath
    $base = Join-Path $RunRoot 'prepared-home'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    New-Item -ItemType Directory -Force -Path $localAppData, $workspace | Out-Null
    & $prepareExe $stateHome $workspace
    if ($LASTEXITCODE -ne 0) {
        Add-Failure "Prepared state home: the helper failed with exit code $LASTEXITCODE."
        return
    }
    Add-SummaryLine "- Prepared state home: one project and one thread written at $stateHome."
    $run = Start-AppRun -Tag 'run-home-project' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Prepared project start'
        return
    }
    Add-SummaryLine "- Prepared project start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-home-project.png' -WindowName 'home-project.png'
        Add-SummaryLine '- Project pictures: home-project.png and screen-home-project.png.'
    } catch {
        Add-Failure "Project pictures failed: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Prepared project close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Prepared project close')
}
