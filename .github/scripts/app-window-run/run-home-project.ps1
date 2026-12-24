function Get-FreeLoopbackPort {
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try {
        return ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
    } finally {
        $listener.Stop()
    }
}

function Get-RandomHex {
    param([int]$ByteCount)
    $bytes = [byte[]]::new($ByteCount)
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($bytes)
    return (($bytes | ForEach-Object { $_.ToString('x2') }) -join '')
}

function Get-StartupToken {
    param([string]$Secret, [uint64]$Window)
    $hmac = [System.Security.Cryptography.HMACSHA256]::new(
        [System.Text.Encoding]::ASCII.GetBytes($Secret))
    try {
        $data = [System.Text.Encoding]::ASCII.GetBytes([string]$Window)
        $hash = $hmac.ComputeHash($data)
        return (($hash | ForEach-Object { $_.ToString('x2') }) -join '')
    } finally {
        $hmac.Dispose()
    }
}

function Invoke-ProjectCreate {
    param([int]$Port, [string]$StartupToken, [string]$WorkspaceRoot, [string]$AgentExe)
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
        throw "seed session start failed with status $($startReply.StatusCode)."
    }
    $session = ($startReply.Content | ConvertFrom-Json).payload.session_token
    if (-not $session) {
        throw 'seed session start returned no session token.'
    }
    if ($AgentExe) {
        Invoke-AgentSettingsUpdate -Port $Port -Session $session -AgentExe $AgentExe
    }
    $commandEnvelope = @{
        version = 1
        kind = 'command'
        id = 'cmd-seed-project'
        name = 'project-create'
        payload = @{
            project_id = 'project-harbor'
            title = 'Harbor Notes'
            workspace_root = $WorkspaceRoot
            create_folder = $false
        }
    } | ConvertTo-Json -Depth 6 -Compress
    $commandReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/commands" `
        -Method Post -ContentType 'application/json' -Body $commandEnvelope -NoProxy `
        -Headers @{ Authorization = "Bearer $session" }
    if ($commandReply.StatusCode -ne 200) {
        throw "seed project create failed with status $($commandReply.StatusCode)."
    }
    $reply = $commandReply.Content | ConvertFrom-Json
    if ($reply.kind -ne 'reply') {
        throw 'seed project create returned no reply.'
    }
}

function Invoke-AgentSettingsUpdate {
    param([int]$Port, [string]$Session, [string]$AgentExe)
    $agentEnvelope = @{
        version = 1
        kind = 'command'
        id = 'cmd-seed-agent'
        name = 'local-agent-settings-update'
        payload = @{
            enabled = $true
            executable = $AgentExe
            arguments = @('--turn-script', 'end-turn', '--models', 'model-1=Model 1,model-2=Model 2')
            environment_variables = @()
        }
    } | ConvertTo-Json -Depth 6 -Compress
    $agentReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/commands" `
        -Method Post -ContentType 'application/json' -Body $agentEnvelope -NoProxy `
        -Headers @{ Authorization = "Bearer $Session" }
    if ($agentReply.StatusCode -ne 200) {
        throw "seed agent settings failed with status $($agentReply.StatusCode)."
    }
}

function Invoke-SeedProjectServer {
    param([string]$StateHome, [string]$LocalAppData, [string]$WorkspaceRoot, [string]$AgentExe = '')
    New-Item -ItemType Directory -Force -Path $StateHome, $LocalAppData, $WorkspaceRoot | Out-Null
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
        throw 'seed server could not start.'
    }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    try {
        $process.StandardInput.WriteLine($launch)
        $process.StandardInput.Flush()
        $ready = $false
        for ($index = 0; $index -lt 120; $index++) {
            $read = $process.StandardOutput.ReadLineAsync()
            if (-not $read.Wait(5000)) {
                throw 'seed server readiness timed out.'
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
            throw 'seed server gave no readiness report.'
        }
        Invoke-ProjectCreate -Port $port -StartupToken $token -WorkspaceRoot $WorkspaceRoot -AgentExe $AgentExe
        $process.StandardInput.WriteLine('{"request":"stop"}')
        $process.StandardInput.Flush()
        $process.StandardInput.Close()
        if (-not $process.WaitForExit(15000)) {
            throw 'seed server did not stop in time.'
        }
        if ($process.ExitCode -ne 0) {
            throw "seed server ended with exit code $($process.ExitCode)."
        }
    } finally {
        if (-not $process.HasExited) {
            try {
                $process.Kill()
            } catch {
                # The seed server already ended.
            }
        }
        [void]$stderrTask.Wait(2000)
    }
}

function Invoke-PreparedHomeRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'prepared-home'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace
    } catch {
        Add-Failure "Seeded state home: $($_.Exception.Message)"
        return
    }
    Add-SummaryLine "- Seeded state home: one project created through the server at $stateHome."
    $run = Start-AppRun -Tag 'run-home-project' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Seeded project start'
        return
    }
    Add-SummaryLine "- Seeded project start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-home-project.png' -WindowName 'home-project.png'
        Add-SummaryLine '- Project pictures: home-project.png and screen-home-project.png.'
    } catch {
        Add-Failure "Project pictures failed: $($_.Exception.Message)"
    }
    $sent = Send-DraftLines -Handle $run.Handle -Keys $DraftThreeLinesKeys
    if ($sent) {
        Start-Sleep -Milliseconds $DraftTypeSettleMilliseconds
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-draft-three-lines-light.png' -WindowName 'draft-three-lines-light.png'
            Add-SummaryLine '- Draft three lines light pictures: draft-three-lines-light.png and screen-draft-three-lines-light.png.'
        } catch {
            Add-Failure "Draft three lines light pictures failed: $($_.Exception.Message)"
        }
    } else {
        Add-SummaryLine '- Draft three lines light picture: skipped because the runner did not send the key presses.'
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Prepared project close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Prepared project close')
    Invoke-PreparedDraftDarkRun -Successful $Successful -ArtifactRoot $ArtifactRoot
}

function Invoke-PreparedDraftDarkRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'prepared-draft-dark'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace
    } catch {
        Add-Failure "Seeded dark state home: $($_.Exception.Message)"
        return
    }
    Add-SummaryLine "- Seeded dark state home: one project created through the server at $stateHome."
    [void](Write-DarkPreferences -StateHome $stateHome)
    $run = Start-AppRun -Tag 'run-draft-dark' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Prepared dark draft start'
        return
    }
    Add-SummaryLine "- Prepared dark draft start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-draft-empty-dark.png' -WindowName 'draft-empty-dark.png'
        Add-SummaryLine '- Draft empty dark pictures: draft-empty-dark.png and screen-draft-empty-dark.png.'
    } catch {
        Add-Failure "Draft empty dark pictures failed: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Prepared dark draft close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Prepared dark draft close')
}
