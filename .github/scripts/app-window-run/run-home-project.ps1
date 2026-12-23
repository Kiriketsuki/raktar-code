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
    $sent = Send-DraftLines -Handle $run.Handle -Keys $DraftThreeLinesKeys
    if ($sent) {
        Start-Sleep -Milliseconds $DraftTypeSettleMilliseconds
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-draft-three-lines-light.png' -WindowName 'draft-three-lines-light.png'
            Add-SummaryLine '- Draft three lines light pictures: draft-three-lines-light.png and screen-draft-three-lines-light.png.'
        } catch {
            Add-Failure "Draft three lines light pictures failed: $($_.Exception.Message)"
        }
    } else {
        Add-SummaryLine '- Draft three lines light picture: skipped because the runner did not send the key presses.'
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Prepared project close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Prepared project close')
    Invoke-PreparedDraftDarkRun -Successful $Successful -ArtifactRoot $ArtifactRoot
}

function Invoke-PreparedDraftDarkRun {
    param($Successful, [string]$ArtifactRoot)
    $prepareExe = Join-Path $RepoRoot $PrepareHomeRelativePath
    $base = Join-Path $RunRoot 'prepared-draft-dark'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    New-Item -ItemType Directory -Force -Path $localAppData, $workspace | Out-Null
    & $prepareExe $stateHome $workspace
    if ($LASTEXITCODE -ne 0) {
        Add-Failure "Prepared dark state home: the helper failed with exit code $LASTEXITCODE."
        return
    }
    [void](Write-DarkPreferences -StateHome $stateHome)
    $run = Start-AppRun -Tag 'run-draft-dark' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Prepared dark draft start'
        return
    }
    Add-SummaryLine "- Prepared dark draft start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-draft-empty-dark.png' -WindowName 'draft-empty-dark.png'
        Add-SummaryLine '- Draft empty dark pictures: draft-empty-dark.png and screen-draft-empty-dark.png.'
    } catch {
        Add-Failure "Draft empty dark pictures failed: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Prepared dark draft close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Prepared dark draft close')
}
