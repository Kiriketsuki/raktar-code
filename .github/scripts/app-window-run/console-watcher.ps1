$ConsoleWatchReadyTimeoutSeconds = 10
$ConsoleWatchReadyPollMilliseconds = 25
$ConsoleWatchStopTimeoutMilliseconds = 5000
$ConsoleWatchDrainMilliseconds = 300
$ConsoleWatchSelfTestHoldMilliseconds = 10
$ConsoleWatchStderrWaitMilliseconds = 2000

function Invoke-ConsoleWatchCommand {
    param([string[]]$Arguments)
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $ConsoleWindowWatchPath
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    foreach ($arg in $Arguments) {
        [void]$psi.ArgumentList.Add($arg)
    }
    $proc = [System.Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    if (-not $proc.Start()) {
        throw "Could not start console_window_watch ($($Arguments -join ' '))."
    }
    $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
    $stderrTask = $proc.StandardError.ReadToEndAsync()
    $proc.WaitForExit()
    return [pscustomobject]@{
        ExitCode = [int]$proc.ExitCode
        Stdout = $stdoutTask.GetAwaiter().GetResult()
        Stderr = $stderrTask.GetAwaiter().GetResult()
    }
}

function Parse-VisibleConsoleLine {
    param([string]$Line)
    $trimmed = $Line.Trim()
    if ($trimmed.Length -eq 0) { return $null }
    if ($trimmed -notmatch '^hwnd=(0x[0-9a-fA-F]+)\s+pid=(\d+)\s+class=(\S+)\s+title=(.*)$') {
        throw "Malformed visible console line: $trimmed"
    }
    return [pscustomobject]@{
        Hwnd = $Matches[1].ToLowerInvariant()
        Pid = [int]$Matches[2]
        Class = $Matches[3]
        Title = $Matches[4]
    }
}

function Get-VisibleConsoleWindows {
    $result = Invoke-ConsoleWatchCommand -Arguments @('list-visible')
    if ($result.ExitCode -ne 0 -or $result.Stderr.Trim().Length -gt 0) {
        throw "console_window_watch list-visible failed (code $($result.ExitCode)): $($result.Stderr.Trim())"
    }
    $entries = [System.Collections.Generic.List[object]]::new()
    foreach ($line in ($result.Stdout -split "`r?`n")) {
        $parsed = Parse-VisibleConsoleLine -Line $line
        if ($null -ne $parsed) { $entries.Add($parsed) }
    }
    return $entries.ToArray()
}

function Wait-ConsoleWatcherReady {
    param($Process, [string]$ReadyFile, $StderrTask, [string]$Tag)
    $deadline = [DateTime]::UtcNow.AddSeconds($ConsoleWatchReadyTimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (Test-Path -LiteralPath $ReadyFile) { return }
        if ($Process.HasExited) {
            $errText = Read-TaskTextBounded -Task $StderrTask
            throw "console_window_watch for $Tag exited before ready (code $($Process.ExitCode)): $errText"
        }
        Start-Sleep -Milliseconds $ConsoleWatchReadyPollMilliseconds
    }
    Stop-ProcessSilently -Process $Process
    throw "console_window_watch for $Tag did not become ready within $ConsoleWatchReadyTimeoutSeconds seconds."
}

function Read-TaskTextBounded {
    param($Task)
    if ($null -eq $Task) { return '' }
    try {
        if ($Task.Wait($ConsoleWatchStderrWaitMilliseconds)) {
            return ([string]$Task.Result).Trim()
        }
    } catch {
        return "could not read watcher stderr: $($_.Exception.Message)"
    }
    return ''
}

function Start-ConsoleWindowListener {
    param([string]$Tag)
    $watchDir = Join-Path (Join-Path $RunRoot 'console-watch') $Tag
    New-Item -ItemType Directory -Force -Path $watchDir | Out-Null
    $readyFile = Join-Path $watchDir 'ready.txt'
    $stopFile = Join-Path $watchDir 'stop.txt'
    $logFile = Join-Path $watchDir 'sightings.log'
    $ignoreFile = Join-Path $watchDir 'ignore-handles.txt'
    foreach ($file in @($readyFile, $stopFile, $logFile, $ignoreFile)) {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force }
    }
    Set-Content -LiteralPath $ignoreFile -Value '' -Encoding utf8 -NoNewline
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $ConsoleWindowWatchPath
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardError = $true
    foreach ($arg in @('watch', '--ready-file', $readyFile, '--stop-file', $stopFile, '--log-file', $logFile)) {
        [void]$psi.ArgumentList.Add($arg)
    }
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    if (-not $process.Start()) { throw "Could not start console_window_watch for $Tag." }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    Wait-ConsoleWatcherReady -Process $process -ReadyFile $readyFile -StderrTask $stderrTask -Tag $Tag
    return [pscustomobject]@{
        Tag = $Tag
        WatchDir = $watchDir
        Process = $process
        ReadyFile = $readyFile
        StopFile = $stopFile
        LogFile = $logFile
        IgnoreFile = $ignoreFile
        StderrTask = $stderrTask
        Stopped = $false
        HealthError = ''
    }
}

