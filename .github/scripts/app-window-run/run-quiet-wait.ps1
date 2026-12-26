$QuietWaitBaseName = 'quiet-wait'
$QuietWaitStepLabel = 'Quiet connection wait (305s)'
$QuietWaitPlacement = @{ X = 60; Y = 40; Width = 1000; Height = 720; Maximized = $false }
$QuietWaitConnectedTimeoutSeconds = 20.0
$QuietWaitReplyTimeoutSeconds = 30.0
$QuietWaitAnswerWord = 'answer'
$QuietWaitAnswerExpectedLine = 'This answer shows bold, slanted, and struck words with inline code.'

function Test-QuietWaitEnabled {
    $raw = [string]$env:APP_WINDOW_RUN_QUIET_WAIT
    return ($raw.Trim().ToLowerInvariant() -eq 'true')
}

function Test-NoConnectionNoticeVisible {
    param([IntPtr]$Handle, [string]$PhaseLabel)
    foreach ($label in @('Connecting', 'Reconnecting', 'Failed', 'Retry')) {
        $node = Find-WindowElementByName -Handle $Handle -Name $label -ControlTypeName ''
        if ($null -ne $node) {
            Add-Failure "${QuietWaitStepLabel}: unexpected connection control '$label' visible $PhaseLabel."
            return $false
        }
    }
    return $true
}

function Wait-QuietWaitConnectedComposer {
    param([IntPtr]$Handle)
    $ready = Wait-WindowCondition -TimeoutSeconds $QuietWaitConnectedTimeoutSeconds -Condition {
        $sendBtn = Find-WindowElementById -Handle $Handle -AutomationId 'composer-send'
        $msgField = Find-WindowElementByName -Handle $Handle -Name 'Message' -ControlTypeName 'Edit'
        if ($null -ne $sendBtn -and $null -ne $msgField) { return $true }
        return $null
    }
    if ($true -ne $ready) {
        Add-Failure "${QuietWaitStepLabel}: connected composer did not appear before quiet wait."
        return $false
    }
    return (Test-NoConnectionNoticeVisible -Handle $Handle -PhaseLabel 'before quiet wait')
}

function Invoke-QuietWaitPostAnswerCheck {
    param([IntPtr]$Handle, [int]$AppPid, [int]$ServerPid, [string]$KeptSocketFile, [string]$ArtifactRoot)
    $msgField = Find-WindowElementByName -Handle $Handle -Name 'Message' -ControlTypeName 'Edit'
    if ($null -eq $msgField -or -not (Set-AppFieldText -Handle $Handle -Element $msgField -Text $QuietWaitAnswerWord -PressEnter)) {
        Add-Failure "${QuietWaitStepLabel}: could not send '$QuietWaitAnswerWord' after quiet wait."
        return
    }
    $replied = Wait-WindowCondition -TimeoutSeconds $QuietWaitReplyTimeoutSeconds -Condition {
        $sendBtn = Find-WindowElementById -Handle $Handle -AutomationId 'composer-send'
        $stopBtn = Find-WindowElementByName -Handle $Handle -Name 'Stop the run' -ControlTypeName 'Button'
        if ($null -eq $sendBtn -or $null -ne $stopBtn) { return $null }
        $matches = @(Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Text' -NameContains $QuietWaitAnswerExpectedLine)
        if ($matches.Count -gt 0) { return $true }
        return $null
    }
    if ($true -ne $replied) {
        Add-Failure "${QuietWaitStepLabel}: fake agent reply did not appear after quiet wait."
        return
    }
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName 'screen-quiet-wait-after-reply.png' -WindowName 'quiet-wait-after-reply.png'
    $keptOut = @(& $WindowPictureCheckPath quiet-wait-kept --app-pid $AppPid --server-pid $ServerPid --kept-socket-file $KeptSocketFile 2>&1)
    $keptLine = ($keptOut | ForEach-Object { ([string]$_).Trim() } | Where-Object { $_.Length -gt 0 }) -join ' '
    if ($LASTEXITCODE -ne 0) {
        Add-Failure "${QuietWaitStepLabel}: kept websocket missing after answer reply ($keptLine)."
        Add-SummaryLine "- Quiet connection post-action socket: FAIL ($keptLine)."
        return
    }
    Add-SummaryLine "- Quiet connection post-wait action: sent '$QuietWaitAnswerWord', verified reply and $keptLine."
}

function Copy-QuietWaitServerLogs {
    param([string]$StateHome)
    $appLogDir = Join-Path $StateHome 'logs'
    if (-not (Test-Path -LiteralPath $appLogDir)) { return }
    foreach ($file in @(Get-ChildItem -LiteralPath $appLogDir -Filter 'server-log-*.log' -File -ErrorAction SilentlyContinue)) {
        Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $LogDir "quiet-wait-$($file.Name)") -Force
    }
}

