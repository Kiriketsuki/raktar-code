function Test-WithinTolerance {
    param([int]$Actual, [int]$Expected, [int]$Tolerance)
    return [Math]::Abs($Actual - $Expected) -le $Tolerance
}

function Write-PlacementFile {
    param([string]$Path, [hashtable]$Values)
    $folder = Split-Path -Parent $Path
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $record = [ordered]@{
        x = [int]$Values.X
        y = [int]$Values.Y
        width = [int]$Values.Width
        height = [int]$Values.Height
        maximized = [bool]$Values.Maximized
    }
    $json = ($record | ConvertTo-Json) + "`n"
    Set-Content -LiteralPath $Path -Value $json -Encoding utf8 -NoNewline
}

function Write-DarkPreferences {
    param([string]$StateHome)
    New-Item -ItemType Directory -Force -Path $StateHome | Out-Null
    $path = Join-Path $StateHome 'device-preferences.json'
    Set-Content -LiteralPath $path -Value $DarkPreferencesJson -Encoding utf8 -NoNewline
    return $path
}

function Read-Placement {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $null
    }
    try {
        $raw = Get-Content -LiteralPath $Path -Raw -Encoding utf8
        $value = $raw | ConvertFrom-Json
        foreach ($name in @('x', 'y', 'width', 'height', 'maximized')) {
            if ($null -eq $value.PSObject.Properties[$name]) {
                throw "The placement file has no field $name."
            }
        }
        return [pscustomobject]@{
            Raw = $raw.Trim()
            X = [int]$value.x
            Y = [int]$value.y
            Width = [int]$value.width
            Height = [int]$value.height
            Maximized = [bool]$value.maximized
        }
    } catch {
        Write-Host "Could not read the placement file: $($_.Exception.Message)"
        return $null
    }
}

function Save-RunPlacement {
    param([string]$PlacementPath, [string]$ArtifactRoot, [string]$ArtifactName, [string]$Heading)
    if (-not (Test-Path -LiteralPath $PlacementPath)) {
        Add-Failure "${Heading}: the placement file is missing at $PlacementPath."
        Add-SummaryLine "- ${Heading}: missing."
        return $null
    }
    Copy-Item -LiteralPath $PlacementPath -Destination (Join-Path $ArtifactRoot $ArtifactName) -Force
    $placement = Read-Placement -Path $PlacementPath
    if ($null -eq $placement) {
        Add-Failure "${Heading}: the placement file could not be parsed."
    }
    Add-PlacementToSummary $Heading $placement
    return $placement
}