function Add-IgnoredConsoleHandles {
    param($Watcher, [string[]]$Handles)
    if ($null -eq $Watcher -or $null -eq $Handles -or $Handles.Count -eq 0) { return }
    foreach ($handle in $Handles) {
        if ($handle -and $handle.Trim().Length -gt 0) {
            Add-Content -LiteralPath $Watcher.IgnoreFile -Value $handle.Trim() -Encoding utf8
        }
    }
}

function Add-WatcherHealthError {
    param($Watcher, [string]$Message)
    if (-not $Message) { return }
    if ($Watcher.HealthError.Length -eq 0) {
        $Watcher.HealthError = $Message
    } else {
        $Watcher.HealthError = "$($Watcher.HealthError), $Message"
    }
}

function Stop-ConsoleWindowListener {
    param($Watcher)
    if ($null -eq $Watcher -or $Watcher.Stopped) { return }
    $Watcher.Stopped = $true
    $exitedEarly = Test-ProcessEnded -Process $Watcher.Process
    if ($exitedEarly) {
        $code = Get-ExitCode -Process $Watcher.Process
        Add-WatcherHealthError -Watcher $Watcher -Message "watcher exited before stop signal (exit code $code)"
    } else {
        Set-Content -LiteralPath $Watcher.StopFile -Value 'stop' -Encoding utf8 -NoNewline
        if (-not $Watcher.Process.WaitForExit($ConsoleWatchStopTimeoutMilliseconds)) {
            Stop-ProcessSilently -Process $Watcher.Process
            Add-WatcherHealthError -Watcher $Watcher -Message 'watcher did not exit within stop timeout'
        }
    }
    $stderrText = Read-TaskTextBounded -Task $Watcher.StderrTask
    $exitCode = Get-ExitCode -Process $Watcher.Process
    if ($exitCode -ne 0) {
        Add-WatcherHealthError -Watcher $Watcher -Message "watcher exit code $exitCode"
    }
    if ($stderrText.Length -gt 0) {
        Add-WatcherHealthError -Watcher $Watcher -Message "watcher stderr: $stderrText"
    }
    if (Test-Path -LiteralPath $Watcher.LogFile) {
        Copy-Item -LiteralPath $Watcher.LogFile -Destination (Join-Path $LogDir "$($Watcher.Tag)-console-watch.log") -Force
    }
}

