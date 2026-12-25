$ThreadActionsPlacement = @{ X = 0; Y = 0; Width = 1000; Height = 700; Maximized = $false }
$ThreadActionsRowId = 'thread-row:thread-harbor-1'
$ThreadActionsRowTitle = 'Plan the release'
$ThreadActionsRenamedTitle = 'Plan the release updated'
$ThreadActionsTopBarTitleId = 'top-bar-thread-title'
$ThreadActionsRenameAriaName = 'Thread title'
$ThreadActionsMenuPanelId = 'shared-list-panel'
$ThreadActionsDialogConfirmId = 'dialog-confirm'
$ThreadActionsSwRestore = 9
$ThreadActionsLightPrefsJson = "{`n  `"appearance_mode`": `"light`"`n}`n"

function Write-LightPreferences {
    param([string]$StateHome)
    New-Item -ItemType Directory -Force -Path $StateHome | Out-Null
    $path = Join-Path $StateHome 'device-preferences.json'
    Set-Content -LiteralPath $path -Value $ThreadActionsLightPrefsJson -Encoding utf8 -NoNewline
    return $path
}

function Get-ElementLogicalCenter {
    param([IntPtr]$Handle, $Element)
    $rect = $Element.Current.BoundingRectangle
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $x = (($rect.Left + $rect.Width / 2.0) - $metrics.PhysicalClientX) / $scale
    $y = (($rect.Top + $rect.Height / 2.0) - $metrics.PhysicalClientY) / $scale
    return [pscustomobject]@{ X = $x; Y = $y }
}

function Send-LogicalRightClick {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY)
    try {
        if (-not (Set-AppForeground -Handle $Handle)) { return $false }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
        $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
        [void][AppWindowRunNative]::SetCursorPos($x - 1, $y)
        Start-Sleep -Milliseconds 60
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 80
        [AppWindowRunNative]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 50
        [AppWindowRunNative]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
        return $true
    } catch {
        return $false
    }
}

function Send-LogicalDoubleClick {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY)
    try {
        if (-not (Set-AppForeground -Handle $Handle)) { return $false }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
        $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
        [void][AppWindowRunNative]::SetCursorPos($x - 1, $y)
        Start-Sleep -Milliseconds 60
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 80
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 35
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 60
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 35
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        return $true
    } catch {
        return $false
    }
}

function Find-ThreadActionRow {
    param([IntPtr]$Handle, [string]$Title = $ThreadActionsRowTitle, [double]$TimeoutSeconds = 10.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $byId = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsRowId
        if ($null -ne $byId -and (Test-ElementHasValidBounds -Element $byId)) {
            return $byId
        }
        $matches = Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Button' -NameContains $Title
        foreach ($node in $matches) {
            if (Test-ElementHasValidBounds -Element $node) {
                return $node
            }
        }
        return $null
    }
}

function Wait-ThreadActionMenu {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 6.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $panel = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsMenuPanelId
        if ($null -ne $panel -and (Test-ElementHasValidBounds -Element $panel)) {
            return $panel
        }
        return Find-WindowElementByName -Handle $Handle -Name 'Rename'
    }
}

function Wait-ThreadActionMenuGone {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 6.0)
    $gone = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $panel = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsMenuPanelId
        $item = Find-WindowElementByName -Handle $Handle -Name 'Rename'
        return ($null -eq $panel -and $null -eq $item)
    }
    return ($true -eq $gone)
}

function Wait-ThreadActionRenameField {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 6.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $byName = Find-WindowElementByName -Handle $Handle -Name $ThreadActionsRenameAriaName -ControlTypeName 'Edit'
        if ($null -ne $byName -and (Test-ElementHasValidBounds -Element $byName)) {
            return $byName
        }
        return $null
    }
}

function Wait-ThreadActionRenameFieldGone {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 6.0)
    return Wait-WindowElementGoneByName -Handle $Handle -Name $ThreadActionsRenameAriaName -ControlTypeName 'Edit' -TimeoutSeconds $TimeoutSeconds
}

function Wait-ThreadActionTopBarTitle {
    param([IntPtr]$Handle, [string]$ExpectedText = $ThreadActionsRowTitle, [double]$TimeoutSeconds = 8.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $byId = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsTopBarTitleId
        if ($null -ne $byId -and (Test-ElementHasValidBounds -Element $byId)) {
            try {
                $name = [string]$byId.Current.Name
                $val = Get-ElementValueText -Element $byId
                if ($name -eq $ExpectedText -or $val -eq $ExpectedText) {
                    return $byId
                }
            } catch {
                # Retry while UIA refreshes.
            }
        }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $candidates = Get-WindowElements -Handle $Handle -ControlTypeName 'Text'
        foreach ($node in $candidates) {
            try {
                if ([string]$node.Current.Name -ne $ExpectedText) { continue }
                $bounds = Get-ElementBounds -Element $node
                if ($null -eq $bounds) { continue }
                $logicalY = ($bounds.Top - $metrics.PhysicalClientY) / $scale
                if ($logicalY -le $TopBarHeightLogical) {
                    return $node
                }
            } catch {
                # Retry while UIA refreshes.
            }
        }
        return $null
    }
}

