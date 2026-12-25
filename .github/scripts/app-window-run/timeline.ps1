$TimelinePictureRelativePath = 'target\debug\examples\timeline_picture.exe'
$TimelinePictureDataRelativePath = 'crates\raktar-app\examples\timeline_picture.json'
$TimelineLabelFailedText = 'Failed'
$TimelineLabelEmptyNoteText = 'The agent sent no text.'
$TimelineLabelTimeoutSeconds = 5.0
$TimelineDarkDataRelativePath = 'crates\raktar-app\examples\timeline_picture_dark.json'
$TimelineApprovalLightDataRelativePath = 'crates\raktar-app\examples\timeline_approval_light.json'
$TimelineApprovalDarkDataRelativePath = 'crates\raktar-app\examples\timeline_approval_dark.json'
$TimelineStopLightDataRelativePath = 'crates\raktar-app\examples\timeline_stop_light.json'
$TimelineStopDarkDataRelativePath = 'crates\raktar-app\examples\timeline_stop_dark.json'
$TimelineToolsLightDataRelativePath = 'crates\raktar-app\examples\timeline_tools_light.json'
$TimelineToolsDarkDataRelativePath = 'crates\raktar-app\examples\timeline_tools_dark.json'
$TimelineDeclinedDataRelativePath = 'crates\raktar-app\examples\timeline_declined.json'
$TimelineFoldsLightDataRelativePath = 'crates\raktar-app\examples\timeline_folds_light.json'
$TimelineFoldsDarkDataRelativePath = 'crates\raktar-app\examples\timeline_folds_dark.json'
$TimelineSplitFoldsLightDataRelativePath = 'crates\raktar-app\examples\timeline_split_folds_light.json'
$TimelineCutWorkClosedDataRelativePath = 'crates\raktar-app\examples\timeline_cut_work_closed.json'
$TimelineCutWorkOpenDataRelativePath = 'crates\raktar-app\examples\timeline_cut_work_open.json'
$TimelineFailedRunLightDataRelativePath = 'crates\raktar-app\examples\timeline_failed_run_light.json'
$TimelineLinksLightDataRelativePath = 'crates\raktar-app\examples\timeline_links_light.json'
$TimelineQueueListDataRelativePath = 'crates\raktar-app\examples\timeline_queue_list.json'
$TimelineQueueEditDataRelativePath = 'crates\raktar-app\examples\timeline_queue_edit.json'
$TimelineQueueNoticeDataRelativePath = 'crates\raktar-app\examples\timeline_queue_notice.json'
$TimelineHistoryLightDataRelativePath = 'crates\raktar-app\examples\timeline_history_light.json'
$TimelineNoteLightDataRelativePath = 'crates\raktar-app\examples\timeline_note_light.json'
$FirstSendWaitingDataRelativePath = 'crates\raktar-app\examples\first_send_waiting.json'

