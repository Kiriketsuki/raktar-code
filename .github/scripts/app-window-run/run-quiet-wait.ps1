$QuietWaitBaseName = 'quiet-wait'
$QuietWaitStepLabel = 'Quiet connection wait (305s)'
$QuietWaitPlacement = @{ X = 60; Y = 40; Width = 1000; Height = 720; Maximized = $false }

function Test-QuietWaitEnabled {
    $raw = [string]$env:APP_WINDOW_RUN_QUIET_WAIT
    return ($raw.Trim().ToLowerInvariant() -eq 'true')
}

function Test-NoConnectionNoticeVisible {
    param([IntPtr]$Handle, [string]$PhaseLabel)
    foreach ($label in @('Reconnecting', 'Failed', 'Retry')) {
        $node = Find-WindowElementByName -Handle $Handle -Name $label -ControlTypeName ''
        if ($null -ne $node) {
            Add-Failure "${QuietWaitStepLabel}: unexpected connection control '$label' visible $PhaseLabel."
            return $false
        }
    }
    return $true
}

function Copy-QuietWaitServerLogs {
    param([string]$StateHome)
    $appLogDir = Join-Path $StateHome 'logs'
    if (-not (Test-Path -LiteralPath $appLogDir)) {
        return
    }
    $files = @(Get-ChildItem -LiteralPath $appLogDir -Filter 'server-log-*.log' -File -ErrorAction SilentlyContinue)
    foreach ($file in $files) {
        Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $LogDir "quiet-wait-$($file.Name)") -Force
    }
}

function Invoke-QuietWaitRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot $QuietWaitBaseName
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $appLogDir = Join-Path $stateHome 'logs'
    $reportFile = Join-Path $LogDir 'quiet-wait-trace.log'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $QuietWaitPlacement

    $run = Start-AppRun -Tag "run-$QuietWaitBaseName" -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading $QuietWaitStepLabel
        return
    }
    Add-SummaryLine ''
    Add-SummaryLine '## Quiet connection wait (02 B168 to B170, 14 B3, B139 to B141)'
    Add-SummaryLine ''
    Add-SummaryLine "- $QuietWaitStepLabel start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    try {
        Start-Sleep -Seconds $SettleSeconds
        Update-ServerProcesses -Run $run
        if ($run.ServerInfo.Count -ne 1) {
            Add-Failure "${QuietWaitStepLabel}: expected 1 server child process, found $($run.ServerInfo.Count)."
            return
        }
        $serverPid = [int]$run.ServerInfo[0].Id
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-quiet-wait-before.png' -WindowName 'quiet-wait-before.png'
        [void](Test-NoConnectionNoticeVisible -Handle $run.Handle -PhaseLabel 'before quiet wait')

        $checkLines = @(& $WindowPictureCheckPath quiet-wait `
            --app-pid $run.Process.Id `
            --server-pid $serverPid `
            --wait-seconds $QuietWaitSeconds `
            --sample-seconds $QuietWaitSampleSeconds `
            --log-dir $appLogDir `
            --report-file $reportFile 2>&1)
        $checkExit = $LASTEXITCODE
        $verdictLine = ($checkLines | ForEach-Object { ([string]$_).Trim() } | Where-Object { $_.Length -gt 0 }) -join ' '
        if ($checkExit -ne 0) {
            Add-Failure "${QuietWaitStepLabel}: quiet-wait check failed ($verdictLine)."
            Add-SummaryLine "- Quiet connection wait result: FAIL ($verdictLine)."
        } else {
            Add-SummaryLine "- Quiet connection wait result: $verdictLine."
        }

        if (Test-ProcessEnded -Process $run.Process) {
            Add-Failure "${QuietWaitStepLabel}: app process ended during the quiet wait."
            return
        }
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-quiet-wait-after.png' -WindowName 'quiet-wait-after.png'
        [void](Test-NoConnectionNoticeVisible -Handle $run.Handle -PhaseLabel 'after quiet wait')
        if (Leave-WelcomeGate -Handle $run.Handle) {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-quiet-wait-home.png' -WindowName 'quiet-wait-home.png'
            Add-SummaryLine '- Quiet connection post-wait action: opened home view from welcome gate.'
        } else {
            Add-Failure "${QuietWaitStepLabel}: could not leave welcome gate after the quiet wait."
        }
    } finally {
        Update-ServerProcesses -Run $run
        Report-ServerBeforeClose -Run $run -Label "$QuietWaitStepLabel close"
        [void](Invoke-CloseAndReport -Run $run -Label "$QuietWaitStepLabel close")
        Copy-QuietWaitServerLogs -StateHome $stateHome
    }
}
