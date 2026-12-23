$ErrorActionPreference = 'Stop'

$ExpectedTitle = 'Raktar Code'
$WindowWaitSeconds = 60
$SettleSeconds = 5
$CloseWaitSeconds = 15
$PollMilliseconds = 250
$ClosePollMilliseconds = 200
$KillWaitMilliseconds = 5000
$SizeToleranceLogicalPixels = 2
$ServerName = 'raktar-server.exe'
$AppRelativePath = 'target\debug\raktar.exe'
$ServerRelativePath = 'target\debug\raktar-server.exe'
$SecretPattern = '[0-9a-fA-F]{64}'
$Attempts = @(
    @{ Name = 'default'; Env = @{} },
    @{ Name = 'GPUI_DISABLE_DIRECT_COMPOSITION=1'; Env = @{ GPUI_DISABLE_DIRECT_COMPOSITION = '1' } }
)

$RepoRoot = $env:GITHUB_WORKSPACE
if (-not $RepoRoot) {
    $RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
}
$RunRoot = Join-Path $env:RUNNER_TEMP 'app-window-run'
if (Test-Path -LiteralPath $RunRoot) {
    Remove-Item -LiteralPath $RunRoot -Recurse -Force
}
$ArtifactDir = Join-Path $RunRoot 'artifact'
$LogDir = Join-Path $ArtifactDir 'logs'
$ProgramDir = Join-Path $ArtifactDir 'programs'
New-Item -ItemType Directory -Force -Path $ArtifactDir, $LogDir, $ProgramDir | Out-Null

$script:SummaryLines = [System.Collections.Generic.List[string]]::new()
$script:Failures = [System.Collections.Generic.List[string]]::new()
$script:LiveRuns = [System.Collections.Generic.List[object]]::new()

function Add-SummaryLine {
    param([string]$Line)
    $script:SummaryLines.Add($Line)
}

function Add-Failure {
    param([string]$Message)
    $script:Failures.Add($Message)
    Write-Host "FAIL: $Message"
}

function Write-RunSummary {
    $text = ($script:SummaryLines -join "`n") + "`n"
    Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $text -Encoding utf8
    Set-Content -Path (Join-Path $ArtifactDir 'summary.md') -Value $text -Encoding utf8 -NoNewline
}

function Format-Seconds {
    param([double]$Seconds)
    return [string]::Format([System.Globalization.CultureInfo]::InvariantCulture, '{0:F2}', $Seconds)
}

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
    }
    return 'unknown'
}

function Add-OutputToSummary {
    param([string]$Output)
    $text = $Output
    if ($null -eq $text -or $text.Trim().Length -eq 0) {
        $text = '(no app output)'
    }
    $safe = $text -replace $SecretPattern, '<redacted-64-hex>'
    Add-SummaryLine '```text'
    Add-SummaryLine $safe.TrimEnd()
    Add-SummaryLine '```'
}

