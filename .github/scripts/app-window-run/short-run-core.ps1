$ShortRunFolderName = 'short-run'
$ShortRunProjectFolderName = 'project'
$ShortRunSessionsFolderName = 'sessions'
$ShortRunShortcutName = 'RaktarCodeShortRun.lnk'
$ShortRunProcessWaitSeconds = 30.0
$ShortRunTileOffsetLogicalPx = 16
$ShortRunTileHalfSizeLogicalPx = 8
$ShortRunTileMinSpread = 15
$ShortRunBoxBackgroundOffsetLogicalPx = 60
$ShortRunBoxInsideOffsetLogicalPx = 4
$ShortRunBoxBorderScanMaxLogicalPx = 28
$ShortRunBoxMinFillDelta = 6
$ShortRunBoxMinBorderDelta = 25
$ShortRunPeSignatureOffset = 0x3C
$ShortRunPeSubsystemOffset = 0x5C
$ShortRunPeGuiSubsystem = 2
$ShortRunExpectedSteps = @(1, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 21, 22, 23, 28, 29, 30, 31, 32, 33, 34, 35, 54, 56, 57, 58)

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
        ConsoleWatcher = $null
        Run = $null
        Sessions = [System.Collections.Generic.List[object]]::new()
        OpenDialogs = [System.Collections.Generic.List[IntPtr]]::new()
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

function Register-ShortRunDialog {
    param($Context, [IntPtr]$DialogHandle)
    if ($DialogHandle -ne [IntPtr]::Zero -and (-not $Context.OpenDialogs.Contains($DialogHandle))) {
        $Context.OpenDialogs.Add($DialogHandle)
    }
}

function Assert-ShortRunAppAlive {
    param($Context, [string]$BeforeStep)
    $alive = ($null -ne $Context.Run -and (-not (Test-ProcessEnded -Process $Context.Run.Process)) -and [AppWindowRunNative]::IsWindow($Context.Run.Handle))
    if (-not $alive) {
        Add-Failure "Short manual run stopped before ${BeforeStep}: the app window ended unexpectedly."
    }
    return $alive
}

function Assert-ShortRunStepCoverage {
    param($Context)
    $counts = @{}
    foreach ($entry in $Context.Results) {
        $stepNum = [int]$entry.Step
        if (-not $counts.ContainsKey($stepNum)) { $counts[$stepNum] = 0 }
        $counts[$stepNum]++
    }
    $missing = @($ShortRunExpectedSteps | Where-Object { -not $counts.ContainsKey($_) })
    $duplicates = @($counts.Keys | Where-Object { $counts[$_] -gt 1 } | Sort-Object)
    $unexpected = @($counts.Keys | Where-Object { $ShortRunExpectedSteps -notcontains $_ } | Sort-Object)
    if ($missing.Count -gt 0) {
        Add-Failure "Short manual run missing steps: $($missing -join ', ')."
    }
    if ($duplicates.Count -gt 0) {
        Add-Failure "Short manual run duplicate steps: $($duplicates -join ', ')."
    }
    if ($unexpected.Count -gt 0) {
        Add-Failure "Short manual run unexpected steps: $($unexpected -join ', ')."
    }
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
    $safeNote = Protect-SensitiveText -Text $Note
    $Context.Results.Add([pscustomobject]@{
        Step = $StepNumber
        Status = $Status
        Note = $safeNote
    })
    if ($Status -eq 'failed') {
        Add-Failure "Short run step $StepNumber ($ExpectedLine): $safeNote"
    }
}

