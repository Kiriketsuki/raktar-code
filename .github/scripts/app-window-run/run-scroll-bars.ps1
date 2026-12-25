$ScrollBarsDataRelativePath = 'crates\raktar-app\examples\timeline_scroll_long.json'
$ScrollBarsTimelineId = 'scroll-bar-timeline-hit'
$ScrollBarsScrollToEndId = 'timeline-scroll-to-end'
$ScrollBarsScrollToEndName = 'Scroll to end'
$ScrollBarsPalettes = @('light', 'dark')
$ScrollBarsDpiBase = 96.0
$ScrollBarsDragSteps = 12
$ScrollBarsDragStepMs = 25
$ScrollBarsMouseDown = 0x0002
$ScrollBarsMouseUp = 0x0004
$ScrollBarsPreClickMs = 100
$ScrollBarsPressSettleMs = 80
$ScrollBarsReleaseSettleMs = 150
$ScrollBarsAfterDragSeconds = 1
$ScrollBarsVerifyTimeoutSeconds = 5.0
$ScrollBarsEdgeInsetLogical = 4.0
$ScrollBarsRightTolerancePx = 20.0
$ScrollBarsThumbGrabOffsetLogical = 12.0
$ScrollBarsFallbackTopLogical = 36.0
$ScrollBarsFallbackBottomMarginLogical = 280.0
$ScrollBarsFallbackMinBottomLogical = 180.0

function Send-LogicalDrag {
    param(
        [IntPtr]$Handle,
        [double]$StartX,
        [double]$StartY,
        [double]$EndX,
        [double]$EndY,
        [int]$Steps = $ScrollBarsDragSteps,
        [int]$StepMilliseconds = $ScrollBarsDragStepMs
    )
    try {
        if (-not (Set-AppForeground -Handle $Handle)) { return $false }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / $ScrollBarsDpiBase
        $startPhysX = [int][Math]::Round($metrics.PhysicalClientX + $StartX * $scale)
        $startPhysY = [int][Math]::Round($metrics.PhysicalClientY + $StartY * $scale)
        $endPhysX = [int][Math]::Round($metrics.PhysicalClientX + $EndX * $scale)
        $endPhysY = [int][Math]::Round($metrics.PhysicalClientY + $EndY * $scale)
        [void][AppWindowRunNative]::SetCursorPos($startPhysX, $startPhysY)
        Start-Sleep -Milliseconds $ScrollBarsPreClickMs
        [AppWindowRunNative]::mouse_event($ScrollBarsMouseDown, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds $ScrollBarsPressSettleMs
        $stepCount = [Math]::Max(1, $Steps)
        for ($step = 1; $step -le $stepCount; $step++) {
            $fraction = $step / [double]$stepCount
            $nextX = [int][Math]::Round($startPhysX + ($endPhysX - $startPhysX) * $fraction)
            $nextY = [int][Math]::Round($startPhysY + ($endPhysY - $startPhysY) * $fraction)
            [void][AppWindowRunNative]::SetCursorPos($nextX, $nextY)
            Start-Sleep -Milliseconds $StepMilliseconds
        }
        [AppWindowRunNative]::mouse_event($ScrollBarsMouseUp, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds $ScrollBarsReleaseSettleMs
        return $true
    } catch {
        return $false
    }
}

function Find-TimelineScrollBarElement {
    param([IntPtr]$Handle)
    $byId = Find-WindowElementById -Handle $Handle -AutomationId $ScrollBarsTimelineId
    if ($null -ne $byId -and (Test-ElementHasValidBounds -Element $byId)) {
        return $byId
    }
    try {
        Initialize-UiAutomationTypes
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($null -eq $root) { return $null }
        $cond = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::ScrollBar
        )
        $found = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)
        $maxRight = [double]::NegativeInfinity
        for ($i = 0; $i -lt $found.Count; $i++) {
            $el = $found.Item($i)
            if (-not (Test-ElementHasValidBounds -Element $el)) { continue }
            $rect = $el.Current.BoundingRectangle
            if ($rect.Right -gt $maxRight) {
                $maxRight = $rect.Right
            }
        }
        if ([double]::IsNegativeInfinity($maxRight)) { return $null }
        # Pick the topmost scroll bar along the right edge to avoid the composer bar.
        $chosen = $null
        $bestTop = [double]::PositiveInfinity
        for ($i = 0; $i -lt $found.Count; $i++) {
            $el = $found.Item($i)
            if (-not (Test-ElementHasValidBounds -Element $el)) { continue }
            $rect = $el.Current.BoundingRectangle
            if ($rect.Right -ge ($maxRight - $ScrollBarsRightTolerancePx) -and $rect.Top -lt $bestTop) {
                $bestTop = $rect.Top
                $chosen = $el
            }
        }
        return $chosen
    } catch {
        return $null
    }
}

