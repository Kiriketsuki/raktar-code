$ShortRunFolderName = 'short-run'
$ShortRunProjectFolderName = 'project'
$ShortRunSessionsFolderName = 'sessions'
$ShortRunShortcutName = 'RaktarCodeShortRun.lnk'
$ShortRunProcessWaitSeconds = 15.0
$ShortRunTileOffsetLogicalPx = 16
$ShortRunTileHalfSizeLogicalPx = 8
$ShortRunTileMinSpread = 15
$ShortRunPeSignatureOffset = 0x3C
$ShortRunPeSubsystemOffset = 0x5C
$ShortRunPeGuiSubsystem = 2

function Test-ExecutableIsGuiSubsystem {
    param([string]$ExecutablePath)
    try {
        $stream = [System.IO.File]::OpenRead($ExecutablePath)
        try {
            $reader = [System.IO.BinaryReader]::new($stream)
            $stream.Position = $ShortRunPeSignatureOffset
            $peOffset = $reader.ReadInt32()
            $stream.Position = $peOffset + $ShortRunPeSubsystemOffset
            $subsystem = $reader.ReadUInt16()
            return ($subsystem -eq $ShortRunPeGuiSubsystem)
        } finally {
            $stream.Dispose()
        }
    } catch {
        return $false
    }
}

function New-ShortRunContext {
    param($Successful, [string]$ArtifactRoot)
    $baseDir = Join-Path $RunRoot $ShortRunFolderName
    $localAppData = Join-Path $baseDir 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $projectDir = Join-Path $baseDir $ShortRunProjectFolderName
    $sessionsDir = Join-Path $baseDir $ShortRunSessionsFolderName
    $fakeAgentCopy = Join-Path $baseDir 'raktar-fake-agent.exe'
    New-Item -ItemType Directory -Force -Path $baseDir, $localAppData, $stateHome, $projectDir, $sessionsDir | Out-Null
    Copy-Item -LiteralPath $FakeAgentProgramPath -Destination $fakeAgentCopy -Force
    Initialize-ShortRunGitProject -ProjectDir $projectDir
    $desktopDir = [Environment]::GetFolderPath('Desktop')
    if (-not $desktopDir) { $desktopDir = $baseDir }
    $shortcutPath = Join-Path $desktopDir $ShortRunShortcutName
    New-AppDesktopShortcut -ShortcutPath $shortcutPath -TargetPath $AppProgramPath -WorkingDirectory $RepoRoot
    return [pscustomobject]@{
        Successful = $Successful
        ArtifactRoot = $ArtifactRoot
        BaseDir = $baseDir
        LocalAppData = $localAppData
        StateHome = $stateHome
        ProjectDir = $projectDir
        SessionsDir = $sessionsDir
        FakeAgentPath = $fakeAgentCopy
        ShortcutPath = $shortcutPath
        AppIsGuiSubsystem = (Test-ExecutableIsGuiSubsystem -ExecutablePath $AppProgramPath)
        Run = $null
        TileColor = $null
        MovedMetrics = $null
        DraftComposerTop = $null
        ThreadId = $null
        Results = [System.Collections.Generic.List[object]]::new()
        StopWatch = [System.Diagnostics.Stopwatch]::StartNew()
    }
}

function Initialize-ShortRunGitProject {
    param([string]$ProjectDir)
    $notesPath = Join-Path $ProjectDir 'notes.md'
    Set-Content -LiteralPath $notesPath -Value "one`ntwo`nthree`nfour`n" -Encoding utf8 -NoNewline
    $gitArgs = @(
        @('init'),
        @('add', 'notes.md'),
        @('-c', 'user.name=check', '-c', 'user.email=check@example.com', 'commit', '-m', 'start')
    )
    foreach ($gitArgList in $gitArgs) {
        $proc = Start-Process -FilePath 'git' -ArgumentList $gitArgList -WorkingDirectory $ProjectDir -Wait -PassThru -NoNewWindow
        if ($proc.ExitCode -ne 0) {
            throw "short run git setup failed on git $($gitArgList -join ' ') with exit code $($proc.ExitCode)."
        }
    }
}

function New-AppDesktopShortcut {
    param([string]$ShortcutPath, [string]$TargetPath, [string]$WorkingDirectory)
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($ShortcutPath)
    $shortcut.TargetPath = $TargetPath
    $shortcut.WorkingDirectory = $WorkingDirectory
    $shortcut.Save()
}

function Add-ShortRunStepResult {
    param(
        $Context,
        [int]$StepNumber,
        [string]$ExpectedLine,
        [ValidateSet('passed', 'failed', 'picture only', 'not possible here', 'fault', 'skipped')]
        [string]$Status,
        [string]$Note = ''
    )
    $Context.Results.Add([pscustomobject]@{
        Step = $StepNumber
        Status = $Status
        Note = $Note
    })
    if ($Status -eq 'failed') {
        Add-Failure "Short run step $StepNumber ($ExpectedLine): $Note"
    }
}