function Invoke-PictureRun {
    param(
        [string]$Palette,
        [string]$Tag,
        [string]$WindowName,
        [string]$ScreenName,
        [string]$DataRelativePath,
        [string]$ArtifactRoot,
        [int]$WaitSeconds = 0
    )
    $exe = Join-Path $RepoRoot $TimelinePictureRelativePath
    $data = Join-Path $RepoRoot $DataRelativePath
    if (-not (Test-Path -LiteralPath $exe)) {
        Add-Failure "Timeline picture ($Tag): the example program is missing at $exe."
        return
    }
    if (-not (Test-Path -LiteralPath $data)) {
        Add-Failure "Timeline picture ($Tag): the data file is missing at $data."
        return
    }
    $localAppData = Join-Path $RunRoot "timeline-$Tag\localappdata"
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $picture = Get-Content -LiteralPath $data -Raw | ConvertFrom-Json
    $hasDraft = $null -ne $picture.PSObject.Properties['draft'] -and $null -ne $picture.draft
    $windowTitle = if ($hasDraft) { 'Raktar Code' } else { "$($picture.project.title) / $($picture.thread.title)" }
    $run = Start-AppRun -Tag $Tag -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, $Palette) -WindowTitle $windowTitle
    if (-not $run.Visible) {
        Add-SummaryLine "- Timeline picture ($Tag): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Timeline picture $Tag"
        $output = Complete-AppOutput -Run $run
        Add-OutputToSummary $output.Combined
        Add-Failure "Timeline picture ($Tag): no visible window with title '$windowTitle' within $WindowWaitSeconds seconds."
        return
    }
    Add-SummaryLine "- Timeline picture ($Tag): visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    $wait = if ($WaitSeconds -gt 0) { $WaitSeconds } else { $SettleSeconds }
    Start-Sleep -Seconds $wait
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName $ScreenName -WindowName $WindowName
        $path = Join-Path $ArtifactRoot $WindowName
        if (Test-Path -LiteralPath $path) {
            Add-SummaryLine "- Timeline picture ($Tag): saved $WindowName."
        } else {
            Add-Failure "Timeline picture ($Tag): the picture file $WindowName is missing."
        }
    } catch {
        Add-Failure "Timeline picture ($Tag): the picture failed: $($_.Exception.Message)"
    }
    if ($Tag -eq 'timeline-light') {
        Test-TimelinePictureLabelNames -Handle $run.Handle -Label 'Timeline light labels'
        Invoke-TimelineSelectionPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Tag $Tag -FirstText 'The next section is still arriving.' -SecondText 'The build stopped on a missing input.' -WindowName 'timeline-selection-two-messages.png' -ScreenName 'screen-timeline-selection-two-messages.png'
    }
    if ($Tag -eq 'timeline-dark') {
        Invoke-TimelineSelectionPicture -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Tag $Tag -FirstText 'Show me the release steps for the harbor build.' -SecondText 'Run the checks before you tag the release. Keep the log file with the build.' -WindowName 'timeline-selection-two-messages-dark.png' -ScreenName 'screen-timeline-selection-two-messages-dark.png'
    }
    if ($Tag -eq 'timeline-approval-light') {
        Test-RealWindowTabFocus -Handle $run.Handle -ProcessId $run.Process.Id -Label 'thread-approval-card' -PressCount 20 -MinDistinct 3 -RequiredPatterns @('Approve', 'Decline') -ArtifactRoot $ArtifactRoot -WindowImageName 'timeline-approval-tab-focus.png' -ScreenImageName 'screen-timeline-approval-tab-focus.png'
    }
    if ($Tag -eq 'timeline-links-light') {
        Invoke-TimelineLinksPictures -Handle $run.Handle -ProcessId $run.Process.Id -ArtifactRoot $ArtifactRoot
    }
    [void](Invoke-CloseAndReport -Run $run -Label "Timeline picture $Tag")
}

function Invoke-TimelineLinksPictures {
    param([IntPtr]$Handle, [int]$ProcessId, [string]$ArtifactRoot)
    Initialize-UiAutomationApi
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 250
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -ne $root) {
            [void]$root.Current.Name
        }
        Start-Sleep -Milliseconds 350
    } catch {
        Add-Failure "Timeline links pictures: could not attach UI Automation: $($_.Exception.Message)"
        return
    }
    $steps = @(
        @{ Key = 'hint'; Pattern = '*safe.example.com*'; Activate = $false; Window = 'timeline-links-hint.png'; Screen = 'screen-timeline-links-hint.png'; Note = 'saved timeline-links-hint.png with web link focused and real address hint.' },
        @{ Key = 'preview'; Pattern = '*main.rs:12*'; Activate = $true; Window = 'timeline-links-preview.png'; Screen = 'screen-timeline-links-preview.png'; Note = 'saved timeline-links-preview.png after activating path reference src/main.rs:12.' },
        @{ Key = 'clamp'; Pattern = '*main.rs:999*'; Activate = $true; Window = 'timeline-links-clamp.png'; Screen = 'screen-timeline-links-clamp.png'; Note = 'saved timeline-links-clamp.png after activating path reference src/main.rs:999 past end.' },
        @{ Key = 'empty'; Pattern = '*empty.txt*'; Activate = $true; Window = 'timeline-links-empty.png'; Screen = 'screen-timeline-links-empty.png'; Note = 'saved timeline-links-empty.png after activating empty file src/empty.txt.' },
        @{ Key = 'missing'; Pattern = '*missing.rs*'; Activate = $true; Window = 'timeline-links-missing.png'; Screen = 'screen-timeline-links-missing.png'; Note = 'saved timeline-links-missing.png after activating missing file src/missing.rs.' },
        @{ Key = 'folder'; Pattern = '*subdir*'; Activate = $true; Window = 'timeline-links-folder.png'; Screen = 'screen-timeline-links-folder.png'; Note = 'saved timeline-links-folder.png after activating folder ./subdir.' }
    )
    $stageIndex = 0
    $seen = New-Object 'System.Collections.Generic.List[string]'
    for ($step = 1; $step -le 180; $step++) {
        if ($stageIndex -ge $steps.Count) {
            break
        }
        if (-not (Send-Keys -Handle $Handle -Keys '{TAB}')) {
            Add-Failure "Timeline links pictures: step $step did not send Tab."
            break
        }
        Start-Sleep -Milliseconds 140
        $focused = Get-RealFocusedElement -ProcessId $ProcessId
        if ($null -eq $focused) {
            continue
        }
        $seen.Add("$($focused.Role): $($focused.Name)")
        $isLink = ($focused.Role -like '*Hyperlink*') -or ($focused.Role -like '*Link*')
        if (-not $isLink) {
            continue
        }
        $target = $steps[$stageIndex]
        if ($focused.Name -like $target.Pattern) {
            if ($target.Activate) {
                Start-Sleep -Milliseconds 180
                if (-not (Send-Keys -Handle $Handle -Keys '{ENTER}')) {
                    Add-Failure "Timeline links pictures: could not press Enter for $($target.Key)."
                    break
                }
                Start-Sleep -Milliseconds 900
            } else {
                Start-Sleep -Milliseconds 300
            }
            Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName $target.Screen -WindowName $target.Window
            Add-SummaryLine "- Timeline picture (timeline-links-light): $($target.Note)"
            $stageIndex++
        }
    }
    $joined = if ($seen.Count -gt 0) { ($seen | Select-Object -Unique) -join ', ' } else { 'none' }
    for ($missingIdx = $stageIndex; $missingIdx -lt $steps.Count; $missingIdx++) {
        $missed = $steps[$missingIdx]
        Add-Failure "Timeline links pictures: did not capture $($missed.Window) for $($missed.Pattern) (saw: $joined)."
    }
}

