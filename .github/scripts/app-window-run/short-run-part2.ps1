$ShortRunPart2BaseDpi = 96.0
$ShortRunPart2TopBarMaxLogicalY = 45.0
$ShortRunPart2SidebarWidthLogicalPx = 256.0
$ShortRunPart2SameRowToleranceLogicalPx = 30.0
$ShortRunPart2AnswerStreamTimeoutSeconds = 30.0
$ShortRunPart2ModeWaitTimeoutSeconds = 15.0
$ShortRunPart2ControlTimeoutSeconds = 15.0
$ShortRunPart2MenuTimeoutSeconds = 10.0
$ShortRunPart2ApprovalCardTimeoutSeconds = 20.0
$ShortRunPart2SidebarMarkTimeoutSeconds = 10.0
$ShortRunPart2ApprovalGoneTimeoutSeconds = 15.0
$ShortRunPart2ApprovalReplyTimeoutSeconds = 20.0
$ShortRunPart2ControlButton = 'Button'
$ShortRunPart2ControlEdit = 'Edit'
$ShortRunPart2ControlText = 'Text'
$ShortRunPart2ControlListItem = 'ListItem'
$ShortRunPart2ControlTable = 'Table'
$ShortRunPart2ComposerSendId = 'composer-send'
$ShortRunPart2ComposerChooserId = 'composer-chooser'
$ShortRunPart2ChooserModeControlId = 'chooser-mode-control'
$ShortRunPart2PermissionModeListId = 'permission-mode-list'
$ShortRunPart2PermissionModeRowZeroId = 'permission-mode-row-0'
$ShortRunPart2ComposerModeId = 'composer-mode'
$ShortRunPart2MessageLabel = 'Message'
$ShortRunPart2StopRunLabel = 'Stop the run'
$ShortRunPart2AskFirstText = 'Ask first'
$ShortRunPart2AskWord = 'ask'
$ShortRunPart2AskCommandText = 'echo hello'
$ShortRunPart2ApprovalHeading = 'Command approval request'
$ShortRunPart2ApproveLabel = 'Approve command request'
$ShortRunPart2DeclineLabel = 'Decline command request'
$ShortRunPart2PendingApprovalText = 'Pending approval'
$ShortRunPart2ApprovedReplyText = 'You said yes.'
$ShortRunPart2AnswerSummaryLine = 'This answer shows bold, slanted, and struck words with inline code.'
$ShortRunPart2TickedBoxText = 'Ticked box'
$ShortRunPart2OpenBoxText = 'Open box'
$ShortRunPart2TableTokens = @('Step', 'Result', 'One', 'Ready', 'Two', 'Done')
$ShortRunPart2CodeLanguageName = 'rust'
$ShortRunPart2CodeHeaderText = 'fn main()'
$ShortRunPart2CodeCallText = 'println!("hello");'
$ShortRunPart2RawBoldMarker = '**'
$ShortRunPart2RawPipeMarker = '|'
$ShortRunPart2CjkCodePoints = @(0x4E2D, 0x6587, 0x6D4B, 0x8BD5)
$ShortRunPart2EmojiCodePoint = 0x1F600
$ShortRunPart2CjkText = (-join ($ShortRunPart2CjkCodePoints | ForEach-Object { [char]$_ }))
$ShortRunPart2EmojiText = [char]::ConvertFromUtf32($ShortRunPart2EmojiCodePoint)
$ShortRunPart2Step16Expected = 'You see bold and slanted words, a list with ticked boxes, a table and a block of coloured code. One line has Chinese signs and an emoji, with no empty box. No sign such as ** or | stands in the text.'
$ShortRunPart2Step21Expected = 'The name of this mode now stands beside the button.'
$ShortRunPart2Step22Expected = 'A card shows the command echo hello, a button to approve and a button to decline. The thread has a mark in the sidebar.'
$ShortRunPart2Step23Expected = 'The card goes away. The agent writes that you said yes.'

