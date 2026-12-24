function Send-LogicalHover {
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
        [void][AppWindowRunNative]::SetCursorPos($x - 2, $y)
        Start-Sleep -Milliseconds 100
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 250
        return $true
    } catch {
        return $false
    }
}

function Write-SidebarDiscardState {
    param([string]$StateHome)
    Write-DraftRowsState -StateHome $StateHome
    $identityPath = Join-Path $StateHome 'environment-identity'
    $identity = (Get-Content -LiteralPath $identityPath -Raw -Encoding utf8).Trim()
    $threadTexts = [ordered]@{
        environments = [ordered]@{
            $identity = [ordered]@{
                'thread-harbor-3' = @(
                    [ordered]@{ text = 'Unsent reply waiting in the composer.' }
                )
                'thread-harbor-2' = @(
                    [ordered]@{ text = 'Another unsent note for review.' }
                )
            }
        }
    }
    $json = ($threadTexts | ConvertTo-Json -Depth 8) + "`n"
    Set-Content -LiteralPath (Join-Path $StateHome 'thread-texts.json') -Value $json -Encoding utf8 -NoNewline
}

function Save-SidebarDiscardShots {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$ThemeTag)
    if (Send-LogicalHover -Handle $Handle -LogicalX 120 -LogicalY 91) {
        try {
            Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-sidebar-discard-hover-$ThemeTag.png" -WindowName "sidebar-discard-hover-$ThemeTag.png"
            Add-SummaryLine "- Sidebar discard $ThemeTag hover picture: sidebar-discard-hover-$ThemeTag.png."
        } catch {
            Add-Failure "Sidebar discard $ThemeTag hover picture failed: $($_.Exception.Message)"
        }
    } else {
        Add-Failure "Sidebar discard $ThemeTag hover picture: runner did not move pointer."
    }
    if (Send-LogicalClick -Handle $Handle -LogicalX 232 -LogicalY 91) {
        Start-Sleep -Milliseconds 150
        [void](Send-LogicalHover -Handle $Handle -LogicalX 120 -LogicalY 155)
        try {
            Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-sidebar-discard-undo-$ThemeTag.png" -WindowName "sidebar-discard-undo-$ThemeTag.png"
            Add-SummaryLine "- Sidebar discard $ThemeTag undo picture: sidebar-discard-undo-$ThemeTag.png."
        } catch {
            Add-Failure "Sidebar discard $ThemeTag undo picture failed: $($_.Exception.Message)"
        }
    } else {
        Add-Failure "Sidebar discard $ThemeTag undo picture: runner did not click discard."
    }
}

function Invoke-SidebarDiscardThemeRun {
    param($Successful, [string]$ArtifactRoot, [string]$ThemeTag, [bool]$DarkMode)
    $base = Join-Path $RunRoot "sidebar-discard-$ThemeTag"
    $localAppData = Join-Path $base 'localappdata'
    $stateHome = Join-Path $localAppData 'raktar-code'
    $workspace = Join-Path $base 'workspace'
    try {
        Invoke-SeedProjectServer -StateHome $stateHome -LocalAppData $localAppData -WorkspaceRoot $workspace
        Write-SidebarDiscardState -StateHome $stateHome
        $placement = @{ X = 40; Y = 40; Width = 1000; Height = 700; Maximized = $false }
        Write-PlacementFile -Path (Join-Path $stateHome 'window-placement.json') -Values $placement
        if ($DarkMode) {
            [void](Write-DarkPreferences -StateHome $stateHome)
        }
    } catch {
        Add-Failure "Sidebar discard $ThemeTag seed: $($_.Exception.Message)"
        return
    }
    $run = Start-AppRun -Tag "run-sidebar-discard-$ThemeTag" -LocalAppData $localAppData -ExtraEnv $Successful.Attempt.Env -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir
    if (-not $run.Visible) {
        Complete-FailedStart -Run $run -Heading "Sidebar discard $ThemeTag start"
        return
    }
    Add-SummaryLine "- Sidebar discard $ThemeTag start: visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    Save-SidebarDiscardShots -Handle $run.Handle -ArtifactRoot $ArtifactRoot -ThemeTag $ThemeTag
    Update-ServerProcesses -Run $run
    Report-ServerBeforeClose -Run $run -Label "Sidebar discard $ThemeTag close"
    [void](Invoke-CloseAndReport -Run $run -Label "Sidebar discard $ThemeTag close")
}

function Invoke-SidebarDiscardPicturesRun {
    param($Successful, [string]$ArtifactRoot)
    Invoke-SidebarDiscardThemeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -ThemeTag 'light' -DarkMode $false
    Invoke-SidebarDiscardThemeRun -Successful $Successful -ArtifactRoot $ArtifactRoot -ThemeTag 'dark' -DarkMode $true
}
