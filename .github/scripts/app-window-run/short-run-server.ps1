$ServerQueryWaitSeconds = 10.0
$ServerQueryStopMilliseconds = 15000
$ServerQueryLineWaitMilliseconds = 5000
$ServerQueryReadyLines = 120
$ServerQueryBufferBytes = 65536
$ServerQueryWindowSeconds = 43200
$ServerQuerySecretBytes = 32
$ServerQueryCloseSeconds = 2

function Receive-SocketTextMessage {
    param($Socket, $Token)
    $buffer = [byte[]]::new($ServerQueryBufferBytes)
    $stream = [System.IO.MemoryStream]::new()
    try {
        do {
            $segment = [ArraySegment[byte]]::new($buffer)
            $result = $Socket.ReceiveAsync($segment, $Token).GetAwaiter().GetResult()
            if ($result.MessageType -eq [System.Net.WebSockets.WebSocketMessageType]::Close) {
                throw 'server socket closed before sending a snapshot.'
            }
            if ($result.Count -gt 0) {
                $stream.Write($buffer, 0, $result.Count)
            }
        } while (-not $result.EndOfMessage)
        return [System.Text.Encoding]::UTF8.GetString($stream.ToArray())
    } finally {
        $stream.Dispose()
    }
}

function Close-QuerySocket {
    param($Socket)
    if ($Socket.State -ne [System.Net.WebSockets.WebSocketState]::Open) { return }
    try {
        $closeCts = [System.Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds($ServerQueryCloseSeconds))
        try {
            $Socket.CloseAsync([System.Net.WebSockets.WebSocketCloseStatus]::NormalClosure, 'done', $closeCts.Token).GetAwaiter().GetResult()
        } finally {
            $closeCts.Dispose()
        }
    } catch {
        # Server shutdown closes the socket if handshake did not complete.
    }
}

function Receive-ServerSnapshot {
    param(
        [int]$Port,
        [string]$Pass,
        [string]$StreamName,
        [string]$SubscribeId,
        [hashtable]$Payload = @{}
    )
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $cts = [System.Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds($ServerQueryWaitSeconds))
    try {
        $uri = [Uri]::new("ws://127.0.0.1:$Port/v1/socket?pass=$Pass")
        $ws.ConnectAsync($uri, $cts.Token).GetAwaiter().GetResult()
        $subscribe = @{
            version = 1
            kind = 'subscribe'
            id = $SubscribeId
            name = $StreamName
            payload = $Payload
        } | ConvertTo-Json -Depth 6 -Compress
        $sendBytes = [System.Text.Encoding]::UTF8.GetBytes($subscribe)
        $sendSegment = [ArraySegment[byte]]::new($sendBytes)
        $ws.SendAsync($sendSegment, [System.Net.WebSockets.WebSocketMessageType]::Text, $true, $cts.Token).GetAwaiter().GetResult()
        while ($ws.State -eq [System.Net.WebSockets.WebSocketState]::Open -and -not $cts.IsCancellationRequested) {
            $text = Receive-SocketTextMessage -Socket $ws -Token $cts.Token
            $message = $text | ConvertFrom-Json
            if ($message.kind -eq 'snapshot' -and $message.name -eq $StreamName) {
                return $message
            }
            if ($message.kind -eq 'error') {
                throw "server returned error on stream ${StreamName}: $($message.payload.message)"
            }
        }
        throw "snapshot for stream $StreamName did not arrive before timeout."
    } catch {
        $safeMsg = Protect-SensitiveText -Text $_.Exception.Message
        throw "server socket failed on stream ${StreamName}: $safeMsg"
    } finally {
        Close-QuerySocket -Socket $ws
        $cts.Dispose()
        $ws.Dispose()
    }
}

function Receive-CatalogSnapshot {
    param([int]$Port, [string]$Pass)
    return Receive-ServerSnapshot -Port $Port -Pass $Pass -StreamName 'catalog' -SubscribeId 'sub-step11' -Payload @{}
}

function Wait-QueryServerReady {
    param($Process)
    for ($index = 0; $index -lt $ServerQueryReadyLines; $index++) {
        $read = $Process.StandardOutput.ReadLineAsync()
        if (-not $read.Wait($ServerQueryLineWaitMilliseconds)) {
            throw 'query server readiness timed out.'
        }
        $line = $read.Result
        if ($null -eq $line) { break }
        if ($line -match '"state"\s*:\s*"ready"') { return }
    }
    throw 'query server gave no readiness report.'
}