function Test-ConsoleWatcherSightings {
    param($Watcher)
    if ($null -eq $Watcher) {
        return [pscustomobject]@{ Passed = $false; Sightings = @('console watcher was not started'); Summary = 'console_sightings=missing' }
    }
    if (-not $Watcher.Stopped -and (Test-ProcessEnded -Process $Watcher.Process)) {
        $err = Read-TaskTextBounded -Task $Watcher.StderrTask
        $code = Get-ExitCode -Process $Watcher.Process
        $msg = "watcher ended while running (exit code $code)"
        if ($err.Length -gt 0) { $msg = "$msg, stderr: $err" }
        Add-WatcherHealthError -Watcher $Watcher -Message $msg
    }
    if ($Watcher.HealthError.Length -gt 0) {
        return [pscustomobject]@{ Passed = $false; Sightings = @($Watcher.HealthError); Summary = 'watcher_health=FAIL' }
    }
    $result = Invoke-ConsoleWatchCommand -Arguments @('check-log', '--log-file', $Watcher.LogFile, '--ignore-handles-file', $Watcher.IgnoreFile)
    if ($result.Stderr.Trim().Length -gt 0) {
        return [pscustomobject]@{ Passed = $false; Sightings = @("check-log stderr: $($result.Stderr.Trim())"); Summary = 'check_log_error' }
    }
    $sightings = [System.Collections.Generic.List[string]]::new()
    $summaryLine = ''
    foreach ($line in ($result.Stdout -split "`r?`n")) {
        $text = $line.Trim()
        if ($text.Length -eq 0) { continue }
        if ($text.StartsWith('console_sightings=', [System.StringComparison]::Ordinal)) { $summaryLine = $text }
        else { $sightings.Add($text) }
    }
    return [pscustomobject]@{ Passed = ($result.ExitCode -eq 0); Sightings = $sightings.ToArray(); Summary = $summaryLine }
}

function Invoke-ConsoleWatcherSelfTest {
    $watcher = $null
    try {
        $watcher = Start-ConsoleWindowListener -Tag 'console-self-test'
        $flash = Invoke-ConsoleWatchCommand -Arguments @('flash-console', '--hold-ms', "$ConsoleWatchSelfTestHoldMilliseconds")
        if ($flash.ExitCode -ne 0) {
            Add-Failure "Console window listener self-test: flash-console failed (code $($flash.ExitCode)): $($flash.Stderr.Trim())"
            return
        }
        Start-Sleep -Milliseconds $ConsoleWatchDrainMilliseconds
        Stop-ConsoleWindowListener -Watcher $watcher
        if ($watcher.HealthError.Length -gt 0) {
            Add-Failure "Console window listener self-test: $($watcher.HealthError)"
            return
        }
        $check = Invoke-ConsoleWatchCommand -Arguments @('check-log', '--log-file', $watcher.LogFile)
        $stdoutFile = Join-Path $watcher.WatchDir 'check-stdout.txt'
        $stderrFile = Join-Path $watcher.WatchDir 'check-stderr.txt'
        Set-Content -LiteralPath $stdoutFile -Value $check.Stdout -Encoding utf8 -NoNewline
        Set-Content -LiteralPath $stderrFile -Value $check.Stderr -Encoding utf8 -NoNewline
        $verify = Invoke-ConsoleWatchCommand -Arguments @('verify-self-test', '--exit-code', "$($check.ExitCode)", '--stdout-file', $stdoutFile, '--stderr-file', $stderrFile)
        $verdictLine = $verify.Stdout.Trim()
        if ($verify.ExitCode -ne 0 -or $verify.Stderr.Trim().Length -gt 0) {
            Add-Failure "Console window listener self-test failed: $verdictLine $($verify.Stderr.Trim())"
            Add-SummaryLine "- Console window listener self-test: FAIL ($verdictLine)."
            return
        }
        Add-SummaryLine "- Console window listener self-test: PASS ($ConsoleWatchSelfTestHoldMilliseconds ms flash, $verdictLine)."
    } catch {
        Add-Failure "Console window listener self-test error: $($_.Exception.Message)"
    } finally {
        Stop-ConsoleWindowListener -Watcher $watcher
    }
}