function Wait-ThreadActionDeleteDialog {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 6.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $confirm = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsDialogConfirmId
        if ($null -ne $confirm -and (Test-ElementHasValidBounds -Element $confirm)) {
            return $confirm
        }
        $title = Find-WindowElementByName -Handle $Handle -Name 'Delete thread'
        if ($null -ne $title) {
            return $title
        }
        return $null
    }
}

function Wait-ThreadActionDeleteDialogGone {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 6.0)
    $gone = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $confirm = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsDialogConfirmId
        $title = Find-WindowElementByName -Handle $Handle -Name 'Delete thread'
        return ($null -eq $confirm -and $null -eq $title)
    }
    return ($true -eq $gone)
}

function Wait-WindowZoomState {
    param([IntPtr]$Handle, [bool]$ExpectedZoomed, [double]$TimeoutSeconds = 6.0)
    $matched = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        return ([AppWindowRunNative]::IsZoomed($Handle) -eq $ExpectedZoomed)
    }
    return ($true -eq $matched)
}

function Save-ThreadActionPicture {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem)
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "$Stem.png"
        Add-SummaryLine "- Thread actions pictures: $Stem.png and screen-$Stem.png."
    } catch {
        Add-Failure "Thread actions picture $Stem failed: $($_.Exception.Message)"
    }
}

function Open-ThreadRowMenu {
    param([IntPtr]$Handle, [string]$ModeLabel, [string]$Title = $ThreadActionsRowTitle)
    $row = Find-ThreadActionRow -Handle $Handle -Title $Title
    if ($null -eq $row) {
        Add-Failure "Thread actions ($ModeLabel): thread row did not appear."
        return $false
    }
    $center = Get-ElementLogicalCenter -Handle $Handle -Element $row
    if (-not (Send-LogicalRightClick -Handle $Handle -LogicalX $center.X -LogicalY $center.Y)) {
        Add-Failure "Thread actions ($ModeLabel): right click on thread row failed."
        return $false
    }
    $menu = Wait-ThreadActionMenu -Handle $Handle
    if ($null -eq $menu) {
        Add-Failure "Thread actions ($ModeLabel): row menu did not open."
        return $false
    }
    return $true
}

