$KeyboardBindingsPlacement = @{ X = 40; Y = 20; Width = 1100; Height = 780; Maximized = $false }

function Open-KeyboardBindingsPage {
    param([IntPtr]$Handle)
    $settingsBtn = Wait-WindowElementByName -Handle $Handle -Name 'Settings' -ControlTypeName 'Button' -TimeoutSeconds 15
    if ($null -eq $settingsBtn -or -not (Send-AppElementClick -Handle $Handle -Element $settingsBtn)) {
        Add-Failure 'Keyboard bindings page: the runner did not click Settings.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    $kbBtn = Wait-WindowElementByName -Handle $Handle -Name 'Keyboard bindings' -ControlTypeName 'Button' -TimeoutSeconds 15
    if ($null -eq $kbBtn -or -not (Send-AppElementClick -Handle $Handle -Element $kbBtn)) {
        Add-Failure 'Keyboard bindings page: the runner did not click Keyboard bindings.'
        return $false
    }
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    return $true
}

function Invoke-KeyboardBindingsThemeRun {
    param($Successful, [string]$ArtifactRoot, [string]$Tag, [string]$Stem, [bool]$Dark)
    $base = Join-Path $RunRoot $Tag
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    New-Item -ItemType Directory -Force -Path $localAppData, $stateHome | Out-Null
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $KeyboardBindingsPlacement
    if ($Dark) {
        [void](Write-DarkPreferences -StateHome $stateHome)
    }
    $run = Start-AppRun -Tag "run-$Tag" -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading "Keyboard bindings $Tag start"
        return
    }
    Add-SummaryLine "- Keyboard bindings $Tag start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds, title: $($run.Title)."
    Start-Sleep -Seconds $SettleSeconds
    if (-not (Leave-WelcomeGate -Handle $run.Handle)) {
        Add-Failure "Keyboard bindings $Tag start: the runner did not leave the welcome gate."
    }
    if (Open-KeyboardBindingsPage -Handle $run.Handle) {
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
            Add-SummaryLine "- Keyboard bindings pictures: $Stem.png and screen-$Stem.png."
        } catch {
            Add-Failure "Keyboard bindings pictures $Stem failed: $($_.Exception.Message)"
        }
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label "Keyboard bindings $Tag close"
    [void](Invoke-CloseAndReport -Run $run -Label "Keyboard bindings $Tag close")
}

function Invoke-KeyboardBindingsPicturesRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-KeyboardBindingsThemeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -Tag 'keyboard-bindings-light' -Stem 'keyboard-bindings-light' -Dark $false
    Invoke-KeyboardBindingsThemeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -Tag 'keyboard-bindings-dark' -Stem 'keyboard-bindings-dark' -Dark $true
}
