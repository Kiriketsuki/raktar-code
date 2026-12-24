function Write-DraftRowsState {
    param([string]$StateHome)
    $identityPath = Join-Path $StateHome 'environment-identity'
    $identity = (Get-Content -LiteralPath $identityPath -Raw -Encoding utf8).Trim()
    if (-not $identity) {
        throw 'seed identity is missing.'
    }
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $drafts = [ordered]@{
        'draft-harbor-new' = [ordered]@{
            draft_id = 'draft-harbor-new'
            environment_id = $identity
            project_id = 'project-harbor'
            created_at_ms = $now
            text = 'Plan the release notes for the new build.'
        }
        'draft-harbor-old' = [ordered]@{
            draft_id = 'draft-harbor-old'
            environment_id = $identity
            project_id = 'project-harbor'
            created_at_ms = $now - 1000
            text = 'Ask the agent to review the login flow.'
        }
    }
    $json = ($drafts | ConvertTo-Json -Depth 6) + "`n"
    Set-Content -LiteralPath (Join-Path $StateHome 'drafts.json') -Value $json -Encoding utf8 -NoNewline
}

function Invoke-DraftRowsRun {
    param($Successful, [string]$ArtifactRoot)
    $base = Join-Path $RunRoot 'draft-rows'
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace
        Write-DraftRowsState -StateHome $stateHome
    } catch {
        Add-Failure "Seeded draft rows state: $($_.Exception.Message)"
        return
    }
    Add-SummaryLine "- Seeded draft rows: two drafts in $stateHome."
    $run = Start-AppRun -Tag 'run-draft-rows' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Seeded draft rows start'
        return
    }
    Add-SummaryLine "- Seeded draft rows start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-draft-rows-light.png' -WindowName 'draft-rows-light.png'
        Add-SummaryLine '- Draft rows light pictures: draft-rows-light.png and screen-draft-rows-light.png.'
    } catch {
        Add-Failure "Draft rows light pictures failed: $($_.Exception.Message)"
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Draft rows close'
    [void](Invoke-CloseAndReport -Run $run -Label 'Draft rows close')
}
