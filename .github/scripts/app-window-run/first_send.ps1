function Invoke-FirstSendRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'first-send'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    $agentExe = Join-Path $ProgramDir 'raktar-fake-agent.exe'
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace -AgentExe $agentExe
    } catch {
        Add-Failure "First send seed: $($_.Exception.Message)"
        return
    }
    Add-SummaryLine "- First send seed: one project and the test agent at $stateHome."
    $run = Start-AppRun -Tag 'run-first-send' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'First send start'
        return
    }
    Add-SummaryLine "- First send start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    Start-Sleep -Seconds 3
    $sent = Send-DraftLines -Handle $run.Handle -Keys "first send{ENTER}"
    if ($sent) {
        Start-Sleep -Seconds 4
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-first-send.png' -WindowName 'first-send.png'
            Add-SummaryLine '- First send pictures: first-send.png and screen-first-send.png.'
        } catch {
            Add-Failure "First send pictures failed: $($_.Exception.Message)"
        }
    } else {
        Add-SummaryLine '- First send picture: skipped because the runner did not send the key presses.'
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'First send close'
    [void](Invoke-CloseAndReport -Run $run -Label 'First send close')
}