function Save-ShortRunPicture {
    param([IntPtr]$Handle, $Context, [string]$Stem)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $Context.ArtifactRoot `
            -ScreenName "screen-short-run-$Stem.png" -WindowName "short-run-$Stem.png"
        return "short-run-$Stem.png"
    } catch {
        Add-Failure "Short run picture $Stem failed: $(Protect-SensitiveText -Text $_.Exception.Message)"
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

function Test-ProcessHasConhostChild {
    param([int]$ParentPid)
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $ParentPid" -ErrorAction SilentlyContinue)
    foreach ($child in $children) {
        if ($child.Name -ieq 'conhost.exe' -or $child.Name -ieq 'OpenConsole.exe') { return $true }
    }
    return $false
}

function Test-ServerHasConhostChild {
    param([int]$AppProcessId)
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $AppProcessId" -ErrorAction SilentlyContinue)
    foreach ($child in $children) {
        if ($child.Name -ieq $ServerName -and (Test-ProcessHasConhostChild -ParentPid ([int]$child.ProcessId))) {
            return $true
        }
    }
    return $false
}

function Test-ConsoleOwnedByDebugApp {
    param($Entry, [int]$AppProcessId)
    if ($Entry.Pid -eq $AppProcessId) { return $true }
    $owner = Get-CimInstance Win32_Process -Filter "ProcessId = $($Entry.Pid)" -ErrorAction SilentlyContinue
    if ($null -ne $owner -and $owner.Name -ieq 'conhost.exe' -and [int]$owner.ParentProcessId -eq $AppProcessId) {
        return $true
    }
    if ($Entry.Class -ne 'CASCADIA_HOSTING_WINDOW_CLASS') { return $false }
    if (Test-ServerHasConhostChild -AppProcessId $AppProcessId) { return $false }
    $title = [string]$Entry.Title
    if ($title -match 'raktar-server|raktar-fake-agent|git\.exe|taskkill') { return $false }
    if ($title -match 'raktar\.exe') { return $true }
    if ($title -ne 'Windows Terminal') { return $false }
    if (Test-ProcessHasConhostChild -ParentPid $AppProcessId) { return $true }
    $appProc = Get-CimInstance Win32_Process -Filter "ProcessId = $AppProcessId" -ErrorAction SilentlyContinue
    if ($null -eq $appProc) { return $false }
    $appParent = Get-CimInstance Win32_Process -Filter "ProcessId = $($appProc.ParentProcessId)" -ErrorAction SilentlyContinue
    return ($null -ne $appParent -and $appParent.Name -imatch '^(OpenConsole|WindowsTerminal|explorer)\.exe$')
}

function Add-DebugStartConsolesToBaseline {
    param($Context, [string[]]$BeforeHandles, [int]$AppProcessId)
    if ($Context.AppIsGuiSubsystem) { return }
    $after = Get-VisibleConsoleWindows
    $added = @($after | Where-Object { $BeforeHandles -notcontains $_.Hwnd })
    if ($added.Count -eq 0) { return }
    if ($added.Count -gt 1) {
        Add-Failure "Debug shortcut start opened $($added.Count) console windows, expected at most 1 for raktar.exe."
        return
    }
    if (Test-ConsoleOwnedByDebugApp -Entry $added[0] -AppProcessId $AppProcessId) {
        Add-IgnoredConsoleHandles -Watcher $Context.ConsoleWatcher -Handles @($added[0].Hwnd)
    } else {
        Add-Failure "Debug shortcut start console ($($added[0].Hwnd) pid=$($added[0].Pid) class=$($added[0].Class) title='$($added[0].Title)') did not belong to debug raktar.exe (pid=$AppProcessId)."
    }
}

function Start-AppViaShortcut {
    param($Context, [string]$Tag)
    $beforePids = @(Get-Process -Name 'raktar' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
    $preConsoles = @(Get-VisibleConsoleWindows | ForEach-Object { $_.Hwnd })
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
    Add-DebugStartConsolesToBaseline -Context $Context -BeforeHandles $preConsoles -AppProcessId $process.Id
    $run = New-ShortcutRunRecord -Tag $Tag -Process $process -Window $window
    $script:LiveRuns.Add($run)
    $Context.Sessions.Add($run)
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

function Test-ShortRunMessageBoxPixels {
    param([IntPtr]$Handle, [string]$WindowImagePath, $AnswerBounds)
    Add-Type -AssemblyName System.Drawing
    Add-Type -AssemblyName System.Windows.Forms
    if ($null -eq $AnswerBounds) { return $null }
    $metrics = Get-WindowMetrics -Handle $Handle
    $virtualScreen = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $cropLeft = [Math]::Max($metrics.Left, [int]$virtualScreen.Left)
    $cropTop = [Math]::Max($metrics.Top, [int]$virtualScreen.Top)
    $scale = $metrics.Dpi / 96.0
    $bitmap = [System.Drawing.Bitmap]::new($WindowImagePath)
    try {
        $midY = [int][Math]::Min($bitmap.Height - 1, [Math]::Max(0, [Math]::Round((($AnswerBounds.Top + $AnswerBounds.Bottom) / 2.0) - $cropTop)))
        $leftX = [int][Math]::Round($AnswerBounds.Left - $cropLeft)
        $bgX = [int][Math]::Max(0, $leftX - [int][Math]::Round($ShortRunBoxBackgroundOffsetLogicalPx * $scale))
        $inX = [int][Math]::Max(0, $leftX - [int][Math]::Round($ShortRunBoxInsideOffsetLogicalPx * $scale))
        $bg = $bitmap.GetPixel($bgX, $midY)
        $inside = $bitmap.GetPixel($inX, $midY)
        $fillDelta = [Math]::Abs($inside.R - $bg.R) + [Math]::Abs($inside.G - $bg.G) + [Math]::Abs($inside.B - $bg.B)
        $maxBorderDelta = 0
        $scanMax = [int][Math]::Round($ShortRunBoxBorderScanMaxLogicalPx * $scale)
        for ($dx = 2; $dx -le $scanMax; $dx++) {
            $sx = [int][Math]::Max(0, $leftX - $dx)
            $c = $bitmap.GetPixel($sx, $midY)
            $d = [Math]::Abs($c.R - $bg.R) + [Math]::Abs($c.G - $bg.G) + [Math]::Abs($c.B - $bg.B)
            if ($d -gt $maxBorderDelta) { $maxBorderDelta = $d }
        }
        $hasBox = ($fillDelta -ge $ShortRunBoxMinFillDelta -and $maxBorderDelta -ge $ShortRunBoxMinBorderDelta)
        return [pscustomobject]@{ HasBox = $hasBox; FillDelta = $fillDelta; BorderDelta = $maxBorderDelta }
    } finally {
        $bitmap.Dispose()
    }
}

function Close-ShortRunAllSessions {
    param($Context)
    foreach ($dialogHandle in @($Context.OpenDialogs)) {
        Close-LingeringFolderDialog -DialogHandle $dialogHandle
    }
    foreach ($session in @($Context.Sessions)) {
        if ($null -eq $session) { continue }
        if (Test-ProcessEnded -Process $session.Process) { continue }
        Update-ServerProcesses -Run $session
        Report-ServerBeforeClose -Run $session -Label "Cleanup $($session.Tag)"
        [void](Invoke-CloseAndReport -Run $session -Label "Cleanup $($session.Tag)")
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
