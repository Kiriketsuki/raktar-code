$FolderDialogChooseBaseName = 'folder-dialog-choose'
$FolderDialogCancelBaseName = 'folder-dialog-cancel'
$FolderDialogProjectName = 'folder-dialog-project'
$FolderDialogPlacement = @{ X = 60; Y = 40; Width = 1000; Height = 700; Maximized = $false }
$FolderDialogGateTimeoutSeconds = 30.0
$FolderDialogControlTimeoutSeconds = 15.0
$FolderDialogOpenTimeoutSeconds = 15.0
$FolderDialogElementTimeoutSeconds = 10.0
$FolderDialogCloseTimeoutSeconds = 15.0
$FolderDialogRetryInvokeSeconds = 2.0
$FolderDialogAppVerifyTimeoutSeconds = 15.0
$FolderDialogCancelVerifyTimeoutSeconds = 10.0
$FolderDialogServerWaitSeconds = 10.0
$FolderDialogServerStopMilliseconds = 15000
$FolderDialogServerLineWaitMilliseconds = 5000
$FolderDialogServerReadyLines = 120
$FolderDialogPollMilliseconds = 150
$FolderDialogDialogCleanupSeconds = 3.0
$FolderDialogEditAutomationId = '1152'
$FolderDialogAcceptAutomationId = '1'
$FolderDialogCancelAutomationId = '2'
$FolderDialogSocketBufferBytes = 65536
$FolderDialogWelcomeGateId = 'welcome-start-primary'
$FolderDialogWelcomeStatusId = 'welcome-agent-status'
$FolderDialogHomeAddId = 'home-add-project'
$FolderDialogPanelId = 'add-step-panel'
$FolderDialogButtonId = 'add-step-folder-dialog'
$FolderDialogDraftHeadingId = 'draft-heading'
$FolderDialogSubscribeId = 'sub-step11'

function Initialize-UiAutomationTypes {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
}

function Find-WindowElementById {
    param([IntPtr]$Handle, [string]$AutomationId)
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -eq $root) {
            return $null
        }
        $condition = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty,
            $AutomationId
        )
        return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    } catch {
        return $null
    }
}

function Find-DialogElement {
    param(
        [IntPtr]$DialogHandle,
        [string]$AutomationId,
        [System.Windows.Automation.ControlType]$ControlType
    )
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($DialogHandle)
        if ($null -eq $root) {
            return $null
        }
        $idCond = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty,
            $AutomationId
        )
        $typeCond = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            $ControlType
        )
        $both = New-Object System.Windows.Automation.AndCondition($idCond, $typeCond)
        return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $both)
    } catch {
        return $null
    }
}