function Start-AppRun {
    param(
        [string]$Tag,
        [string]$LocalAppData,
        [hashtable]$ExtraEnv,
        [int]$WaitSeconds,
        [string]$RepoRootPath,
        [string]$LogPath
    )
    $appExe = Join-Path $RepoRootPath $AppRelativePath
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $appExe
    $psi.WorkingDirectory = $RepoRootPath
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Environment['LOCALAPPDATA'] = $LocalAppData
    foreach ($key in $ExtraEnv.Keys) {
        $psi.Environment[$key] = [string]$ExtraEnv[$key]
    }
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    $started = [System.Diagnostics.Stopwatch]::StartNew()
    if (-not $process.Start()) {
        throw "Could not start the app process for $Tag."
    }
    $run = @{
        Tag = $Tag
        Process = $process
        Started = $started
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
    $limit = [double]$WaitSeconds
    while ($started.Elapsed.TotalSeconds -lt $limit) {
        try {
            if ($process.HasExited) {
                break
            }
            $process.Refresh()
            $handle = $process.MainWindowHandle
            $title = $process.MainWindowTitle
        } catch {
            break
        }
        if ($handle -ne [IntPtr]::Zero -and $title -eq $ExpectedTitle) {
            $run.Visible = $true
            $run.Handle = $handle
            $run.Title = $title
            $run.TimeToWindowSeconds = $started.Elapsed.TotalSeconds
            break
        }
        Start-Sleep -Milliseconds $PollMilliseconds
    }
    return $run
}

function Complete-AppOutput {
    param($Run)
    if ($Run.LogsWritten) {
        return [pscustomobject]@{ Combined = '' }
    }
    $Run.LogsWritten = $true
    $stdout = ''
    $stderr = ''
    try {
        if ($Run.StdoutTask.Wait($KillWaitMilliseconds)) {
            $stdout = [string]$Run.StdoutTask.Result
        } else {
            $stderr += "Could not read the app stdout in $KillWaitMilliseconds ms.`n"
        }
    } catch {
        $stderr += "Could not read the app stdout: $($_.Exception.Message)`n"
    }
    try {
        if ($Run.StderrTask.Wait($KillWaitMilliseconds)) {
            $stderr = [string]$Run.StderrTask.Result + $stderr
        } else {
            $stderr += "Could not read the app stderr in $KillWaitMilliseconds ms.`n"
        }
    } catch {
        $stderr += "Could not read the app stderr: $($_.Exception.Message)`n"
    }
    Set-Content -Path $Run.StdoutPath -Value $stdout -Encoding utf8 -NoNewline
    Set-Content -Path $Run.StderrPath -Value $stderr -Encoding utf8 -NoNewline
    $parts = [System.Collections.Generic.List[string]]::new()
    if ($stdout.Trim().Length -gt 0) {
        $parts.Add("stdout:")
        $parts.Add($stdout.TrimEnd())
    }
    if ($stderr.Trim().Length -gt 0) {
        $parts.Add("stderr:")
        $parts.Add($stderr.TrimEnd())
    }
    return [pscustomobject]@{ Combined = ($parts -join "`n") }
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
            }
        }
        $Run.ServerInfo.Add([pscustomobject]@{
                Id = [int]$child.ProcessId
                Path = $path
                Process = $process
            })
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
    if (-not (Test-ProcessEnded $app)) {
        Add-Failure "${Reason}: app process $($app.Id) was still running. It was killed."
        try {
            $app.Kill($true)
        } catch {
            try {
                $app.Kill()
            } catch {
            }
        }
        [void]$app.WaitForExit($KillWaitMilliseconds)
    }
    foreach ($server in $Run.ServerInfo) {
        if ($null -ne $server.Process -and (-not (Test-ProcessEnded $server.Process))) {
            Add-Failure "${Reason}: server process $($server.Id) was still running. It was killed."
            try {
                $server.Process.Kill()
            } catch {
            }
            [void]$server.Process.WaitForExit($KillWaitMilliseconds)
        }
    }
}

function Get-WindowMetrics {
    param([IntPtr]$Handle)
    $rect = [AppWindowRunNative+WindowRect]::new()
    if (-not [AppWindowRunNative]::GetWindowRect($Handle, [ref]$rect)) {
        throw "GetWindowRect failed for window handle $Handle."
    }
    $client = [AppWindowRunNative+WindowRect]::new()
    if (-not [AppWindowRunNative]::GetClientRect($Handle, [ref]$client)) {
        throw "GetClientRect failed for window handle $Handle."
    }
    $dpi = [AppWindowRunNative]::GetDpiForWindow($Handle)
    if ($dpi -eq 0) {
        $dpi = 96
    }
    $outerWidth = [int]($rect.Right - $rect.Left)
    $outerHeight = [int]($rect.Bottom - $rect.Top)
    $clientWidth = [int]($client.Right - $client.Left)
    $clientHeight = [int]($client.Bottom - $client.Top)
    $logicalWidth = [int][Math]::Round(($clientWidth * 96.0) / $dpi)
    $logicalHeight = [int][Math]::Round(($clientHeight * 96.0) / $dpi)
    return [pscustomobject]@{
        Left = [int]$rect.Left
        Top = [int]$rect.Top
        Right = [int]$rect.Right
        Bottom = [int]$rect.Bottom
        OuterWidth = $outerWidth
        OuterHeight = $outerHeight
        ClientWidth = $clientWidth
        ClientHeight = $clientHeight
        Dpi = [int]$dpi
        LogicalWidth = $logicalWidth
        LogicalHeight = $logicalHeight
    }
}

