function Initialize-ArtifactPrograms {
    $appExe = $AppProgramPath
    $serverExe = $ServerProgramPath
    $fakeAgentExe = $FakeAgentProgramPath
    if (-not (Test-Path -LiteralPath $appExe)) {
        throw "The app program is missing at $appExe."
    }
    if (-not (Test-Path -LiteralPath $serverExe)) {
        throw "The server program is missing at $serverExe."
    }
    if (-not (Test-Path -LiteralPath $fakeAgentExe)) {
        throw "The fake agent program is missing at $fakeAgentExe."
    }
    if (-not (Test-Path -LiteralPath $WindowPictureCheckPath)) {
        throw "The window picture check program is missing at $WindowPictureCheckPath."
    }
    if (-not (Test-Path -LiteralPath $ConsoleWindowWatchPath)) {
        throw "The console window watch program is missing at $ConsoleWindowWatchPath."
    }
    Copy-Item -LiteralPath $appExe -Destination (Join-Path $ProgramDir 'raktar.exe') -Force
    Copy-Item -LiteralPath $serverExe -Destination (Join-Path $ProgramDir 'raktar-server.exe') -Force
    Copy-Item -LiteralPath $fakeAgentExe -Destination (Join-Path $ProgramDir 'raktar-fake-agent.exe') -Force
}

function Find-VisibleAttempt {
    for ($index = 0; $index -lt $Attempts.Count; $index++) {
        $attempt = $Attempts[$index]
        $attemptNumber = $index + 1
        $localAppData = Join-Path $RunRoot "attempt-$attemptNumber\localappdata"
        New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
        $run = Start-AppRun -Tag "attempt-$attemptNumber" -LocalAppData $localAppData -ExtraEnv $attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
        if ($run.Visible) {
            Add-SummaryLine "- Visible window: attempt $attemptNumber ($($attempt.Name)) at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
            return @{ Run = $run; LocalAppData = $localAppData; AttemptNumber = $attemptNumber; Attempt = $attempt }
        }
        $state = 'the app process is still running.'
        if (Test-ProcessEnded $run.Process) {
            $state = "the app process ended with exit code $(Get-ExitCode $run.Process)."
        }
        $titleMismatch = Get-TitleMismatchText -Title $run.Title
        Add-SummaryLine "- Attempt $attemptNumber ($($attempt.Name)): no visible window within $WindowWaitSeconds seconds. $state$titleMismatch"
        Stop-AppRun -Run $run -Reason "Attempt $attemptNumber"
        $output = Complete-AppOutput -Run $run
        Add-SummaryLine 'App output:'
        Add-OutputToSummary $output.Combined
        Add-Failure "Attempt $attemptNumber ($($attempt.Name)): no visible window with title '$ExpectedTitle' within $WindowWaitSeconds seconds. $state$titleMismatch"
    }
    return $null
}

function Invoke-ExamplePictures {
    param([string]$ArtifactRoot)
    if ($script:PackageProgramsDir) {
        Add-SummaryLine '- Example pictures: skipped in package mode.'
        return
    }
    Invoke-TimelinePictures -ArtifactRoot $ArtifactRoot
    Invoke-ScrollBarsPicturesRun -ArtifactRoot $ArtifactRoot
    Invoke-WorkPanelPictures -ArtifactRoot $ArtifactRoot
}