function Test-TopBarRenameAndFreeDrag {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$ModeLabel)
    $row = Find-ThreadActionRow -Handle $Handle
    if ($null -eq $row -or -not (Send-AppElementClick -Handle $Handle -Element $row)) {
        Add-Failure "Thread actions ($ModeLabel): could not open the thread row."
        return $false
    }
    $title = Wait-ThreadActionTopBarTitle -Handle $Handle -ExpectedText $ThreadActionsRowTitle
    if ($null -eq $title) {
        Add-SummaryLine "- Thread actions ($ModeLabel) tree on missing title: $(Get-WindowTreeDump -Handle $Handle)"
        Add-Failure "Thread actions ($ModeLabel): top bar thread title did not appear."
        return $false
    }
    $center = Get-ElementLogicalCenter -Handle $Handle -Element $title
    if (-not (Send-LogicalDoubleClick -Handle $Handle -LogicalX $center.X -LogicalY $center.Y)) {
        Add-Failure "Thread actions ($ModeLabel): double click on top bar title failed."
        return $false
    }
    $topField = Wait-ThreadActionRenameField -Handle $Handle
    if ($null -eq $topField) {
        Add-Failure "Thread actions ($ModeLabel): top bar rename field did not open."
        return $false
    }
    if ([AppWindowRunNative]::IsZoomed($Handle)) {
        Add-Failure "Thread actions ($ModeLabel): double click on top bar title maximized the window."
        return $false
    }
    Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-rename-topbar-$ModeLabel"
    if (-not (Send-AppVirtualKey -Handle $Handle -Vk $UiVkKeyA -Ctrl $true) `
        -or -not (Send-AppVirtualKey -Handle $Handle -Vk $UiVkBack) `
        -or -not (Send-AppUnicodeText -Handle $Handle -Text $ThreadActionsRenamedTitle) `
        -or -not (Send-AppVirtualKey -Handle $Handle -Vk $UiVkReturn)) {
        Add-Failure "Thread actions ($ModeLabel): typing into top bar rename field failed."
        return $false
    }
    if (-not (Wait-ThreadActionRenameFieldGone -Handle $Handle)) {
        Add-Failure "Thread actions ($ModeLabel): top bar rename field did not close on Enter."
        return $false
    }
    $renamed = Wait-ThreadActionTopBarTitle -Handle $Handle -ExpectedText $ThreadActionsRenamedTitle
    if ($null -eq $renamed) {
        Add-Failure "Thread actions ($ModeLabel): top bar title did not update after Enter."
        return $false
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / 96.0
    $titleBounds = Get-ElementBounds -Element $renamed
    $titleRightLogical = (($titleBounds.Right - $metrics.PhysicalClientX) / $scale)
    $controlsLeftLogical = $metrics.LogicalWidth - ($WindowControlWidthLogical * $WindowControlCount)
    $freeX = ($titleRightLogical + $controlsLeftLogical) / 2.0
    $freeY = $TopBarHeightLogical / 2.0
    if (-not (Send-LogicalDoubleClick -Handle $Handle -LogicalX $freeX -LogicalY $freeY)) {
        Add-Failure "Thread actions ($ModeLabel): double click on free top bar space failed."
        return $false
    }
    if (-not (Wait-WindowZoomState -Handle $Handle -ExpectedZoomed $true)) {
        Add-Failure "Thread actions ($ModeLabel): double click on free top bar space did not maximize the window."
        return $false
    }
    [void][AppWindowRunNative]::ShowWindow($Handle, $ThreadActionsSwRestore)
    if (-not (Wait-WindowZoomState -Handle $Handle -ExpectedZoomed $false)) {
        Add-Failure "Thread actions ($ModeLabel): window did not restore after top bar maximize check."
        return $false
    }
    Add-SummaryLine "- Thread actions ($ModeLabel): top bar rename and free drag double click passed."
    return $true
}

function Capture-ThreadActionsMode {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$ModeLabel)
    if (Open-ThreadRowMenu -Handle $Handle -ModeLabel $ModeLabel) {
        Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-menu-$ModeLabel"
        $renameItem = Find-WindowElementByName -Handle $Handle -Name 'Rename'
        if ($null -ne $renameItem -and (Send-AppElementClick -Handle $Handle -Element $renameItem)) {
            $field = Wait-ThreadActionRenameField -Handle $Handle
            if ($null -ne $field) {
                Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-rename-row-$ModeLabel"
            } else {
                Add-Failure "Thread actions ($ModeLabel): sidebar rename field did not open."
            }
            [void](Send-AppVirtualKey -Handle $Handle -Vk $UiVkEscape)
            if (-not (Wait-ThreadActionRenameFieldGone -Handle $Handle)) {
                Add-Failure "Thread actions ($ModeLabel): sidebar rename field did not close on Escape."
            }
        } else {
            Add-Failure "Thread actions ($ModeLabel): Rename menu item click failed."
            [void](Send-AppVirtualKey -Handle $Handle -Vk $UiVkEscape)
            [void](Wait-ThreadActionMenuGone -Handle $Handle)
        }
    }
    $renamedOk = Test-TopBarRenameAndFreeDrag -Handle $Handle -ArtifactRoot $ArtifactRoot -ModeLabel $ModeLabel
    $rowTitle = if ($renamedOk) { $ThreadActionsRenamedTitle } else { $ThreadActionsRowTitle }
    if (Open-ThreadRowMenu -Handle $Handle -ModeLabel $ModeLabel -Title $rowTitle) {
        $deleteItem = Find-WindowElementByName -Handle $Handle -Name 'Delete'
        if ($null -ne $deleteItem -and (Send-AppElementClick -Handle $Handle -Element $deleteItem)) {
            $dialog = Wait-ThreadActionDeleteDialog -Handle $Handle
            if ($null -ne $dialog) {
                Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-delete-dialog-$ModeLabel"
            } else {
                Add-Failure "Thread actions ($ModeLabel): delete confirm dialog did not open."
            }
            [void](Send-AppVirtualKey -Handle $Handle -Vk $UiVkEscape)
            if (-not (Wait-ThreadActionDeleteDialogGone -Handle $Handle)) {
                Add-Failure "Thread actions ($ModeLabel): delete confirm dialog did not close on Escape."
            }
        } else {
            Add-Failure "Thread actions ($ModeLabel): Delete menu item click failed."
            [void](Send-AppVirtualKey -Handle $Handle -Vk $UiVkEscape)
            [void](Wait-ThreadActionMenuGone -Handle $Handle)
        }
    }
}

function Invoke-ThreadActionsModeRun {
    param($Successful, [string]$ArtifactRoot, [string]$ModeLabel, [bool]$Dark)
    $base = Join-Path $RunRoot "thread-actions-$ModeLabel"
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace
    } catch {
        Add-Failure "Thread actions ($ModeLabel) seed: $($_.Exception.Message)"
        return
    }
    Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $ThreadActionsPlacement
    if ($Dark) {
        [void](Write-DarkPreferences -StateHome $stateHome)
    } else {
        [void](Write-LightPreferences -StateHome $stateHome)
    }
    $run = Start-AppRun -Tag "run-thread-actions-$ModeLabel" -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading "Thread actions $ModeLabel start"
        return
    }
    Add-SummaryLine "- Thread actions $ModeLabel start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    if ($null -eq (Find-ThreadActionRow -Handle $run.Handle)) {
        Add-Failure "Thread actions ($ModeLabel): seeded thread rows did not appear."
    } else {
        Capture-ThreadActionsMode -Handle $run.Handle -ArtifactRoot $ArtifactRoot -ModeLabel $ModeLabel
    }
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label "Thread actions $ModeLabel close"
    [void](Invoke-CloseAndReport -Run $run -Label "Thread actions $ModeLabel close")
}

function Invoke-ThreadActionsRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-ThreadActionsModeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -ModeLabel 'light' -Dark $false
    Invoke-ThreadActionsModeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -ModeLabel 'dark' -Dark $true
}