function Test-ShortRunPart2WindowAlive {
    param($Context)
    if ($null -eq $Context.Run) { return $false }
    if (Test-ProcessEnded -Process $Context.Run.Process) { return $false }
    return [AppWindowRunNative]::IsWindow($Context.Run.Handle)
}

function Complete-ShortRunPart2Step {
    param(
        $Context,
        [int]$StepNumber,
        [string]$ExpectedLine,
        $Issues,
        [string]$PassNote = '',
        [string]$PassStatus = 'passed'
    )
    if ($Issues.Count -eq 0) {
        Add-ShortRunStepResult -Context $Context -StepNumber $StepNumber `
            -ExpectedLine $ExpectedLine -Status $PassStatus -Note $PassNote
        return
    }
    $note = ($Issues -join ' | ')
    if ($null -ne $Context.Run -and $Context.Run.Handle -ne [IntPtr]::Zero) {
        $dump = Get-WindowTreeDump -Handle $Context.Run.Handle
        if ($dump) { $note = "$note | tree: $dump" }
    }
    Add-ShortRunStepResult -Context $Context -StepNumber $StepNumber `
        -ExpectedLine $ExpectedLine -Status 'failed' -Note $note
}

function Get-ShortRunElementNames {
    param($Elements)
    $names = [System.Collections.Generic.List[string]]::new()
    foreach ($el in $Elements) {
        try {
            $names.Add([string]$el.Current.Name)
        } catch {
            # Ignore transient elements while reading names.
        }
    }
    return $names.ToArray()
}

function Test-ShortRunAnyNameContains {
    param([string[]]$Names, [string]$Token)
    foreach ($name in $Names) {
        if ($name.Contains($Token)) { return $true }
    }
    return $false
}

function Get-ShortRunTimelineTextNames {
    param([IntPtr]$Handle)
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / $ShortRunPart2BaseDpi
    $topBarBottom = $metrics.PhysicalClientY + ($ShortRunPart2TopBarMaxLogicalY * $scale)
    $sidebarRight = $metrics.PhysicalClientX + ($ShortRunPart2SidebarWidthLogicalPx * $scale)
    $composer = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2MessageLabel `
        -ControlTypeName $ShortRunPart2ControlEdit
    $maxBottom = $metrics.Bottom
    if ($null -ne $composer) {
        $composerBounds = Get-ElementBounds -Element $composer
        if ($null -ne $composerBounds) { $maxBottom = $composerBounds.Top }
    }
    $elements = Get-WindowElements -Handle $Handle -ControlTypeName $ShortRunPart2ControlText
    $names = [System.Collections.Generic.List[string]]::new()
    foreach ($el in $elements) {
        try {
            $bounds = Get-ElementBounds -Element $el
            if ($null -eq $bounds) { continue }
            $inBand = ($bounds.Top -gt $topBarBottom -and $bounds.Bottom -le $maxBottom)
            if ($inBand -and $bounds.Left -ge $sidebarRight) {
                $names.Add([string]$el.Current.Name)
            }
        } catch {
            # Ignore transient elements while scanning the timeline.
        }
    }
    return $names.ToArray()
}

function Wait-ShortRunStep16Ready {
    param([IntPtr]$Handle)
    return Wait-WindowCondition -TimeoutSeconds $ShortRunPart2AnswerStreamTimeoutSeconds -Condition {
        $sendBtn = Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart2ComposerSendId
        $stopBtn = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2StopRunLabel `
            -ControlTypeName $ShortRunPart2ControlButton
        if ($null -eq $sendBtn -or $null -ne $stopBtn) { return $null }
        $cjkMatches = @(Find-WindowElementsMatching -Handle $Handle `
            -ControlTypeName $ShortRunPart2ControlText -NameContains $ShortRunPart2CjkText)
        if ($cjkMatches.Count -gt 0) { return $true }
        return $null
    }
}

function Test-ShortRunStep16MarkdownBlocks {
    param([IntPtr]$Handle, [string[]]$TextNames, [string[]]$ListNames, $Issues)
    if (-not (Test-ShortRunAnyNameContains -Names $TextNames -Token $ShortRunPart2AnswerSummaryLine)) {
        $Issues.Add('missing styled answer summary line')
    }
    $boxNames = @($ListNames) + @($TextNames)
    foreach ($boxToken in @($ShortRunPart2TickedBoxText, $ShortRunPart2OpenBoxText)) {
        if (-not (Test-ShortRunAnyNameContains -Names $boxNames -Token $boxToken)) {
            $Issues.Add("missing list item '$boxToken'")
        }
    }
    $tables = @(Get-WindowElements -Handle $Handle -ControlTypeName $ShortRunPart2ControlTable)
    if ($tables.Count -eq 0) {
        $Issues.Add('missing Table element')
    }
    foreach ($token in $ShortRunPart2TableTokens) {
        if (-not (Test-ShortRunAnyNameContains -Names $TextNames -Token $token)) {
            $Issues.Add("missing table text '$token'")
        }
    }
    if ($null -eq (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2CodeLanguageName)) {
        $Issues.Add("missing code language label '$ShortRunPart2CodeLanguageName'")
    }
    foreach ($codeLine in @($ShortRunPart2CodeHeaderText, $ShortRunPart2CodeCallText)) {
        if (-not (Test-ShortRunAnyNameContains -Names $TextNames -Token $codeLine)) {
            $Issues.Add("missing code text '$codeLine'")
        }
    }
}

function Test-ShortRunStep16UnicodeAndRaw {
    param([IntPtr]$Handle, [string[]]$TextNames, $Issues)
    $hasUnicodeLine = $false
    foreach ($name in $TextNames) {
        if ($name.Contains($ShortRunPart2CjkText) -and $name.Contains($ShortRunPart2EmojiText)) {
            $hasUnicodeLine = $true
            break
        }
    }
    if (-not $hasUnicodeLine) {
        $Issues.Add('missing combined CJK and emoji text element')
    }
    $timelineNames = @(Get-ShortRunTimelineTextNames -Handle $Handle)
    if ($timelineNames.Count -eq 0) {
        $Issues.Add('no timeline text elements found for raw markdown check')
        return
    }
    $foundBoldMarker = $false
    $foundPipeMarker = $false
    foreach ($name in $timelineNames) {
        if ($name.Contains($ShortRunPart2RawBoldMarker)) { $foundBoldMarker = $true }
        if ($name.Contains($ShortRunPart2RawPipeMarker)) { $foundPipeMarker = $true }
    }
    if ($foundBoldMarker) { $Issues.Add('timeline text contains raw double star marker') }
    if ($foundPipeMarker) { $Issues.Add('timeline text contains raw pipe marker') }
}

function Invoke-ShortRunStep16 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    if ($true -ne (Wait-ShortRunStep16Ready -Handle $h)) {
        $issues.Add('answer stream did not finish with send button, no stop button, and CJK text')
    }
    $textNames = @(Get-ShortRunElementNames -Elements (Get-WindowElements -Handle $h -ControlTypeName $ShortRunPart2ControlText))
    $listNames = @(Get-ShortRunElementNames -Elements (Get-WindowElements -Handle $h -ControlTypeName $ShortRunPart2ControlListItem))
    Test-ShortRunStep16MarkdownBlocks -Handle $h -TextNames $textNames -ListNames $listNames -Issues $issues
    Test-ShortRunStep16UnicodeAndRaw -Handle $h -TextNames $textNames -Issues $issues
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step16-answer'
    $passNote = "Programmatic text, role, and raw markdown checks passed. Bold, slanted, code colours, and glyphs need an eye ($pic)."
    Complete-ShortRunPart2Step -Context $Context -StepNumber 16 `
        -ExpectedLine $ShortRunPart2Step16Expected -Issues $issues `
        -PassNote $passNote -PassStatus 'picture only'
}

function Test-ShortRunComposerRowAlignment {
    param([IntPtr]$Handle, $ModeNode, $Issues)
    $sendNode = Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart2ComposerSendId
    if ($null -eq $sendNode) {
        $Issues.Add("$ShortRunPart2ComposerSendId not found for row check")
        return
    }
    $modeBounds = Get-ElementBounds -Element $ModeNode
    $sendBounds = Get-ElementBounds -Element $sendNode
    if ($null -eq $modeBounds -or $null -eq $sendBounds) {
        $Issues.Add('could not read bounds for mode and send row check')
        return
    }
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / $ShortRunPart2BaseDpi
    $modeCenterY = ($modeBounds.Top + $modeBounds.Bottom) / 2.0
    $sendCenterY = ($sendBounds.Top + $sendBounds.Bottom) / 2.0
    $tolerance = $ShortRunPart2SameRowToleranceLogicalPx * $scale
    if ([Math]::Abs($modeCenterY - $sendCenterY) -gt $tolerance) {
        $Issues.Add("$ShortRunPart2ComposerModeId center $modeCenterY is not aligned with $ShortRunPart2ComposerSendId center $sendCenterY")
    }
}

function Select-ShortRunAskFirstMode {
    param([IntPtr]$Handle, $Issues)
    $chooser = Wait-ClickableAppNode -Handle $Handle -AutomationId $ShortRunPart2ComposerChooserId `
        -TimeoutSeconds $ShortRunPart2ControlTimeoutSeconds
    if ($null -eq $chooser -or -not (Send-AppElementClick -Handle $Handle -Element $chooser)) {
        $Issues.Add("could not click $ShortRunPart2ComposerChooserId")
        return $false
    }
    $modeControl = Wait-ClickableAppNode -Handle $Handle -AutomationId $ShortRunPart2ChooserModeControlId `
        -TimeoutSeconds $ShortRunPart2MenuTimeoutSeconds
    if ($null -eq $modeControl -or -not (Send-AppElementClick -Handle $Handle -Element $modeControl)) {
        $Issues.Add("could not click $ShortRunPart2ChooserModeControlId")
        return $false
    }
    $modeList = Wait-ClickableAppNode -Handle $Handle -AutomationId $ShortRunPart2PermissionModeListId `
        -TimeoutSeconds $ShortRunPart2MenuTimeoutSeconds
    $rowZero = Wait-ClickableAppNode -Handle $Handle -AutomationId $ShortRunPart2PermissionModeRowZeroId `
        -TimeoutSeconds $ShortRunPart2MenuTimeoutSeconds
    if ($null -eq $modeList) {
        $Issues.Add("$ShortRunPart2PermissionModeListId did not appear")
        return $false
    }
    if ($null -eq $rowZero) {
        $Issues.Add("$ShortRunPart2PermissionModeRowZeroId did not appear")
        return $false
    }
    $rowName = ''
    try { $rowName = [string]$rowZero.Current.Name } catch { $rowName = '' }
    if ($rowName -ne $ShortRunPart2AskFirstText) {
        $Issues.Add("$ShortRunPart2PermissionModeRowZeroId name was '$rowName' instead of '$ShortRunPart2AskFirstText'")
        return $false
    }
    if (-not (Send-AppElementClick -Handle $Handle -Element $rowZero)) {
        $Issues.Add("could not click $ShortRunPart2PermissionModeRowZeroId")
        return $false
    }
    return $true
}

function Invoke-ShortRunStep21 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    if (Select-ShortRunAskFirstMode -Handle $h -Issues $issues) {
        $modeNode = Wait-WindowCondition -TimeoutSeconds $ShortRunPart2ModeWaitTimeoutSeconds -Condition {
            $node = Find-WindowElementById -Handle $h -AutomationId $ShortRunPart2ComposerModeId
            if ($null -ne $node) {
                try {
                    if (([string]$node.Current.Name).Contains($ShortRunPart2AskFirstText)) { return $node }
                } catch {
                    # Retry while the tree updates.
                }
            }
            return $null
        }
        if ($null -eq $modeNode) {
            $issues.Add("$ShortRunPart2ComposerModeId did not show '$ShortRunPart2AskFirstText'")
        } else {
            Test-ShortRunComposerRowAlignment -Handle $h -ModeNode $modeNode -Issues $issues
        }
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step21-ask-first'
    Complete-ShortRunPart2Step -Context $Context -StepNumber 21 `
        -ExpectedLine $ShortRunPart2Step21Expected -Issues $issues `
        -PassNote "Ask first mode shown beside send button ($pic)."
}

function Test-ShortRunApprovalCardPresent {
    param([IntPtr]$Handle, $Issues)
    $cardReady = Wait-WindowCondition -TimeoutSeconds $ShortRunPart2ApprovalCardTimeoutSeconds -Condition {
        $heading = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2ApprovalHeading
        $approve = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2ApproveLabel `
            -ControlTypeName $ShortRunPart2ControlButton
        $decline = Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2DeclineLabel `
            -ControlTypeName $ShortRunPart2ControlButton
        $cmdMatches = @(Find-WindowElementsMatching -Handle $Handle -NameContains $ShortRunPart2AskCommandText)
        if ($null -ne $heading -and $null -ne $approve -and $null -ne $decline -and $cmdMatches.Count -gt 0) {
            return $true
        }
        return $null
    }
    if ($true -ne $cardReady) {
        if ($null -eq (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2ApprovalHeading)) {
            $Issues.Add("missing '$ShortRunPart2ApprovalHeading'")
        }
        if ($null -eq (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2ApproveLabel -ControlTypeName $ShortRunPart2ControlButton)) {
            $Issues.Add("missing button '$ShortRunPart2ApproveLabel'")
        }
        if ($null -eq (Find-WindowElementByName -Handle $Handle -Name $ShortRunPart2DeclineLabel -ControlTypeName $ShortRunPart2ControlButton)) {
            $Issues.Add("missing button '$ShortRunPart2DeclineLabel'")
        }
        $cmdAfter = @(Find-WindowElementsMatching -Handle $Handle -NameContains $ShortRunPart2AskCommandText)
        if ($cmdAfter.Count -eq 0) {
            $Issues.Add("missing element containing '$ShortRunPart2AskCommandText'")
        }
    }
    $sidebarMark = Wait-WindowCondition -TimeoutSeconds $ShortRunPart2SidebarMarkTimeoutSeconds -Condition {
        $marks = @(Find-WindowElementsMatching -Handle $Handle `
            -ControlTypeName $ShortRunPart2ControlButton -NameContains $ShortRunPart2PendingApprovalText)
        if ($marks.Count -gt 0) { return $true }
        return $null
    }
    if ($true -ne $sidebarMark) {
        $Issues.Add("missing sidebar button containing '$ShortRunPart2PendingApprovalText'")
    }
}