function Save-Screenshots {
    param([IntPtr]$WindowHandle, [string]$OutputDir)
    Add-Type -AssemblyName System.Drawing
    Add-Type -AssemblyName System.Windows.Forms
    $metrics = Get-WindowMetrics -Handle $WindowHandle
    $virtualScreen = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $screenBitmap = [System.Drawing.Bitmap]::new([int]$virtualScreen.Width, [int]$virtualScreen.Height)
    try {
        $graphics = [System.Drawing.Graphics]::FromImage($screenBitmap)
        try {
            $graphics.CopyFromScreen([int]$virtualScreen.Left, [int]$virtualScreen.Top, 0, 0, $screenBitmap.Size)
        } finally {
            $graphics.Dispose()
        }
        $screenPath = Join-Path $OutputDir 'screen.png'
        $screenBitmap.Save($screenPath, [System.Drawing.Imaging.ImageFormat]::Png)
        $left = [Math]::Max($metrics.Left, [int]$virtualScreen.Left)
        $top = [Math]::Max($metrics.Top, [int]$virtualScreen.Top)
        $right = [Math]::Min($metrics.Right, [int]$virtualScreen.Right)
        $bottom = [Math]::Min($metrics.Bottom, [int]$virtualScreen.Bottom)
        $width = $right - $left
        $height = $bottom - $top
        if ($width -le 0 -or $height -le 0) {
            throw "The window rectangle does not intersect the screen."
        }
        $crop = [System.Drawing.Rectangle]::new(($left - [int]$virtualScreen.Left), ($top - [int]$virtualScreen.Top), $width, $height)
        $windowBitmap = $screenBitmap.Clone($crop, $screenBitmap.PixelFormat)
        try {
            $windowPath = Join-Path $OutputDir 'window.png'
            $windowBitmap.Save($windowPath, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $windowBitmap.Dispose()
        }
    } finally {
        $screenBitmap.Dispose()
    }
}

function Close-AppRun {
    param($Run, [string]$Label, [int]$WaitSeconds)
    $app = $Run.Process
    $sent = $false
    if (Test-ProcessEnded $app) {
        Add-Failure "${Label}: the app process $($app.Id) ended before the close."
    } else {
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
    }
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
            Add-Failure "${Label}: server process $($server.Id) did not end within $WaitSeconds seconds. It was killed."
            try {
                $server.Process.Kill()
            } catch {
            }
            [void]$server.Process.WaitForExit($KillWaitMilliseconds)
        }
    }
    if (-not $appEnded) {
        Add-Failure "${Label}: app process $($app.Id) did not end within $WaitSeconds seconds. It was killed."
        try {
            $app.Kill($true)
        } catch {
            try {
                $app.Kill()
            } catch {
            }
        }
        [void]$app.WaitForExit($KillWaitMilliseconds)
    }
    $exitCode = Get-ExitCode $app
    return [pscustomobject]@{
        Sent = $sent
        AppEnded = $appEnded
        ServersEnded = $serversEnded
        ExitCode = $exitCode
        Seconds = $elapsedSeconds
    }
}

function Read-Placement {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $null
    }
    try {
        $raw = Get-Content -LiteralPath $Path -Raw -Encoding utf8
        $value = $raw | ConvertFrom-Json
        foreach ($name in @('x', 'y', 'width', 'height', 'maximized')) {
            if ($null -eq $value.PSObject.Properties[$name]) {
                throw "The placement file has no field $name."
            }
        }
        return [pscustomobject]@{
            Raw = $raw.Trim()
            X = [int]$value.x
            Y = [int]$value.y
            Width = [int]$value.width
            Height = [int]$value.height
            Maximized = [bool]$value.maximized
        }
    } catch {
        Write-Host "Could not read the placement file: $($_.Exception.Message)"
        return $null
    }
}