function Invoke-TimelineSelectionPicture {
    param(
        [IntPtr]$Handle,
        [string]$ArtifactRoot,
        [string]$Tag,
        [string]$FirstText,
        [string]$SecondText,
        [string]$WindowName,
        [string]$ScreenName
    )
    Initialize-UiAutomationApi
    Initialize-HintsWindowUia -Handle $Handle
    $first = Wait-WindowElementByName -Handle $Handle -Name $FirstText -ControlTypeName 'Text' -TimeoutSeconds $TimelineLabelTimeoutSeconds
    $second = Wait-WindowElementByName -Handle $Handle -Name $SecondText -ControlTypeName 'Text' -TimeoutSeconds $TimelineLabelTimeoutSeconds
    if ($null -eq $first -or $null -eq $second) {
        Add-Failure "Timeline selection picture ($Tag): target message elements were not found."
        return
    }
    $r1 = $first.Current.BoundingRectangle
    $r2 = $second.Current.BoundingRectangle
    if ($r1.IsEmpty -or $r2.IsEmpty -or $r1.Width -le 0 -or $r2.Width -le 0) {
        Add-Failure "Timeline selection picture ($Tag): target bounds were empty."
        return
    }
    $startX = [int][Math]::Round($r1.Left + 4)
    $startY = [int][Math]::Round($r1.Top + ($r1.Height / 2.0))
    $endX = [int][Math]::Round($r2.Right - 4)
    $endY = [int][Math]::Round($r2.Top + ($r2.Height / 2.0))
    $dragged = Send-ScreenDrag -Handle $Handle -StartX $startX -StartY $startY -EndX $endX -EndY $endY
    if (-not $dragged) {
        Add-Failure "Timeline selection picture ($Tag): the runner did not send the drag."
        return
    }
    Start-Sleep -Milliseconds 300
    Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName $ScreenName -WindowName $WindowName
    Add-SummaryLine "- Timeline picture ($Tag): saved $WindowName."
}

function Test-TimelinePictureLabelNames {
    param([IntPtr]$Handle, [string]$Label)
    Initialize-UiAutomationApi
    Initialize-HintsWindowUia -Handle $Handle
    $missing = [System.Collections.Generic.List[string]]::new()
    foreach ($expected in @($TimelineLabelFailedText, $TimelineLabelEmptyNoteText)) {
        $found = Wait-WindowElementByName -Handle $Handle -Name $expected -ControlTypeName 'Text' -TimeoutSeconds $TimelineLabelTimeoutSeconds
        if ($null -eq $found) {
            $missing.Add($expected)
        }
    }
    if ($missing.Count -eq 0) {
        Add-SummaryLine "- ${Label}: read '$TimelineLabelFailedText' and '$TimelineLabelEmptyNoteText' from the real window."
        return
    }
    $dump = Get-WindowTreeDump -Handle $Handle
    Add-Failure "${Label}: missing real-window label names: $($missing -join ', ') | tree: $dump"
}