function Invoke-QuietWaitMeasure {
    param($Run, [string]$StateHome, [string]$ReportFile, [string]$KeptSocketFile, [string]$ArtifactRoot)
    if (-not (Wait-QuietWaitConnectedComposer -Handle $Run.Handle)) { return }
    Update-ServerProcesses -Run $Run
    if ($Run.ServerInfo.Count -ne 1) {
        Add-Failure "${QuietWaitStepLabel}: expected 1 server child process, found $($Run.ServerInfo.Count)."
        return
    }
    $serverPid = [int]$Run.ServerInfo[0].Id
    Save-Screenshots -WindowHandle $Run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-quiet-wait-before.png' -WindowName 'quiet-wait-before.png'
    $checkLines = @(& $WindowPictureCheckPath quiet-wait --app-pid $Run.Process.Id --server-pid $serverPid --wait-seconds $QuietWaitSeconds --sample-seconds $QuietWaitSampleSeconds --stable-seconds $QuietWaitStableSeconds --log-dir (Join-Path $StateHome 'logs') --report-file $ReportFile --kept-socket-file $KeptSocketFile 2>&1)
    $verdictLine = ($checkLines | ForEach-Object { ([string]$_).Trim() } | Where-Object { $_.Length -gt 0 }) -join ' '
    if ($LASTEXITCODE -ne 0) {
        Add-Failure "${QuietWaitStepLabel}: quiet-wait check failed ($verdictLine)."
        Add-SummaryLine "- Quiet connection wait result: FAIL ($verdictLine)."
        return
    }
    Add-SummaryLine "- Quiet connection wait result: $verdictLine."
    if (Test-ProcessEnded -Process $Run.Process) {
        Add-Failure "${QuietWaitStepLabel}: app process ended during the quiet wait."
        return
    }
    Save-Screenshots -WindowHandle $Run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-quiet-wait-after.png' -WindowName 'quiet-wait-after.png'
    [void](Test-NoConnectionNoticeVisible -Handle $Run.Handle -PhaseLabel 'after quiet wait')
    Invoke-QuietWaitPostAnswerCheck -Handle $Run.Handle -AppPid $Run.Process.Id -ServerPid $serverPid -KeptSocketFile $KeptSocketFile -ArtifactRoot $ArtifactRoot
}

function Invoke-QuietWaitRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot $QuietWaitBaseName
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    $sessionsDir = Join-Path $base 'sessions'
    $keptSocketFile = Join-Path $base 'kept-socket.txt'
    $reportFile = Join-Path $LogDir 'quiet-wait-trace.log'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome, $workspace, $sessionsDir | Out-Null
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace -AgentExe $FakeAgentProgramPath -AgentArguments @("--by-hand=$sessionsDir")
    } catch {
        Add-Failure "${QuietWaitStepLabel}: seed failed: $($_.Exception.Message)"
        return
    }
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
        Invoke-QuietWaitMeasure -Run $run -StateHome $stateHome -ReportFile $reportFile -KeptSocketFile $keptSocketFile -ArtifactRoot $ArtifactRoot
    } finally {
        Update-ServerProcesses -Run $run
        Report-ServerBeforeClose -Run $run -Label "$QuietWaitStepLabel close"
        [void](Invoke-CloseAndReport -Run $run -Label "$QuietWaitStepLabel close")
        Copy-QuietWaitServerLogs -StateHome $stateHome
    }
}