function Add-PlacementToSummary {
    param([string]$Heading, $Placement)
    if ($null -eq $Placement) {
        Add-SummaryLine "- ${Heading}: missing or unreadable."
        return
    }
    Add-SummaryLine "- ${Heading}: x=$($Placement.X), y=$($Placement.Y), width=$($Placement.Width), height=$($Placement.Height), maximized=$($Placement.Maximized)."
    Add-SummaryLine '```json'
    Add-SummaryLine $Placement.Raw
    Add-SummaryLine '```'
}

function Invoke-FirstRun {
    param($Successful, [string]$ArtifactRoot)
    $run = $Successful.Run
    $localAppData = $Successful.LocalAppData
    $placementPath = Join-Path (Join-Path $localAppData 'raktar-code') 'window-placement.json'
    Add-SummaryLine "- Title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    Add-SummaryLine "- Waited $SettleSeconds seconds after the window became visible."
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        Add-SummaryLine "- Window size: $($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (client physical $($metrics.ClientWidth) x $($metrics.ClientHeight), outer physical $($metrics.OuterWidth) x $($metrics.OuterHeight), dpi $($metrics.Dpi))."
    } catch {
        Add-Failure "First start: could not measure the window: $($_.Exception.Message)"
    }
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot
        Add-SummaryLine '- Pictures: screen.png and window.png.'
    } catch {
        Add-Failure "Pictures failed: $($_.Exception.Message)"
        Add-SummaryLine "- Pictures: not saved. $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'First close'
    $close = Close-AppRun -Run $run -Label 'First close' -WaitSeconds $CloseWaitSeconds
    [void](Complete-AppOutput -Run $run)
    Add-SummaryLine "- First close: CloseMainWindow sent=$($close.Sent), app exit code=$($close.ExitCode), app ended=$($close.AppEnded), server ended=$($close.ServersEnded), wait $(Format-Seconds $close.Seconds) seconds."
    if ($close.ExitCode -ne 0) {
        Add-Failure "First close: app exit code was $($close.ExitCode), expected 0."
    }
    $placement = $null
    if (Test-Path -LiteralPath $placementPath) {
        Copy-Item -LiteralPath $placementPath -Destination (Join-Path $ArtifactRoot 'window-placement-first-run.json') -Force
        $placement = Read-Placement -Path $placementPath
        if ($null -eq $placement) {
            Add-Failure "First close: the placement file could not be parsed."
        }
        Add-PlacementToSummary 'Placement file after first close' $placement
    } else {
        Add-Failure "First close: the placement file is missing at $placementPath."
        Add-SummaryLine '- Placement file after first close: missing.'
    }
    $passed = $close.AppEnded -and $close.ServersEnded -and ($close.ExitCode -eq 0) -and ($null -ne $placement)
    return [pscustomobject]@{
        Passed = $passed
        LocalAppData = $localAppData
        PlacementPath = $placementPath
        Placement = $placement
    }
}

