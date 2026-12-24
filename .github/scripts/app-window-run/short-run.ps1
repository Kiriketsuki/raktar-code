$ShortRunModeDefault = 'on'

function Get-ShortRunMode {
    $raw = [string]$env:APP_WINDOW_RUN_SHORT_RUN
    if (-not $raw) { return $ShortRunModeDefault }
    $normalized = $raw.Trim().ToLowerInvariant()
    if ($normalized -in @('on', 'off', 'only')) { return $normalized }
    return $ShortRunModeDefault
}

function Close-ShortRunActiveApp {
    param($Context, [string]$Label)
    if ($null -eq $Context.Run) { return }
    if (Test-ProcessEnded -Process $Context.Run.Process) { return }
    Update-ServerProcesses -Run $Context.Run
    Report-ServerBeforeClose -Run $Context.Run -Label $Label
    [void](Invoke-CloseAndReport -Run $Context.Run -Label $Label)
}

function Test-ShortRunPart1ServerState {
    param($Context)
    try {
        $bundle = Read-ServerStateBundle -StateHome $Context.StateHome -LocalAppData $Context.LocalAppData
        $projects = @($bundle.Catalog.payload.projects)
        $threads = @($bundle.Catalog.payload.threads)
        $settings = $bundle.Environment.payload.local_agent_settings
        $expectedRoot = Normalize-WindowsFolderPath -Path $Context.ProjectDir
        $actualRoot = if ($projects.Count -ge 1) { Normalize-WindowsFolderPath -Path ([string]$projects[0].workspace_root) } else { '' }
        $hasArg = @($settings.arguments) -contains "--by-hand=$($Context.SessionsDir)"
        if ($projects.Count -ne 1 -or [string]$projects[0].title -ne 'project' -or (-not [string]::Equals($actualRoot, $expectedRoot, [System.StringComparison]::OrdinalIgnoreCase))) {
            Add-Failure "Short run server check (Step 12): expected project 'project' at '$expectedRoot', got count=$($projects.Count)."
        }
        if (-not $hasArg) {
            Add-Failure "Short run server check (Step 7): local_agent_settings missing --by-hand argument."
        }
        if ($threads.Count -lt 1) {
            Add-Failure "Short run server check (Step 14): expected at least 1 thread in catalog, found 0."
        } else {
            Add-SummaryLine "- Short run server check (Steps 6-14): projects=$($projects.Count), threads=$($threads.Count), has_by_hand=$hasArg."
        }
    } catch {
        Add-Failure "Short run server check (Steps 6-14) failed: $($_.Exception.Message)"
    }
}

function Invoke-ShortRun {
    param($Successful, [string]$ArtifactRoot)
    $mode = Get-ShortRunMode
    if ($mode -eq 'off') {
        Add-SummaryLine '- Short manual run: skipped (short_run=off).'
        return
    }
    $ctx = $null
    try {
        $ctx = New-ShortRunContext -Successful $Successful -ArtifactRoot $ArtifactRoot
        $part1Ready = Invoke-ShortRunPart1 -Context $ctx
        $hasPart2 = $null -ne (Get-Command 'Invoke-ShortRunPart2' -ErrorAction SilentlyContinue)
        $hasPart3 = $null -ne (Get-Command 'Invoke-ShortRunPart3' -ErrorAction SilentlyContinue)
        if ($part1Ready -and $hasPart2) {
            $part2Ready = Invoke-ShortRunPart2 -Context $ctx
            if ($part2Ready -and $hasPart3) {
                Invoke-ShortRunPart3 -Context $ctx
            }
        }
        Close-ShortRunActiveApp -Context $ctx -Label 'Short run cleanup close'
        if ($part1Ready -and (-not $hasPart3)) {
            Test-ShortRunPart1ServerState -Context $ctx
        }
    } catch {
        Add-Failure "Short manual run unhandled error: $($_.Exception.Message)"
    } finally {
        [AppWindowRunNative]::StopConsoleWatcher()
        if ($null -ne $ctx) {
            Close-ShortRunActiveApp -Context $ctx -Label 'Short run final close'
            Copy-ShortRunAppLogs -Context $ctx
            Remove-ShortRunShortcut -Context $ctx
            Write-ShortRunSummaryTable -Context $ctx
        }
    }
}