function Get-ScrollBarLogicalBounds {
    param([IntPtr]$Handle)
    $metrics = Get-WindowMetrics -Handle $Handle
    $scale = $metrics.Dpi / $ScrollBarsDpiBase
    $bar = Find-TimelineScrollBarElement -Handle $Handle
    if ($null -ne $bar) {
        $rect = $bar.Current.BoundingRectangle
        $x = (($rect.Right - $metrics.PhysicalClientX) / $scale) - $ScrollBarsEdgeInsetLogical
        $top = ($rect.Top - $metrics.PhysicalClientY) / $scale
        $bottom = ($rect.Bottom - $metrics.PhysicalClientY) / $scale
        if ($bottom -gt $top) {
            return [pscustomobject]@{ X = $x; Top = $top; Bottom = $bottom; Source = 'uia' }
        }
    }
    $fallbackBottom = [Math]::Max(
        $ScrollBarsFallbackMinBottomLogical,
        $metrics.LogicalHeight - $ScrollBarsFallbackBottomMarginLogical
    )
    return [pscustomobject]@{
        X = $metrics.LogicalWidth - $ScrollBarsEdgeInsetLogical
        Top = $ScrollBarsFallbackTopLogical
        Bottom = $fallbackBottom
        Source = 'fallback'
    }
}

function Save-ScrollBarShot {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Tag, [string]$Phase, [string]$Palette)
    $windowName = "scroll-bars-$Palette-$Phase.png"
    $screenName = "screen-scroll-bars-$Palette-$Phase.png"
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName $screenName -WindowName $windowName
        $path = Join-Path $ArtifactRoot $windowName
        if (Test-Path -LiteralPath $path) {
            Add-SummaryLine "- Scroll bars ($Tag): saved $windowName."
        } else {
            Add-Failure "Scroll bars ($Tag): the picture file $windowName is missing."
        }
    } catch {
        Add-Failure "Scroll bars ($Tag): the $Phase picture failed: $($_.Exception.Message)"
    }
}

function Find-ScrollToEndControl {
    param([IntPtr]$Handle)
    return Wait-WindowCondition -TimeoutSeconds $ScrollBarsVerifyTimeoutSeconds -Condition {
        $byId = Find-WindowElementById -Handle $Handle -AutomationId $ScrollBarsScrollToEndId
        if ($null -ne $byId) { return $byId }
        return Find-WindowElementByName -Handle $Handle -Name $ScrollBarsScrollToEndName -ControlTypeName 'Button'
    }
}

function Invoke-ScrollBarsPaletteRun {
    param([string]$Palette, [string]$ArtifactRoot)
    $tag = "scroll-bars-$Palette"
    $exe = Join-Path $RepoRoot $TimelinePictureRelativePath
    $data = Join-Path $RepoRoot $ScrollBarsDataRelativePath
    if (-not (Test-Path -LiteralPath $exe)) {
        Add-Failure "Scroll bars ($tag): the example program is missing at $exe."
        return
    }
    if (-not (Test-Path -LiteralPath $data)) {
        Add-Failure "Scroll bars ($tag): the data file is missing at $data."
        return
    }
    $localAppData = Join-Path $RunRoot "$tag\localappdata"
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $picture = Get-Content -LiteralPath $data -Raw | ConvertFrom-Json
    $windowTitle = "$($picture.project.title) / $($picture.thread.title)"
    $run = Start-AppRun -Tag $tag -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, $Palette) -WindowTitle $windowTitle
    if (-not $run.Visible) {
        Add-SummaryLine "- Scroll bars ($tag): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Scroll bars $tag"
        $output = Complete-AppOutput -Run $run
        Add-OutputToSummary $output.Combined
        Add-Failure "Scroll bars ($tag): no visible window with title '$windowTitle' within $WindowWaitSeconds seconds."
        return
    }
    Add-SummaryLine "- Scroll bars ($tag): visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    Save-ScrollBarShot -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Tag $tag -Phase 'bottom' -Palette $Palette
    $bar = Get-ScrollBarLogicalBounds -Handle $run.Handle
    $startY = $bar.Bottom - $ScrollBarsThumbGrabOffsetLogical
    $midY = ($bar.Top + $bar.Bottom) / 2.0
    $xText = [Math]::Round($bar.X, 1)
    $startText = [Math]::Round($startY, 1)
    $midText = [Math]::Round($midY, 1)
    Add-SummaryLine "- Scroll bars ($tag): dragging ($($bar.Source)) x=$xText from y=$startText to y=$midText."
    $dragged = Send-LogicalDrag -Handle $run.Handle -StartX $bar.X -StartY $startY -EndX $bar.X -EndY $midY
    if (-not $dragged) {
        Add-Failure "Scroll bars ($tag): could not send the mouse drag."
    }
    Start-Sleep -Seconds $ScrollBarsAfterDragSeconds
    $control = Find-ScrollToEndControl -Handle $run.Handle
    if ($null -eq $control) {
        Add-Failure "Scroll bars ($tag): dragging the timeline scroll bar did not show '$ScrollBarsScrollToEndName'."
    } else {
        Add-SummaryLine "- Scroll bars ($tag): '$ScrollBarsScrollToEndName' appeared after the drag."
    }
    Save-ScrollBarShot -Handle $run.Handle -ArtifactRoot $ArtifactRoot -Tag $tag -Phase 'middle' -Palette $Palette
    [void](Invoke-CloseAndReport -Run $run -Label "Scroll bars $tag")
}

function Invoke-ScrollBarsPicturesRun {
    param([string]$ArtifactRoot)
    Add-SummaryLine ''
    Add-SummaryLine '## Scroll bars pictures'
    Add-SummaryLine ''
    foreach ($palette in $ScrollBarsPalettes) {
        Invoke-ScrollBarsPaletteRun -Palette $palette -ArtifactRoot $ArtifactRoot
    }
}