function Invoke-SecondRun {
    param($Successful, $FirstResult, [string]$ArtifactRoot)
    $localAppData = $FirstResult.LocalAppData
    $placementPath = $FirstResult.PlacementPath
    $expected = $FirstResult.Placement
    $run = Start-AppRun -Tag 'run2' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        $state = 'the app process is still running.'
        if (Test-ProcessEnded $run.Process) {
            $state = "the app process ended with exit code $(Get-ExitCode $run.Process)."
        }
        Add-SummaryLine "- Second start: no visible window within $WindowWaitSeconds seconds. $state"
        Stop-AppRun -Run $run -Reason 'Second start'
        $output = Complete-AppOutput -Run $run
        Add-SummaryLine 'App output:'
        Add-OutputToSummary $output.Combined
        Add-Failure "Second start: no visible window with title '$ExpectedTitle' within $WindowWaitSeconds seconds. $state"
        if (Test-Path -LiteralPath $placementPath) {
            Copy-Item -LiteralPath $placementPath -Destination (Join-Path $ArtifactRoot 'window-placement.json') -Force
        }
        return
    }
    Add-SummaryLine "- Second start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        $widthDelta = [Math]::Abs($metrics.LogicalWidth - $expected.Width)
        $heightDelta = [Math]::Abs($metrics.LogicalHeight - $expected.Height)
        $sizeMatches = ($widthDelta -le $SizeToleranceLogicalPixels) -and ($heightDelta -le $SizeToleranceLogicalPixels)
        Add-SummaryLine "- Second window size: $($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (client physical $($metrics.ClientWidth) x $($metrics.ClientHeight), outer physical $($metrics.OuterWidth) x $($metrics.OuterHeight), dpi $($metrics.Dpi)). Placement: $($expected.Width) x $($expected.Height). Size matches: $sizeMatches."
        if (-not $sizeMatches) {
            Add-Failure "Second start: window size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) does not match the placement $($expected.Width) x $($expected.Height)."
        }
    } catch {
        Add-Failure "Second start: could not measure the window: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Second close'
    $close = Close-AppRun -Run $run -Label 'Second close' -WaitSeconds $CloseWaitSeconds
    [void](Complete-AppOutput -Run $run)
    Add-SummaryLine "- Second close: CloseMainWindow sent=$($close.Sent), app exit code=$($close.ExitCode), app ended=$($close.AppEnded), server ended=$($close.ServersEnded), wait $(Format-Seconds $close.Seconds) seconds."
    if ($close.ExitCode -ne 0) {
        Add-Failure "Second close: app exit code was $($close.ExitCode), expected 0."
    }
    if (Test-Path -LiteralPath $placementPath) {
        Copy-Item -LiteralPath $placementPath -Destination (Join-Path $ArtifactRoot 'window-placement.json') -Force
        $placement = Read-Placement -Path $placementPath
        if ($null -eq $placement) {
            Add-Failure "Second close: the placement file could not be parsed."
        }
        Add-PlacementToSummary 'Placement file after second close' $placement
    } else {
        Add-Failure "Second close: the placement file is missing at $placementPath."
        Add-SummaryLine '- Placement file after second close: missing.'
    }
}

function Invoke-AppWindowRun {
    Add-SummaryLine '# App window run'
    Add-SummaryLine ''
    $appExe = Join-Path $RepoRoot $AppRelativePath
    $serverExe = Join-Path $RepoRoot $ServerRelativePath
    if (-not (Test-Path -LiteralPath $appExe)) {
        throw "The app program is missing at $appExe."
    }
    if (-not (Test-Path -LiteralPath $serverExe)) {
        throw "The server program is missing at $serverExe."
    }
    Copy-Item -LiteralPath $appExe -Destination (Join-Path $ProgramDir 'raktar.exe') -Force
    Copy-Item -LiteralPath $serverExe -Destination (Join-Path $ProgramDir 'raktar-server.exe') -Force
    [void][AppWindowRunNative]::SetProcessDpiAwarenessContext([IntPtr](-4))
    $successful = $null
    for ($index = 0; $index -lt $Attempts.Count; $index++) {
        $attempt = $Attempts[$index]
        $attemptNumber = $index + 1
        $localAppData = Join-Path $RunRoot "attempt-$attemptNumber\localappdata"
        New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
        $run = Start-AppRun -Tag "attempt-$attemptNumber" -LocalAppData $localAppData -ExtraEnv $attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
        if ($run.Visible) {
            Add-SummaryLine "- Visible window: attempt $attemptNumber ($($attempt.Name)) at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
            $successful = @{ Run = $run; LocalAppData = $localAppData; AttemptNumber = $attemptNumber; Attempt = $attempt }
            break
        }
        $state = 'the app process is still running.'
        if (Test-ProcessEnded $run.Process) {
            $state = "the app process ended with exit code $(Get-ExitCode $run.Process)."
        }
        Add-SummaryLine "- Attempt $attemptNumber ($($attempt.Name)): no visible window within $WindowWaitSeconds seconds. $state"
        Stop-AppRun -Run $run -Reason "Attempt $attemptNumber"
        $output = Complete-AppOutput -Run $run
        Add-SummaryLine 'App output:'
        Add-OutputToSummary $output.Combined
        Add-Failure "Attempt $attemptNumber ($($attempt.Name)): no visible window with title '$ExpectedTitle' within $WindowWaitSeconds seconds. $state"
    }
    if ($null -eq $successful) {
        Add-Failure "The runner did not draw a GPUI window in $($Attempts.Count) attempts. This is a valid runner limit. See the app output above."
        return
    }
    $first = Invoke-FirstRun -Successful $successful -ArtifactRoot $ArtifactDir
    if (-not $first.Passed) {
        Add-SummaryLine '- Second start: skipped because the first run did not pass every check.'
        if (Test-Path -LiteralPath $first.PlacementPath) {
            Copy-Item -LiteralPath $first.PlacementPath -Destination (Join-Path $ArtifactDir 'window-placement.json') -Force
        }
        return
    }
    Invoke-SecondRun -Successful $successful -FirstResult $first -ArtifactRoot $ArtifactDir
}

