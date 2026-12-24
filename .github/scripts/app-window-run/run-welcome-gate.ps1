function Leave-WelcomeGate {
    param([IntPtr]$Handle)
    $sent = Send-DraftLines -Handle $Handle -Keys '{ENTER}'
    if ($sent) {
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    }
    return $sent
}

function Send-LocalAgentSettingsSeed {
    param([int]$Port, [string]$StartupToken, [string]$Executable)
    $startEnvelope = @{
        version = 1
        kind = 'command'
        id = 'session-start'
        name = 'session-start'
        payload = @{ startup_token = $StartupToken }
    } | ConvertTo-Json -Depth 6 -Compress
    $startReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/session/start" `
        -Method Post -ContentType 'application/json' -Body $startEnvelope -NoProxy
    if ($startReply.StatusCode -ne 200) {
        throw "gate seed session start failed with status $($startReply.StatusCode)."
    }
    $session = ($startReply.Content | ConvertFrom-Json).payload.session_token
    if (-not $session) {
        throw 'gate seed session start returned no session token.'
    }
    $commandEnvelope = @{
        version = 1
        kind = 'command'
        id = 'cmd-seed-local-agent'
        name = 'local-agent-settings-update'
        payload = @{
            enabled = $true
            display_name = 'Test agent'
            executable = $Executable
            arguments = @()
            environment_variables = @()
        }
    } | ConvertTo-Json -Depth 8 -Compress
    $commandReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/commands" `
        -Method Post -ContentType 'application/json' -Body $commandEnvelope -NoProxy `
        -Headers @{ Authorization = "Bearer $session" }
    if ($commandReply.StatusCode -ne 200) {
        throw "gate seed settings update failed with status $($commandReply.StatusCode)."
    }
    $reply = $commandReply.Content | ConvertFrom-Json
    if ($reply.kind -ne 'reply') {
        throw 'gate seed settings update returned no reply.'
    }
}

function Invoke-SeedLocalAgentServer {
    param([string]$StateHome, [string]$LocalAppData, [string]$Executable)
    New-Item -ItemType Directory -Force -Path $StateHome, $LocalAppData | Out-Null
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
    $serverExe = Join-Path $RepoRoot $ServerRelativePath
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $serverExe
    $psi.WorkingDirectory = $RepoRoot
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Environment['LOCALAPPDATA'] = $LocalAppData
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    if (-not $process.Start()) {
        throw 'gate seed server could not start.'
    }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    try {
        $process.StandardInput.WriteLine($launch)
        $process.StandardInput.Flush()
        $ready = $false
        for ($index = 0; $index -lt 120; $index++) {
            $read = $process.StandardOutput.ReadLineAsync()
            if (-not $read.Wait(5000)) {
                throw 'gate seed server readiness timed out.'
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
            throw 'gate seed server gave no readiness report.'
        }
        Send-LocalAgentSettingsSeed -Port $port -StartupToken $token -Executable $Executable
        $process.StandardInput.WriteLine('{"request":"stop"}')
        $process.StandardInput.Flush()
        $process.StandardInput.Close()
        if (-not $process.WaitForExit(15000)) {
            throw 'gate seed server did not stop in time.'
        }
        if ($process.ExitCode -ne 0) {
            throw "gate seed server ended with exit code $($process.ExitCode)."
        }
    } finally {
        if (-not $process.HasExited) {
            try {
                $process.Kill()
            } catch {
                # The gate seed server already ended.
            }
        }
        [void]$stderrTask.Wait(2000)
    }
}

function Save-WelcomeGatePictures {
    param($Run, [string]$ArtifactRoot, [string]$Stem, [string]$Name)
    try {
        Save-Screenshots -WindowHandle $Run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "window-$Stem.png"
        Add-SummaryLine "- ${Name} pictures: window-$Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "${Name} pictures failed: $($_.Exception.Message)"
    }
}

function Invoke-WelcomeGateReadyRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'welcome-gate-ready'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $fakeAgent = Join-Path $RepoRoot $FakeAgentRelativePath
    if (-not (Test-Path -LiteralPath $fakeAgent)) {
        Add-Failure 'Welcome gate ready seed: the fake agent program is missing.'
        return
    }
    try {
        Invoke-SeedLocalAgentServer -StateHome $stateHome -LocalAppData $localAppData -Executable $fakeAgent
    } catch {
        Add-Failure "Welcome gate ready seed failed: $($_.Exception.Message)"
        return
    }
    $run = Start-AppRun -Tag 'run-welcome-gate-ready' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Welcome gate ready start'
        return
    }
    Add-SummaryLine "- Welcome gate ready start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds ($SettleSeconds + $WelcomeGateReadyExtraSeconds)
    Save-WelcomeGatePictures -Run $run -ArtifactRoot $ArtifactRoot -Stem 'welcome-gate-ready' -Name 'Welcome gate ready'
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Welcome gate ready close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Welcome gate ready close')
}

function Invoke-WelcomeGateSettingsNoticeRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'welcome-gate-settings-notice'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $stateHome 'device-preferences.json') | Out-Null
    $run = Start-AppRun -Tag 'run-welcome-gate-settings-notice' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Welcome gate settings notice start'
        return
    }
    Add-SummaryLine "- Welcome gate settings notice start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    Save-WelcomeGatePictures -Run $run -ArtifactRoot $ArtifactRoot -Stem 'welcome-gate-settings-notice' -Name 'Welcome gate settings notice'
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Welcome gate settings notice close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Welcome gate settings notice close')
}
