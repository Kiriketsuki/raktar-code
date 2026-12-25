$FatalErrorMaxWidthLogical = 460
$FatalErrorMaxHeightLogical = 240
$FatalErrorMinMainHeightLogical = 360

function Copy-FatalStartupLogs {
    param([string]$LocalAppData)
    $sourceDir = Join-Path (Join-Path $LocalAppData 'raktar-code') 'logs'
    $destDir = Join-Path $LogDir 'fatal-startup-server'
    New-Item -ItemType Directory -Force -Path $destDir | Out-Null
    $logs = @()
    if (Test-Path -LiteralPath $sourceDir) {
        $files = @(Get-ChildItem -LiteralPath $sourceDir -Filter 'server-log-*.log' -File -ErrorAction SilentlyContinue)
        foreach ($file in $files) {
            Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $destDir $file.Name) -Force
            $logs += $file.FullName
        }
    }
    return $logs
}

function Test-FatalStartupLogMarkers {
    param([string[]]$LogFiles)
    $hasErrorWindow = $false
    $hasStartupOrigin = $false
    $hasPanic = $false
    foreach ($file in $LogFiles) {
        $text = Get-Content -LiteralPath $file -Raw -ErrorAction SilentlyContinue
        if (-not $text) { continue }
        if ($text -match 'event=error_window') { $hasErrorWindow = $true }
        if ($text -match 'origin=startup') { $hasStartupOrigin = $true }
        if ($text -match 'panic location=|panicked at') { $hasPanic = $true }
    }
    Add-SummaryLine "- Fatal startup log (08 B5, E3, A2): files=$($LogFiles.Count), error_window=$hasErrorWindow, origin_startup=$hasStartupOrigin, panic=$hasPanic."
    if (-not $hasErrorWindow -or -not $hasStartupOrigin) {
        Add-Failure "Fatal startup error (A2): app log did not record event=error_window origin=startup (files=$($LogFiles.Count))."
    }
    if ($hasPanic) {
        Add-Failure 'Fatal startup error (A2): app log contains a panic.'
    }
}

function Invoke-FatalStartupRun {
    param($Successful, [string]$ArtifactRoot)
    $fatalRoot = Join-Path $RunRoot 'fatal-startup'
    $localAppData = Join-Path $fatalRoot 'localappdata'
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $missingServer = Join-Path $fatalRoot 'missing-raktar-server.exe'

    $extraEnv = @{}
    foreach ($key in $Successful.Attempt.Env.Keys) {
        $extraEnv[$key] = $Successful.Attempt.Env[$key]
    }
    $extraEnv['RAKTAR_SERVER_BIN'] = $missingServer

    $run = Start-AppRun -Tag 'fatal-startup' -LocalAppData $localAppData -ExtraEnv $extraEnv -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Fatal startup error (A2)'
        return
    }
    Start-Sleep -Milliseconds 1500

    $windowCount = [AppWindowRunNative]::CountVisibleTopWindowsForProcess([uint32]$run.Process.Id)
    $metrics = Get-WindowMetrics -Handle $run.Handle
    $isErrorSize = ($metrics.LogicalWidth -le $FatalErrorMaxWidthLogical) -and ($metrics.LogicalHeight -le $FatalErrorMaxHeightLogical) -and ($metrics.LogicalHeight -lt $FatalErrorMinMainHeightLogical)
    Add-SummaryLine "- Fatal startup error (08 B5, E3, A2): window count=$windowCount, size=$($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (error dialog size: $isErrorSize), title=$($run.Title)."
    if ($windowCount -ne 1) {
        Add-Failure "Fatal startup error (A2): expected 1 visible top window, saw $windowCount."
    }
    if (-not $isErrorSize) {
        Add-Failure "Fatal startup error (A2): window size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) does not look like the error dialog."
    }

    Update-ServerProcesses -Run $run
    if ($run.ServerInfo.Count -ne 0) {
        Add-Failure "Fatal startup error (A2): expected no raktar-server child process, saw $($run.ServerInfo.Count)."
    }

    $quitButton = Wait-WindowElementByName -Handle $run.Handle -Name 'Quit Raktar Code' -ControlTypeName 'Button' -TimeoutSeconds 10.0
    $heading = Find-WindowElementByName -Handle $run.Handle -Name 'The app could not start'
    $missingMsg = @(Find-WindowElementsMatching -Handle $run.Handle -NameContains 'RAKTAR_SERVER_BIN')
    $welcomeBtn = Find-WindowElementById -Handle $run.Handle -AutomationId 'welcome-start-primary'
    $sidebarToggle = Find-WindowElementById -Handle $run.Handle -AutomationId 'sidebar-toggle'
    $noMainControls = ($null -eq $welcomeBtn) -and ($null -eq $sidebarToggle)
    Add-SummaryLine "- Fatal startup dialog controls (08 B5, E3, A2): heading=$($null -ne $heading), missing_server_message=$($missingMsg.Count -gt 0), quit_button=$($null -ne $quitButton), no_main_controls=$noMainControls."
    if ($null -eq $heading) {
        Add-Failure 'Fatal startup error (A2): error heading was not found in the error window.'
    }
    if ($missingMsg.Count -eq 0) {
        Add-Failure 'Fatal startup error (A2): missing server error message was not found in the error window.'
    }
    if (-not $noMainControls) {
        Add-Failure 'Fatal startup error (A2): main window controls appeared during fatal startup.'
    }

    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-fatal-startup.png' -WindowName 'window-fatal-startup.png'
        Add-SummaryLine '- Fatal startup pictures: screen-fatal-startup.png and window-fatal-startup.png.'
    } catch {
        Add-Failure "Fatal startup error (A2): screenshots failed: $($_.Exception.Message)"
    }

    if ($null -eq $quitButton) {
        Add-Failure 'Fatal startup error (A2): Quit button was not found.'
        Stop-AppRun -Run $run -Reason 'Fatal startup error (A2)'
        [void](Complete-AppOutput -Run $run)
        return
    }

    $clicked = Send-AppElementClick -Handle $run.Handle -Element $quitButton
    $close = Wait-CloseResult -Run $run -Label 'Fatal startup Quit (A2)' -WaitSeconds $CloseWaitSeconds
    [void](Complete-AppOutput -Run $run)
    Add-SummaryLine "- Fatal startup Quit (08 B5, E3, A2): quit_clicked=$clicked, app_ended=$($close.AppEnded), exit_code=$($close.ExitCode), wait $(Format-Seconds $close.Seconds) seconds."
    if (-not $clicked) {
        Add-Failure 'Fatal startup error (A2): runner did not click the Quit button.'
    }
    if (-not $close.AppEnded) {
        Add-Failure 'Fatal startup error (A2): clicking Quit did not end the app.'
    }
    if ($close.ExitCode -ne 0) {
        Add-Failure "Fatal startup error (A2): app exit code after Quit was $($close.ExitCode), expected 0."
    }

    $logFiles = Copy-FatalStartupLogs -LocalAppData $localAppData
    Test-FatalStartupLogMarkers -LogFiles $logFiles
}
