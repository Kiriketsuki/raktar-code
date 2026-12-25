function Copy-FatalStartupLogs {
    param([string]$LocalAppData)
    $sourceDir = Join-Path (Join-Path $LocalAppData 'raktar-code') 'logs'
    $destDir = Join-Path $LogDir 'fatal-startup-server'
    New-Item -ItemType Directory -Force -Path $destDir | Out-Null
    $copied = [System.Collections.Generic.List[string]]::new()
    if (Test-Path -LiteralPath $sourceDir) {
        $files = @(Get-ChildItem -LiteralPath $sourceDir -Filter 'server-log-*.log' -File -ErrorAction SilentlyContinue)
        foreach ($file in $files) {
            $dest = Join-Path $destDir $file.Name
            Copy-Item -LiteralPath $file.FullName -Destination $dest -Force
            $copied.Add($dest)
        }
    }
    return $copied.ToArray()
}

function Invoke-WindowPictureCheck {
    param([string[]]$Arguments)
    $output = @(& $WindowPictureCheckPath @Arguments 2>&1)
    $exitCode = $LASTEXITCODE
    return [pscustomobject]@{
        ExitCode = $exitCode
        Output = ($output -join ' ').Trim()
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

    $run = $null
    $opened = $false
    try {
        $run = Start-AppRun -Tag 'fatal-startup' -LocalAppData $localAppData -ExtraEnv $extraEnv -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
        if (-not $run.Visible) {
            Complete-FailedStart -Run $run -Heading 'Fatal startup error (A2)'
            return
        }
        $opened = $true
        Start-Sleep -Milliseconds 1500

        $windowCount = [AppWindowRunNative]::CountVisibleTopWindowsForProcess([uint32]$run.Process.Id)
        $metrics = Get-WindowMetrics -Handle $run.Handle
        $sizeCheck = Invoke-WindowPictureCheck -Arguments @('error-dialog-size', [string]$metrics.LogicalWidth, [string]$metrics.LogicalHeight)
        Add-SummaryLine "- Fatal startup error (08 B5, E3, A2): window count=$windowCount, size=$($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels ($($sizeCheck.Output)), title=$($run.Title)."
        if ($windowCount -ne 1) {
            Add-Failure "Fatal startup error (A2): expected 1 visible top window, saw $windowCount."
        }
        if ($sizeCheck.ExitCode -ne 0) {
            Add-Failure "Fatal startup error (A2): window size check failed ($($sizeCheck.Output))."
        }

        Update-ServerProcesses -Run $run
        if ($run.ServerInfo.Count -ne 0) {
            Add-Failure "Fatal startup error (A2): expected no raktar-server child process, saw $($run.ServerInfo.Count)."
        }

        $quitButton = Wait-WindowElementByName -Handle $run.Handle -Name 'Quit Raktar Code' -ControlTypeName 'Button' -TimeoutSeconds 10.0
        $heading = Find-WindowElementByName -Handle $run.Handle -Name 'The app could not start'
        $missingMsgNodes = @(Find-WindowElementsMatching -Handle $run.Handle -NameContains 'RAKTAR_SERVER_BIN')
        $msgBounds = if ($missingMsgNodes.Count -gt 0) { Get-ElementBounds -Element $missingMsgNodes[0] } else { $null }
        $msgBoundsCheck = $null
        if ($null -ne $msgBounds) {
            $clientRight = $metrics.PhysicalClientX + $metrics.ClientWidth
            $clientBottom = $metrics.PhysicalClientY + $metrics.ClientHeight
            $msgBoundsCheck = Invoke-WindowPictureCheck -Arguments @(
                'error-dialog-message-bounds',
                [string]$msgBounds.Left,
                [string]$msgBounds.Top,
                [string]$msgBounds.Width,
                [string]$msgBounds.Height,
                [string]$metrics.PhysicalClientX,
                [string]$metrics.PhysicalClientY,
                [string]$clientRight,
                [string]$clientBottom,
                [string]$metrics.Dpi
            )
        }
        $msgBoundsOk = ($null -ne $msgBoundsCheck) -and ($msgBoundsCheck.ExitCode -eq 0)
        $msgBoundsText = if ($null -ne $msgBoundsCheck) { $msgBoundsCheck.Output } else { 'missing' }
        $welcomeBtn = Find-WindowElementById -Handle $run.Handle -AutomationId 'welcome-start-primary'
        $sidebarToggle = Find-WindowElementById -Handle $run.Handle -AutomationId 'sidebar-toggle'
        $noMainControls = ($null -eq $welcomeBtn) -and ($null -eq $sidebarToggle)
        Add-SummaryLine "- Fatal startup dialog controls (08 B5, E3, A2): heading=$($null -ne $heading), missing_server_message_node=$($missingMsgNodes.Count -gt 0), message_bounds=($msgBoundsText), quit_button=$($null -ne $quitButton), no_main_controls=$noMainControls."
        if ($null -eq $heading) {
            Add-Failure 'Fatal startup error (A2): error heading was not found in the error window.'
        }
        if (-not $msgBoundsOk) {
            Add-Failure "Fatal startup error (A2): missing server error message bounds check failed ($msgBoundsText)."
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

        $windowCountBeforeQuit = [AppWindowRunNative]::CountVisibleTopWindowsForProcess([uint32]$run.Process.Id)
        Update-ServerProcesses -Run $run
        $aliveBeforeQuit = -not (Test-ProcessEnded $run.Process)
        Add-SummaryLine "- Fatal startup pre-Quit check (08 B5, E3, A2): window_count=$windowCountBeforeQuit, server_count=$($run.ServerInfo.Count), alive=$aliveBeforeQuit."
        if ($windowCountBeforeQuit -ne 1) {
            Add-Failure "Fatal startup error (A2): expected 1 visible top window before Quit, saw $windowCountBeforeQuit."
        }
        if ($run.ServerInfo.Count -ne 0) {
            Add-Failure "Fatal startup error (A2): expected no raktar-server child process before Quit, saw $($run.ServerInfo.Count)."
        }
        if (-not $aliveBeforeQuit) {
            Add-Failure 'Fatal startup error (A2): app ended before clicking Quit.'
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
    } finally {
        if ($null -ne $run -and -not $run.LogsWritten) {
            Stop-AppRun -Run $run -Reason 'Fatal startup cleanup (A2)'
            [void](Complete-AppOutput -Run $run)
        }
        $logFiles = Copy-FatalStartupLogs -LocalAppData $localAppData
        if ($opened -and $null -ne $run) {
            $checkFiles = [System.Collections.Generic.List[string]]::new()
            foreach ($file in $logFiles) { $checkFiles.Add($file) }
            if (Test-Path -LiteralPath $run.StdoutPath) { $checkFiles.Add($run.StdoutPath) }
            if (Test-Path -LiteralPath $run.StderrPath) { $checkFiles.Add($run.StderrPath) }
            $logCheck = Invoke-WindowPictureCheck -Arguments (@('fatal-startup-logs') + $checkFiles.ToArray())
            Add-SummaryLine "- Fatal startup log (08 B5, E3, A2): $($logCheck.Output)."
            if ($logCheck.ExitCode -ne 0) {
                Add-Failure "Fatal startup error (A2): log check failed ($($logCheck.Output))."
            }
        }
    }
}
