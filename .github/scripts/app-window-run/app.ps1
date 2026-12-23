function New-AppProcess {
    param(
        [string]$Tag,
        [string]$LocalAppData,
        [hashtable]$ExtraEnv,
        [string]$RepoRootPath,
        [string]$ExecutablePath = '',
        [string[]]$Arguments = @()
    )
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    if ($ExecutablePath) {
        $psi.FileName = $ExecutablePath
    } else {
        $psi.FileName = Join-Path $RepoRootPath $AppRelativePath
    }
    $psi.WorkingDirectory = $RepoRootPath
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Environment['LOCALAPPDATA'] = $LocalAppData
    foreach ($argument in $Arguments) {
        [void]$psi.ArgumentList.Add($argument)
    }
    foreach ($key in $ExtraEnv.Keys) {
        $psi.Environment[$key] = [string]$ExtraEnv[$key]
    }
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    if (-not $process.Start()) {
        throw "Could not start the app process for $Tag."
    }
    return $process
}

function Wait-AppWindow {
    param($Process, [int]$WaitSeconds, [string]$WindowTitle = '')
    if (-not $WindowTitle) {
        $WindowTitle = $ExpectedTitle
    }
    $started = [System.Diagnostics.Stopwatch]::StartNew()
    $limit = [double]$WaitSeconds
    $seenTitle = ''
    while ($started.Elapsed.TotalSeconds -lt $limit) {
        try {
            if ($Process.HasExited) {
                break
            }
            $Process.Refresh()
            $handle = $Process.MainWindowHandle
            $title = $Process.MainWindowTitle
        } catch {
            # The process ended between the exit check and the window read.
            break
        }
        if ($handle -ne [IntPtr]::Zero) {
            $seenTitle = $title
        }
        if ($handle -ne [IntPtr]::Zero -and $title -eq $WindowTitle) {
            return [pscustomobject]@{
                Visible = $true
                Handle = $handle
                Title = $title
                Seconds = $started.Elapsed.TotalSeconds
            }
        }
        Start-Sleep -Milliseconds $PollMilliseconds
    }
    return [pscustomobject]@{ Visible = $false; Handle = [IntPtr]::Zero; Title = $seenTitle; Seconds = $null }
}

function Get-TitleMismatchText {
    param([string]$Title)
    if ($Title -and $Title -ne $ExpectedTitle) {
        return " The window title was '$Title'."
    }
    return ''
}

function Start-AppRun {
    param(
        [string]$Tag,
        [string]$LocalAppData,
        [hashtable]$ExtraEnv,
        [int]$WaitSeconds,
        [string]$RepoRootPath,
        [string]$LogPath,
        [string]$ExecutablePath = '',
        [string[]]$Arguments = @(),
        [string]$WindowTitle = ''
    )
    $process = New-AppProcess -Tag $Tag -LocalAppData $LocalAppData -ExtraEnv $ExtraEnv -RepoRootPath $RepoRootPath -ExecutablePath $ExecutablePath -Arguments $Arguments
    $run = @{
        Tag = $Tag
        Process = $process
        StdoutTask = $process.StandardOutput.ReadToEndAsync()
        StderrTask = $process.StandardError.ReadToEndAsync()
        StdoutPath = Join-Path $LogPath "$Tag-app-stdout.log"
        StderrPath = Join-Path $LogPath "$Tag-app-stderr.log"
        LogsWritten = $false
        Visible = $false
        Handle = [IntPtr]::Zero
        Title = ''
        TimeToWindowSeconds = $null
        ServerInfo = [System.Collections.Generic.List[object]]::new()
    }
    $script:LiveRuns.Add($run)
    $window = Wait-AppWindow -Process $process -WaitSeconds $WaitSeconds -WindowTitle $WindowTitle
    $run.Visible = $window.Visible
    $run.Handle = $window.Handle
    $run.Title = $window.Title
    $run.TimeToWindowSeconds = $window.Seconds
    return $run
}

function Complete-FailedStart {
    param($Run, [string]$Heading)
    $state = 'the app process is still running.'
    if (Test-ProcessEnded $Run.Process) {
        $state = "the app process ended with exit code $(Get-ExitCode $Run.Process)."
    }
    $titleMismatch = Get-TitleMismatchText -Title $Run.Title
    Add-SummaryLine "- ${Heading}: no visible window within $WindowWaitSeconds seconds. $state$titleMismatch"
    Stop-AppRun -Run $Run -Reason $Heading
    $output = Complete-AppOutput -Run $Run
    Add-SummaryLine 'App output:'
    Add-OutputToSummary $output.Combined
    Add-Failure "${Heading}: no visible window with title '$ExpectedTitle' within $WindowWaitSeconds seconds. $state$titleMismatch"
}
