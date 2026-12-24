$UiPollMilliseconds = 150
$UiFocusSettleMilliseconds = 120
$UiForegroundTimeoutSeconds = 5.0
$UiFocusTimeoutSeconds = 5.0
$UiDialogEditCtrlId = 1152
$UiDialogComboCtrlId = 1148
$UiDialogAcceptCtrlId = 1
$UiDialogCancelCtrlId = 2
$UiDialogElementTimeoutSeconds = 10.0
$UiDialogCloseTimeoutSeconds = 15.0
$UiDialogRetryInvokeSeconds = 2.0
$UiDialogCleanupSeconds = 3.0
$UiWelcomeGateId = 'welcome-start-primary'
$UiWelcomeCheckingId = 'welcome-agent-checking'
$UiVkReturn = [uint16]0x0D
$UiVkBack = [uint16]0x08
$UiVkEscape = [uint16]0x1B
$UiVkKeyA = [uint16]0x41

function Initialize-UiAutomationTypes {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
}

function Get-UiControlType {
    param([string]$ControlTypeName)
    switch ($ControlTypeName) {
        'Button' { return [System.Windows.Automation.ControlType]::Button }
        'Edit' { return [System.Windows.Automation.ControlType]::Edit }
        'Text' { return [System.Windows.Automation.ControlType]::Text }
        'List' { return [System.Windows.Automation.ControlType]::List }
        'ListItem' { return [System.Windows.Automation.ControlType]::ListItem }
        'Table' { return [System.Windows.Automation.ControlType]::Table }
        'Group' { return [System.Windows.Automation.ControlType]::Group }
        'Window' { return [System.Windows.Automation.ControlType]::Window }
        'CheckBox' { return [System.Windows.Automation.ControlType]::CheckBox }
        'Custom' { return [System.Windows.Automation.ControlType]::Custom }
        'Document' { return [System.Windows.Automation.ControlType]::Document }
        default { return $null }
    }
}

function Find-WindowElementById {
    param([IntPtr]$Handle, [string]$AutomationId)
    Initialize-UiAutomationTypes
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -eq $root) { return $null }
        $condition = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::AutomationIdProperty,
            $AutomationId
        )
        return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
    } catch {
        return $null
    }
}

function Find-WindowElementByName {
    param([IntPtr]$Handle, [string]$Name, [string]$ControlTypeName = '')
    Initialize-UiAutomationTypes
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -eq $root) { return $null }
        $nameCond = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::NameProperty,
            $Name
        )
        $cond = $nameCond
        if ($ControlTypeName) {
            $ct = Get-UiControlType -ControlTypeName $ControlTypeName
            if ($null -ne $ct) {
                $ctCond = New-Object System.Windows.Automation.PropertyCondition(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    $ct
                )
                $cond = New-Object System.Windows.Automation.AndCondition($nameCond, $ctCond)
            }
        }
        return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
    } catch {
        return $null
    }
}

function Get-WindowElements {
    param([IntPtr]$Handle, [string]$ControlTypeName = '')
    Initialize-UiAutomationTypes
    try {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -eq $root) { return @() }
        $cond = [System.Windows.Automation.Condition]::TrueCondition
        if ($ControlTypeName) {
            $ct = Get-UiControlType -ControlTypeName $ControlTypeName
            if ($null -ne $ct) {
                $cond = New-Object System.Windows.Automation.PropertyCondition(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    $ct
                )
            }
        }
        $found = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)
        $list = [System.Collections.Generic.List[object]]::new()
        for ($i = 0; $i -lt $found.Count; $i++) {
            $list.Add($found.Item($i))
        }
        return $list.ToArray()
    } catch {
        return @()
    }
}

