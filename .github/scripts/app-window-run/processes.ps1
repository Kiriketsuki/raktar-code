function Test-ProcessEnded {
    param($Process)
    if ($null -eq $Process) {
        return $true
    }
    try {
        $Process.Refresh()
        return $Process.HasExited
    } catch {
        return $true
    }
}

function Get-ExitCode {
    param($Process)
    try {
        if ($Process.HasExited) {
            return $Process.ExitCode
        }
    } catch {
        # A process that cannot report an exit code is still running.
    }
    return 'unknown'
}

function Stop-ProcessSilently {
    param($Process, [switch]$Tree)
    if ($null -eq $Process -or (Test-ProcessEnded $Process)) {
        return
    }
    try {
        if ($Tree) {
            $Process.Kill($true)
        } else {
            $Process.Kill()
        }
    } catch {
        # The process may end between the check and the kill.
        try {
            $Process.Kill()
        } catch {
            # A process that cannot be killed has ended or cannot be reached.
        }
    }
    [void]$Process.WaitForExit($KillWaitMilliseconds)
}

function Stop-ProcessSafely {
    param($Process, [string]$Message, [switch]$Tree)
    if ($null -eq $Process -or (Test-ProcessEnded $Process)) {
        return
    }
    Add-Failure $Message
    Stop-ProcessSilently -Process $Process -Tree:$Tree
}

function Update-ServerProcesses {
    param($Run)
    $Run.ServerInfo = [System.Collections.Generic.List[object]]::new()
    $children = @()
    try {
        $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($Run.Process.Id)")
    } catch {
        Add-Failure "Could not list the child processes: $($_.Exception.Message)"
    }
    foreach ($child in $children) {
        if ($child.Name -ne $ServerName) {
            continue
        }
        $process = Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
        $path = [string]$child.ExecutablePath
        if (-not $path -and $process) {
            try {
                $path = [string]$process.Path
            } catch {
                # The process can end between the lookup and the path read.
            }
        }
        $Run.ServerInfo.Add([pscustomobject]@{ Id = [int]$child.ProcessId; Path = $path; Process = $process })
    }
}

function Report-ServerBeforeClose {
    param($Run, [string]$Label)
    if ($Run.ServerInfo.Count -eq 0) {
        Add-Failure "${Label}: no server process found as a child of app process $($Run.Process.Id)."
        Add-SummaryLine "- Server before ${Label}: missing."
        return
    }
    foreach ($server in $Run.ServerInfo) {
        $alive = ($null -ne $server.Process) -and (-not (Test-ProcessEnded $server.Process))
        $state = 'not running'
        if ($alive) {
            $state = 'running'
        }
        Add-SummaryLine "- Server before ${Label}: pid $($server.Id), path $($server.Path), state $state."
        if (-not $alive) {
            Add-Failure "${Label}: server process $($server.Id) was not running before the close."
        }
    }
}

function Stop-AppRun {
    param($Run, [string]$Reason)
    Update-ServerProcesses -Run $Run
    $app = $Run.Process
    $message = "${Reason}: app process $($app.Id) was still running. It was killed."
    Stop-ProcessSafely -Process $app -Message $message -Tree
    foreach ($server in $Run.ServerInfo) {
        $serverMessage = "${Reason}: server process $($server.Id) was still running. It was killed."
        Stop-ProcessSafely -Process $server.Process -Message $serverMessage
    }
}

function Send-CloseRequest {
    param($Run, [string]$Label)
    $app = $Run.Process
    $sent = $false
    if (Test-ProcessEnded $app) {
        Add-Failure "${Label}: the app process $($app.Id) ended before the close."
        return $false
    }
    try {
        $app.Refresh()
        $sent = $app.CloseMainWindow()
    } catch {
        Add-Failure "${Label}: CloseMainWindow failed for app process $($app.Id): $($_.Exception.Message)"
        $sent = $false
    }
    if (-not $sent) {
        Add-Failure "${Label}: CloseMainWindow returned false for app process $($app.Id)."
    }
    return $sent
}

function Wait-CloseResult {
    param($Run, [string]$Label, [int]$WaitSeconds)
    $app = $Run.Process
    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    while ($stopwatch.Elapsed.TotalSeconds -lt $WaitSeconds) {
        $allEnded = Test-ProcessEnded $app
        foreach ($server in $Run.ServerInfo) {
            if (-not (Test-ProcessEnded $server.Process)) {
                $allEnded = $false
            }
        }
        if ($allEnded) {
            break
        }
        Start-Sleep -Milliseconds $ClosePollMilliseconds
    }
    $elapsedSeconds = $stopwatch.Elapsed.TotalSeconds
    $appEnded = Test-ProcessEnded $app
    $serversEnded = $true
    foreach ($server in $Run.ServerInfo) {
        if (-not (Test-ProcessEnded $server.Process)) {
            $serversEnded = $false
            $message = "${Label}: server process $($server.Id) did not end within $WaitSeconds seconds. It was killed."
            Stop-ProcessSafely -Process $server.Process -Message $message
        }
    }
    if (-not $appEnded) {
        $message = "${Label}: app process $($app.Id) did not end within $WaitSeconds seconds. It was killed."
        Stop-ProcessSafely -Process $app -Message $message -Tree
    }
    return [pscustomobject]@{
        Sent = $false
        AppEnded = $appEnded
        ServersEnded = $serversEnded
        ExitCode = (Get-ExitCode $app)
        Seconds = $elapsedSeconds
    }
}

function Close-AppRun {
    param($Run, [string]$Label, [int]$WaitSeconds)
    $sent = Send-CloseRequest -Run $Run -Label $Label
    $close = Wait-CloseResult -Run $Run -Label $Label -WaitSeconds $WaitSeconds
    $close.Sent = $sent
    return $close
}

function Invoke-CloseAndReport {
    param($Run, [string]$Label)
    $close = Close-AppRun -Run $Run -Label $Label -WaitSeconds $CloseWaitSeconds
    [void](Complete-AppOutput -Run $Run)
    Add-SummaryLine "- ${Label}: CloseMainWindow sent=$($close.Sent), app exit code=$($close.ExitCode), app ended=$($close.AppEnded), server ended=$($close.ServersEnded), wait $(Format-Seconds $close.Seconds) seconds."
    if ($close.ExitCode -ne 0) {
        Add-Failure "${Label}: app exit code was $($close.ExitCode), expected 0."
    }
    return $close
}
