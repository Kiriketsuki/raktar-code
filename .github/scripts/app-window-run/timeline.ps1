$TimelinePictureRelativePath = 'target\debug\examples\timeline_picture.exe'
$TimelinePictureDataRelativePath = 'crates\raktar-app\examples\timeline_approval_light.json'
$TimelinePictureDarkDataRelativePath = 'crates\raktar-app\examples\timeline_approval_dark.json'

function Invoke-PictureRun {
    param(
        [string]$Palette,
        [string]$Tag,
        [string]$WindowName,
        [string]$ArtifactRoot
    )
    $exe = Join-Path $RepoRoot $TimelinePictureRelativePath
    $dataRelative = if ($Palette -eq 'dark') { $TimelinePictureDarkDataRelativePath } else { $TimelinePictureDataRelativePath }
    $data = Join-Path $RepoRoot $dataRelative
    if (-not (Test-Path -LiteralPath $exe)) {
        Add-Failure "Timeline picture ($Palette): the example program is missing at $exe."
        return
    }
    if (-not (Test-Path -LiteralPath $data)) {
        Add-Failure "Timeline picture ($Palette): the data file is missing at $data."
        return
    }
    $localAppData = Join-Path $RunRoot "timeline-$Palette\localappdata"
    New-Item -ItemType Directory -Force -Path $localAppData | Out-Null
    $picture = Get-Content -LiteralPath $data -Raw | ConvertFrom-Json
    $windowTitle = "$($picture.project.title) / $($picture.thread.title)"
    $run = Start-AppRun -Tag $Tag -LocalAppData $localAppData -ExtraEnv @{} -WaitSeconds $WindowWaitSeconds -RepoRootPath $RepoRoot -LogPath $LogDir -ExecutablePath $exe -Arguments @($data, $Palette) -WindowTitle $windowTitle
    if (-not $run.Visible) {
        Add-SummaryLine "- Timeline picture ($Palette): no visible window within $WindowWaitSeconds seconds."
        Stop-AppRun -Run $run -Reason "Timeline picture $Palette"
        $output = Complete-AppOutput -Run $run
        Add-OutputToSummary $output.Combined
        Add-Failure "Timeline picture ($Palette): no visible window with title '$windowTitle' within $WindowWaitSeconds seconds."
        return
    }
    Add-SummaryLine "- Timeline picture ($Palette): visible window at $(Format-Seconds $run.TimeToWindowSeconds) seconds."
    Start-Sleep -Seconds $SettleSeconds
    try {
        Save-Screenshots -WindowHandle $run.Handle -OutputDir $ArtifactRoot -ScreenName "timeline-screen-$Palette.png" -WindowName $WindowName
        $path = Join-Path $ArtifactRoot $WindowName
        if (Test-Path -LiteralPath $path) {
            Add-SummaryLine "- Timeline picture ($Palette): saved $WindowName."
        } else {
            Add-Failure "Timeline picture ($Palette): the picture file $WindowName is missing."
        }
    } catch {
        Add-Failure "Timeline picture ($Palette): the picture failed: $($_.Exception.Message)"
    }
    [void](Invoke-CloseAndReport -Run $run -Label "Timeline picture $Palette")
}

function Invoke-TimelinePictures {
    param([string]$ArtifactRoot)
    Add-SummaryLine ''
    Add-SummaryLine '## Timeline pictures'
    Add-SummaryLine ''
    Invoke-PictureRun -Palette 'light' -Tag 'timeline-light' -WindowName 'timeline.png' -ArtifactRoot $ArtifactRoot
    Invoke-PictureRun -Palette 'dark' -Tag 'timeline-dark' -WindowName 'timeline-dark.png' -ArtifactRoot $ArtifactRoot
}