function Find-WindowElementsMatching {
    param(
        [IntPtr]$Handle,
        [string]$ControlTypeName = '',
        [string]$NameContains = '',
        [string]$NameRegex = ''
    )
    $all = Get-WindowElements -Handle $Handle -ControlTypeName $ControlTypeName
    $matched = [System.Collections.Generic.List[object]]::new()
    foreach ($el in $all) {
        try {
            $name = [string]$el.Current.Name
            if ($NameContains -and (-not $name.Contains($NameContains))) { continue }
            if ($NameRegex -and (-not ($name -match $NameRegex))) { continue }
            $matched.Add($el)
        } catch {
            # Tree can change while reading elements.
        }
    }
    return $matched.ToArray()
}

function Wait-WindowCondition {
    param([scriptblock]$Condition, [double]$TimeoutSeconds)
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $result = & $Condition
        if ($null -ne $result -and (-not ($result -is [bool] -and -not $result))) {
            return $result
        }
        Start-Sleep -Milliseconds $UiPollMilliseconds
    }
    return $null
}

function Wait-WindowElementByName {
    param(
        [IntPtr]$Handle,
        [string]$Name,
        [string]$ControlTypeName = '',
        [double]$TimeoutSeconds = 15.0
    )
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $node = Find-WindowElementByName -Handle $Handle -Name $Name -ControlTypeName $ControlTypeName
        if ($null -ne $node) {
            if (Test-ElementHasValidBounds -Element $node) { return $node }
        }
        return $null
    }
}

function Wait-WindowElementGoneById {
    param([IntPtr]$Handle, [string]$AutomationId, [double]$TimeoutSeconds = 15.0)
    $gone = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        return ($null -eq (Find-WindowElementById -Handle $Handle -AutomationId $AutomationId))
    }
    return ($true -eq $gone)
}

function Wait-WindowElementGoneByName {
    param(
        [IntPtr]$Handle,
        [string]$Name,
        [string]$ControlTypeName = '',
        [double]$TimeoutSeconds = 15.0
    )
    $gone = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        return ($null -eq (Find-WindowElementByName -Handle $Handle -Name $Name -ControlTypeName $ControlTypeName))
    }
    return ($true -eq $gone)
}

function Test-ElementHasValidBounds {
    param($Element)
    try {
        $rect = $Element.Current.BoundingRectangle
        return ((-not [double]::IsInfinity($rect.Left)) -and $rect.Width -gt 0 -and $rect.Height -gt 0)
    } catch {
        return $false
    }
}

function Get-ElementBounds {
    param($Element)
    try {
        $rect = $Element.Current.BoundingRectangle
        if ([double]::IsInfinity($rect.Left) -or [double]::IsNaN($rect.Left)) { return $null }
        return [pscustomobject]@{
            Left = [double]$rect.Left
            Top = [double]$rect.Top
            Right = [double]($rect.Left + $rect.Width)
            Bottom = [double]($rect.Top + $rect.Height)
            Width = [double]$rect.Width
            Height = [double]$rect.Height
        }
    } catch {
        return $null
    }
}

function Get-ElementValueText {
    param($Element)
    if ($null -eq $Element) { return $null }
    try {
        $pattern = $null
        if ($Element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            return [string]$pattern.Current.Value
        }
        return $null
    } catch {
        return $null
    }
}

function Test-ElementHasFocus {
    param($Element)
    if ($null -eq $Element) { return $false }
    try {
        return [bool]$Element.Current.HasKeyboardFocus
    } catch {
        return $false
    }
}

function Test-ElementIsSwitch {
    param($Element)
    if ($null -eq $Element) { return $false }
    try {
        if ($Element.Current.ControlType -ne [System.Windows.Automation.ControlType]::Button) {
            return $false
        }
        $localType = [string]$Element.Current.LocalizedControlType
        if ($localType -and $localType.Trim().ToLowerInvariant() -eq 'switch') {
            return $true
        }
        $pattern = $null
        return [bool]$Element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)
    } catch {
        return $false
    }
}

