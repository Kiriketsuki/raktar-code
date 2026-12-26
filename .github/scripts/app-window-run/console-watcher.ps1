$ConsoleWatchReadyTimeoutSeconds = 10
$ConsoleWatchStopTimeoutMilliseconds = 5000
$ConsoleWatchDrainMilliseconds = 300
$ConsoleWatchSelfTestHoldMilliseconds = 10

function Get-VisibleConsoleHandleList {
    $lines = @(& $ConsoleWindowWatchPath list-visible 2>&1)
    if ($LASTEXITCODE -ne 0) {
        throw "console_window_watch list-visible failed with exit code $LASTEXITCODE."
    }
    $handles = [System.Collections.Generic.List[string]]::new()
    foreach ($line in $lines) {
        $text = [string]$line
        if ($text.Trim().Length -gt 0) {
            $handles.Add($text.Trim())
        }
    }
    return $handles.ToArray()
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
    if (-not $process.Start()) {
        throw "Could not start console_window_watch for $Tag."
    }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    $deadline = [DateTime]::UtcNow.AddSeconds($ConsoleWatchReadyTimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (Test-Path -LiteralPath $readyFile) {
            break
        }
        if ($process.HasExited) {
            $errText = ''
            try { $errText = $stderrTask.GetAwaiter().GetResult() } catch { }
            throw "console_window_watch for $Tag exited before ready (code $($process.ExitCode)): $errText"
        }
        Start-Sleep -Milliseconds 25
    }
    if (-not (Test-Path -LiteralPath $readyFile)) {
        Stop-ProcessSilently -Process $process
        throw "console_window_watch for $Tag did not become ready within $ConsoleWatchReadyTimeoutSeconds seconds."
    }
    return [pscustomobject]@{
        Tag = $Tag
        Process = $process
        ReadyFile = $readyFile
        StopFile = $stopFile
        LogFile = $logFile
        IgnoreFile = $ignoreFile
        StderrTask = $stderrTask
        Stopped = $false
    }
}

function Add-IgnoredConsoleHandles {
    param($Watcher, [string[]]$Handles)
    if ($null -eq $Watcher -or $null -eq $Handles -or $Handles.Count -eq 0) {
        return
    }
    foreach ($handle in $Handles) {
        if ($handle -and $handle.Trim().Length -gt 0) {
            Add-Content -LiteralPath $Watcher.IgnoreFile -Value $handle.Trim() -Encoding utf8
        }
    }
}

function Test-ConsoleWatcherSightings {
    param($Watcher)
    if ($null -eq $Watcher) {
        return [pscustomobject]@{ Passed = $false; Sightings = @('console watcher was not started'); Summary = 'console_sightings=missing' }
    }
    $output = @(& $ConsoleWindowWatchPath check-log --log-file $Watcher.LogFile --ignore-handles-file $Watcher.IgnoreFile 2>&1)
    $exitCode = $LASTEXITCODE
    $sightings = [System.Collections.Generic.List[string]]::new()
    $summaryLine = ''
    foreach ($item in $output) {
        $text = ([string]$item).Trim()
        if ($text.Length -eq 0) { continue }
        if ($text.StartsWith('console_sightings=', [System.StringComparison]::Ordinal)) {
            $summaryLine = $text
        } else {
            $sightings.Add($text)
        }
    }
    return [pscustomobject]@{
        Passed = ($exitCode -eq 0)
        Sightings = $sightings.ToArray()
        Summary = $summaryLine
    }
}

function Stop-ConsoleWindowListener {
    param($Watcher)
    if ($null -eq $Watcher -or $Watcher.Stopped) {
        return
    }
    $Watcher.Stopped = $true
    try {
        Set-Content -LiteralPath $Watcher.StopFile -Value 'stop' -Encoding utf8 -NoNewline
        if (-not $Watcher.Process.WaitForExit($ConsoleWatchStopTimeoutMilliseconds)) {
            Stop-ProcessSilently -Process $Watcher.Process
        }
    } catch {
        Stop-ProcessSilently -Process $Watcher.Process
    }
    if (Test-Path -LiteralPath $Watcher.LogFile) {
        Copy-Item -LiteralPath $Watcher.LogFile -Destination (Join-Path $LogDir "$($Watcher.Tag)-console-watch.log") -Force
    }
}

function Invoke-ConsoleWatcherSelfTest {
    $watcher = $null
    try {
        $watcher = Start-ConsoleWindowListener -Tag 'console-self-test'
        $flashOut = @(& $ConsoleWindowWatchPath flash-console --hold-ms $ConsoleWatchSelfTestHoldMilliseconds 2>&1)
        if ($LASTEXITCODE -ne 0) {
            Add-Failure "Console window listener self-test: flash-console failed ($($flashOut -join ' '))."
            return
        }
        Start-Sleep -Milliseconds $ConsoleWatchDrainMilliseconds
        Stop-ConsoleWindowListener -Watcher $watcher
        $check = Test-ConsoleWatcherSightings -Watcher $watcher
        if ($check.Passed -or $check.Sightings.Count -eq 0) {
            Add-Failure "Console window listener self-test: listener missed the $ConsoleWatchSelfTestHoldMilliseconds ms console window flash."
            Add-SummaryLine "- Console window listener self-test: FAIL (0 sightings for $ConsoleWatchSelfTestHoldMilliseconds ms flash)."
            return
        }
        $first = $check.Sightings[0]
        Add-SummaryLine "- Console window listener self-test: PASS ($ConsoleWatchSelfTestHoldMilliseconds ms flash caught by event hook, check-log failed as expected, $($check.Sightings.Count) sighting, $first)."
    } catch {
        Add-Failure "Console window listener self-test error: $($_.Exception.Message)"
    } finally {
        Stop-ConsoleWindowListener -Watcher $watcher
    }
}
