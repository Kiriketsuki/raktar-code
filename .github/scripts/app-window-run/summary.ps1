function Add-SummaryLine {
    param([string]$Line)
    $script:SummaryLines.Add($Line)
}

function Add-Failure {
    param([string]$Message)
    $script:Failures.Add($Message)
    Write-Host "FAIL: $Message"
}

function Write-RunSummary {
    $text = ($script:SummaryLines -join "`n") + "`n"
    Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $text -Encoding utf8
    Set-Content -Path (Join-Path $ArtifactDir 'summary.md') -Value $text -Encoding utf8 -NoNewline
}

function Format-Seconds {
    param([double]$Seconds)
    return [string]::Format([System.Globalization.CultureInfo]::InvariantCulture, '{0:F2}', $Seconds)
}

function Add-PlacementToSummary {
    param([string]$Heading, $Placement)
    if ($null -eq $Placement) {
        Add-SummaryLine "- ${Heading}: missing or unreadable."
        return
    }
    Add-SummaryLine "- ${Heading}: x=$($Placement.X), y=$($Placement.Y), width=$($Placement.Width), height=$($Placement.Height), maximized=$($Placement.Maximized)."
    Add-SummaryLine '```json'
    Add-SummaryLine $Placement.Raw
    Add-SummaryLine '```'
}