function Get-WindowTreeDump {
    param([IntPtr]$Handle, [int]$MaxNodes = 60)
    $elements = Get-WindowElements -Handle $Handle
    $lines = [System.Collections.Generic.List[string]]::new()
    foreach ($el in $elements) {
        if ($lines.Count -ge $MaxNodes) { break }
        try {
            $ct = $el.Current.ControlType.ProgrammaticName
            $aid = [string]$el.Current.AutomationId
            $name = [string]$el.Current.Name
            if ($name.Length -gt 80) { $name = $name.Substring(0, 80) }
            $val = ''
            $pattern = $null
            if ($el.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
                $rawVal = [string]$pattern.Current.Value
                if ($rawVal.Length -gt 60) { $rawVal = $rawVal.Substring(0, 60) }
                $val = " val='$rawVal'"
            }
            if ($aid -or $name -or $val) {
                $lines.Add("$ct id='$aid' name='$name'$val")
            }
        } catch {
            # Ignore transient UIA elements.
        }
    }
    return ($lines -join ' | ')
}

function Send-AppElementClick {
    param([IntPtr]$Handle, $Element)
    try {
        $rect = $Element.Current.BoundingRectangle
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = (($rect.Left + $rect.Width / 2.0) - $metrics.PhysicalClientX) / $scale
        $y = (($rect.Top + $rect.Height / 2.0) - $metrics.PhysicalClientY) / $scale
        return Send-LogicalClick -Handle $Handle -LogicalX $x -LogicalY $y
    } catch {
        return $false
    }
}

function Set-AppForeground {
    param([IntPtr]$Handle)
    [void][AppWindowRunNative]::SetForegroundWindow($Handle)
    $ready = Wait-WindowCondition -TimeoutSeconds $UiForegroundTimeoutSeconds -Condition {
        return ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -eq $Handle.ToInt64())
    }
    return ($true -eq $ready)
}

function Send-AppMouseWheel {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY, [int]$Delta)
    if (-not (Set-AppForeground -Handle $Handle)) { return $false }
    try {
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = [int][Math]::Round($metrics.PhysicalClientX + ($LogicalX * $scale))
        $y = [int][Math]::Round($metrics.PhysicalClientY + ($LogicalY * $scale))
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 40
        [AppWindowRunNative]::SendMouseWheel($Delta)
        return $true
    } catch {
        return $false
    }
}

function Send-AppUnicodeText {
    param([IntPtr]$Handle, [string]$Text)
    if (-not (Set-AppForeground -Handle $Handle)) { return $false }
    return [AppWindowRunNative]::SendUnicodeText($Text)
}

function Send-AppVirtualKey {
    param([IntPtr]$Handle, [uint16]$Vk, [bool]$Ctrl = $false, [bool]$Shift = $false)
    if (-not (Set-AppForeground -Handle $Handle)) { return $false }
    return [AppWindowRunNative]::SendVirtualKey($Vk, $Ctrl, $Shift)
}

function Set-AppFieldText {
    param(
        [IntPtr]$Handle,
        $Element,
        [string]$Text,
        [switch]$PressEnter,
        [switch]$NoClick
    )
    if (-not $NoClick) {
        if (-not (Send-AppElementClick -Handle $Handle -Element $Element)) { return $false }
        $focused = Wait-WindowCondition -TimeoutSeconds $UiFocusTimeoutSeconds -Condition {
            return (Test-ElementHasFocus -Element $Element)
        }
        if ($true -ne $focused) { return $false }
        if (-not (Send-AppVirtualKey -Handle $Handle -Vk $UiVkKeyA -Ctrl $true)) { return $false }
        if (-not (Send-AppVirtualKey -Handle $Handle -Vk $UiVkBack)) { return $false }
    }
    if (-not (Send-AppUnicodeText -Handle $Handle -Text $Text)) { return $false }
    if ($PressEnter) {
        if (-not (Send-AppVirtualKey -Handle $Handle -Vk $UiVkReturn)) { return $false }
    }
    return $true
}

function Wait-WelcomeGateReady {
    param([IntPtr]$Handle, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $checking = Find-WindowElementById -Handle $Handle -AutomationId $UiWelcomeCheckingId
        $button = Find-WindowElementById -Handle $Handle -AutomationId $UiWelcomeGateId
        if ($null -eq $checking -and $null -ne $button) {
            try {
                if ([bool]$button.Current.IsKeyboardFocusable -and (Test-ElementHasValidBounds -Element $button)) {
                    return $button
                }
            } catch {
                # Retry when the tree changes between reads.
            }
        }
        return $null
    }
}

