function Initialize-SecondStart {
    param($FirstResult)
    $stateHome = Join-Path $FirstResult.LocalAppData 'raktar-code'
    Write-PlacementFile -Path $FirstResult.PlacementPath -Values $RestorePlacement
    $written = Read-Placement -Path $FirstResult.PlacementPath
    Add-SummaryLine "- Placement set before second start: x=$($RestorePlacement.X), y=$($RestorePlacement.Y), width=$($RestorePlacement.Width), height=$($RestorePlacement.Height), maximized=$($RestorePlacement.Maximized)."
    if ($null -eq $written) {
        Add-Failure 'Second start: could not read the placement file written before the start.'
    }
    $preferencesPath = Write-DarkPreferences -StateHome $stateHome
    Add-SummaryLine "- Wrote device-preferences.json with appearance_mode dark at $preferencesPath."
}

function Test-SecondWindow {
    param($Metrics)
    $originMatches = (Test-WithinTolerance $Metrics.ClientX $RestorePlacement.X $PlacementOriginToleranceLogicalPixels) -and (Test-WithinTolerance $Metrics.ClientY $RestorePlacement.Y $PlacementOriginToleranceLogicalPixels)
    $sizeMatches = ($Metrics.LogicalWidth -eq $RestorePlacement.Width) -and ($Metrics.LogicalHeight -eq $RestorePlacement.Height)
    Add-SummaryLine "- Second window client: size $($Metrics.LogicalWidth) x $($Metrics.LogicalHeight) logical pixels (client physical $($Metrics.ClientWidth) x $($Metrics.ClientHeight), outer physical $($Metrics.OuterWidth) x $($Metrics.OuterHeight), outer origin ($($Metrics.Left), $($Metrics.Top)), dpi $($Metrics.Dpi)). Expected size: $($RestorePlacement.Width) x $($RestorePlacement.Height). Size matches exactly: $sizeMatches. GPUI window bounds origin ($($Metrics.BoundsX), $($Metrics.BoundsY)). Win32 client origin ($($Metrics.ClientX), $($Metrics.ClientY)). Expected position ($($RestorePlacement.X), $($RestorePlacement.Y)). Origin within $PlacementOriginToleranceLogicalPixels pixels on each axis: $originMatches."
    if (-not $originMatches) {
        Add-Failure "Second start: Win32 client origin ($($Metrics.ClientX), $($Metrics.ClientY)) is more than $PlacementOriginToleranceLogicalPixels pixels from the placement ($($RestorePlacement.X), $($RestorePlacement.Y))."
    }
    if (-not $sizeMatches) {
        Add-Failure "Second start: window client size $($Metrics.LogicalWidth) x $($Metrics.LogicalHeight) does not equal the placement $($RestorePlacement.Width) x $($RestorePlacement.Height)."
    }
}

function Save-DarkScreenshots {
    param($Run, [string]$ArtifactRoot)
    try {
        Save-Screenshots -WindowHandle $Run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-dark.png' -WindowName 'window-dark.png'
        Add-SummaryLine '- Dark pictures: screen-dark.png and window-dark.png.'
        if (-not (Leave-WelcomeGate -Handle $Run.Handle)) {
            Add-Failure 'Second start: the runner did not leave the welcome gate.'
            return $false
        }
        Save-Screenshots -WindowHandle $Run.Handle -OutputDir $ArtifactRoot -ScreenName 'screen-home-empty-dark.png' -WindowName 'home-empty-dark.png'
        Add-SummaryLine '- Dark empty home pictures: home-empty-dark.png and screen-home-empty-dark.png.'
        return $true
    } catch {
        Add-Failure "Dark pictures failed: $($_.Exception.Message)"
        Add-SummaryLine "- Dark pictures: not saved. $($_.Exception.Message)"
        return $false
    }
}

