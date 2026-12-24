function Read-StreamTaskText {
    param($Task, [string]$StreamLabel, [ref]$ErrorText)
    if ($null -eq $Task) {
        return ''
    }
    try {
        if ($Task.Wait($KillWaitMilliseconds)) {
            return [string]$Task.Result
        }
        $ErrorText.Value += "Could not read the app $StreamLabel in $KillWaitMilliseconds ms.`n"
    } catch {
        $ErrorText.Value += "Could not read the app ${StreamLabel}: $(Protect-SensitiveText -Text $_.Exception.Message)`n"
    }
    return ''
}

function Complete-AppOutput {
    param($Run)
    $Run.LogsWritten = $true
    $errNotes = ''
    $stdout = Read-StreamTaskText -Task $Run.StdoutTask -StreamLabel 'stdout' -ErrorText ([ref]$errNotes)
    $stderr = Read-StreamTaskText -Task $Run.StderrTask -StreamLabel 'stderr' -ErrorText ([ref]$errNotes)
    $stderr = $stderr + $errNotes
    Set-Content -Path $Run.StdoutPath -Value $stdout -Encoding utf8 -NoNewline
    Set-Content -Path $Run.StderrPath -Value $stderr -Encoding utf8 -NoNewline
    $parts = [System.Collections.Generic.List[string]]::new()
    if ($stdout.Trim().Length -gt 0) {
        $parts.Add('stdout:')
        $parts.Add($stdout.TrimEnd())
    }
    if ($stderr.Trim().Length -gt 0) {
        $parts.Add('stderr:')
        $parts.Add($stderr.TrimEnd())
    }
    return [pscustomobject]@{ Combined = ($parts -join "`n") }
}

function Add-OutputToSummary {
    param([string]$Output)
    $text = $Output
    if ($null -eq $text -or $text.Trim().Length -eq 0) {
        $text = '(no app output)'
    }
    $safe = Protect-SensitiveText -Text $text
    Add-SummaryLine '```text'
    Add-SummaryLine $safe.TrimEnd()
    Add-SummaryLine '```'
}

function Protect-FileFromSecrets {
    param($FileInfo)
    $text = Get-Content -LiteralPath $FileInfo.FullName -Raw -Encoding utf8
    if ($null -eq $text) {
        return 0
    }
    $hexCount = ([regex]::Matches($text, $SecretPattern)).Count
    $passCount = ([regex]::Matches($text, $PassQueryPattern)).Count
    $bearerCount = ([regex]::Matches($text, $BearerTokenPattern)).Count
    $total = $hexCount + $passCount + $bearerCount
    if ($total -gt 0) {
        $redacted = Protect-SensitiveText -Text $text
        Set-Content -LiteralPath $FileInfo.FullName -Value $redacted -Encoding utf8 -NoNewline
        Add-Failure "Secret scan: $($FileInfo.Name) held $total secret value. The value was redacted."
        Write-Host "SECRET SCAN: $($FileInfo.Name) held $total secret value. The value was redacted."
    }
    return $total
}

function Protect-LogsFromSecrets {
    $files = [System.Collections.Generic.List[object]]::new()
    foreach ($logFile in @(Get-ChildItem -Path $LogDir -Filter '*.log' -File -ErrorAction SilentlyContinue)) {
        $files.Add($logFile)
    }
    $summaryPath = Join-Path $ArtifactDir 'summary.md'
    if (Test-Path -LiteralPath $summaryPath) {
        $files.Add((Get-Item -LiteralPath $summaryPath))
    }
    $found = 0
    foreach ($file in $files) {
        $found += Protect-FileFromSecrets -FileInfo $file
    }
    return [pscustomobject]@{ LogCount = $files.Count; Found = $found }
}
