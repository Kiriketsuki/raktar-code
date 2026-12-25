function Invoke-LocalAgentSettingsSeed {
    param([int]$Port, [string]$StartupToken)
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
        throw "providers seed session start failed with status $($startReply.StatusCode)."
    }
    $session = ($startReply.Content | ConvertFrom-Json).payload.session_token
    if (-not $session) {
        throw 'providers seed session start returned no session token.'
    }
    $commandEnvelope = @{
        version = 1
        kind = 'command'
        id = 'cmd-seed-local-agent'
        name = 'local-agent-settings-update'
        payload = @{
            enabled = $true
            display_name = 'Agent'
            executable = 'agent'
            arguments = @('-m', 'stdio')
            environment_variables = @(
                @{ name = 'REGION'; value = 'eu-west'; sensitive = $false },
                @{ name = 'API_TOKEN'; value = 'secret-value'; sensitive = $true }
            )
        }
    } | ConvertTo-Json -Depth 8 -Compress
    $commandReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/commands" `
        -Method Post -ContentType 'application/json' -Body $commandEnvelope -NoProxy `
        -Headers @{ Authorization = "Bearer $session" }
    if ($commandReply.StatusCode -ne 200) {
        throw "providers seed settings update failed with status $($commandReply.StatusCode)."
    }
    $reply = $commandReply.Content | ConvertFrom-Json
    if ($reply.kind -ne 'reply') {
        throw 'providers seed settings update returned no reply.'
    }
}

function Invoke-SeedProvidersServer {
    param([string]$StateHome, [string]$LocalAppData)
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
    $serverExe = $ServerProgramPath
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
        throw 'providers seed server could not start.'
    }
    $stderrTask = $process.StandardError.ReadToEndAsync()
    try {
        $process.StandardInput.WriteLine($launch)
        $process.StandardInput.Flush()
        $ready = $false
        for ($index = 0; $index -lt 120; $index++) {
            $read = $process.StandardOutput.ReadLineAsync()
            if (-not $read.Wait(5000)) {
                throw 'providers seed server readiness timed out.'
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
            throw 'providers seed server gave no readiness report.'
        }
        Invoke-LocalAgentSettingsSeed -Port $port -StartupToken $token
        $process.StandardInput.WriteLine('{"request":"stop"}')
        $process.StandardInput.Flush()
        $process.StandardInput.Close()
        if (-not $process.WaitForExit(15000)) {
            throw 'providers seed server did not stop in time.'
        }
        if ($process.ExitCode -ne 0) {
            throw "providers seed server ended with exit code $($process.ExitCode)."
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

function Save-ProvidersScreenshots {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem, [int[]]$Points)
    for ($index = 0; $index -lt $Points.Count; $index += 2) {
        $sent = Send-LogicalClick -Handle $Handle -LogicalX $Points[$index] -LogicalY $Points[$index + 1]
        if (-not $sent) {
            Add-Failure "Providers pictures ${Stem}: the runner did not send the click."
            return
        }
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    }
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        Add-SummaryLine "- Providers pictures: $Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "Providers pictures $Stem failed: $($_.Exception.Message)"
    }
}

function Test-ProvidersElementInView {
    param([IntPtr]$Handle, $Element)
    $bounds = Get-ElementBounds -Element $Element
    if ($null -eq $bounds) { return $false }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $centerY = ($bounds.Top + $bounds.Bottom) / 2.0
    $topLimit = $metrics.PhysicalClientY + (96.0 * $scale)
    $bottomLimit = $metrics.PhysicalClientY + $metrics.ClientHeight - (40.0 * $scale)
    return ($centerY -ge $topLimit -and $centerY -le $bottomLimit)
}

function Wait-ProvidersElementInView {
    param([IntPtr]$Handle, [string]$Name, [string]$ControlTypeName)
    $element = Wait-WindowElementByName -Handle $Handle -Name $Name -ControlTypeName $ControlTypeName -TimeoutSeconds 10.0
    if ($null -eq $element) { return $null }
    if (Test-ProvidersElementInView -Handle $Handle -Element $element) { return $element }
    for ($tick = 0; $tick -lt 6; $tick++) {
        $bounds = Get-ElementBounds -Element $element
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $topLimit = $metrics.PhysicalClientY + (96.0 * $scale)
        $delta = -720
        if ($null -ne $bounds -and (($bounds.Top + $bounds.Bottom) / 2.0) -lt $topLimit) {
            $delta = 720
        }
        [void](Send-AppMouseWheel -Handle $Handle -LogicalX 550 -LogicalY 400 -Delta $delta)
        Start-Sleep -Milliseconds 300
        $element = Find-WindowElementByName -Handle $Handle -Name $Name -ControlTypeName $ControlTypeName
        if ($null -ne $element -and (Test-ElementHasValidBounds -Element $element) -and (Test-ProvidersElementInView -Handle $Handle -Element $element)) {
            return $element
        }
    }
    return $element
}

function Open-ProvidersPage {
    param([IntPtr]$Handle)
    $settingsButton = Wait-WindowElementByName -Handle $Handle -Name 'Settings' -ControlTypeName 'Button' -TimeoutSeconds 10.0
    if ($null -eq $settingsButton -or -not (Send-AppElementClick -Handle $Handle -Element $settingsButton)) {
        Add-Failure 'Providers page: the runner did not click the settings control.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    $providersButton = Wait-WindowElementByName -Handle $Handle -Name 'Providers' -ControlTypeName 'Button' -TimeoutSeconds 10.0
    if ($null -eq $providersButton -or -not (Send-AppElementClick -Handle $Handle -Element $providersButton)) {
        Add-Failure 'Providers page: the runner did not click the providers entry.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    return $true
}

function Open-ProvidersPageNarrow {
    param([IntPtr]$Handle)
    if (-not (Send-OverlayToggleKey -Handle $Handle)) {
        Add-Failure 'Providers narrow page: the runner did not open the sidebar.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    $settingsButton = Wait-WindowElementByName -Handle $Handle -Name 'Settings' -ControlTypeName 'Button' -TimeoutSeconds 10.0
    if ($null -eq $settingsButton -or -not (Send-AppElementClick -Handle $Handle -Element $settingsButton)) {
        Add-Failure 'Providers narrow page: the runner did not click the settings control.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    $providersButton = Wait-WindowElementByName -Handle $Handle -Name 'Providers' -ControlTypeName 'Button' -TimeoutSeconds 10.0
    if ($null -eq $providersButton -or -not (Send-AppElementClick -Handle $Handle -Element $providersButton)) {
        Add-Failure 'Providers narrow page: the runner did not click the providers entry.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    return $true
}

function Invoke-ProvidersLightRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'providers-light'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    try {
        Invoke-SeedProvidersServer -StateHome $stateHome -LocalAppData $localAppData
    } catch {
        Add-Failure "Providers light seed: $($_.Exception.Message)"
        return
    }
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $ProvidersPlacement
    $run = Start-AppRun -Tag 'run-providers-light' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Providers light start'
        return
    }
    Add-SummaryLine "- Providers light start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-Failure 'Providers light start: the runner did not leave the welcome gate.'
    }
    if (Open-ProvidersPage -Handle $run.Handle) {
        Save-ProvidersScreenshots -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'providers-light' -Points @()
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Providers light close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Providers light close')
}

function Invoke-ProvidersDarkEmptyNameRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'providers-dark'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    try {
        Invoke-SeedProvidersServer -StateHome $stateHome -LocalAppData $localAppData
    } catch {
        Add-Failure "Providers dark seed: $($_.Exception.Message)"
        return
    }
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $ProvidersPlacement
    [void](Write-DarkPreferences -StateHome $stateHome)
    $run = Start-AppRun -Tag 'run-providers-dark' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Providers dark start'
        return
    }
    Add-SummaryLine "- Providers dark start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-Failure 'Providers dark start: the runner did not leave the welcome gate.'
    }
    if (Open-ProvidersPage -Handle $run.Handle) {
        $addButton = Wait-ProvidersElementInView -Handle $run.Handle -Name 'Add variable' -ControlTypeName 'Button'
        if ($null -eq $addButton -or -not (Send-AppElementClick -Handle $run.Handle -Element $addButton)) {
            Add-Failure 'Providers dark picture: the runner did not click Add variable.'
        } else {
            Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
            $valueField = Wait-ProvidersElementInView -Handle $run.Handle -Name 'Variable value 3' -ControlTypeName 'Edit'
            if ($null -eq $valueField -or -not (Set-AppFieldText -Handle $run.Handle -Element $valueField -Text 'value' -PressEnter)) {
                Add-Failure 'Providers dark picture: the runner did not set the value field.'
            } else {
                Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                try {
                    Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-providers-dark-empty-name.png' -WindowName 'providers-dark-empty-name.png'
                    Add-SummaryLine '- Providers pictures: providers-dark-empty-name.png and screen-providers-dark-empty-name.png.'
                } catch {
                    Add-Failure "Providers dark picture failed: $($_.Exception.Message)"
                }
                if (Send-Keys -Handle $run.Handle -Keys '{TAB}') {
                    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                    try {
                        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-focus-mark-dark.png' -WindowName 'window-focus-mark-dark.png'
                        Add-SummaryLine '- Focus mark dark pictures: screen-focus-mark-dark.png and window-focus-mark-dark.png.'
                    } catch {
                        Add-Failure "Focus mark dark pictures failed: $($_.Exception.Message)"
                    }
                }
            }
        }
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Providers dark close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Providers dark close')
}

function Invoke-ProvidersNarrowRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'providers-narrow'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    try {
        Invoke-SeedProvidersServer -StateHome $stateHome -LocalAppData $localAppData
    } catch {
        Add-Failure "Providers narrow seed: $($_.Exception.Message)"
        return
    }
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $ProvidersNarrowPlacement
    $run = Start-AppRun -Tag 'run-providers-narrow' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Providers narrow start'
        return
    }
    Add-SummaryLine "- Providers narrow start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-Failure 'Providers narrow start: the runner did not leave the welcome gate.'
    }
    if (Open-ProvidersPageNarrow -Handle $run.Handle) {
        Save-ProvidersScreenshots -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'providers-narrow' -Points @()
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Providers narrow close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Providers narrow close')
}