function Invoke-TimelineLabelCheckRun {
    if ($script:PackageProgramsDir) {
        Add-SummaryLine '- Timeline label check: skipped in package mode.'
        return
    }
    $exe = Join-Path $RepoRoot $TimelinePictureRelativePath
    $data = Join-Path $RepoRoot $TimelinePictureDataRelativePath
    if (-not (Test-Path -LiteralPath $exe) -or -not (Test-Path -LiteralPath $data)) {
        Add-Failure "Timeline label check: missing example program or data file ($exe)."
        return
    }
    $localAppData = Join-Path $RunRoot 'timeline-label-check\localappdata'
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $picture = Get-Content -LiteralPath $data -Raw | ConvertFrom-Json
    $windowTitle = "$($picture.project.title) / $($picture.thread.title)"
    $run = Start-AppRun -Tag 'timeline-label-check' -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, 'light') -WindowTitle $windowTitle
    if (-not $run.Visible) {
        Stop-AppRun -Run $run -Reason 'Timeline label check'
        Add-Failure "Timeline label check: no visible window with title '$windowTitle' within $WindowWaitSeconds seconds."
        return
    }
    Start-Sleep -Seconds $SettleSeconds
    try {
        Test-TimelinePictureLabelNames -Handle $run.Handle -Label 'Short run timeline labels'
    } finally {
        [void](Invoke-CloseAndReport -Run $run -Label 'Timeline label check')
    }
}

function Invoke-TimelinePictures {
    param([string]$ArtifactRoot)
    Add-SummaryLine ''
    Add-SummaryLine '## Timeline pictures'
    Add-SummaryLine ''
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-light' -WindowName 'composer-ten-lines-light.png' -ScreenName 'timeline-screen-light.png' -DataRelativePath $TimelinePictureDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-dark' -WindowName 'thread-answer-banner-dark.png' -ScreenName 'timeline-screen-dark.png' -DataRelativePath $TimelineDarkDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-approval-light' -WindowName 'timeline-approval.png' -ScreenName 'timeline-approval-screen-light.png' -DataRelativePath $TimelineApprovalLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-approval-dark' -WindowName 'timeline-approval-dark.png' -ScreenName 'timeline-approval-screen-dark.png' -DataRelativePath $TimelineApprovalDarkDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'stop-line-light' -WindowName 'stop-line-light.png' -ScreenName 'stop-line-screen-light.png' -DataRelativePath $TimelineStopLightDataRelativePath -ArtifactRoot $ArtifactRoot -WaitSeconds 12
    Invoke-PictureRun -Palette 'dark' -Tag 'stop-composer-dark' -WindowName 'stop-composer-dark.png' -ScreenName 'stop-composer-screen-dark.png' -DataRelativePath $TimelineStopDarkDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-tools-light' -WindowName 'timeline-tools-light.png' -ScreenName 'timeline-tools-screen-light.png' -DataRelativePath $TimelineToolsLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-tools-dark' -WindowName 'timeline-tools-dark.png' -ScreenName 'timeline-tools-screen-dark.png' -DataRelativePath $TimelineToolsDarkDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-declined-light' -WindowName 'timeline-declined-light.png' -ScreenName 'timeline-declined-screen-light.png' -DataRelativePath $TimelineDeclinedDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-declined-dark' -WindowName 'timeline-declined-dark.png' -ScreenName 'timeline-declined-screen-dark.png' -DataRelativePath $TimelineDeclinedDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-folds-light' -WindowName 'timeline-folds-light.png' -ScreenName 'timeline-folds-screen-light.png' -DataRelativePath $TimelineFoldsLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-folds-dark' -WindowName 'timeline-folds-dark.png' -ScreenName 'timeline-folds-screen-dark.png' -DataRelativePath $TimelineFoldsDarkDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-split-folds-light' -WindowName 'timeline-split-folds-light.png' -ScreenName 'timeline-split-folds-screen-light.png' -DataRelativePath $TimelineSplitFoldsLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-cut-work-closed-light' -WindowName 'timeline-cut-work-closed-light.png' -ScreenName 'timeline-cut-work-closed-screen-light.png' -DataRelativePath $TimelineCutWorkClosedDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-cut-work-closed-dark' -WindowName 'timeline-cut-work-closed-dark.png' -ScreenName 'timeline-cut-work-closed-screen-dark.png' -DataRelativePath $TimelineCutWorkClosedDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-cut-work-open-light' -WindowName 'timeline-cut-work-open-light.png' -ScreenName 'timeline-cut-work-open-screen-light.png' -DataRelativePath $TimelineCutWorkOpenDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-cut-work-open-dark' -WindowName 'timeline-cut-work-open-dark.png' -ScreenName 'timeline-cut-work-open-screen-dark.png' -DataRelativePath $TimelineCutWorkOpenDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'failed-run-light' -WindowName 'failed-run-notice-light.png' -ScreenName 'failed-run-notice-screen-light.png' -DataRelativePath $TimelineFailedRunLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-links-light' -WindowName 'timeline-links-light.png' -ScreenName 'timeline-links-screen-light.png' -DataRelativePath $TimelineLinksLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'queue-list-light' -WindowName 'queue-list-light.png' -ScreenName 'queue-list-screen-light.png' -DataRelativePath $TimelineQueueListDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'queue-list-dark' -WindowName 'queue-list-dark.png' -ScreenName 'queue-list-screen-dark.png' -DataRelativePath $TimelineQueueListDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'queue-edit-light' -WindowName 'queue-edit-light.png' -ScreenName 'queue-edit-screen-light.png' -DataRelativePath $TimelineQueueEditDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'queue-edit-dark' -WindowName 'queue-edit-dark.png' -ScreenName 'queue-edit-screen-dark.png' -DataRelativePath $TimelineQueueEditDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'queue-notice-light' -WindowName 'queue-notice-light.png' -ScreenName 'queue-notice-screen-light.png' -DataRelativePath $TimelineQueueNoticeDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'queue-notice-dark' -WindowName 'queue-notice-dark.png' -ScreenName 'queue-notice-screen-dark.png' -DataRelativePath $TimelineQueueNoticeDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-HistoryPictureRun -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-note-light' -WindowName 'timeline-note-light.png' -ScreenName 'timeline-note-screen-light.png' -DataRelativePath $TimelineNoteLightDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'light' -Tag 'first-send-waiting' -WindowName 'first-send-waiting.png' -ScreenName 'first-send-waiting-screen.png' -DataRelativePath $FirstSendWaitingDataRelativePath -ArtifactRoot $ArtifactRoot
    Invoke-HintsAndNoticesPictures -ArtifactRoot $ArtifactRoot
}

