$FolderDialogChooseBaseName = 'folder-dialog-choose'
$FolderDialogCancelBaseName = 'folder-dialog-cancel'
$FolderDialogProjectName = 'folder-dialog-project'
$FolderDialogPlacement = @{ X = 60; Y = 40; Width = 1000; Height = 700; Maximized = $false }
$FolderDialogGateTimeoutSeconds = 30.0
$FolderDialogControlTimeoutSeconds = 15.0
$FolderDialogOpenTimeoutSeconds = 15.0
$FolderDialogAppVerifyTimeoutSeconds = 15.0
$FolderDialogCancelVerifyTimeoutSeconds = 10.0
$FolderDialogPollMilliseconds = 150
$FolderDialogWelcomeGateId = 'welcome-start-primary'
$FolderDialogHomeAddId = 'home-add-project'
$FolderDialogPanelId = 'add-step-panel'
$FolderDialogButtonId = 'add-step-folder-dialog'
$FolderDialogDraftHeadingId = 'draft-heading'

function Save-FolderDialogPictures {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem, [string]$StepLabel)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        Add-SummaryLine "- $StepLabel pictures: $Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "$StepLabel pictures failed for ${Stem}: $($_.Exception.Message)"
    }
}

function Close-FolderDialogRun {
    param($Run, [IntPtr]$DialogHandle, [string]$Label)
    Close-LingeringFolderDialog -DialogHandle $DialogHandle
    Update-ServerProcesses -Run $Run
    Report-ServerBeforeClose -Run $Run -Label $Label
    [void](Invoke-CloseAndReport -Run $Run -Label $Label)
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