function Invoke-ShortRunStep22 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $msgField = Wait-WindowElementByName -Handle $h -Name $ShortRunPart2MessageLabel `
        -ControlTypeName $ShortRunPart2ControlEdit -TimeoutSeconds $ShortRunPart2ControlTimeoutSeconds
    if ($null -eq $msgField) {
        $issues.Add("field '$ShortRunPart2MessageLabel' not found")
    } elseif (-not (Set-AppFieldText -Handle $h -Element $msgField -Text $ShortRunPart2AskWord -PressEnter)) {
        $issues.Add("could not send '$ShortRunPart2AskWord'")
    } else {
        Test-ShortRunApprovalCardPresent -Handle $h -Issues $issues
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step22-approval-card'
    Complete-ShortRunPart2Step -Context $Context -StepNumber 22 `
        -ExpectedLine $ShortRunPart2Step22Expected -Issues $issues `
        -PassNote "Approval card and sidebar pending mark present ($pic)."
}

function Wait-ShortRunStep23Reply {
    param([IntPtr]$Handle, $Issues)
    $approveGone = Wait-WindowElementGoneByName -Handle $Handle -Name $ShortRunPart2ApproveLabel `
        -ControlTypeName $ShortRunPart2ControlButton -TimeoutSeconds $ShortRunPart2ApprovalGoneTimeoutSeconds
    if (-not $approveGone) {
        $Issues.Add("button '$ShortRunPart2ApproveLabel' did not go away")
    }
    $headingGone = Wait-WindowElementGoneByName -Handle $Handle -Name $ShortRunPart2ApprovalHeading `
        -TimeoutSeconds $ShortRunPart2ApprovalGoneTimeoutSeconds
    if (-not $headingGone) {
        $Issues.Add("'$ShortRunPart2ApprovalHeading' did not go away")
    }
    $replyReady = Wait-WindowCondition -TimeoutSeconds $ShortRunPart2ApprovalReplyTimeoutSeconds -Condition {
        $sendBtn = Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart2ComposerSendId
        $replyMatches = @(Find-WindowElementsMatching -Handle $Handle `
            -ControlTypeName $ShortRunPart2ControlText -NameContains $ShortRunPart2ApprovedReplyText)
        if ($null -ne $sendBtn -and $replyMatches.Count -gt 0) { return $true }
        return $null
    }
    if ($true -ne $replyReady) {
        if ($null -eq (Find-WindowElementById -Handle $Handle -AutomationId $ShortRunPart2ComposerSendId)) {
            $Issues.Add("$ShortRunPart2ComposerSendId did not return")
        }
        $replyAfter = @(Find-WindowElementsMatching -Handle $Handle `
            -ControlTypeName $ShortRunPart2ControlText -NameContains $ShortRunPart2ApprovedReplyText)
        if ($replyAfter.Count -eq 0) {
            $Issues.Add("missing text containing '$ShortRunPart2ApprovedReplyText'")
        }
    }
}

function Invoke-ShortRunStep23 {
    param($Context)
    $h = $Context.Run.Handle
    $issues = [System.Collections.Generic.List[string]]::new()
    $approveBtn = Wait-WindowElementByName -Handle $h -Name $ShortRunPart2ApproveLabel `
        -ControlTypeName $ShortRunPart2ControlButton -TimeoutSeconds $ShortRunPart2ControlTimeoutSeconds
    if ($null -eq $approveBtn -or -not (Send-AppElementClick -Handle $h -Element $approveBtn)) {
        $issues.Add("could not click button '$ShortRunPart2ApproveLabel'")
    } else {
        Wait-ShortRunStep23Reply -Handle $h -Issues $issues
    }
    $pic = Save-ShortRunPicture -Handle $h -Context $Context -Stem 'step23-approved'
    Complete-ShortRunPart2Step -Context $Context -StepNumber 23 `
        -ExpectedLine $ShortRunPart2Step23Expected -Issues $issues `
        -PassNote "Approval card closed and reply confirmed ($pic)."
}

function Invoke-ShortRunPart2 {
    param($Context)
    if (-not (Test-ShortRunPart2WindowAlive -Context $Context)) { return $false }
    Invoke-ShortRunStep16 -Context $Context
    if (-not (Test-ShortRunPart2WindowAlive -Context $Context)) { return $false }
    Invoke-ShortRunStep21 -Context $Context
    if (-not (Test-ShortRunPart2WindowAlive -Context $Context)) { return $false }
    Invoke-ShortRunStep22 -Context $Context
    if (-not (Test-ShortRunPart2WindowAlive -Context $Context)) { return $false }
    Invoke-ShortRunStep23 -Context $Context
    return (Test-ShortRunPart2WindowAlive -Context $Context)
}