function Wait-ClickableAppNode {
    param([IntPtr]$Handle, [string]$AutomationId, [double]$TimeoutSeconds)
    Initialize-UiAutomationTypes
    return Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $node = Find-WindowElementById -Handle $Handle -AutomationId $AutomationId
        if ($null -ne $node -and (Test-ElementHasValidBounds -Element $node)) {
            return $node
        }
        return $null
    }
}

function Wait-DialogChildControl {
    param([IntPtr]$DialogHandle, [string]$ClassName, [int]$ControlId, [double]$TimeoutSeconds)
    $found = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $child = [AppWindowRunNative]::FindChildControl($DialogHandle, $ClassName, $ControlId)
        if ($child -ne [IntPtr]::Zero) { return $child }
        return $null
    }
    if ($null -eq $found) { return [IntPtr]::Zero }
    return [IntPtr]$found
}

function Wait-DialogFolderEditControl {
    param([IntPtr]$DialogHandle, [double]$TimeoutSeconds)
    $found = Wait-WindowCondition -TimeoutSeconds $TimeoutSeconds -Condition {
        $edit = [AppWindowRunNative]::FindDialogFolderEdit($DialogHandle, $UiDialogEditCtrlId, $UiDialogComboCtrlId)
        if ($edit -ne [IntPtr]::Zero) { return $edit }
        return $null
    }
    if ($null -eq $found) { return [IntPtr]::Zero }
    return [IntPtr]$found
}

function Send-NativeControlClick {
    param([IntPtr]$WindowHandle, [IntPtr]$ControlHandle)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($WindowHandle)
        Start-Sleep -Milliseconds $UiFocusSettleMilliseconds
        $rect = [AppWindowRunNative+WindowRect]::new()
        if (-not [AppWindowRunNative]::GetWindowRect($ControlHandle, [ref]$rect)) { return $false }
        if ($rect.Right -le $rect.Left -or $rect.Bottom -le $rect.Top) { return $false }
        $x = [int][Math]::Round(($rect.Left + $rect.Right) / 2.0)
        $y = [int][Math]::Round(($rect.Top + $rect.Bottom) / 2.0)
        [void][AppWindowRunNative]::SetCursorPos($x - 1, $y)
        Start-Sleep -Milliseconds 80
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 100
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds $UiFocusSettleMilliseconds
        return $true
    } catch {
        return $false
    }
}

function Test-FolderDialogInFront {
    param([IntPtr]$AppHandle, [IntPtr]$DialogHandle)
    $owner = [AppWindowRunNative]::GetOwnerWindow($DialogHandle)
    $foreground = [AppWindowRunNative]::GetForegroundWindow()
    $isOwned = ($owner.ToInt64() -eq $AppHandle.ToInt64())
    $isForeground = ($foreground.ToInt64() -eq $DialogHandle.ToInt64())
    return [pscustomobject]@{
        IsOwned = $isOwned
        IsForeground = $isForeground
        InFront = ($isOwned -or $isForeground)
    }
}

function Close-LingeringFolderDialog {
    param([IntPtr]$DialogHandle)
    if ($DialogHandle -eq [IntPtr]::Zero) { return }
    if (-not [AppWindowRunNative]::IsWindow($DialogHandle)) { return }
    try {
        [void][AppWindowRunNative]::PostCloseWindow($DialogHandle)
        [void](Wait-WindowClosed -Handle $DialogHandle -TimeoutSeconds $UiDialogCleanupSeconds)
    } catch {
        # App cleanup ends the process tree if the dialog refuses close.
    }
}