function Wait-DialogElement {
    param(
        [IntPtr]$DialogHandle,
        [string]$AutomationId,
        [System.Windows.Automation.ControlType]$ControlType,
        [double]$TimeoutSeconds
    )
    Initialize-UiAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $element = Find-DialogElement -DialogHandle $DialogHandle -AutomationId $AutomationId -ControlType $ControlType
        if ($null -ne $element) {
            return $element
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return $null
}

function Wait-WelcomeGateReady {
    param([IntPtr]$Handle, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $status = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogWelcomeStatusId
        $button = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogWelcomeGateId
        if ($null -ne $status -and $null -ne $button) {
            try {
                $statusName = [string]$status.Current.Name
                $focusable = [bool]$button.Current.IsKeyboardFocusable
                $rect = $button.Current.BoundingRectangle
                $hasBounds = (-not [double]::IsInfinity($rect.Left)) -and $rect.Width -gt 0 -and $rect.Height -gt 0
                if ($statusName -match 'Ready' -and $focusable -and $hasBounds) {
                    return $button
                }
            } catch {
                # Retry when the tree changes between reads.
            }
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return $null
}

function Wait-ClickableAppNode {
    param([IntPtr]$Handle, [string]$AutomationId, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $node = Get-AppAccessibilityNode -Handle $Handle -AutomationId $AutomationId -TimeoutSeconds 0.5
        if ($null -ne $node) {
            try {
                $rect = $node.Current.BoundingRectangle
                if ((-not [double]::IsInfinity($rect.Left)) -and $rect.Width -gt 0 -and $rect.Height -gt 0) {
                    return $node
                }
            } catch {
                # Retry when the tree changes between reads.
            }
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return $null
}

function Send-AppElementClick {
    param([IntPtr]$Handle, $Element)
    try {
        $rect = $Element.Current.BoundingRectangle
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = (($rect.Left + $rect.Width / 2.0) - $metrics.PhysicalClientX) / $scale
        $y = (($rect.Top + $rect.Height / 2.0) - $metrics.PhysicalClientY) / $scale
        return Send-LogicalClick -Handle $Handle -LogicalX $x -LogicalY $y
    } catch {
        return $false
    }
}

function Save-FolderDialogPictures {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem, [string]$StepLabel)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        Add-SummaryLine "- $StepLabel pictures: $Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "$StepLabel pictures failed for ${Stem}: $($_.Exception.Message)"
    }
}

function Test-FolderDialogInFront {
    param([IntPtr]$AppHandle, [IntPtr]$DialogHandle)
    $owner = [AppWindowRunNative]::GetOwnerWindow($DialogHandle)
    $foreground = [AppWindowRunNative]::GetForegroundWindow()
    $isOwned = ($owner.ToInt64() -eq $AppHandle.ToInt64())
    $isForeground = ($foreground.ToInt64() -eq $DialogHandle.ToInt64())
    return [pscustomobject]@{
        IsOwned = $isOwned
        IsForeground = $isForeground
        InFront = ($isOwned -or $isForeground)
    }
}

function Get-ElementValueText {
    param($Element)
    if ($null -eq $Element) {
        return $null
    }
    try {
        $pattern = $Element.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        return [string]$pattern.Current.Value
    } catch {
        return $null
    }
}

function Invoke-ButtonElement {
    param($Element)
    $pattern = $Element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
}

function Close-LingeringFolderDialog {
    param([IntPtr]$DialogHandle)
    if ($DialogHandle -eq [IntPtr]::Zero) {
        return
    }
    if (-not [AppWindowRunNative]::IsWindow($DialogHandle)) {
        return
    }
    try {
        $cancel = Wait-DialogElement -DialogHandle $DialogHandle -AutomationId $FolderDialogCancelAutomationId `
            -ControlType ([System.Windows.Automation.ControlType]::Button) -TimeoutSeconds 1.0
        if ($null -ne $cancel) {
            Invoke-ButtonElement -Element $cancel
            [void](Wait-WindowClosed -Handle $DialogHandle -TimeoutSeconds $FolderDialogDialogCleanupSeconds)
        }
    } catch {
        # App cleanup ends the process tree if the dialog refuses cancel.
    }
}

function Close-FolderDialogRun {
    param($Run, [IntPtr]$DialogHandle, [string]$Label)
    Close-LingeringFolderDialog -DialogHandle $DialogHandle
    Update-ServerProcesses -Run $Run
    Report-ServerBeforeClose -Run $Run -Label $Label
    [void](Invoke-CloseAndReport -Run $Run -Label $Label)
}

function Find-FolderDialogEdit {
    param([IntPtr]$DialogHandle)
    $byId = Find-DialogElement -DialogHandle $DialogHandle -AutomationId $FolderDialogEditAutomationId `
        -ControlType ([System.Windows.Automation.ControlType]::Edit)
    if ($null -ne $byId) {
        return $byId
    }
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($DialogHandle)
        if ($null -eq $root) {
            return $null
        }
        $editCond = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Edit
        )
        $edits = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $editCond)
        for ($index = 0; $index -lt $edits.Count; $index++) {
            $candidate = $edits.Item($index)
            if ([string]$candidate.Current.Name -match '^Folder') {
                return $candidate
            }
        }
    } catch {
        return $null
    }
    return $null
}

function Wait-FolderDialogEdit {
    param([IntPtr]$DialogHandle, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $element = Find-FolderDialogEdit -DialogHandle $DialogHandle
        if ($null -ne $element) {
            return $element
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return $null
}

function Set-FolderDialogPathAndAccept {
    param(
        [IntPtr]$DialogHandle,
        [string]$TargetFolder,
        [string]$StepLabel
    )
    $edit = Wait-FolderDialogEdit -DialogHandle $DialogHandle -TimeoutSeconds $FolderDialogElementTimeoutSeconds
    if ($null -eq $edit) {
        return "${StepLabel}: folder edit box $FolderDialogEditAutomationId did not appear."
    }
    $initialValue = Get-ElementValueText -Element $edit
    if ($null -eq $initialValue) {
        $initialValue = ''
    }
    try {
        $valuePattern = $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $valuePattern.SetValue($TargetFolder)
    } catch {
        return "${StepLabel}: could not set folder path in edit box: $($_.Exception.Message)"
    }
    $accept = Wait-DialogElement -DialogHandle $DialogHandle -AutomationId $FolderDialogAcceptAutomationId `
        -ControlType ([System.Windows.Automation.ControlType]::Button) -TimeoutSeconds $FolderDialogElementTimeoutSeconds
    if ($null -eq $accept) {
        return "${StepLabel}: Select Folder button $FolderDialogAcceptAutomationId did not appear."
    }
    try {
        Invoke-ButtonElement -Element $accept
    } catch {
        return "${StepLabel}: could not invoke Select Folder button: $($_.Exception.Message)"
    }
    $leafName = Split-Path -Leaf $TargetFolder
    $timer = [System.Diagnostics.Stopwatch]::StartNew()
    $retried = $false
    while ($timer.Elapsed.TotalSeconds -lt $FolderDialogCloseTimeoutSeconds) {
        if (-not [AppWindowRunNative]::IsWindow($DialogHandle)) {
            return $null
        }
        if (-not $retried -and $timer.Elapsed.TotalSeconds -ge $FolderDialogRetryInvokeSeconds) {
            $currentEdit = Find-FolderDialogEdit -DialogHandle $DialogHandle
            $currentValue = Get-ElementValueText -Element $currentEdit
            $navigated = ($currentValue -eq $leafName) -or ($null -ne $currentValue -and $currentValue -ne $initialValue -and $currentValue.Length -gt 0)
            if ($navigated) {
                $retryButton = Find-DialogElement -DialogHandle $DialogHandle -AutomationId $FolderDialogAcceptAutomationId `
                    -ControlType ([System.Windows.Automation.ControlType]::Button)
                if ($null -ne $retryButton) {
                    try {
                        Invoke-ButtonElement -Element $retryButton
                    } catch {
                        return "${StepLabel}: second Select Folder invoke failed: $($_.Exception.Message)"
                    }
                }
            }
            $retried = $true
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return "${StepLabel}: folder dialog did not close within $FolderDialogCloseTimeoutSeconds seconds."
}

function Cancel-FolderDialog {
    param([IntPtr]$DialogHandle, [string]$StepLabel)
    $cancel = Wait-DialogElement -DialogHandle $DialogHandle -AutomationId $FolderDialogCancelAutomationId `
        -ControlType ([System.Windows.Automation.ControlType]::Button) -TimeoutSeconds $FolderDialogElementTimeoutSeconds
    if ($null -eq $cancel) {
        return "${StepLabel}: Cancel button $FolderDialogCancelAutomationId did not appear."
    }
    try {
        Invoke-ButtonElement -Element $cancel
    } catch {
        return "${StepLabel}: could not invoke Cancel button: $($_.Exception.Message)"
    }
    if (-not (Wait-WindowClosed -Handle $DialogHandle -TimeoutSeconds $FolderDialogCloseTimeoutSeconds)) {
        return "${StepLabel}: folder dialog did not close after Cancel within $FolderDialogCloseTimeoutSeconds seconds."
    }
    return $null
}

function Wait-AppAddedProjectState {
    param([IntPtr]$Handle, [string]$ExpectedTitle, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $panel = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogPanelId
        $heading = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogDraftHeadingId
        if ($null -eq $panel -and $null -ne $heading) {
            try {
                if ([string]$heading.Current.Name -eq $ExpectedTitle) {
                    return $true
                }
            } catch {
                # Retry when the tree changes between reads.
            }
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return $false
}

function Wait-AppCancelledState {
    param([IntPtr]$Handle, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $panel = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogPanelId
        $button = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogButtonId
        $heading = Find-WindowElementById -Handle $Handle -AutomationId $FolderDialogDraftHeadingId
        if ($null -ne $panel -and $null -ne $button -and $null -eq $heading) {
            return $true
        }
        Start-Sleep -Milliseconds $FolderDialogPollMilliseconds
    }
    return $false
}

function Normalize-WindowsFolderPath {
    param([string]$Path)
    return [System.IO.Path]::GetFullPath($Path).TrimEnd('\', '/')
}

function Receive-CatalogSnapshot {
    param([int]$Port, [string]$Pass)
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $cts = [System.Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds($FolderDialogServerWaitSeconds))
    try {
        $uri = [Uri]::new("ws://127.0.0.1:$Port/v1/socket?pass=$Pass")
        $ws.ConnectAsync($uri, $cts.Token).GetAwaiter().GetResult()
        $subscribe = @{
            version = 1
            kind = 'subscribe'
            id = $FolderDialogSubscribeId
            name = 'catalog'
            payload = @{}
        } | ConvertTo-Json -Compress
        $sendBytes = [System.Text.Encoding]::UTF8.GetBytes($subscribe)
        $sendSegment = [ArraySegment[byte]]::new($sendBytes)
        $ws.SendAsync($sendSegment, [System.Net.WebSockets.WebSocketMessageType]::Text, $true, $cts.Token).GetAwaiter().GetResult()
        $buffer = [byte[]]::new($FolderDialogSocketBufferBytes)
        while ($ws.State -eq [System.Net.WebSockets.WebSocketState]::Open -and -not $cts.IsCancellationRequested) {
            $stream = [System.IO.MemoryStream]::new()
            try {
                do {
                    $segment = [ArraySegment[byte]]::new($buffer)
                    $result = $ws.ReceiveAsync($segment, $cts.Token).GetAwaiter().GetResult()
                    if ($result.MessageType -eq [System.Net.WebSockets.WebSocketMessageType]::Close) {
                        throw 'catalog socket closed before sending a snapshot.'
                    }
                    if ($result.Count -gt 0) {
                        $stream.Write($buffer, 0, $result.Count)
                    }
                } while (-not $result.EndOfMessage)
                $text = [System.Text.Encoding]::UTF8.GetString($stream.ToArray())
            } finally {
                $stream.Dispose()
            }
            $message = $text | ConvertFrom-Json
            if ($message.kind -eq 'snapshot' -and $message.name -eq 'catalog') {
                return $message
            }
        }
        throw 'catalog snapshot did not arrive before timeout.'
    } finally {
        if ($ws.State -eq [System.Net.WebSockets.WebSocketState]::Open) {
            try {
                $closeCts = [System.Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds(2))
                try {
                    $ws.CloseAsync([System.Net.WebSockets.WebSocketCloseStatus]::NormalClosure, 'done', $closeCts.Token).GetAwaiter().GetResult()
                } finally {
                    $closeCts.Dispose()
                }
            } catch {
                # Server shutdown closes the socket if handshake did not complete.
            }
        }
        $cts.Dispose()
        $ws.Dispose()
    }
}

function Read-ServerCatalogSnapshot {
    param([string]$StateHome, [string]$LocalAppData)
    $port = Get-FreeLoopbackPort
    $secret = Get-RandomHex -ByteCount 32
    $window = [uint64]([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() / 43200)
    $token = Get-StartupToken -Secret $secret -Window $window
    $launch = @{
        home_path = $StateHome
        bind_host = '127.0.0.1'
        port = $port
        startup_secret = $secret
        startup_token = $token
    } | ConvertTo-Json -Compress
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $ServerProgramPath
    $psi.WorkingDirectory = $RepoRoot
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Environment['LOCALAPPDATA'] = $LocalAppData
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    if (-not $process.Start()) {
        throw 'catalog check server could not start.'
    }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    try {
        $process.StandardInput.WriteLine($launch)
        $process.StandardInput.Flush()
        $ready = $false
        for ($index = 0; $index -lt $FolderDialogServerReadyLines; $index++) {
            $read = $process.StandardOutput.ReadLineAsync()
            if (-not $read.Wait($FolderDialogServerLineWaitMilliseconds)) {
                throw 'catalog check server readiness timed out.'
            }
            $line = $read.Result
            if ($null -eq $line) {
                break
            }
            if ($line -match '"state"\s*:\s*"ready"') {
                $ready = $true
                break
            }
        }
        if (-not $ready) {
            throw 'catalog check server gave no readiness report.'
        }
        $startEnvelope = @{
            version = 1
            kind = 'command'
            id = 'session-start-step11'
            name = 'session-start'
            payload = @{ startup_token = $token }
        } | ConvertTo-Json -Depth 6 -Compress
        $startReply = Invoke-WebRequest -Uri "http://127.0.0.1:$port/v1/session/start" `
            -Method Post -ContentType 'application/json' -Body $startEnvelope -NoProxy
        if ($startReply.StatusCode -ne 200) {
            throw "catalog check session start failed with status $($startReply.StatusCode)."
        }
        $sessionToken = ($startReply.Content | ConvertFrom-Json).payload.session_token
        if (-not $sessionToken) {
            throw 'catalog check session start returned no session token.'
        }
        $passReply = Invoke-WebRequest -Uri "http://127.0.0.1:$port/v1/session/pass" `
            -Method Post -NoProxy -Headers @{ Authorization = "Bearer $sessionToken" }
        if ($passReply.StatusCode -ne 200) {
            throw "catalog check session pass failed with status $($passReply.StatusCode)."
        }
        $pass = ($passReply.Content | ConvertFrom-Json).payload.pass
        if (-not $pass) {
            throw 'catalog check session pass returned no pass.'
        }
        $snapshot = Receive-CatalogSnapshot -Port $port -Pass $pass
        $process.StandardInput.WriteLine('{"request":"stop"}')
        $process.StandardInput.Flush()
        $process.StandardInput.Close()
        if (-not $process.WaitForExit($FolderDialogServerStopMilliseconds)) {
            throw 'catalog check server did not stop in time.'
        }
        if ($process.ExitCode -ne 0) {
            throw "catalog check server ended with exit code $($process.ExitCode)."
        }
        return $snapshot
    } finally {
        if (-not $process.HasExited) {
            try {
                $process.Kill()
            } catch {
                # The catalog check server already ended.
            }
        }
        [void]$stderrTask.Wait(2000)
    }
}

function Open-FolderDialogInApp {
    param(
        $Run,
        [string]$ArtifactRoot,
        [string]$OpenStem,
        [string]$StepLabel
    )
    $startButton = Wait-WelcomeGateReady -Handle $Run.Handle -TimeoutSeconds $FolderDialogGateTimeoutSeconds
    if ($null -eq $startButton) {
        Save-FolderDialogPictures -Handle $Run.Handle -ArtifactRoot $ArtifactRoot -Stem "$OpenStem-gate-timeout" -StepLabel $StepLabel
        Add-Failure "${StepLabel}: welcome gate did not become ready within $FolderDialogGateTimeoutSeconds seconds."
        return [IntPtr]::Zero
    }
    if (-not (Send-AppElementClick -Handle $Run.Handle -Element $startButton)) {
        Add-Failure "${StepLabel}: could not click $FolderDialogWelcomeGateId."
        return [IntPtr]::Zero
    }
    $addProjectButton = Wait-ClickableAppNode -Handle $Run.Handle -AutomationId $FolderDialogHomeAddId -TimeoutSeconds $FolderDialogControlTimeoutSeconds
    if ($null -eq $addProjectButton) {
        Save-FolderDialogPictures -Handle $Run.Handle -ArtifactRoot $ArtifactRoot -Stem "$OpenStem-home-timeout" -StepLabel $StepLabel
        Add-Failure "${StepLabel}: button $FolderDialogHomeAddId did not appear within $FolderDialogControlTimeoutSeconds seconds."
        return [IntPtr]::Zero
    }
    if (-not (Send-AppElementClick -Handle $Run.Handle -Element $addProjectButton)) {
        Add-Failure "${StepLabel}: could not click $FolderDialogHomeAddId."
        return [IntPtr]::Zero
    }
    $folderButton = Wait-ClickableAppNode -Handle $Run.Handle -AutomationId $FolderDialogButtonId -TimeoutSeconds $FolderDialogControlTimeoutSeconds
    if ($null -eq $folderButton) {
        Save-FolderDialogPictures -Handle $Run.Handle -ArtifactRoot $ArtifactRoot -Stem "$OpenStem-add-step-timeout" -StepLabel $StepLabel
        Add-Failure "${StepLabel}: button $FolderDialogButtonId did not appear within $FolderDialogControlTimeoutSeconds seconds."
        return [IntPtr]::Zero
    }
    if (-not (Send-AppElementClick -Handle $Run.Handle -Element $folderButton)) {
        Add-Failure "${StepLabel}: could not click $FolderDialogButtonId."
        return [IntPtr]::Zero
    }
    $dialogHandle = Wait-ProcessDialogWindow -ProcessId $Run.Process.Id -TimeoutSeconds $FolderDialogOpenTimeoutSeconds
    if ($dialogHandle -eq [IntPtr]::Zero) {
        Save-FolderDialogPictures -Handle $Run.Handle -ArtifactRoot $ArtifactRoot -Stem "$OpenStem-missing" -StepLabel $StepLabel
        Add-Failure "${StepLabel}: Windows folder dialog did not open within $FolderDialogOpenTimeoutSeconds seconds."
        return [IntPtr]::Zero
    }
    $front = Test-FolderDialogInFront -AppHandle $Run.Handle -DialogHandle $dialogHandle
    Add-SummaryLine "- $StepLabel dialog front check: owned=$($front.IsOwned), foreground=$($front.IsForeground)."
    Save-FolderDialogPictures -Handle $Run.Handle -ArtifactRoot $ArtifactRoot -Stem $OpenStem -StepLabel $StepLabel
    if (-not $front.InFront) {
        Add-Failure "${StepLabel}: folder dialog is neither owned by the app nor the foreground window."
        Close-LingeringFolderDialog -DialogHandle $dialogHandle
        return [IntPtr]::Zero
    }
    return $dialogHandle
}

function Prepare-FolderDialogState {
    param([string]$BaseDir, [string]$StepLabel)
    $localAppData = Join-Path $BaseDir 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    try {
        Invoke-SeedLocalAgentServer -StateHome $stateHome -LocalAppData $localAppData -Executable $FakeAgentProgramPath
    } catch {
        Add-Failure "${StepLabel}: local agent seed failed: $($_.Exception.Message)"
        return $null
    }
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $FolderDialogPlacement
    return [pscustomobject]@{ LocalAppData = $localAppData; StateHome = $stateHome }
}

function Invoke-FolderDialogChooseRun {
    param($Successful, [string]$ArtifactRoot)
    $stepLabel = 'Step 11 (choose)'
    $base = Join-Path $RunRoot $FolderDialogChooseBaseName
    $chosenFolder = Join-Path $base $FolderDialogProjectName
    New-Item -ItemType Directory -Force -Path $chosenFolder | Out-Null
    $paths = Prepare-FolderDialogState -BaseDir $base -StepLabel $stepLabel
    if ($null -eq $paths) {
        return
    }
    $run = Start-AppRun -Tag "run-$FolderDialogChooseBaseName" -LocalAppData $paths.LocalAppData -ExtraEnv $Successful.Attempt.Env `
        -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading $stepLabel
        return
    }
    Add-SummaryLine "- $stepLabel start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    $dialogHandle = Open-FolderDialogInApp -Run $run -ArtifactRoot $ArtifactRoot -OpenStem 'folder-dialog-open' -StepLabel $stepLabel
    if ($dialogHandle -eq [IntPtr]::Zero) {
        Close-FolderDialogRun -Run $run -DialogHandle $dialogHandle -Label "$stepLabel close"
        return
    }
    $dialogError = Set-FolderDialogPathAndAccept -DialogHandle $dialogHandle -TargetFolder $chosenFolder -StepLabel $stepLabel
    if ($null -ne $dialogError) {
        Save-FolderDialogPictures -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'folder-dialog-choose-failed' -StepLabel $stepLabel
        Add-Failure $dialogError
        Close-FolderDialogRun -Run $run -DialogHandle $dialogHandle -Label "$stepLabel close"
        return
    }
    $addedInApp = Wait-AppAddedProjectState -Handle $run.Handle -ExpectedTitle $FolderDialogProjectName -TimeoutSeconds $FolderDialogAppVerifyTimeoutSeconds
    Save-FolderDialogPictures -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'folder-dialog-added' -StepLabel $stepLabel
    if (-not $addedInApp) {
        Add-Failure "${stepLabel}: app did not close $FolderDialogPanelId and show $FolderDialogDraftHeadingId '$FolderDialogProjectName'."
    } else {
        Add-SummaryLine "- $stepLabel app check: $FolderDialogPanelId closed and $FolderDialogDraftHeadingId is '$FolderDialogProjectName'."
    }
    Close-FolderDialogRun -Run $run -DialogHandle ([IntPtr]::Zero) -Label "$stepLabel close"
    try {
        $snapshot = Read-ServerCatalogSnapshot -StateHome $paths.StateHome -LocalAppData $paths.LocalAppData
    } catch {
        Add-Failure "${stepLabel}: server catalog check failed: $($_.Exception.Message)"
        return
    }
    $projects = @($snapshot.payload.projects)
    if ($projects.Count -ne 1) {
        Add-Failure "${stepLabel}: expected 1 project in server catalog, found $($projects.Count)."
        return
    }
    $actualTitle = [string]$projects[0].title
    $actualRoot = Normalize-WindowsFolderPath -Path ([string]$projects[0].workspace_root)
    $expectedRoot = Normalize-WindowsFolderPath -Path $chosenFolder
    $titleMatches = ($actualTitle -eq $FolderDialogProjectName)
    $rootMatches = [string]::Equals($actualRoot, $expectedRoot, [System.StringComparison]::OrdinalIgnoreCase)
    if (-not $titleMatches) {
        Add-Failure "${stepLabel}: expected project title '$FolderDialogProjectName', found '$actualTitle'."
    }
    if (-not $rootMatches) {
        Add-Failure "${stepLabel}: expected workspace_root '$expectedRoot', found '$actualRoot'."
    }
    if ($titleMatches -and $rootMatches) {
        Add-SummaryLine "- $stepLabel server check: 1 project '$actualTitle' at '$actualRoot'."
    }
}

function Invoke-FolderDialogCancelRun {
    param($Successful, [string]$ArtifactRoot)
    $stepLabel = 'Step 11 (cancel)'
    $base = Join-Path $RunRoot $FolderDialogCancelBaseName
    $paths = Prepare-FolderDialogState -BaseDir $base -StepLabel $stepLabel
    if ($null -eq $paths) {
        return
    }
    $run = Start-AppRun -Tag "run-$FolderDialogCancelBaseName" -LocalAppData $paths.LocalAppData -ExtraEnv $Successful.Attempt.Env `
        -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading $stepLabel
        return
    }
    Add-SummaryLine "- $stepLabel start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    $dialogHandle = Open-FolderDialogInApp -Run $run -ArtifactRoot $ArtifactRoot -OpenStem 'folder-dialog-cancel-open' -StepLabel $stepLabel
    if ($dialogHandle -eq [IntPtr]::Zero) {
        Close-FolderDialogRun -Run $run -DialogHandle $dialogHandle -Label "$stepLabel close"
        return
    }
    $cancelError = Cancel-FolderDialog -DialogHandle $dialogHandle -StepLabel $stepLabel
    if ($null -ne $cancelError) {
        Save-FolderDialogPictures -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'folder-dialog-cancel-failed' -StepLabel $stepLabel
        Add-Failure $cancelError
        Close-FolderDialogRun -Run $run -DialogHandle $dialogHandle -Label "$stepLabel close"
        return
    }
    $stillOpen = Wait-AppCancelledState -Handle $run.Handle -TimeoutSeconds $FolderDialogCancelVerifyTimeoutSeconds
    Save-FolderDialogPictures -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'folder-dialog-cancelled' -StepLabel $stepLabel
    if (-not $stillOpen) {
        Add-Failure "${stepLabel}: app did not keep $FolderDialogPanelId and $FolderDialogButtonId without $FolderDialogDraftHeadingId."
    } else {
        Add-SummaryLine "- $stepLabel app check: $FolderDialogPanelId remained open with no $FolderDialogDraftHeadingId."
    }
    Close-FolderDialogRun -Run $run -DialogHandle ([IntPtr]::Zero) -Label "$stepLabel close"
    try {
        $snapshot = Read-ServerCatalogSnapshot -StateHome $paths.StateHome -LocalAppData $paths.LocalAppData
    } catch {
        Add-Failure "${stepLabel}: server catalog check failed: $($_.Exception.Message)"
        return
    }
    $projects = @($snapshot.payload.projects)
    if ($projects.Count -ne 0) {
        Add-Failure "${stepLabel}: expected 0 projects in server catalog after cancel, found $($projects.Count)."
    } else {
        Add-SummaryLine "- $stepLabel server check: 0 projects."
    }
}
