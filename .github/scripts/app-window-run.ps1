$ErrorActionPreference = 'Stop'

$ExpectedTitle = 'Raktar Code'
$WindowWaitSeconds = 60
$SettleSeconds = 5
$CloseWaitSeconds = 15
$PollMilliseconds = 250
$ClosePollMilliseconds = 200
$KillWaitMilliseconds = 5000
# GPUI splits the Windows invisible window border symmetrically, so the Win32 client origin can differ by 4 pixels on the vertical axis. Allow 8 pixels on each axis.
$PlacementOriginToleranceLogicalPixels = 8
$ServerName = 'raktar-server.exe'
$AppRelativePath = 'target\debug\raktar.exe'
$ServerRelativePath = 'target\debug\raktar-server.exe'
$SecretPattern = '[0-9a-fA-F]{64}'
$RestorePlacement = @{ X = 60; Y = 40; Width = 800; Height = 600; Maximized = $false }
$OffDisplayPlacement = @{ X = 5000; Y = 5000; Width = 800; Height = 600; Maximized = $false }
$TopBarHeightLogical = 36.0
$WindowControlWidthLogical = 46.0
$WindowControlCount = 3
$DarkPanelLimit = 80
$DarkButtonBrightLimit = 160
$DarkPreferencesJson = "{`n  `"appearance_mode`": `"dark`"`n}`n"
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
$script:CurrentPlacementPath = $null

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

function Test-WithinTolerance {
    param([int]$Actual, [int]$Expected, [int]$Tolerance)
    return [Math]::Abs($Actual - $Expected) -le $Tolerance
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

function Write-PlacementFile {
    param([string]$Path, [hashtable]$Values)
    $folder = Split-Path -Parent $Path
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $record = [ordered]@{
        x = [int]$Values.X
        y = [int]$Values.Y
        width = [int]$Values.Width
        height = [int]$Values.Height
        maximized = [bool]$Values.Maximized
    }
    $json = ($record | ConvertTo-Json) + "`n"
    Set-Content -LiteralPath $Path -Value $json -Encoding utf8 -NoNewline
}

function Write-DarkPreferences {
    param([string]$StateHome)
    New-Item -ItemType Directory -Force -Path $StateHome | Out-Null
    $path = Join-Path $StateHome 'device-preferences.json'
    Set-Content -LiteralPath $path -Value $DarkPreferencesJson -Encoding utf8 -NoNewline
    return $path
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
        $parts.Add('stdout:')
        $parts.Add($stdout.TrimEnd())
    }
    if ($stderr.Trim().Length -gt 0) {
        $parts.Add('stderr:')
        $parts.Add($stderr.TrimEnd())
    }
    return [pscustomobject]@{ Combined = ($parts -join "`n") }
}