function Start-QueryServerProcess {
    param([string]$StateHome, [string]$LocalAppData)
    $port = Get-FreeLoopbackPort
    $secret = Get-RandomHex -ByteCount $ServerQuerySecretBytes
    $window = [uint64]([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() / $ServerQueryWindowSeconds)
    $token = Get-StartupToken -Secret $secret -Window $window
    $launch = @{
        home_path = $StateHome
        bind_host = '127.0.0.1'
        port = $port
        startup_secret = $secret
        startup_token = $token
    } | ConvertTo-Json -Compress
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $ServerProgramPath
    $psi.WorkingDirectory = $RepoRoot
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Environment['LOCALAPPDATA'] = $LocalAppData
    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $psi
    if (-not $process.Start()) { throw 'query server could not start.' }
    try {
        $stderrTask = $process.StandardError.ReadToEndAsync()
        $process.StandardInput.WriteLine($launch)
        $process.StandardInput.Flush()
        Wait-QueryServerReady -Process $process
        return [pscustomobject]@{ Process = $process; StderrTask = $stderrTask; Port = $port; Token = $token }
    } catch {
        try {
            if (-not $process.HasExited) { $process.Kill() }
        } catch {
            # Ignore kill failure when the server already exited.
        }
        throw
    }
}

function Open-QuerySessionPass {
    param([int]$Port, [string]$StartupToken)
    $startEnvelope = @{
        version = 1
        kind = 'command'
        id = 'session-start-query'
        name = 'session-start'
        payload = @{ startup_token = $StartupToken }
    } | ConvertTo-Json -Depth 6 -Compress
    $startReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/session/start" `
        -Method Post -ContentType 'application/json' -Body $startEnvelope -NoProxy
    if ($startReply.StatusCode -ne 200) {
        throw "query session start failed with status $($startReply.StatusCode)."
    }
    $sessionToken = ($startReply.Content | ConvertFrom-Json).payload.session_token
    if (-not $sessionToken) {
        throw 'query session start returned no session token.'
    }
    $passReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/session/pass" `
        -Method Post -NoProxy -Headers @{ Authorization = "Bearer $sessionToken" }
    if ($passReply.StatusCode -ne 200) {
        throw "query session pass failed with status $($passReply.StatusCode)."
    }
    $pass = ($passReply.Content | ConvertFrom-Json).payload.pass
    if (-not $pass) {
        throw 'query session pass returned no pass.'
    }
    return [pscustomobject]@{ SessionToken = $sessionToken; Pass = $pass }
}

function Request-ExtraQueryPass {
    param([int]$Port, [string]$SessionToken)
    $passReply = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/session/pass" `
        -Method Post -NoProxy -Headers @{ Authorization = "Bearer $SessionToken" }
    if ($passReply.StatusCode -ne 200) {
        throw "extra query pass failed with status $($passReply.StatusCode)."
    }
    return ($passReply.Content | ConvertFrom-Json).payload.pass
}

function Stop-QueryServerProcess {
    param($Server)
    $process = $Server.Process
    try {
        if (-not $process.HasExited) {
            $process.StandardInput.WriteLine('{"request":"stop"}')
            $process.StandardInput.Flush()
            $process.StandardInput.Close()
            if (-not $process.WaitForExit($ServerQueryStopMilliseconds)) {
                throw 'query server did not stop in time.'
            }
            if ($process.ExitCode -ne 0) {
                throw "query server ended with exit code $($process.ExitCode)."
            }
        }
    } finally {
        if (-not $process.HasExited) {
            try { $process.Kill() } catch { }
        }
        [void]$Server.StderrTask.Wait(2000)
    }
}

function Read-ServerCatalogSnapshot {
    param([string]$StateHome, [string]$LocalAppData)
    $server = Start-QueryServerProcess -StateHome $StateHome -LocalAppData $LocalAppData
    try {
        $auth = Open-QuerySessionPass -Port $server.Port -StartupToken $server.Token
        $snapshot = Receive-CatalogSnapshot -Port $server.Port -Pass $auth.Pass
        Stop-QueryServerProcess -Server $server
        return $snapshot
    } catch {
        try { Stop-QueryServerProcess -Server $server } catch { }
        throw
    }
}

function Read-ServerStateBundle {
    param([string]$StateHome, [string]$LocalAppData)
    $server = Start-QueryServerProcess -StateHome $StateHome -LocalAppData $LocalAppData
    try {
        $auth = Open-QuerySessionPass -Port $server.Port -StartupToken $server.Token
        $catalog = Receive-ServerSnapshot -Port $server.Port -Pass $auth.Pass -StreamName 'catalog' -SubscribeId 'sub-short-catalog'
        $envPass = Request-ExtraQueryPass -Port $server.Port -SessionToken $auth.SessionToken
        $environment = Receive-ServerSnapshot -Port $server.Port -Pass $envPass -StreamName 'environment' -SubscribeId 'sub-short-env'
        $threads = @{}
        $index = 0
        foreach ($row in @($catalog.payload.threads)) {
            $index++
            $tid = [string]$row.id
            if (-not $tid) { $tid = [string]$row.thread_id }
            if (-not $tid) { continue }
            $tPass = Request-ExtraQueryPass -Port $server.Port -SessionToken $auth.SessionToken
            $threads[$tid] = Receive-ServerSnapshot -Port $server.Port -Pass $tPass `
                -StreamName 'thread' -SubscribeId "sub-short-thread-$index" -Payload @{ thread_id = $tid }
        }
        Stop-QueryServerProcess -Server $server
        return [pscustomobject]@{
            Catalog = $catalog
            Environment = $environment
            Threads = $threads
        }
    } catch {
        try { Stop-QueryServerProcess -Server $server } catch { }
        throw
    }
}