function Invoke-HistoryPictureRun {
    param([string]$ArtifactRoot)
    $tag = 'timeline-history-light'
    $exe = Join-Path $RepoRoot $TimelinePictureRelativePath
    $data = Join-Path $RepoRoot $TimelineHistoryLightDataRelativePath
    if (-not (Test-Path -LiteralPath $exe)) {
        Add-Failure "Timeline picture ($tag): the example program is missing at $exe."
        return
    }
    if (-not (Test-Path -LiteralPath $data)) {
        Add-Failure "Timeline picture ($tag): the data file is missing at $data."
        return
    }
    $localAppData = Join-Path $RunRoot "timeline-$tag\localappdata"
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $picture = Get-Content -LiteralPath $data -Raw | ConvertFrom-Json
    $windowTitle = "$($picture.project.title) / $($picture.thread.title)"
    $run = Start-AppRun -Tag $tag -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, 'light') -WindowTitle $windowTitle
    if (-not $run.Visible) {
        Add-SummaryLine "- Timeline picture ($tag): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Timeline picture $tag"
        $output = Complete-AppOutput -Run $run
        Add-OutputToSummary $output.Combined
        Add-Failure "Timeline picture ($tag): no visible window with title '$windowTitle' within $WindowWaitSeconds seconds."
        return
    }
    Add-SummaryLine "- Timeline picture ($tag): visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'timeline-history-before-screen.png' -WindowName 'timeline-history-before.png'
        Add-SummaryLine "- Timeline picture ($tag): saved timeline-history-before.png."
    } catch {
        Add-Failure "Timeline picture ($tag): the before picture failed: $($_.Exception.Message)"
    }
    $clicked = Send-LogicalClick -Handle $run.Handle -LogicalX 628 -LogicalY 99
    if ($clicked) {
        Start-Sleep -Seconds 2
        try {
            Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName 'timeline-history-after-screen.png' -WindowName 'timeline-history-after.png'
            Add-SummaryLine "- Timeline picture ($tag): saved timeline-history-after.png."
        } catch {
            Add-Failure "Timeline picture ($tag): the after picture failed: $($_.Exception.Message)"
        }
    } else {
        Add-SummaryLine "- Timeline picture ($tag): skipped timeline-history-after.png because the runner did not send the click."
    }
    [void](Invoke-CloseAndReport -Run $run -Label "Timeline picture $tag")
}