function Complete-FailedStart {
    param($Run, [string]$Heading)
    $state = 'the app process is still running.'
    if (Test-ProcessEnded $Run.Process) {
        $state = "the app process ended with exit code $(Get-ExitCode $Run.Process)."
    }
    Add-SummaryLine "- ${Heading}: no visible window within $WindowWaitSeconds seconds. $state"
    Stop-AppRun -Run $Run -Reason $Heading
    $output = Complete-AppOutput -Run $Run
    Add-SummaryLine 'App output:'
    Add-OutputToSummary $output.Combined
    Add-Failure "${Heading}: no visible window with title '$ExpectedTitle' within $WindowWaitSeconds seconds. $state"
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
    $origin = [AppWindowRunNative+WindowPoint]::new()
    if (-not [AppWindowRunNative]::ClientToScreen($Handle, [ref]$origin)) {
        throw "ClientToScreen failed for window handle $Handle."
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
    $logicalX = [int][Math]::Round(($origin.X * 96.0) / $dpi)
    $logicalY = [int][Math]::Round(($origin.Y * 96.0) / $dpi)
    $widthOffset = $outerWidth - $clientWidth
    $heightOffset = $outerHeight - $clientHeight
    $boundsX = [int]([int]$rect.Left + [int][Math]::Floor($widthOffset / 2.0))
    $boundsY = [int]([int]$rect.Top + [int][Math]::Floor($heightOffset / 2.0))
    $boundsLogicalX = [int][Math]::Round(($boundsX * 96.0) / $dpi)
    $boundsLogicalY = [int][Math]::Round(($boundsY * 96.0) / $dpi)
    return [pscustomobject]@{
        Left = [int]$rect.Left
        Top = [int]$rect.Top
        Right = [int]$rect.Right
        Bottom = [int]$rect.Bottom
        OuterWidth = $outerWidth
        OuterHeight = $outerHeight
        ClientWidth = $clientWidth
        ClientHeight = $clientHeight
        ClientX = $logicalX
        ClientY = $logicalY
        BoundsX = $boundsLogicalX
        BoundsY = $boundsLogicalY
        Dpi = [int]$dpi
        LogicalWidth = $logicalWidth
        LogicalHeight = $logicalHeight
    }
}

function Measure-DarkButtonStrip {
    param([string]$WindowImagePath, $Metrics)
    Add-Type -AssemblyName System.Drawing
    $bitmap = [System.Drawing.Bitmap]::new($WindowImagePath)
    try {
        $scale = $Metrics.Dpi / 96.0
        $leftOffset = [int](($Metrics.OuterWidth - $Metrics.ClientWidth) / 2)
        $topOffset = [int](($Metrics.OuterHeight - $Metrics.ClientHeight) / 2)
        $stripWidth = [int][Math]::Round($WindowControlCount * $WindowControlWidthLogical * $scale)
        $barHeight = [int][Math]::Round($TopBarHeightLogical * $scale)
        $x0 = [Math]::Max(0, $leftOffset + $Metrics.ClientWidth - $stripWidth)
        $y0 = [Math]::Max(0, $topOffset)
        $x1 = [Math]::Min($bitmap.Width, $leftOffset + $Metrics.ClientWidth)
        $y1 = [Math]::Min($bitmap.Height, $topOffset + $barHeight)
        $bright = 0
        $count = 0
        for ($y = $y0; $y -lt $y1; $y++) {
            for ($x = $x0; $x -lt $x1; $x++) {
                $color = $bitmap.GetPixel($x, $y)
                if ($color.R -ge $DarkButtonBrightLimit -and $color.G -ge $DarkButtonBrightLimit -and $color.B -ge $DarkButtonBrightLimit) {
                    $bright++
                }
                $count++
            }
        }
        $panelX = [Math]::Min($bitmap.Width - 1, $leftOffset + 4)
        $panelY = [Math]::Min($bitmap.Height - 1, $topOffset + 4)
        $panel = $bitmap.GetPixel($panelX, $panelY)
        return [pscustomobject]@{
            BrightPixels = $bright
            Pixels = $count
            PanelR = [int]$panel.R
            PanelG = [int]$panel.G
            PanelB = [int]$panel.B
        }
    } finally {
        $bitmap.Dispose()
    }
}

function Save-Screenshots {
    param([IntPtr]$WindowHandle, [string]$OutputDir, [string]$ScreenName, [string]$WindowName)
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
        $screenPath = Join-Path $OutputDir $ScreenName
        $screenBitmap.Save($screenPath, [System.Drawing.Imaging.ImageFormat]::Png)
        $left = [Math]::Max($metrics.Left, [int]$virtualScreen.Left)
        $top = [Math]::Max($metrics.Top, [int]$virtualScreen.Top)
        $right = [Math]::Min($metrics.Right, [int]$virtualScreen.Right)
        $bottom = [Math]::Min($metrics.Bottom, [int]$virtualScreen.Bottom)
        $width = $right - $left
        $height = $bottom - $top
        if ($width -le 0 -or $height -le 0) {
            throw 'The window rectangle does not intersect the screen.'
        }
        $crop = [System.Drawing.Rectangle]::new(($left - [int]$virtualScreen.Left), ($top - [int]$virtualScreen.Top), $width, $height)
        $windowBitmap = $screenBitmap.Clone($crop, $screenBitmap.PixelFormat)
        try {
            $windowPath = Join-Path $OutputDir $WindowName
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
    return [pscustomobject]@{
        Sent = $sent
        AppEnded = $appEnded
        ServersEnded = $serversEnded
        ExitCode = (Get-ExitCode $app)
        Seconds = $elapsedSeconds
    }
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

function Save-RunPlacement {
    param([string]$PlacementPath, [string]$ArtifactRoot, [string]$ArtifactName, [string]$Heading)
    if (-not (Test-Path -LiteralPath $PlacementPath)) {
        Add-Failure "${Heading}: the placement file is missing at $PlacementPath."
        Add-SummaryLine "- ${Heading}: missing."
        return $null
    }
    Copy-Item -LiteralPath $PlacementPath -Destination (Join-Path $ArtifactRoot $ArtifactName) -Force
    $placement = Read-Placement -Path $PlacementPath
    if ($null -eq $placement) {
        Add-Failure "${Heading}: the placement file could not be parsed."
    }
    Add-PlacementToSummary $Heading $placement
    return $placement
}

function Invoke-FirstRun {
    param($Successful, [string]$ArtifactRoot)
    $run = $Successful.Run
    $localAppData = $Successful.LocalAppData
    $placementPath = Join-Path (Join-Path $localAppData 'raktar-code') 'window-placement.json'
    $script:CurrentPlacementPath = $placementPath
    Add-SummaryLine "- Title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    Add-SummaryLine "- Waited $SettleSeconds seconds after the window became visible."
    $defaultMetrics = $null
    try {
        $defaultMetrics = Get-WindowMetrics -Handle $run.Handle
        Add-SummaryLine "- Window size: $($defaultMetrics.LogicalWidth) x $($defaultMetrics.LogicalHeight) logical pixels (client physical $($defaultMetrics.ClientWidth) x $($defaultMetrics.ClientHeight), outer physical $($defaultMetrics.OuterWidth) x $($defaultMetrics.OuterHeight), dpi $($defaultMetrics.Dpi))."
    } catch {
        Add-Failure "First start: could not measure the window: $($_.Exception.Message)"
    }
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen.png' -WindowName 'window.png'
        Add-SummaryLine '- Pictures: screen.png and window.png.'
    } catch {
        Add-Failure "Pictures failed: $($_.Exception.Message)"
        Add-SummaryLine "- Pictures: not saved. $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'First close'
    $close = Invoke-CloseAndReport -Run $run -Label 'First close'
    $placement = Save-RunPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot -ArtifactName 'window-placement-first-run.json' -Heading 'Placement file after first close'
    $passed = $close.AppEnded -and $close.ServersEnded -and ($close.ExitCode -eq 0) -and ($null -ne $placement) -and ($null -ne $defaultMetrics)
    return [pscustomobject]@{
        Passed = $passed
        LocalAppData = $localAppData
        PlacementPath = $placementPath
        Placement = $placement
        DefaultWidth = $defaultMetrics.LogicalWidth
        DefaultHeight = $defaultMetrics.LogicalHeight
    }
}

function Invoke-SecondRun {
    param($Successful, $FirstResult, [string]$ArtifactRoot)
    $localAppData = $FirstResult.LocalAppData
    $stateHome = Join-Path $localAppData 'raktar-code'
    $placementPath = $FirstResult.PlacementPath
    Write-PlacementFile -Path $placementPath -Values $RestorePlacement
    $written = Read-Placement -Path $placementPath
    Add-SummaryLine "- Placement set before second start: x=$($RestorePlacement.X), y=$($RestorePlacement.Y), width=$($RestorePlacement.Width), height=$($RestorePlacement.Height), maximized=$($RestorePlacement.Maximized)."
    if ($null -eq $written) {
        Add-Failure 'Second start: could not read the placement file written before the start.'
    }
    $preferencesPath = Write-DarkPreferences -StateHome $stateHome
    Add-SummaryLine "- Wrote device-preferences.json with appearance_mode dark at $preferencesPath."
    $run = Start-AppRun -Tag 'run2' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Second start'
        return $false
    }
    Add-SummaryLine "- Second start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    $deletedPlacement = $false
    if (Test-Path -LiteralPath $placementPath) {
        Remove-Item -LiteralPath $placementPath -Force
        $deletedPlacement = $true
    }
    Add-SummaryLine "- Deleted the placement file after the window showed: $deletedPlacement."
    if (-not $deletedPlacement) {
        Add-Failure 'Second start: the placement file was missing after the window showed, so the delete proof failed.'
    }
    Start-Sleep -Seconds $SettleSeconds
    Add-SummaryLine "- Waited $SettleSeconds seconds after the visible window."
    $metrics = $null
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        $originMatches = (Test-WithinTolerance $metrics.ClientX $RestorePlacement.X $PlacementOriginToleranceLogicalPixels) -and (Test-WithinTolerance $metrics.ClientY $RestorePlacement.Y $PlacementOriginToleranceLogicalPixels)
        $sizeMatches = ($metrics.LogicalWidth -eq $RestorePlacement.Width) -and ($metrics.LogicalHeight -eq $RestorePlacement.Height)
        Add-SummaryLine "- Second window client: size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (client physical $($metrics.ClientWidth) x $($metrics.ClientHeight), outer physical $($metrics.OuterWidth) x $($metrics.OuterHeight), outer origin ($($metrics.Left), $($metrics.Top)), dpi $($metrics.Dpi)). Expected size: $($RestorePlacement.Width) x $($RestorePlacement.Height). Size matches exactly: $sizeMatches. GPUI window bounds origin ($($metrics.BoundsX), $($metrics.BoundsY)). Win32 client origin ($($metrics.ClientX), $($metrics.ClientY)). Expected position ($($RestorePlacement.X), $($RestorePlacement.Y)). Origin within $PlacementOriginToleranceLogicalPixels pixels on each axis: $originMatches."
        if (-not $originMatches) {
            Add-Failure "Second start: Win32 client origin ($($metrics.ClientX), $($metrics.ClientY)) is more than $PlacementOriginToleranceLogicalPixels pixels from the placement ($($RestorePlacement.X), $($RestorePlacement.Y))."
        }
        if (-not $sizeMatches) {
            Add-Failure "Second start: window client size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) does not equal the placement $($RestorePlacement.Width) x $($RestorePlacement.Height)."
        }
    } catch {
        Add-Failure "Second start: could not measure the window: $($_.Exception.Message)"
    }
    $shotsSaved = $false
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-dark.png' -WindowName 'window-dark.png'
        $shotsSaved = $true
        Add-SummaryLine '- Dark pictures: screen-dark.png and window-dark.png.'
    } catch {
        Add-Failure "Dark pictures failed: $($_.Exception.Message)"
        Add-SummaryLine "- Dark pictures: not saved. $($_.Exception.Message)"
    }
    if ($shotsSaved -and $null -ne $metrics) {
        try {
            $dark = Measure-DarkButtonStrip -WindowImagePath (Join-Path $ArtifactRoot 'window-dark.png') -Metrics $metrics
            $darkPanel = ($dark.PanelR -le $DarkPanelLimit) -and ($dark.PanelG -le $DarkPanelLimit) -and ($dark.PanelB -le $DarkPanelLimit)
            $lightSymbols = $dark.BrightPixels -gt 0
            Add-SummaryLine "- Dark window buttons: bright pixels in the button strip $($dark.BrightPixels) of $($dark.Pixels) (light symbols: $lightSymbols). Top bar panel pixel: $($dark.PanelR), $($dark.PanelG), $($dark.PanelB) (dark panel: $darkPanel)."
            if (-not $darkPanel) {
                Add-Failure 'Second start: the top bar panel pixel is not dark. The dark palette did not apply.'
            }
            if (-not $lightSymbols) {
                Add-Failure 'Second start: no light window button pixels found in the dark palette.'
            }
        } catch {
            Add-Failure "Second start: could not check the dark window buttons: $($_.Exception.Message)"
        }
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Second close'
    $close = Invoke-CloseAndReport -Run $run -Label 'Second close'
    $placement = Save-RunPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot -ArtifactName 'window-placement-after-second-run.json' -Heading 'Placement file after second close'
    if ($null -ne $placement) {
        Add-SummaryLine '- The app wrote the placement file on close: True.'
        $fileMatches = ($placement.X -eq $RestorePlacement.X) -and ($placement.Y -eq $RestorePlacement.Y) -and ($placement.Width -eq $RestorePlacement.Width) -and ($placement.Height -eq $RestorePlacement.Height) -and ($placement.Maximized -eq [bool]$RestorePlacement.Maximized)
        Add-SummaryLine "- Placement file after close holds the same position and size as before the start: $fileMatches."
        if (-not $fileMatches) {
            Add-Failure 'Second close: the placement file does not hold the same position and size as before the start.'
        }
    }
    return ($close.AppEnded -and $close.ServersEnded)
}

function Invoke-ThirdRun {
    param($Successful, $FirstResult, [string]$ArtifactRoot)
    $localAppData = $FirstResult.LocalAppData
    $placementPath = $FirstResult.PlacementPath
    Write-PlacementFile -Path $placementPath -Values $OffDisplayPlacement
    Add-SummaryLine "- Placement set before third start: x=$($OffDisplayPlacement.X), y=$($OffDisplayPlacement.Y), width=$($OffDisplayPlacement.Width), height=$($OffDisplayPlacement.Height), maximized=$($OffDisplayPlacement.Maximized) (outside every display)."
    $run = Start-AppRun -Tag 'run3' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Third start'
        if (Test-Path -LiteralPath $placementPath) {
            Copy-Item -LiteralPath $placementPath -Destination (Join-Path $ArtifactRoot 'window-placement.json') -Force
        }
        return
    }
    Add-SummaryLine "- Third start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        $defaultMatches = ($metrics.LogicalWidth -eq $FirstResult.DefaultWidth) -and ($metrics.LogicalHeight -eq $FirstResult.DefaultHeight)
        Add-SummaryLine "- Third window size: $($metrics.LogicalWidth) x $($metrics.LogicalHeight) logical pixels (client physical $($metrics.ClientWidth) x $($metrics.ClientHeight), outer physical $($metrics.OuterWidth) x $($metrics.OuterHeight), dpi $($metrics.Dpi)). Default size from first start: $($FirstResult.DefaultWidth) x $($FirstResult.DefaultHeight). Matches: $defaultMatches."
        if (-not $defaultMatches) {
            Add-Failure "Third start: window size $($metrics.LogicalWidth) x $($metrics.LogicalHeight) does not match the default size $($FirstResult.DefaultWidth) x $($FirstResult.DefaultHeight)."
        }
    } catch {
        Add-Failure "Third start: could not measure the window: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Third close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Third close')
    [void](Save-RunPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot -ArtifactName 'window-placement.json' -Heading 'Placement file after third close')
}

