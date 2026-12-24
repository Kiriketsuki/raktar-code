$PassQueryPattern = '(?i)([?&]pass=)[^&\s''"\)\]]+'
$BearerTokenPattern = '(?i)(Bearer\s+)[^\s''"\)\]]+'

function Protect-SensitiveText {
    param([string]$Text)
    if ($null -eq $Text -or $Text.Length -eq 0) {
        return ''
    }
    $safe = [regex]::Replace($Text, $SecretPattern, '<redacted-64-hex>')
    $safe = [regex]::Replace($safe, $PassQueryPattern, '$1<redacted-pass>')
    $safe = [regex]::Replace($safe, $BearerTokenPattern, '$1<redacted-token>')
    return $safe
}

function Add-SummaryLine {
    param([string]$Line)
    $script:SummaryLines.Add((Protect-SensitiveText -Text $Line))
}

function Add-Failure {
    param([string]$Message)
    $safe = Protect-SensitiveText -Text $Message
    $script:Failures.Add($safe)
    Write-Host "FAIL: $safe"
}

function Write-SummaryArtifactFile {
    $text = ($script:SummaryLines -join "`n") + "`n"
    $summaryPath = Join-Path $ArtifactDir 'summary.md'
    Set-Content -Path $summaryPath -Value $text -Encoding utf8 -NoNewline
    return $summaryPath
}

function Write-RunSummary {
    $summaryPath = Write-SummaryArtifactFile
    $text = Get-Content -LiteralPath $summaryPath -Raw -Encoding utf8
    if ($env:GITHUB_STEP_SUMMARY) {
        Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $text -Encoding utf8 -NoNewline
    }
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
