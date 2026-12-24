function Initialize-UiAutomationApi {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
}

function Get-RealFocusedElement {
    param([int]$ProcessId)
    try {
        $el = [System.Windows.Automation.AutomationElement]::FocusedElement
        if ($null -eq $el) {
            return $null
        }
        $current = $el.Current
        if ($current.ProcessId -ne $ProcessId) {
            return $null
        }
        $role = if ($null -ne $current.ControlType) {
            $current.ControlType.ProgrammaticName
        } else {
            'Unknown'
        }
        return [pscustomobject]@{
            Name = [string]$current.Name
            Role = [string]$role
            Key = "$role|$($current.Name)"
        }
    } catch {
        return $null
    }
}

function Test-RealWindowTabFocus {
    param(
        [IntPtr]$Handle,
        [int]$ProcessId,
        [string]$Label,
        [int]$PressCount,
        [int]$MinDistinct,
        [string[]]$RequiredPatterns,
        [string]$ArtifactRoot = '',
        [string]$WindowImageName = '',
        [string]$ScreenImageName = ''
    )
    Initialize-UiAutomationApi
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 200
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -ne $root) {
            [void]$root.Current.Name
        }
        Start-Sleep -Milliseconds 350
    } catch {
        Add-Failure "Real window Tab ($Label): could not attach UI Automation: $($_.Exception.Message)"
        return
    }
    $seen = New-Object 'System.Collections.Generic.List[string]'
    $seenSet = New-Object 'System.Collections.Generic.HashSet[string]'
    $names = New-Object 'System.Collections.Generic.List[string]'
    $captured = $false
    for ($step = 1; $step -le $PressCount; $step++) {
        $sent = Send-Keys -Handle $Handle -Keys '{TAB}'
        if (-not $sent) {
            Add-Failure "Real window Tab ($Label): step $step did not send Tab."
            break
        }
        Start-Sleep -Milliseconds 250
        $focused = Get-RealFocusedElement -ProcessId $ProcessId
        if ($null -ne $focused) {
            if ($seenSet.Add($focused.Key)) {
                $seen.Add("$($focused.Role): $($focused.Name)")
            }
            if ($focused.Name) {
                $names.Add($focused.Name)
            }
            if (-not $captured -and $ArtifactRoot -and $WindowImageName -and $ScreenImageName) {
                $matchAny = $false
                foreach ($pattern in $RequiredPatterns) {
                    if ($focused.Name -like "*$pattern*") {
                        $matchAny = $true
                        break
                    }
                }
                if ($matchAny -or $step -eq $PressCount) {
                    try {
                        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName $ScreenImageName -WindowName $WindowImageName
                        $captured = $true
                    } catch {
                        Add-Failure "Real window Tab ($Label): screenshot failed: $($_.Exception.Message)"
                    }
                }
            }
        }
    }
    $joined = if ($seen.Count -gt 0) { $seen -join ', ' } else { 'none' }
    Add-SummaryLine "- Real window Tab ($Label): $($seen.Count) distinct focused controls: $joined."
    if ($seen.Count -lt $MinDistinct) {
        Add-Failure "Real window Tab ($Label): expected at least $MinDistinct distinct focused controls, saw $($seen.Count) ($joined)."
    }
    foreach ($pattern in $RequiredPatterns) {
        $matched = $false
        foreach ($name in $names) {
            if ($name -like "*$pattern*") {
                $matched = $true
                break
            }
        }
        if (-not $matched) {
            Add-Failure "Real window Tab ($Label): Tab did not focus any element matching '$pattern' (saw: $joined)."
        }
    }
}