function Invoke-AppWindowRun {
    Add-SummaryLine '# App window run'
    Add-SummaryLine ''
    $branch = $env:GITHUB_REF_NAME
    if (-not $branch) {
        $branch = $env:GITHUB_REF
    }
    $headSha = $env:GITHUB_SHA
    Add-SummaryLine "- Branch: $branch"
    Add-SummaryLine "- Head SHA: $headSha"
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
        return
    }
    $secondCompleted = Invoke-SecondRun -Successful $successful -FirstResult $first -ArtifactRoot $ArtifactDir
    if (-not $secondCompleted) {
        Add-SummaryLine '- Third start: skipped because the second run did not complete.'
        return
    }
    Invoke-ThirdRun -Successful $successful -FirstResult $first -ArtifactRoot $ArtifactDir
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
    [StructLayout(LayoutKind.Sequential)]
    public struct WindowPoint {
        public int X;
        public int Y;
    }
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr handle, out WindowRect rect);
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr handle, out WindowRect rect);
    [DllImport("user32.dll")]
    public static extern bool ClientToScreen(IntPtr handle, ref WindowPoint point);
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
    $finalPlacement = Join-Path $ArtifactDir 'window-placement.json'
    if ($null -ne $script:CurrentPlacementPath -and (Test-Path -LiteralPath $script:CurrentPlacementPath) -and (-not (Test-Path -LiteralPath $finalPlacement))) {
        Copy-Item -LiteralPath $script:CurrentPlacementPath -Destination $finalPlacement -Force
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
