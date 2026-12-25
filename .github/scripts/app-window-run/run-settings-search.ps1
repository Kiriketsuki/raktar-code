$SettingsSearchWidePlacement = @{ X = 0; Y = 0; Width = 1000; Height = 700; Maximized = $false }
$SettingsSearchNarrowPlacement = @{ X = 0; Y = 0; Width = 700; Height = 700; Maximized = $false }
$SettingsSearchTimeoutSeconds = 10.0
$SettingsSearchQueryClock = 'clock'
$SettingsSearchQueryEmpty = 'zzzznoresult'
$SettingsSearchResultText = 'Clock format'
$SettingsSearchEmptyText = 'No settings match'

function Save-SettingsSearchPicture {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        Add-SummaryLine "- Settings search pictures: $Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "Settings search pictures $Stem failed: $($_.Exception.Message)"
    }
}

function Open-SettingsSearchScreen {
    param([IntPtr]$Handle, [string]$Label, [switch]$Narrow)
    if ($Narrow) {
        if (-not (Send-OverlayToggleKey -Handle $Handle)) {
            Add-Failure "${Label}: the runner did not open the sidebar."
            return $false
        }
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    }
    $settingsButton = Wait-WindowElementByName -Handle $Handle -Name 'Settings' -ControlTypeName 'Button' -TimeoutSeconds $SettingsSearchTimeoutSeconds
    if ($null -eq $settingsButton -or -not (Send-AppElementClick -Handle $Handle -Element $settingsButton)) {
        Add-Failure "${Label}: the runner did not click the settings control."
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    return $true
}

function Wait-SettingsSearchMatch {
    param([IntPtr]$Handle, [string]$NameContains, [string]$ControlTypeName = '')
    return Wait-WindowCondition -TimeoutSeconds $SettingsSearchTimeoutSeconds -Condition {
        $items = @(Find-WindowElementsMatching -Handle $Handle -ControlTypeName $ControlTypeName -NameContains $NameContains)
        foreach ($item in $items) {
            if (Test-ElementHasValidBounds -Element $item) { return $item }
        }
        return $null
    }
}

function Set-SettingsSearchQuery {
    param([IntPtr]$Handle, [string]$Query, [string]$Label)
    $searchField = Wait-WindowElementByName -Handle $Handle -Name 'Search settings' -ControlTypeName 'Edit' -TimeoutSeconds $SettingsSearchTimeoutSeconds
    if ($null -eq $searchField) {
        Add-Failure "${Label}: the search field did not appear."
        return $false
    }
    if (-not (Set-AppFieldText -Handle $Handle -Element $searchField -Text $Query)) {
        Add-Failure "${Label}: the runner did not type the search query."
        return $false
    }
    return $true
}

function Start-SettingsSearchApp {
    param($Successful, [string]$Tag, [string]$Heading, [hashtable]$Placement, [bool]$Dark)
    $base = Join-Path $RunRoot $Tag
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $Placement
    if ($Dark) {
        [void](Write-DarkPreferences -StateHome $stateHome)
    }
    $run = Start-AppRun -Tag "run-$Tag" -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading "$Heading start"
        return $null
    }
    Add-SummaryLine "- $Heading start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-Failure "$Heading start: the runner did not leave the welcome gate."
    }
    return $run
}

function Stop-SettingsSearchApp {
    param($Run, [string]$Label)
    Update-ServerProcesses -Run $Run
    Report-ServerBeforeClose -Run $Run -Label $Label
    [void](Invoke-CloseAndReport -Run $Run -Label $Label)
}

function Invoke-SettingsSearchWideCase {
    param($Successful, [string]$ArtifactRoot, [string]$ThemeName, [bool]$Dark)
    $heading = "Settings search wide $ThemeName"
    $run = Start-SettingsSearchApp -Successful $Successful -Tag "settings-search-wide-$ThemeName" -Heading $heading -Placement $SettingsSearchWidePlacement -Dark $Dark
    if ($null -eq $run) { return }
    if (Open-SettingsSearchScreen -Handle $run.Handle -Label $heading) {
        if (Set-SettingsSearchQuery -Handle $run.Handle -Query $SettingsSearchQueryClock -Label "$heading results") {
            $result = Wait-SettingsSearchMatch -Handle $run.Handle -ControlTypeName 'Button' -NameContains $SettingsSearchResultText
            if ($null -eq $result) {
                Add-Failure "${heading}: the clock format result did not appear."
            } else {
                Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                Save-SettingsSearchPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem "settings-search-results-$ThemeName"
            }
        }
        if (Set-SettingsSearchQuery -Handle $run.Handle -Query $SettingsSearchQueryEmpty -Label "$heading empty") {
            $empty = Wait-SettingsSearchMatch -Handle $run.Handle -NameContains $SettingsSearchEmptyText
            if ($null -eq $empty) {
                Add-Failure "${heading}: the empty search text did not appear."
            } else {
                Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                Save-SettingsSearchPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem "settings-search-empty-$ThemeName"
            }
        }
    }
    Stop-SettingsSearchApp -Run $run -Label "$heading close"
}

function Invoke-SettingsSearchNarrowCase {
    param($Successful, [string]$ArtifactRoot, [string]$ThemeName, [bool]$Dark)
    $heading = "Settings search narrow $ThemeName"
    $run = Start-SettingsSearchApp -Successful $Successful -Tag "settings-search-narrow-$ThemeName" -Heading $heading -Placement $SettingsSearchNarrowPlacement -Dark $Dark
    if ($null -eq $run) { return }
    if (Open-SettingsSearchScreen -Handle $run.Handle -Label $heading -Narrow) {
        $searchButton = Wait-WindowElementByName -Handle $run.Handle -Name 'Search settings' -ControlTypeName 'Button' -TimeoutSeconds $SettingsSearchTimeoutSeconds
        if ($null -eq $searchButton -or -not (Send-AppElementClick -Handle $run.Handle -Element $searchButton)) {
            Add-Failure "${heading}: the runner did not click the search button."
        } else {
            Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
            if (Set-SettingsSearchQuery -Handle $run.Handle -Query $SettingsSearchQueryClock -Label $heading) {
                $result = Wait-SettingsSearchMatch -Handle $run.Handle -ControlTypeName 'Button' -NameContains $SettingsSearchResultText
                if ($null -eq $result) {
                    Add-Failure "${heading}: the clock format result did not appear."
                } else {
                    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                    Save-SettingsSearchPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem "settings-search-narrow-$ThemeName"
                }
            }
        }
    }
    Stop-SettingsSearchApp -Run $run -Label "$heading close"
}

function Invoke-SettingsSearchLightRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-SettingsSearchWideCase -Successful $Successful -ArtifactRoot $ArtifactRoot -ThemeName 'light' -Dark $false
    Invoke-SettingsSearchNarrowCase -Successful $Successful -ArtifactRoot $ArtifactRoot -ThemeName 'light' -Dark $false
}

function Invoke-SettingsSearchDarkRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-SettingsSearchWideCase -Successful $Successful -ArtifactRoot $ArtifactRoot -ThemeName 'dark' -Dark $true
    Invoke-SettingsSearchNarrowCase -Successful $Successful -ArtifactRoot $ArtifactRoot -ThemeName 'dark' -Dark $true
}