function Protect-LogsFromSecrets {
    $files = @(Get-ChildItem -Path $LogDir -Filter '*.log' -File -ErrorAction SilentlyContinue)
    $found = 0
    foreach ($file in $files) {
        $text = Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8
        if ($null -eq $text) {
            continue
        }
        $count = ([regex]::Matches($text, $SecretPattern)).Count
        if ($count -gt 0) {
            $found += $count
            $redacted = [regex]::Replace($text, $SecretPattern, '<redacted-64-hex>')
            Set-Content -LiteralPath $file.FullName -Value $redacted -Encoding utf8 -NoNewline
            Add-Failure "Secret scan: $($file.Name) held $count 64 hex character value. The value was redacted."
            Write-Host "SECRET SCAN: $($file.Name) held $count 64 hex character value. The value was redacted."
        }
    }
    return [pscustomobject]@{ LogCount = $files.Count; Found = $found }
}

$exitCode = 0
try {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AppWindowRunNative {
    [StructLayout(LayoutKind.Sequential)]
    public struct WindowRect {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr handle, out WindowRect rect);
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr handle, out WindowRect rect);
    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr handle);
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
}
"@
    Invoke-AppWindowRun
} catch {
    Add-Failure "Unhandled error: $($_.Exception.Message)"
} finally {
    foreach ($run in $script:LiveRuns) {
        try {
            if (-not (Test-ProcessEnded $run.Process)) {
                try {
                    $run.Process.Kill($true)
                } catch {
                    try {
                        $run.Process.Kill()
                    } catch {
                    }
                }
                [void]$run.Process.WaitForExit($KillWaitMilliseconds)
            }
            foreach ($server in $run.ServerInfo) {
                if ($null -ne $server.Process -and (-not (Test-ProcessEnded $server.Process))) {
                    try {
                        $server.Process.Kill()
                    } catch {
                    }
                    [void]$server.Process.WaitForExit($KillWaitMilliseconds)
                }
            }
            if (-not $run.LogsWritten) {
                [void](Complete-AppOutput -Run $run)
            }
        } catch {
            Add-Failure "Cleanup failed for $($run.Tag): $($_.Exception.Message)"
        }
    }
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
    Add-SummaryLine "- Secret scan: $($secretScan.Found) 64 hex character values in $($secretScan.LogCount) log files."
    try {
        Write-RunSummary
    } catch {
        Write-Host "Could not write the run summary: $($_.Exception.Message)"
        $exitCode = 1
    }
}
exit $exitCode