function Invoke-AppWindowRun {
    Add-SummaryLine '# App window run'
    Add-SummaryLine ''
    $branch = $env:GITHUB_REF_NAME
    if (-not $branch) {
        $branch = $env:GITHUB_REF
    }
    Add-SummaryLine "- Branch: $branch"
    Add-SummaryLine "- Head SHA: $($env:GITHUB_SHA)"
    Add-SummaryLine ''
    Initialize-ArtifactPrograms
    $successful = Find-VisibleAttempt
    if ($null -eq $successful) {
        Add-Failure "The runner did not draw a GPUI window in $($Attempts.Count) attempts. This is a valid runner limit. See the app output above."
        return
    }
    if ((Get-ShortRunMode) -eq 'only') {
        Update-ServerProcesses -Run $successful.Run
        [void](Invoke-CloseAndReport -Run $successful.Run -Label 'Attempt probe close')
        Invoke-ConsoleWatcherSelfTest
        Invoke-ShortRun -Successful $successful -ArtifactRoot $ArtifactDir
        return
    }
    $first = Invoke-FirstRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ConsoleWatcherSelfTest
    if (-not $first.Passed) {
        Add-SummaryLine '- Second start: skipped because the first run did not pass every check.'
        Invoke-ExamplePictures -ArtifactRoot $ArtifactDir
        return
    }
    $secondCompleted = Invoke-SecondRun -Successful $successful -FirstResult $first -ArtifactRoot $ArtifactDir
    if (-not $secondCompleted) {
        Add-SummaryLine '- Third start: skipped because the second run did not complete.'
        Invoke-ExamplePictures -ArtifactRoot $ArtifactDir
        return
    }
    Invoke-ThirdRun -Successful $successful -FirstResult $first -ArtifactRoot $ArtifactDir
    Invoke-FourthRun -Successful $successful -FirstResult $first -ArtifactRoot $ArtifactDir
    Invoke-FatalStartupRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-TopBarDragRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-WindowFrameAndClockRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-WelcomeGateReadyRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-WelcomeGateSettingsNoticeRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-PreparedHomeRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-DraftRowsRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-SidebarDiscardPicturesRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-FirstSendRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-SettingsLightRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-SettingsSearchLightRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-SettingsSearchDarkRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-KeyboardBindingsPicturesRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ProvidersLightRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ProvidersDarkEmptyNameRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ProvidersNarrowRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ChooserDraftLightRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ChooserModesDarkRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ChooserNoticeRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ThreadActionsRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-FolderDialogChooseRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-FolderDialogCancelRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-FileDiffPicturesRun -Successful $successful -ArtifactRoot $ArtifactDir
    Invoke-ShortRun -Successful $successful -ArtifactRoot $ArtifactDir
    if (Test-QuietWaitEnabled) {
        Invoke-QuietWaitRun -Successful $successful -ArtifactRoot $ArtifactDir
    } else {
        Add-SummaryLine '- Quiet connection wait (305s): skipped (quiet_wait=false).'
    }
    Invoke-ExamplePictures -ArtifactRoot $ArtifactDir
}

function Invoke-CleanupRuns {
    foreach ($run in $script:LiveRuns) {
        try {
            Stop-ProcessSilently -Process $run.Process -Tree
            foreach ($server in $run.ServerInfo) {
                Stop-ProcessSilently -Process $server.Process
            }
            if (-not $run.LogsWritten) {
                [void](Complete-AppOutput -Run $run)
            }
        } catch {
            Add-Failure "Cleanup failed for $($run.Tag): $($_.Exception.Message)"
        }
    }
}

function Copy-CurrentPlacement {
    $finalPlacement = Join-Path $ArtifactDir 'window-placement.json'
    if ($null -ne $script:CurrentPlacementPath -and (Test-Path -LiteralPath $script:CurrentPlacementPath) -and (-not (Test-Path -LiteralPath $finalPlacement))) {
        Copy-Item -LiteralPath $script:CurrentPlacementPath -Destination $finalPlacement -Force
    }
}

function Complete-RunCleanup {
    Invoke-CleanupRuns
    Copy-CurrentPlacement
    [void](Write-SummaryArtifactFile)
    $secretScan = Protect-LogsFromSecrets
    Add-SummaryLine ''
    Add-SummaryLine '## Checks'
    Add-SummaryLine ''
    if ($script:Failures.Count -eq 0) {
        Add-SummaryLine '- Outcome: PASS'
        $exitCode = 0
    } else {
        Add-SummaryLine '- Outcome: FAIL'
        Add-SummaryLine '- Failures:'
        foreach ($failure in $script:Failures) {
            Add-SummaryLine "  - $failure"
        }
        $exitCode = 1
    }
    Add-SummaryLine "- Secret scan: $($secretScan.Found) secret values in $($secretScan.LogCount) files (logs and summary)."
    try {
        Write-RunSummary
    } catch {
        Write-Host "Could not write the run summary: $(Protect-SensitiveText -Text $_.Exception.Message)"
        $exitCode = 1
    }
    return $exitCode
}