function Test-DarkButtons {
    param($Metrics, [string]$ArtifactRoot)
    try {
        $dark = Measure-DarkButtonStrip -WindowImagePath (Join-Path $ArtifactRoot 'window-dark.png') -Metrics $Metrics
        $darkPanel = ($dark.PanelR -le $DarkPanelLimit) -and ($dark.PanelG -le $DarkPanelLimit) -and ($dark.PanelB -le $DarkPanelLimit)
        $lightSymbols = $dark.BrightPixels -gt 0
        Add-SummaryLine "- Dark window buttons: bright pixels in the button strip $($dark.BrightPixels) of $($dark.Pixels) (light symbols: $lightSymbols). Top bar panel pixel: $($dark.PanelR), $($dark.PanelG), $($dark.PanelB) (dark panel: $darkPanel)."
        if (-not $darkPanel) {
            Add-Failure 'Second start: the top bar panel pixel is not dark. The dark palette did not apply.'
        }
        if (-not $lightSymbols) {
            Add-Failure 'Second start: no light window button pixels found in the dark palette.'
        }
    } catch {
        Add-Failure "Second start: could not check the dark window buttons: $($_.Exception.Message)"
    }
}

function Test-SecondPlacement {
    param([string]$PlacementPath, [string]$ArtifactRoot, [string]$ArtifactName = 'window-placement-after-second-run.json', [string]$Heading = 'Placement file after second close', [hashtable]$Expected = $RestorePlacement)
    $placement = Save-RunPlacement -PlacementPath $PlacementPath -ArtifactRoot $ArtifactRoot -ArtifactName $ArtifactName -Heading $Heading
    if ($null -eq $placement) {
        return
    }
    Add-SummaryLine '- The app wrote the placement file on close: True.'
    $fileMatches = ($placement.X -eq $Expected.X) -and ($placement.Y -eq $Expected.Y) -and ($placement.Width -eq $Expected.Width) -and ($placement.Height -eq $Expected.Height) -and ($placement.Maximized -eq [bool]$Expected.Maximized)
    Add-SummaryLine "- Placement file after close holds the same position and size as before the start: $fileMatches."
    if (-not $fileMatches) {
        Add-Failure "${Heading}: the placement file does not hold the same position and size as before the start."
    }
}

function Invoke-SecondRun {
    param($Successful, $FirstResult, [string]$ArtifactRoot)
    $localAppData = $FirstResult.LocalAppData
    $placementPath = $FirstResult.PlacementPath
    Initialize-SecondStart -FirstResult $FirstResult
    $run = Start-AppRun -Tag 'run2' -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading 'Second start'
        return $false
    }
    Add-SummaryLine "- Second start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    $deletedPlacement = Test-Path -LiteralPath $placementPath
    if ($deletedPlacement) {
        Remove-Item -LiteralPath $placementPath -Force
    }
    Add-SummaryLine "- Deleted the placement file after the window showed: $deletedPlacement."
    if (-not $deletedPlacement) {
        Add-Failure 'Second start: the placement file was missing after the window showed, so the delete proof failed.'
    }
    Start-Sleep -Seconds $SettleSeconds
    Add-SummaryLine "- Waited $SettleSeconds seconds after the visible window."
    $metrics = $null
    try {
        $metrics = Get-WindowMetrics -Handle $run.Handle
        Test-SecondWindow -Metrics $metrics
    } catch {
        Add-Failure "Second start: could not measure the window: $($_.Exception.Message)"
    }
    $shotsSaved = Save-DarkScreenshots -Run $run -ArtifactRoot $ArtifactRoot
    if ($shotsSaved -and $null -ne $metrics) {
        Test-DarkButtons -Metrics $metrics -ArtifactRoot $ArtifactRoot
        Save-SettingsScreenshots -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Stem 'settings-look-dark' -Points @(40, ($metrics.LogicalHeight - 20), 144, 168)
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label 'Second close'
    $close = Invoke-CloseAndReport -Run $run -Label 'Second close'
    Test-SecondPlacement -PlacementPath $placementPath -ArtifactRoot $ArtifactRoot
    return ($close.AppEnded -and $close.ServersEnded)
}