function Save-ShortRunPicture {
    param([IntPtr]$Handle, $Context, [string]$Stem)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $Context.ArtifactRoot `
            -ScreenName "screen-short-run-$Stem.png" -WindowName "short-run-$Stem.png"
        return "short-run-$Stem.png"
    } catch {
        Add-Failure "Short run picture $Stem failed: $($_.Exception.Message)"
        return ''
    }
}

function New-ShortcutRunRecord {
    param([string]$Tag, $Process, $Window)
    return @{
        Tag = $Tag
        Process = $Process
        StdoutTask = $null
        StderrTask = $null
        StdoutPath = Join-Path $LogDir "$Tag-app-stdout.log"
        StderrPath = Join-Path $LogDir "$Tag-app-stderr.log"
        LogsWritten = $true
        Visible = $Window.Visible
        Handle = $Window.Handle
        Title = $Window.Title
        TimeToWindowSeconds = $Window.Seconds
        ServerInfo = [System.Collections.Generic.List[object]]::new()
    }
}

function Start-AppViaShortcut {
    param($Context, [string]$Tag)
    $beforePids = @(Get-Process -Name 'raktar' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
    $savedEnv = @{}
    $savedEnv['LOCALAPPDATA'] = [Environment]::GetEnvironmentVariable('LOCALAPPDATA', 'Process')
    [Environment]::SetEnvironmentVariable('LOCALAPPDATA', $Context.LocalAppData, 'Process')
    foreach ($key in $Context.Successful.Attempt.Env.Keys) {
        $savedEnv[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
        [Environment]::SetEnvironmentVariable($key, [string]$Context.Successful.Attempt.Env[$key], 'Process')
    }
    try {
        $psi = [System.Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = $Context.ShortcutPath
        $psi.UseShellExecute = $true
        [void][System.Diagnostics.Process]::Start($psi)
    } finally {
        foreach ($key in $savedEnv.Keys) {
            [Environment]::SetEnvironmentVariable($key, $savedEnv[$key], 'Process')
        }
    }
    $process = Wait-WindowCondition -TimeoutSeconds $ShortRunProcessWaitSeconds -Condition {
        $current = @(Get-Process -Name 'raktar' -ErrorAction SilentlyContinue)
        foreach ($proc in $current) {
            if ($beforePids -notcontains $proc.Id) { return $proc }
        }
        return $null
    }
    if ($null -eq $process) {
        throw "shortcut launch did not start raktar.exe within $ShortRunProcessWaitSeconds seconds."
    }
    try { $null = $process.Handle } catch { }
    $window = Wait-AppWindow -Process $process -WaitSeconds $WindowWaitSeconds
    $run = New-ShortcutRunRecord -Tag $Tag -Process $process -Window $window
    $script:LiveRuns.Add($run)
    $Context.Run = $run
    return $run
}

function Sample-TopBarTileColor {
    param([IntPtr]$Handle, [string]$WindowImagePath, $ProjectLabelElement)
    Add-Type -AssemblyName System.Drawing
    $bounds = Get-ElementBounds -Element $ProjectLabelElement
    if ($null -eq $bounds) { return $null }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $bitmap = [System.Drawing.Bitmap]::new($WindowImagePath)
    try {
        $relX = [int][Math]::Round(($bounds.Left - $metrics.Left) - ($ShortRunTileOffsetLogicalPx * $scale))
        $relY = [int][Math]::Round((($bounds.Top + $bounds.Bottom) / 2.0) - $metrics.Top)
        $half = [int][Math]::Max(2, [Math]::Round($ShortRunTileHalfSizeLogicalPx * $scale))
        $counts = @{}
        for ($dy = -$half; $dy -le $half; $dy++) {
            for ($dx = -$half; $dx -le $half; $dx++) {
                $px = [Math]::Min($bitmap.Width - 1, [Math]::Max(0, $relX + $dx))
                $py = [Math]::Min($bitmap.Height - 1, [Math]::Max(0, $relY + $dy))
                $c = $bitmap.GetPixel($px, $py)
                $sat = [Math]::Max($c.R, [Math]::Max($c.G, $c.B)) - [Math]::Min($c.R, [Math]::Min($c.G, $c.B))
                if ($sat -le $ShortRunTileMinSpread) { continue }
                $key = "$($c.R),$($c.G),$($c.B)"
                if (-not $counts.ContainsKey($key)) { $counts[$key] = 0 }
                $counts[$key]++
            }
        }
        if ($counts.Count -eq 0) { return $null }
        $top = $counts.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 1
        $parts = $top.Key.Split(',')
        $r = [int]$parts[0]
        $g = [int]$parts[1]
        $b = [int]$parts[2]
        $spread = [Math]::Max($r, [Math]::Max($g, $b)) - [Math]::Min($r, [Math]::Min($g, $b))
        return [pscustomobject]@{ R = $r; G = $g; B = $b; Spread = [int]$spread }
    } finally {
        $bitmap.Dispose()
    }
}

function Copy-ShortRunAppLogs {
    param($Context)
    $appLogDir = Join-Path $Context.StateHome 'logs'
    if (-not (Test-Path -LiteralPath $appLogDir)) { return }
    $files = @(Get-ChildItem -LiteralPath $appLogDir -Filter '*.log' -File -ErrorAction SilentlyContinue)
    foreach ($file in $files) {
        Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $LogDir "short-run-$($file.Name)") -Force
    }
}

function Remove-ShortRunShortcut {
    param($Context)
    if ($Context.ShortcutPath -and (Test-Path -LiteralPath $Context.ShortcutPath)) {
        Remove-Item -LiteralPath $Context.ShortcutPath -Force -ErrorAction SilentlyContinue
    }
}

function Write-ShortRunSummaryTable {
    param($Context)
    $elapsed = Format-Seconds $Context.StopWatch.Elapsed.TotalSeconds
    Add-SummaryLine ''
    Add-SummaryLine '## Short manual run'
    Add-SummaryLine ''
    Add-SummaryLine "- Duration: $elapsed seconds."
    Add-SummaryLine ''
    Add-SummaryLine '| Step | Result | Note |'
    Add-SummaryLine '|:--|:--|:--|'
    foreach ($entry in $Context.Results) {
        $safeNote = ([string]$entry.Note) -replace '\|', '/'
        Add-SummaryLine "| $($entry.Step) S | $($entry.Status) | $safeNote |"
    }
}
