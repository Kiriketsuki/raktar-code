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
        $ctx.ConsoleWatcher = Start-ConsoleWindowListener -Tag 'short-run'
        $part1Ready = Invoke-ShortRunPart1 -Context $ctx
        if ($part1Ready -and (Assert-ShortRunAppAlive -Context $ctx -BeforeStep 'Part 2')) {
            $part2Ready = Invoke-ShortRunPart2 -Context $ctx
            if ($part2Ready -and (Assert-ShortRunAppAlive -Context $ctx -BeforeStep 'Part 3')) {
                Invoke-ShortRunPart3 -Context $ctx
            }
        }
        Close-ShortRunActiveApp -Context $ctx -Label 'Short run cleanup close'
        Close-ShortRunAllSessions -Context $ctx
        Start-Sleep -Milliseconds $ConsoleWatchDrainMilliseconds
        Stop-ConsoleWindowListener -Watcher $ctx.ConsoleWatcher
        $watchCheck = Test-ConsoleWatcherSightings -Watcher $ctx.ConsoleWatcher
        if (-not $watchCheck.Passed) {
            Add-Failure "Short manual run console window check (start to close): console windows seen ($($watchCheck.Sightings -join ', '))."
            Add-SummaryLine "- Short run console window check (start to close): FAIL ($($watchCheck.Sightings -join ', '))."
        } else {
            Add-SummaryLine '- Short run console window check (start to close): PASS (0 unexpected console windows seen, event listener).'
        }
        Invoke-TimelineLabelCheckRun
    } catch {
        Add-Failure "Short manual run unhandled error: $(Protect-SensitiveText -Text $_.Exception.Message)"
    } finally {
        if ($null -ne $ctx) {
            Close-ShortRunAllSessions -Context $ctx
            Start-Sleep -Milliseconds $ConsoleWatchDrainMilliseconds
            Stop-ConsoleWindowListener -Watcher $ctx.ConsoleWatcher
            Assert-ShortRunStepCoverage -Context $ctx
            Copy-ShortRunAppLogs -Context $ctx
            Remove-ShortRunShortcut -Context $ctx
            Write-ShortRunSummaryTable -Context $ctx
        }
    }
}
