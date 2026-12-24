function Save-ChooserPicture {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem, [int[]]$Points)
    for ($index = 0; $index -lt $Points.Count; $index += 2) {
        if (-not (Send-LogicalClick -Handle $Handle -LogicalX $Points[$index] -LogicalY $Points[$index + 1])) {
            Add-Failure "Chooser picture ${Stem}: the runner did not send the click."
            return
        }
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    }
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        Add-SummaryLine "- Chooser pictures: $Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "Chooser picture ${Stem} failed: $($_.Exception.Message)"
    }
}

function Start-ChooserRun {
    param([string]$BaseName, [string]$AgentExe, [bool]$Dark, [hashtable]$ExtraEnv)
    $base = Join-Path $RunRoot $BaseName
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace -AgentExe $AgentExe | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values @{ X = 0; Y = 0; Width = 1000; Height = 740; Maximized = $false } | Out-Null
    if ($Dark) { [void](Write-DarkPreferences -StateHome $stateHome) }
    $run = Start-AppRun -Tag "run-$BaseName" -LocalAppData $localAppData -ExtraEnv $ExtraEnv -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading "$BaseName start"
        return $null
    }
    Add-SummaryLine "- $BaseName start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    return $run
}

function Stop-ChooserRun {
    param($Run, [string]$Label)
    Update-ServerProcesses -Run $Run
    Report-ServerBeforeClose -Run $Run -Label $Label
    [void](Invoke-CloseAndReport -Run $Run -Label $Label)
}

function Invoke-ChooserDraftLightRun {
    param($Successful, [string]$ArtifactRoot)
    $run = Start-ChooserRun -BaseName 'chooser-draft-light' -AgentExe $FakeAgentProgramPath -Dark $false -ExtraEnv $Successful.Attempt.Env
    if ($null -eq $run) { return }
    Send-DraftLines -Handle $run.Handle -Keys 'hello' | Out-Null
    Start-Sleep -Milliseconds $DraftTypeSettleMilliseconds
    Save-ChooserPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'chooser-draft-light' -Points @(486, 386)
    Stop-ChooserRun -Run $run -Label 'Chooser draft light close'
}

function Invoke-ChooserModesDarkRun {
    param($Successful, [string]$ArtifactRoot)
    $run = Start-ChooserRun -BaseName 'chooser-modes-dark' -AgentExe $FakeAgentProgramPath -Dark $true -ExtraEnv $Successful.Attempt.Env
    if ($null -eq $run) { return }
    Send-DraftLines -Handle $run.Handle -Keys 'hello{ENTER}' | Out-Null
    Start-Sleep -Seconds 4
    Save-ChooserPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'modes-thread-dark' -Points @(714, 716, 880, 606)
    Stop-ChooserRun -Run $run -Label 'Chooser modes dark close'
}

function Invoke-ChooserNoticeRun {
    param($Successful, [string]$ArtifactRoot)
    $missing = Join-Path $RunRoot 'missing-agent.exe'
    $run = Start-ChooserRun -BaseName 'chooser-agent-notice' -AgentExe $missing -Dark $false -ExtraEnv $Successful.Attempt.Env
    if ($null -eq $run) { return }
    Send-DraftLines -Handle $run.Handle -Keys '{ENTER}' | Out-Null
    Start-Sleep -Seconds 2
    Save-ChooserPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'agent-notice-wrong-path' -Points @()
    Stop-ChooserRun -Run $run -Label 'Chooser notice close'
}
