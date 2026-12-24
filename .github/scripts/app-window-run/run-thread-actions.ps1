$ThreadActionsPlacement = @{ X = 0; Y = 0; Width = 1000; Height = 700; Maximized = $false }
$ThreadActionsRowId = 'thread-row:thread-harbor-1'
$ThreadActionsRowTitle = 'Plan the release'
$ThreadActionsTopBarTitleId = 'top-bar-thread-title'
$ThreadActionsRowRenameFieldId = 'sidebar-rename-field'
$ThreadActionsTopBarRenameFieldId = 'top-bar-rename-field'
$ThreadActionsRenameAriaName = 'Thread title'
$ThreadActionsMenuPanelId = 'shared-list-panel'
$ThreadActionsDialogConfirmId = 'dialog-confirm'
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
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
        $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
        [void][AppWindowRunNative]::SetCursorPos($x - 1, $y)
        Start-Sleep -Milliseconds 100
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 150
        [AppWindowRunNative]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
        [AppWindowRunNative]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 150
        return $true
    } catch {
        return $false
    }
}

function Send-LogicalDoubleClick {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
        $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
        [void][AppWindowRunNative]::SetCursorPos($x - 1, $y)
        Start-Sleep -Milliseconds 80
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 120
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 40
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 40
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 150
        return $true
    } catch {
        return $false
    }
}

function Find-ThreadActionRow {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 10.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $byId = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsRowId
        if ($null -ne $byId -and (Test-ElementHasValidBounds -Element $byId)) {
            return $byId
        }
        $matches = Find-WindowElementsMatching -Handle $Handle -ControlTypeName 'Button' -NameContains $ThreadActionsRowTitle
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
        if ($null -ne $panel) {
            return $panel
        }
        return Find-WindowElementByName -Handle $Handle -Name 'Rename'
    }
}

function Wait-ThreadActionRenameField {
    param([IntPtr]$Handle, [string]$FieldId, [double]$TimeoutSeconds = 6.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $byId = Find-WindowElementById -Handle $Handle -AutomationId $FieldId
        if ($null -ne $byId -and (Test-ElementHasValidBounds -Element $byId)) {
            return $byId
        }
        $byName = Find-WindowElementByName -Handle $Handle -Name $ThreadActionsRenameAriaName -ControlTypeName 'Edit'
        if ($null -ne $byName -and (Test-ElementHasValidBounds -Element $byName)) {
            return $byName
        }
        return $null
    }
}

function Wait-ThreadActionTopBarTitle {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 8.0)
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $byId = Find-WindowElementById -Handle $Handle -AutomationId $ThreadActionsTopBarTitleId
        if ($null -ne $byId -and (Test-ElementHasValidBounds -Element $byId)) {
            return $byId
        }
        $byName = Find-WindowElementByName -Handle $Handle -Name $ThreadActionsRowTitle -ControlTypeName 'Text'
        if ($null -ne $byName -and (Test-ElementHasValidBounds -Element $byName)) {
            return $byName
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
    param([IntPtr]$Handle, [string]$ModeLabel)
    $row = Find-ThreadActionRow -Handle $Handle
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
    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    return $true
}

function Capture-ThreadActionsMode {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$ModeLabel)
    if (Open-ThreadRowMenu -Handle $Handle -ModeLabel $ModeLabel) {
        Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-menu-$ModeLabel"
        $renameItem = Find-WindowElementByName -Handle $Handle -Name 'Rename'
        if ($null -ne $renameItem -and (Send-AppElementClick -Handle $Handle -Element $renameItem)) {
            $field = Wait-ThreadActionRenameField -Handle $Handle -FieldId $ThreadActionsRowRenameFieldId
            if ($null -ne $field) {
                Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-rename-row-$ModeLabel"
            } else {
                Add-Failure "Thread actions ($ModeLabel): sidebar rename field did not open."
            }
            [void](Send-Keys -Handle $Handle -Keys '{ESC}')
            Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
        } else {
            Add-Failure "Thread actions ($ModeLabel): Rename menu item click failed."
            [void](Send-Keys -Handle $Handle -Keys '{ESC}')
        }
    }
    $row = Find-ThreadActionRow -Handle $Handle
    if ($null -ne $row -and (Send-AppElementClick -Handle $Handle -Element $row)) {
        $title = Wait-ThreadActionTopBarTitle -Handle $Handle
        if ($null -ne $title) {
            $center = Get-ElementLogicalCenter -Handle $Handle -Element $title
            if (Send-LogicalDoubleClick -Handle $Handle -LogicalX $center.X -LogicalY $center.Y) {
                $topField = Wait-ThreadActionRenameField -Handle $Handle -FieldId $ThreadActionsTopBarRenameFieldId
                if ($null -ne $topField) {
                    Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                    Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-rename-topbar-$ModeLabel"
                } else {
                    Add-Failure "Thread actions ($ModeLabel): top bar rename field did not open."
                }
                [void](Send-Keys -Handle $Handle -Keys '{ESC}')
                Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
            } else {
                Add-Failure "Thread actions ($ModeLabel): double click on top bar title failed."
            }
        } else {
            Add-Failure "Thread actions ($ModeLabel): top bar thread title did not appear."
        }
    } else {
        Add-Failure "Thread actions ($ModeLabel): could not open the thread row."
    }
    if (Open-ThreadRowMenu -Handle $Handle -ModeLabel $ModeLabel) {
        $deleteItem = Find-WindowElementByName -Handle $Handle -Name 'Delete'
        if ($null -ne $deleteItem -and (Send-AppElementClick -Handle $Handle -Element $deleteItem)) {
            $dialog = Wait-ThreadActionDeleteDialog -Handle $Handle
            if ($null -ne $dialog) {
                Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
                Save-ThreadActionPicture -Handle $Handle -ArtifactRoot $ArtifactRoot -Stem "thread-delete-dialog-$ModeLabel"
            } else {
                Add-Failure "Thread actions ($ModeLabel): delete confirm dialog did not open."
            }
            [void](Send-Keys -Handle $Handle -Keys '{ESC}')
            Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
        } else {
            Add-Failure "Thread actions ($ModeLabel): Delete menu item click failed."
            [void](Send-Keys -Handle $Handle -Keys '{ESC}')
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
    Start-Sleep -Seconds $SettleSeconds
    Capture-ThreadActionsMode -Handle $run.Handle -ArtifactRoot $ArtifactRoot -ModeLabel $ModeLabel
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label "Thread actions $ModeLabel close"
    [void](Invoke-CloseAndReport -Run $run -Label "Thread actions $ModeLabel close")
}

function Invoke-ThreadActionsRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-ThreadActionsModeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -ModeLabel 'light' -Dark $false
    Invoke-ThreadActionsModeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -ModeLabel 'dark' -Dark $true
}