function Wait-DialogAcceptClosed {
    param([IntPtr]$DialogHandle, [string]$StepLabel)
    $timer = [System.Diagnostics.Stopwatch]::StartNew()
    $retried = $false
    while ($timer.Elapsed.TotalSeconds -lt $UiDialogCloseTimeoutSeconds) {
        if (-not [AppWindowRunNative]::IsWindow($DialogHandle)) { return $null }
        if (-not $retried -and $timer.Elapsed.TotalSeconds -ge $UiDialogRetryInvokeSeconds) {
            $retryButton = [AppWindowRunNative]::FindChildControl($DialogHandle, 'Button', $UiDialogAcceptCtrlId)
            if ($retryButton -ne [IntPtr]::Zero) {
                [void](Send-NativeControlClick -WindowHandle $DialogHandle -ControlHandle $retryButton)
            }
            $retried = $true
        }
        Start-Sleep -Milliseconds $UiPollMilliseconds
    }
    return "${StepLabel}: folder dialog did not close within $UiDialogCloseTimeoutSeconds seconds."
}

function Set-FolderDialogPathAndAccept {
    param([IntPtr]$DialogHandle, [string]$TargetFolder, [string]$StepLabel)
    $edit = Wait-DialogFolderEditControl -DialogHandle $DialogHandle -TimeoutSeconds $UiDialogElementTimeoutSeconds
    if ($edit -eq [IntPtr]::Zero) {
        Add-SummaryLine "- $StepLabel dialog controls: $([AppWindowRunNative]::DescribeChildControls($DialogHandle))"
        return "${StepLabel}: folder edit box $UiDialogEditCtrlId did not appear."
    }
    [void](Send-NativeControlClick -WindowHandle $DialogHandle -ControlHandle $edit)
    if (-not [AppWindowRunNative]::SetControlText($edit, $TargetFolder)) {
        return "${StepLabel}: could not set folder path in edit box $UiDialogEditCtrlId."
    }
    $actualEdit = [AppWindowRunNative]::GetControlText($edit)
    if ($actualEdit -ne $TargetFolder) {
        return "${StepLabel}: folder edit box text was '$actualEdit', expected '$TargetFolder'."
    }
    $accept = Wait-DialogChildControl -DialogHandle $DialogHandle -ClassName 'Button' -ControlId $UiDialogAcceptCtrlId -TimeoutSeconds $UiDialogElementTimeoutSeconds
    if ($accept -eq [IntPtr]::Zero) {
        Add-SummaryLine "- $StepLabel dialog controls: $([AppWindowRunNative]::DescribeChildControls($DialogHandle))"
        return "${StepLabel}: Select Folder button $UiDialogAcceptCtrlId did not appear."
    }
    if (-not (Send-NativeControlClick -WindowHandle $DialogHandle -ControlHandle $accept)) {
        return "${StepLabel}: could not click Select Folder button $UiDialogAcceptCtrlId."
    }
    return Wait-DialogAcceptClosed -DialogHandle $DialogHandle -StepLabel $StepLabel
}

function Cancel-FolderDialog {
    param([IntPtr]$DialogHandle, [string]$StepLabel)
    $cancel = Wait-DialogChildControl -DialogHandle $DialogHandle -ClassName 'Button' -ControlId $UiDialogCancelCtrlId -TimeoutSeconds $UiDialogElementTimeoutSeconds
    if ($cancel -eq [IntPtr]::Zero) {
        Add-SummaryLine "- $StepLabel dialog controls: $([AppWindowRunNative]::DescribeChildControls($DialogHandle))"
        return "${StepLabel}: Cancel button $UiDialogCancelCtrlId did not appear."
    }
    if (-not (Send-NativeControlClick -WindowHandle $DialogHandle -ControlHandle $cancel)) {
        return "${StepLabel}: could not click Cancel button $UiDialogCancelCtrlId."
    }
    if (-not (Wait-WindowClosed -Handle $DialogHandle -TimeoutSeconds $UiDialogCloseTimeoutSeconds)) {
        return "${StepLabel}: folder dialog did not close after Cancel within $UiDialogCloseTimeoutSeconds seconds."
    }
    return $null
}

function Normalize-WindowsFolderPath {
    param([string]$Path)
    return [System.IO.Path]::GetFullPath($Path).TrimEnd('\', '/')
}
