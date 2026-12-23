function Complete-AppOutput {
    param($Run)
    $Run.LogsWritten = $true
    $stdout = ''
    $stderr = ''
    try {
        if ($Run.StdoutTask.Wait($KillWaitMilliseconds)) {
            $stdout = [string]$Run.StdoutTask.Result
        } else {
            $stderr += "Could not read the app stdout in $KillWaitMilliseconds ms.`n"
        }
    } catch {
        $stderr += "Could not read the app stdout: $($_.Exception.Message)`n"
    }
    try {
        if ($Run.StderrTask.Wait($KillWaitMilliseconds)) {
            $stderr = [string]$Run.StderrTask.Result + $stderr
        } else {
            $stderr += "Could not read the app stderr in $KillWaitMilliseconds ms.`n"
        }
    } catch {
        $stderr += "Could not read the app stderr: $($_.Exception.Message)`n"
    }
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
    $safe = $text -replace $SecretPattern, '<redacted-64-hex>'
    Add-SummaryLine '```text'
    Add-SummaryLine $safe.TrimEnd()
    Add-SummaryLine '```'
}

function Protect-LogsFromSecrets {
    $files = @(Get-ChildItem -Path $LogDir -Filter '*.log' -File -ErrorAction SilentlyContinue)
    $found = 0
    foreach ($file in $files) {
        $text = Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8
        if ($null -eq $text) {
            continue
        }
        $count = ([regex]::Matches($text, $SecretPattern)).Count
        if ($count -gt 0) {
            $found += $count
            $redacted = [regex]::Replace($text, $SecretPattern, '<redacted-64-hex>')
            Set-Content -LiteralPath $file.FullName -Value $redacted -Encoding utf8 -NoNewline
            Add-Failure "Secret scan: $($file.Name) held $count 64 hex character value. The value was redacted."
            Write-Host "SECRET SCAN: $($file.Name) held $count 64 hex character value. The value was redacted."
        }
    }
    return [pscustomobject]@{ LogCount = $files.Count; Found = $found }
}
