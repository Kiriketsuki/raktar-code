$WorkPanelPictureRelativePath = 'target\debug\examples\work_panel_picture.exe'
$WorkPanelPictures = @(
    @{ Tag = 'work-panel-light'; Palette = 'light'; Mode = 'docked'; WindowName = 'work-panel.png' },
    @{ Tag = 'work-panel-dark'; Palette = 'dark'; Mode = 'docked'; WindowName = 'work-panel-dark.png' },
    @{ Tag = 'work-panel-overlay'; Palette = 'light'; Mode = 'overlay'; WindowName = 'work-panel-overlay.png' },
    @{ Tag = 'work-panel-eight'; Palette = 'light'; Mode = 'docked'; Eight = 'eight'; WindowName = 'work-panel-eight.png' }
)

function Invoke-WorkPanelPicture {
    param($Picture, [string]$ArtifactRoot)
    $exe = Join-Path $RepoRoot $WorkPanelPictureRelativePath
    if (-not (Test-Path -LiteralPath $exe)) {
        Add-Failure "Work panel picture ($($Picture.Tag)): the example program is missing at $exe."
        return
    }
    $localAppData = Join-Path $RunRoot "work-panel\$($Picture.Tag)\localappdata"
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $arguments = @($Picture.Palette, $Picture.Mode)
    if ($Picture.ContainsKey('Eight')) {
        $arguments += $Picture.Eight
    }
    $run = Start-AppRun -Tag $Picture.Tag -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments $arguments
    if (-not $run.Visible) {
        Add-SummaryLine "- Work panel picture ($($Picture.Tag)): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Work panel picture $($Picture.Tag)"
        $output = Complete-AppOutput -Run $run
        Add-OutputToSummary $output.Combined
        Add-Failure "Work panel picture ($($Picture.Tag)): no visible window with title '$ExpectedTitle' within $WindowWaitSeconds seconds."
        return
    }
    Add-SummaryLine "- Work panel picture ($($Picture.Tag)): visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "screen-$($Picture.WindowName)" -WindowName $Picture.WindowName
        $path = Join-Path $ArtifactRoot $Picture.WindowName
        if (Test-Path -LiteralPath $path) {
            Add-SummaryLine "- Work panel picture ($($Picture.Tag)): saved $($Picture.WindowName)."
        } else {
            Add-Failure "Work panel picture ($($Picture.Tag)): the picture file $($Picture.WindowName) is missing."
        }
    } catch {
        Add-Failure "Work panel picture ($($Picture.Tag)): the picture failed: $($_.Exception.Message)"
    }
    [void](Invoke-CloseAndReport -Run $run -Label "Work panel picture $($Picture.Tag)")
}

function Invoke-WorkPanelPictures {
    param([string]$ArtifactRoot)
    Add-SummaryLine ''
    Add-SummaryLine '## Work panel pictures'
    Add-SummaryLine ''
    foreach ($picture in $WorkPanelPictures) {
        Invoke-WorkPanelPicture -Picture $picture -ArtifactRoot $ArtifactRoot
    }
}
