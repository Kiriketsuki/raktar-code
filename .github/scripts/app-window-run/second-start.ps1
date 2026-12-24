$SecondStartWaitSeconds = 15
$SecondStartPollMilliseconds = 100
$MinimizeWindowCommand = 6
$SecondStartExpectedExitCode = 0

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AppWindowSecondStartNative {
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr handle, int command);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr handle);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr handle);
}
"@

function Wait-SecondStartChild {
    param($Process, [int]$WaitSeconds)
    $started = [System.Diagnostics.Stopwatch]::StartNew()
    while ($started.Elapsed.TotalSeconds -lt $WaitSeconds) {
        if (Test-ProcessEnded $Process) { return $true }
        Start-Sleep -Milliseconds $SecondStartPollMilliseconds
    }
    return $false
}

function Wait-ForegroundRestored {
    param([IntPtr]$Handle, [int]$WaitSeconds)
    $started = [System.Diagnostics.Stopwatch]::StartNew()
    while ($started.Elapsed.TotalSeconds -lt $WaitSeconds) {
        $iconic = [AppWindowSecondStartNative]::IsIconic($Handle)
        $visible = [AppWindowSecondStartNative]::IsWindowVisible($Handle)
        $foreground = [AppWindowRunNative]::GetForegroundWindow()
        if (-not $iconic -and $visible -and ($foreground.ToInt64() -eq $Handle.ToInt64())) {
            return $true
        }
        Start-Sleep -Milliseconds $SecondStartPollMilliseconds
    }
    return $false
}

function Invoke-SecondStartCheck {
    param($Run, [string]$LocalAppData, [hashtable]$ExtraEnv, [string]$RepoRootPath)
    Add-SummaryLine ''
    Add-SummaryLine '## Second start while the first app runs'
    [void][AppWindowSecondStartNative]::ShowWindow($Run.Handle, $MinimizeWindowCommand)
    $minimized = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not [AppWindowSecondStartNative]::IsIconic($Run.Handle) -and $minimized.Elapsed.TotalSeconds -lt $SecondStartWaitSeconds) {
        Start-Sleep -Milliseconds $SecondStartPollMilliseconds
    }
    if (-not [AppWindowSecondStartNative]::IsIconic($Run.Handle)) {
        Add-Failure 'Second start: the first window did not minimize.'
        return $false
    }
    Add-SummaryLine '- Minimized the first window.'
    $second = New-AppProcess -Tag 'second-start' -LocalAppData $LocalAppData -ExtraEnv $ExtraEnv -RepoRootPath $RepoRootPath
    $stdoutTask = $second.StandardOutput.ReadToEndAsync()
    $stderrTask = $second.StandardError.ReadToEndAsync()
    $passed = $true
    if (-not (Wait-SecondStartChild -Process $second -WaitSeconds $SecondStartWaitSeconds)) {
        Add-Failure "Second start: the second app did not end within $SecondStartWaitSeconds seconds."
        Stop-ProcessSafely -Process $second -Message 'Second start: the second app was still running.' -Tree
        $passed = $false
    } else {
        $exitCode = Get-ExitCode $second
        Add-SummaryLine "- Second start: second app exit code $exitCode."
        if ($exitCode -ne $SecondStartExpectedExitCode) {
            Add-Failure "Second start: exit code was $exitCode, expected $SecondStartExpectedExitCode."
            $passed = $false
        }
    }
    if (-not (Wait-ForegroundRestored -Handle $Run.Handle -WaitSeconds $SecondStartWaitSeconds)) {
        Add-Failure 'Second start: the first window did not come back to the foreground.'
        $passed = $false
    } else {
        Add-SummaryLine '- Second start: the first window is restored and in the foreground.'
    }
    if (Test-ProcessEnded $Run.Process) {
        Add-Failure "Second start: first app process $($Run.Process.Id) ended."
        $passed = $false
    } else {
        Add-SummaryLine "- Second start: first app process $($Run.Process.Id) stays."
    }
    if (-not $passed) {
        $stdout = ''
        $stderr = ''
        try { if ($stdoutTask.Wait($KillWaitMilliseconds)) { $stdout = [string]$stdoutTask.Result } } catch {}
        try { if ($stderrTask.Wait($KillWaitMilliseconds)) { $stderr = [string]$stderrTask.Result } } catch {}
        Add-SummaryLine "- Second start output: stdout='$stdout' stderr='$stderr'."
    } else {
        Add-SummaryLine '- Second start check passed.'
    }
    return $passed
}
