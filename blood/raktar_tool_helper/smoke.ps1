param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$limit = [TimeSpan]::FromSeconds(30)
$utf8 = [Text.UTF8Encoding]::new($false, $true)
$secret = [guid]::NewGuid().ToString('N')
$ping = '{"jsonrpc":"2.0","id":7,"method":"ping"}'
$ok = '{"jsonrpc":"2.0","id":7,"result":{}}'
$note = '{"jsonrpc":"2.0","method":"notifications/initialized"}'
$answer = '{"jsonrpc":"2.0","id":"server","result":{"roots":[]}}'
$init = '{"jsonrpc":"2.0","id":7,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}'
$hello = '{"jsonrpc":"2.0","id":7,"result":{"protocolVersion":"2025-06-18"}}'
$discovery = '{"jsonrpc":"2.0","id":8,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"}}}}'
$rejected = '{"jsonrpc":"2.0","id":8,"error":{"code":-32602,"message":"Invalid params"}}'
$changed = '{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}'
$wide = '123456789012345678901234567890'
$maxLine = 16777216

function Start-Bridge([string]$Address, [string]$Credential = $secret) {
    $info = [Diagnostics.ProcessStartInfo]::new($Binary)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardInputEncoding = $utf8
    $info.StandardOutputEncoding = $utf8
    $info.StandardErrorEncoding = $utf8
    [void]$info.Environment.Remove('RAKTAR_TOOL_ENDPOINT_URL')
    [void]$info.Environment.Remove('RAKTAR_TOOL_CREDENTIAL')
    if ($Address) { $info.Environment['RAKTAR_TOOL_ENDPOINT_URL'] = $Address }
    if ($Credential) { $info.Environment['RAKTAR_TOOL_CREDENTIAL'] = $Credential }
    return [Diagnostics.Process]::Start($info)
}

function Close-Bridge($Child) {
    if (!$Child.HasExited) {
        $Child.Kill($true)
        $Child.WaitForExit()
    }
    $Child.Dispose()
}

function Assert-Exit($Child, [int]$Code = 0) {
    if (!$Child.WaitForExit([int]$limit.TotalMilliseconds)) { throw 'The helper did not exit' }
    if ($Child.ExitCode -ne $Code) { throw "Unexpected exit code $($Child.ExitCode)" }
    if ($Child.StandardOutput.ReadToEnd()) { throw 'Unexpected output after the last frame' }
    $errorText = $Child.StandardError.ReadToEnd()
    if ($errorText.Contains($secret)) { throw 'The helper exposed a credential on stderr' }
    if ($Code -eq 0 -and $errorText) { throw 'Unexpected standard error' }
    if ($Code -eq 2 -and (!$errorText.Trim() -or $errorText.Length -gt 200)) {
        throw 'Expected a short startup error'
    }
}

function Send-Bytes($Child, [byte[]]$Data) {
    $task = $Child.StandardInput.BaseStream.WriteAsync($Data, 0, $Data.Length)
    [void]$task.WaitAsync($limit).GetAwaiter().GetResult()
}

function Send-Line($Child, [string]$Text) {
    Send-Bytes $Child $utf8.GetBytes("$Text`n")
}

function Read-Frame($Child, [string]$Expected = '') {
    $line = $Child.StandardOutput.ReadLineAsync().WaitAsync($limit).GetAwaiter().GetResult()
    if (!$line -or $line.Contains($secret)) { throw 'Missing or unsafe output line' }
    if ($Expected -and $line -cne $Expected) { throw 'The helper changed the server request' }
    $frame = $line | ConvertFrom-Json -AsHashtable
    if ($frame.jsonrpc -cne '2.0') { throw 'Expected a JSON-RPC message' }
    return $frame
}

function Assert-ErrorFrame($Child, $Id, [int]$Code, [string]$Reason = '') {
    $reply = Read-Frame $Child
    if (!$reply.Contains('id') -or $reply.error.code -ne $Code) { throw "Expected error $Code" }
    if ($null -eq $Id) {
        if ($null -ne $reply.id) { throw 'Expected a null id' }
    } elseif ([string]$reply.id -cne [string]$Id -or ($Id -is [string]) -ne ($reply.id -is [string])) {
        throw 'The error id changed'
    }
    if (!$reply.error.message -or $reply.error.message -notmatch $Reason) { throw 'Missing failure reason' }
}

function Start-Endpoint {
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    return $listener
}

function Receive-Post($Listener, [string]$Body = '') {
    $connection = $Listener.AcceptTcpClientAsync().WaitAsync($limit).GetAwaiter().GetResult()
    try {
        $connection.ReceiveTimeout = [int]$limit.TotalMilliseconds
        $connection.SendTimeout = [int]$limit.TotalMilliseconds
        $stream = $connection.GetStream()
        $head = [Text.StringBuilder]::new()
        do {
            $byte = $stream.ReadByte()
            if ($byte -lt 0 -or $head.Length -gt 16384) { throw 'Incomplete request head' }
            [void]$head.Append([char]$byte)
        } until ($byte -eq 10 -and $head.ToString().EndsWith("`r`n`r`n"))
        $lines = $head.ToString() -split "`r`n"
        if ($lines[0] -cne 'POST /mcp HTTP/1.1') { throw 'Unexpected method or path' }
        $fields = @{}
        foreach ($line in $lines[1..($lines.Length - 1)]) {
            if (!$line) { continue }
            $name, $value = $line -split ':', 2
            if ($fields.Contains($name)) { throw 'Duplicate request header' }
            $fields[$name] = $value.Trim()
        }
        if ($fields.Authorization -cne "Bearer $secret") { throw 'Invalid authorization' }
        if ($fields.'Content-Type' -cne 'application/json') { throw 'Invalid content type' }
        if ($fields.Accept -cne 'application/json, text/event-stream') { throw 'Invalid Accept header' }
        foreach ($name in 'Origin', 'Forwarded', 'X-Forwarded-For') {
            if ($fields.Contains($name)) { throw 'Unexpected proxy or origin header' }
        }
        $length = [int]$fields.'Content-Length'
        if ($length -lt 1 -or $length -gt $maxLine) { throw 'Invalid request length' }
        $data = [byte[]]::new($length)
        $at = 0
        while ($at -lt $length) {
            $count = $stream.Read($data, $at, $length - $at)
            if ($count -eq 0) { throw 'Incomplete request body' }
            $at += $count
        }
        $text = $utf8.GetString($data)
        if ($Body -and $text -cne $Body) { throw 'The helper changed the request body' }
        return @{ Connection = $connection; Stream = $stream; Fields = $fields; Text = $text }
    } catch {
        $connection.Dispose()
        throw
    }
}

function Send-Wire($Post, [string]$Wire) {
    $bytes = $utf8.GetBytes($Wire)
    $Post.Stream.Write($bytes, 0, $bytes.Length)
}

function Send-Reply($Post, [string]$Body = '', [int]$Status = 200, [string]$Fields = '') {
    try {
        $size = $utf8.GetByteCount($Body)
        $type = if ($Body) { "Content-Type: application/json; charset=utf-8`r`n" } else { '' }
        Send-Wire $Post "HTTP/1.1 $Status Reply`r`n$type$($Fields)Content-Length: $size`r`n`r`n$Body"
    } finally { $Post.Connection.Dispose() }
}

function Send-Chunk($Post, [string]$Text) {
    $size = $utf8.GetByteCount($Text).ToString('x')
    Send-Wire $Post "$size`r`n$Text`r`n"
}

function Invoke-Case([string]$Name, [scriptblock]$Test) {
    $listener = Start-Endpoint
    $child = Start-Bridge "http://127.0.0.1:$($listener.LocalEndpoint.Port)/mcp"
    try {
        & $Test $child $listener
        $child.StandardInput.Close()
        Assert-Exit $child
        if ($listener.Pending()) { throw 'Unexpected extra POST' }
        Write-Host "ok $Name"
    } finally {
        $listener.Stop()
        Close-Bridge $child
    }
}

function Test-Startup {
    $url = 'http://localhost:9100/mcp'
    foreach ($case in @('', ''), @('', $secret), @($url, ''), @('  ', $secret), @($url, " `t "),
        @('bad', $secret), @('https://localhost/mcp', $secret), @('http://10.0.0.1/mcp', $secret),
        @('http://[::]/mcp', $secret), @('http://localhost:0/mcp', $secret),
        @("http://$secret@127.0.0.1/mcp", $secret), @($url, "$secret`r`nOrigin: x")) {
        $child = Start-Bridge $case[0] $case[1]
        try { Assert-Exit $child 2 } finally { Close-Bridge $child }
    }
    foreach ($hostName in 'localhost', '[::1]', '127.0.0.1') {
        $child = Start-Bridge "http://$hostName/mcp"
        try {
            $child.StandardInput.Close()
            Assert-Exit $child
        } finally { Close-Bridge $child }
    }
    Write-Host 'ok private settings and loopback URLs'
}

function Test-Session($Child, $Listener) {
    Send-Line $Child $init
    $first = Receive-Post $Listener $init
    if ($first.Fields.Contains('Mcp-Session-Id')) { throw 'Unexpected initial session' }
    Send-Reply $first $hello 200 "mcP-SEssion-ID: state`r`n"
    if ((Read-Frame $Child).result.protocolVersion -cne '2025-06-18') { throw 'Missing negotiation' }
    Send-Line $Child $note
    $event = Receive-Post $Listener $note
    if ($event.Fields.'Mcp-Session-Id' -cne 'state' -or $event.Fields.'MCP-Protocol-Version' -cne '2025-06-18') {
        throw 'Missing session or version on the notification'
    }
    Send-Reply $event '' 202
    Send-Line $Child $ping
    $next = Receive-Post $Listener $ping
    if ($next.Fields.'Mcp-Session-Id' -cne 'state' -or $next.Fields.'MCP-Protocol-Version' -cne '2025-06-18') {
        throw 'Lost the session or negotiated version'
    }
    $pretty = "{`r`n`"jsonrpc`":`"2.0`",`n`"id`":7,`n`"result`":`"line\n水`"`r`n}"
    Send-Reply $next $pretty
    if ((Read-Frame $Child).result -cne "line`n水") { throw 'Bad one-line JSON reply' }
}

function Test-Stateless($Child, $Listener) {
    $metadata = '"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"}}'
    $discover = '{"jsonrpc":"2.0","id":7,"method":"server/discover","params":{' + $metadata + '}}'
    Send-Line $Child $discover
    $first = Receive-Post $Listener $discover
    if ($first.Fields.'Mcp-Method' -cne 'server/discover' -or $first.Fields.'MCP-Protocol-Version' -cne '2026-07-28') {
        throw 'Missing discovery headers'
    }
    Send-Reply $first $ok 200 "mcp-protocol-version: 2026-07-28`r`nMcP-Session-Id: unused`r`n"
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing discovery reply' }
    foreach ($case in @('tools/call', 'name', 'show_threads'), @('resources/read', 'uri', 'file:///resource')) {
        $method, $key, $target = $case
        $request = "{`"jsonrpc`":`"2.0`",`"id`":7,`"method`":`"$method`",`"params`":{`"$key`":`"$target`"}}"
        Send-Line $Child $request
        $post = Receive-Post $Listener $request
        if ($post.Fields.'MCP-Protocol-Version' -cne '2026-07-28' -or $post.Fields.Contains('Mcp-Session-Id')) {
            throw 'Invalid stateless session'
        }
        if ($post.Fields.'Mcp-Method' -cne $method -or $post.Fields.'Mcp-Name' -cne $target) {
            throw 'Invalid stateless headers'
        }
        Send-Reply $post $ok
        if ((Read-Frame $Child).id -ne 7) { throw 'Missing stateless reply' }
    }
}

function Test-Stream($Child, $Listener) {
    Send-Line $Child $ping
    $sse = Receive-Post $Listener $ping
    try {
        Send-Wire $sse "HTTP/1.1 100 Continue`r`n`r`nHTTP/1.1 200 OK`r`nTransfer-Encoding: chunked`r`n"
        Send-Wire $sse "content-type: Text/Event-Stream; charset=utf-8`r`nMCP-Session-ID: live`r`nMCP-Protocol-Version: 2025-06-18`r`n`r`n"
        Send-Chunk $sse ": heartbeat`r`nid: 1`revent: message`nretry: 20`r`nda"
        Send-Chunk $sse "ta: {`"jsonrpc`":`"2.0`",`r"
        Send-Chunk $sse "`ndata: `"method`":`"notifications/progress`"}`r`n`r"
        if ((Read-Frame $Child).method -cne 'notifications/progress') { throw 'The first event did not arrive' }
        $payload = ('x' * 2MB) + '水'
        $large = 'data: {"jsonrpc":"2.0","method":"notifications/message","params":{"data":"' + $payload + '"}}'
        Send-Chunk $sse "`n$large`r`n`r`n"
        if ((Read-Frame $Child).params.data -cne $payload) { throw 'The helper truncated a large event' }
        Send-Chunk $sse "`ndata: {`"jsonrpc`":`"2.0`",`"id`":`"server`",`"method`":`"roots/list`"}`n`n"
        $ask = Read-Frame $Child
        if ($ask.id -cne 'server' -or $ask.method -cne 'roots/list') { throw 'Missing server request' }
        Send-Line $Child $answer
        $reply = Receive-Post $Listener $answer
        if ($reply.Fields.'Mcp-Session-Id' -cne 'live' -or $reply.Fields.'MCP-Protocol-Version' -cne '2025-06-18') {
            throw 'Lost the session during a stream'
        }
        Send-Reply $reply '' 202
        Send-Chunk $sse "data:$ok`r`r"
        if ((Read-Frame $Child).id -ne 7) { throw 'The result did not arrive before stream close' }
    } finally { $sse.Connection.Dispose() }
}

function Test-StreamEnd($Child, $Listener) {
    Send-Line $Child $ping
    $sse = Receive-Post $Listener $ping
    Send-Wire $sse "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`nConnection: close`r`n`r`ndata: $ok"
    $sse.Connection.Dispose()
    if ((Read-Frame $Child).id -ne 7) { throw 'Lost the final event at EOF' }
    Send-Line $Child $ping
    $broken = Receive-Post $Listener $ping
    Send-Wire $broken "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`n`r`ndata: $note`n`n"
    $broken.Connection.Dispose()
    if ((Read-Frame $Child).method -cne 'notifications/initialized') { throw 'Missing event before EOF' }
    Assert-ErrorFrame $Child 7 -32603 'connection'
}

function Test-Failures($Child, $Listener) {
    foreach ($status in 307, 400, 401, 403, 404, 405, 500, 503) {
        $request = $ping.Replace('7', $wide)
        Send-Line $Child $request
        $post = Receive-Post $Listener $request
        $fields = "Location: http://127.0.0.1:$($Listener.LocalEndpoint.Port)/mcp`r`n"
        Send-Reply $post $secret $status $fields
        Assert-ErrorFrame $Child ([bigint]::Parse($wide)) -32603 "$status"
    }
    foreach ($silent in $note, $answer) {
        Send-Line $Child $silent
        Send-Reply (Receive-Post $Listener $silent) $secret 500
    }
    $textId = $ping.Replace('7', '"text\"id"')
    Send-Line $Child $textId
    $partial = Receive-Post $Listener $textId
    Send-Wire $partial "HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: 50`r`n`r`n{"
    $partial.Connection.Dispose()
    Assert-ErrorFrame $Child 'text"id' -32603 'connection'
    Send-Line $Child $ping
    Send-Reply (Receive-Post $Listener $ping) $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'The next request failed' }
}

function Test-Unreachable {
    $listener = Start-Endpoint
    $port = $listener.LocalEndpoint.Port
    $listener.Stop()
    $child = Start-Bridge "http://127.0.0.1:$port/mcp"
    try {
        Send-Line $child $ping
        Assert-ErrorFrame $child 7 -32603 'connection'
        $restarted = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port)
        $restarted.Start()
        try {
            Send-Line $child $ping
            Send-Reply (Receive-Post $restarted $ping) $ok
            if ((Read-Frame $child).id -ne 7) { throw 'The helper did not recover after connection refusal' }
        } finally { $restarted.Stop() }
        Send-Line $child $note
        Send-Line $child $answer
        $child.StandardInput.Close()
        Assert-Exit $child
        Write-Host 'ok connection refusal and silent failures'
    } finally { Close-Bridge $child }
}

function Test-InvalidInput($Child, $Listener) {
    Send-Bytes $Child $utf8.GetBytes("`r`n`n")
    foreach ($line in ' ', 'not json', 'null', '[]', '{}', '{"jsonrpc":"2.0","id":"\udfff","method":"ping"}') {
        Send-Line $Child $line
        Assert-ErrorFrame $Child $null -32700
    }
    Send-Bytes $Child ([byte[]]@(0xff, 0x0a))
    Assert-ErrorFrame $Child $null -32700
    Send-Line $Child $ping
    Send-Reply (Receive-Post $Listener $ping) $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'Input did not recover' }
}

function Test-LineBound($Child, $Listener) {
    $prefix = '{"jsonrpc":"2.0","id":7,"method":"ping","params":["'
    $tail = '"]}'
    $exact = $prefix + ('x' * ($maxLine - $prefix.Length - $tail.Length)) + $tail
    Send-Bytes $Child $utf8.GetBytes("$exact`r`n")
    $post = Receive-Post $Listener $exact
    if ($post.Text.Length -ne $maxLine) { throw 'The endpoint did not receive 16 MiB' }
    Send-Reply $post $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing reply at the line limit' }
    Send-Bytes $Child $utf8.GetBytes("$exact `n")
    Assert-ErrorFrame $Child $null -32700
    Send-Bytes $Child $utf8.GetBytes("$exact$ping`r`n$ping`n")
    Assert-ErrorFrame $Child $null -32700
    Send-Reply (Receive-Post $Listener $ping) $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'The next frame contained stale input' }
}

function Test-Overlap($Child, $Listener) {
    $count = 6
    $calls = @{}
    try {
        foreach ($id in 1..$count) {
            Send-Line $Child $ping.Replace('7', [string]$id)
            $calls[$id] = Receive-Post $Listener
        }
        $Child.StandardInput.Close()
        $writes = foreach ($id in 1..$count) {
            $data = ([string]$id) * 70000
            $body = "{`"jsonrpc`":`"2.0`",`"id`":$id,`"result`":`"$data`"}"
            $wire = "HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: $($body.Length)`r`n`r`n$body"
            $bytes = $utf8.GetBytes($wire)
            $calls[$id].Stream.WriteAsync($bytes, 0, $bytes.Length)
        }
        $seen = @{}
        foreach ($index in 1..$count) {
            $line = Read-Frame $Child
            if ($seen.Contains($line.id) -or $line.result -cne ([string]$line.id) * 70000) {
                throw 'Concurrent output did not preserve one whole response per line'
            }
            $seen[$line.id] = $true
        }
        foreach ($task in $writes) { [void]$task.WaitAsync($limit).GetAwaiter().GetResult() }
    } finally {
        foreach ($call in $calls.Values) { $call.Connection.Dispose() }
    }
}

function Test-Drain($Child, $Listener) {
    Send-Bytes $Child $utf8.GetBytes($ping)
    $Child.StandardInput.Close()
    $post = Receive-Post $Listener $ping
    if ($Child.WaitForExit(5500)) { throw 'The helper stopped waiting for the endpoint' }
    Send-Reply $post $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'The last request did not finish' }
}

function Test-SessionExpiry($Child, $Listener) {
    Send-Line $Child $init
    Send-Reply (Receive-Post $Listener $init) $hello 200 "Mcp-Session-Id: former`r`n"
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing initial result' }
    Send-Line $Child $ping
    $expired = Receive-Post $Listener $ping
    if ($expired.Fields.'Mcp-Session-Id' -cne 'former') { throw 'Missing initial session' }
    Send-Reply $expired '' 404
    Assert-ErrorFrame $Child 7 -32603 '404'
    Send-Line $Child $ping
    $next = Receive-Post $Listener $ping
    if ($next.Fields.Contains('Mcp-Session-Id')) { throw 'The helper reused an ended session' }
    Send-Reply $next $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing later result' }
}

function Test-LateReplies($Child, $Listener) {
    Send-Line $Child $init
    Send-Reply (Receive-Post $Listener $init) $hello 200 "Mcp-Session-Id: first`r`n"
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing start' }
    $old = $ping.Replace('7', '8')
    Send-Line $Child $old
    $previous = Receive-Post $Listener $old
    $delayed = $ping.Replace('7', '9')
    Send-Line $Child $delayed
    $other = Receive-Post $Listener $delayed
    Send-Line $Child $init
    $fresh = Receive-Post $Listener $init
    if ($fresh.Fields.Contains('Mcp-Session-Id')) { throw 'Initialization used a previous session' }
    Send-Reply $fresh $hello 200 "Mcp-Session-Id: next`r`n"
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing restart' }
    Send-Reply $previous '' 404
    Assert-ErrorFrame $Child 8 -32603 '404'
    Send-Reply $other $ok.Replace('7', '9') 200 "Mcp-Session-Id: first`r`n"
    if ((Read-Frame $Child).id -ne 9) { throw 'Lost the delayed result' }
    Send-Line $Child $ping
    $post = Receive-Post $Listener $ping
    if ($post.Fields.'Mcp-Session-Id' -cne 'next') { throw 'A late reply removed the new session' }
    Send-Reply $post $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing final result' }
}

function Start-ActiveSession($Child, $Listener, [string]$Session = 'active') {
    Send-Line $Child $init
    $post = Receive-Post $Listener $init
    Send-Reply $post $hello 200 "Mcp-Session-Id: $Session`r`nMCP-Protocol-Version: 2025-06-18`r`n"
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing active session' }
}

function Assert-ActiveSession($Child, $Listener, [string]$Session = 'active') {
    Send-Line $Child $ping
    $next = Receive-Post $Listener $ping
    $fields = $next.Fields
    Send-Reply $next $ok
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing session probe' }
    if ($fields.'Mcp-Session-Id' -cne $Session -or $fields.'MCP-Protocol-Version' -cne '2025-06-18' -or
        $fields.Contains('Mcp-Method')) { throw 'A reply replaced the active session or protocol version' }
}

function Test-PingDuringInitialize($Child, $Listener, [int]$Status) {
    Start-ActiveSession $Child $Listener
    $renew = $init.Replace('7', '2')
    Send-Line $Child $renew
    $held = Receive-Post $Listener $renew
    try {
        $probe = $ping.Replace('7', '3')
        Send-Line $Child $probe
        $post = Receive-Post $Listener $probe
        if ($post.Fields.'Mcp-Session-Id' -cne 'active') { throw 'The pending session replaced the current one' }
        if ($Status -eq 404) {
            Send-Reply $post '' 404
            Assert-ErrorFrame $Child 3 -32603 '404'
        } else {
            Send-Reply $post $ok.Replace('7', '3') 200 "MCP-Protocol-Version: 2025-06-18`r`n"
            if ((Read-Frame $Child).id -ne 3) { throw 'Missing ping reply' }
        }
        Send-Reply $held $hello.Replace('7', '2') 200 "Mcp-Session-Id: next`r`n"
        if ((Read-Frame $Child).id -ne 2) { throw 'Missing initialization reply' }
        Assert-ActiveSession $Child $Listener 'next'
    } finally { $held.Connection.Dispose() }
}

function Test-ServerReplyRoute($Child, $Listener, [string]$Mode, [string]$ServerId = '"server"',
    [string]$AnswerId = '"server"', [bool]$Echo = ($Mode -eq 'closed')) {
    Start-ActiveSession $Child $Listener
    $list = $ping.Replace('ping', 'tools/list').Replace('7', '8')
    Send-Line $Child $list
    $post = Receive-Post $Listener $list
    try {
        if ($post.Fields.'Mcp-Session-Id' -cne 'active') { throw 'The stream used the wrong session' }
        Send-Wire $post "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`nTransfer-Encoding: chunked`r`n"
        if ($Echo) {
            Send-Wire $post "Mcp-Session-Id: active`r`nMCP-Protocol-Version: 2025-06-18`r`n"
        }
        if ($Mode -eq 'late') { Send-Wire $post "MCP-Protocol-Version: 2025-06-18`r`n" }
        Send-Wire $post "`r`n"
        $result = $ok.Replace('7', '8')
        if ($Mode -eq 'closed') {
            Send-Chunk $post "data: $result`n`n"
            if ((Read-Frame $Child).id -ne 8) { throw 'Missing stream result' }
        }
        if ($Mode -eq 'late') { Start-ActiveSession $Child $Listener 'next' }
        $request = '{"jsonrpc":"2.0","id":' + $ServerId + ',"method":"roots/list"}'
        Send-Chunk $post "data: $request`n`n"
        if ($Mode -eq 'closed') { Send-Wire $post "0`r`n`r`n" }
        if ((Read-Frame $Child $request).method -cne 'roots/list') { throw 'Missing server request' }
        if ($Mode -eq 'closed' -and $post.Stream.ReadByte() -ne -1) { throw 'The stream did not close' }
        if ($Mode -ne 'late') { Start-ActiveSession $Child $Listener 'next' }
        if ($Mode -eq 'payload') {
            $answer = '{"jsonrpc":"2.0","id":"server","result":{"roots":[],"protocolVersion":"2026-07-28"}}'
        }
        $response = $answer.Replace('"server"', $AnswerId)
        Send-Line $Child $response
        $reply = Receive-Post $Listener $response
        Send-Reply $reply '' 202
        if ($reply.Fields.'Mcp-Session-Id' -cne 'active' -or $reply.Fields.'MCP-Protocol-Version' -cne '2025-06-18') {
            throw 'The reply lost the original stream session or protocol version'
        }
        if ($Mode -ne 'closed') {
            Send-Chunk $post "data: $result`n`n"
            Send-Wire $post "0`r`n`r`n"
            if ((Read-Frame $Child).id -ne 8) { throw 'Missing stream result' }
        }
        Assert-ActiveSession $Child $Listener 'next'
    } finally { $post.Connection.Dispose() }
}

function Test-OrderedRoutes($Child, $Listener, $Requests, $Replies) {
    foreach ($entry in $Requests) {
        $name, $id = $entry
        $request = '{"jsonrpc":"2.0","id":' + $id + ',"method":"roots/list"}'
        Start-ActiveSession $Child $Listener $name
        Send-Line $Child $ping
        $post = Receive-Post $Listener $ping
        Send-Reply $post "[$ok,$request]"
        if ((Read-Frame $Child).id -ne 7) { throw 'Missing result' }
        if ((Read-Frame $Child $request).method -cne 'roots/list') { throw 'Missing server request' }
    }
    Start-ActiveSession $Child $Listener 'third'
    foreach ($entry in $Replies) {
        $name, $id = $entry
        $response = $answer.Replace('"server"', $id)
        Send-Line $Child $response
        $reply = Receive-Post $Listener $response
        Send-Reply $reply '' 202
        if ($reply.Fields.'Mcp-Session-Id' -cne $name -or $reply.Fields.'MCP-Protocol-Version' -cne '2025-06-18') {
            throw 'The reply used the wrong session or version'
        }
    }
    Assert-ActiveSession $Child $Listener 'third'
}

function Test-SameId($Child, $Listener) {
    $requests = @('first', '"server"'), @('second', '"server"')
    $replies = @('first', '"server"'), @('second', '"server"'), @('third', '"server"')
    Test-OrderedRoutes $Child $Listener $requests $replies
}

function Test-ReusedZero($Child, $Listener) {
    $requests = @('first', '-0'), @('second', '0')
    $replies = @('first', '0'), @('second', '0'), @('third', '-0')
    Test-OrderedRoutes $Child $Listener $requests $replies
}

function Test-DistinctIds($Child, $Listener) {
    $requests = @('negative-text', '"-0"'), @('zero-text', '"0"'), @('numeric', '-0'), @('wide', $wide)
    $replies = @('numeric', '0'), @('zero-text', '"\u0030"'), @('negative-text', '"-0"'), @('wide', $wide)
    Test-OrderedRoutes $Child $Listener $requests $replies
}

function Test-LateDiscovery($Child, $Listener) {
    Send-Line $Child $discovery
    $held = Receive-Post $Listener $discovery
    Start-ActiveSession $Child $Listener
    Send-Reply $held $ok.Replace('7', '8') 200 "MCP-Protocol-Version: 2026-07-28`r`n"
    if ((Read-Frame $Child).id -ne 8) { throw 'Lost the delayed discovery result' }
    Assert-ActiveSession $Child $Listener
}

function Test-ActiveDiscovery($Child, $Listener) {
    Start-ActiveSession $Child $Listener
    Send-Line $Child $discovery
    $post = Receive-Post $Listener $discovery
    if ($post.Fields.Contains('Mcp-Session-Id')) { throw 'Discovery used the active session' }
    Send-Reply $post $ok.Replace('7', '8') 200 "MCP-Protocol-Version: 2026-07-28`r`n"
    if ((Read-Frame $Child).id -ne 8) { throw 'Missing discovery result' }
    Assert-ActiveSession $Child $Listener
}

function Test-LateInitialize($Child, $Listener) {
    $earlier = $init.Replace('7', '8')
    Send-Line $Child $earlier
    $held = Receive-Post $Listener $earlier
    Start-ActiveSession $Child $Listener
    Send-Reply $held $hello.Replace('7', '8') 200 "Mcp-Session-Id: obsolete`r`n"
    if ((Read-Frame $Child).id -ne 8) { throw 'Lost the earlier initialization result' }
    Assert-ActiveSession $Child $Listener
}

function Test-RejectedInitialize($Child, $Listener) {
    Start-ActiveSession $Child $Listener
    $invalid = '{"jsonrpc":"2.0","id":8,"method":"initialize","params":{}}'
    foreach ($fields in '', "Mcp-Session-Id: other`r`nMCP-Protocol-Version: 2026-07-28`r`n") {
        Send-Line $Child $invalid
        Send-Reply (Receive-Post $Listener $invalid) $rejected 200 $fields
        Assert-ErrorFrame $Child 8 -32602
        Assert-ActiveSession $Child $Listener
    }
}

function Test-ProvisionalSession($Child, $Listener) {
    Start-ActiveSession $Child $Listener
    $retry = $init.Replace('7', '8')
    Send-Line $Child $retry
    $post = Receive-Post $Listener $retry
    try {
        Send-Wire $post "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`nTransfer-Encoding: chunked`r`n"
        Send-Wire $post "Mcp-Session-Id: pending`r`nMCP-Protocol-Version: 2025-06-18`r`n`r`n"
        Send-Chunk $post "data: {`"jsonrpc`":`"2.0`",`"id`":`"\u0073erver`",`"method`":`"roots/list`"}`n`n"
        if ((Read-Frame $Child).id -cne 'server') { throw 'Missing server call during initialization' }
        Assert-ActiveSession $Child $Listener
        Send-Line $Child $answer
        $reply = Receive-Post $Listener $answer
        if ($reply.Fields.'Mcp-Session-Id' -cne 'pending') { throw 'The response used the wrong stream' }
        Send-Reply $reply '' 202
        Send-Chunk $post "data: $rejected`n`n"
        Send-Wire $post "0`r`n`r`n"
        Assert-ErrorFrame $Child 8 -32602
        Assert-ActiveSession $Child $Listener
    } finally { $post.Connection.Dispose() }
}

function Test-TrailingEvent($Child, $Listener, [string]$Framing) {
    Send-Line $Child $ping
    $Child.StandardInput.Close()
    $post = Receive-Post $Listener $ping
    $body = "data: $ok`n`ndata: $changed`n`n"
    $size = $utf8.GetByteCount($body)
    $head = "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`n"
    $wire = switch ($Framing) {
        'sized' { "Content-Length: $size`r`n`r`n$body" }
        'chunked' { "Transfer-Encoding: chunked`r`n`r`n$($size.ToString('x'))`r`n$body`r`n0`r`n`r`n" }
        'close' { "Connection: close`r`n`r`n$body" }
    }
    try { Send-Wire $post "$head$wire" } finally { $post.Connection.Dispose() }
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing first SSE result' }
    if ((Read-Frame $Child).method -cne 'notifications/tools/list_changed') { throw 'Missing trailing event' }
}

function Test-LaterEvent($Child, $Listener) {
    Send-Line $Child $ping
    $Child.StandardInput.Close()
    $post = Receive-Post $Listener $ping
    try {
        Send-Wire $post "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`nTransfer-Encoding: chunked`r`n`r`n"
        Send-Chunk $post "data: $ok`n`n"
        if ((Read-Frame $Child).id -ne 7) { throw 'Missing initial SSE answer' }
        if ($Child.WaitForExit(150)) { throw 'The helper exited before the stream ended' }
        Send-Chunk $post "data: $changed`r`r"
        if ((Read-Frame $Child).method -cne 'notifications/tools/list_changed') { throw 'Missing later event' }
        Send-Wire $post "0`r`n`r`n"
        if (!$Child.WaitForExit(5000)) { throw 'The helper waited beyond the final chunk' }
    } finally { $post.Connection.Dispose() }
}

function Test-Chunked($Child, $Listener) {
    Send-Line $Child $ping
    $first = Receive-Post $Listener $ping
    Send-Wire $first "HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nTransfer-Encoding: chunked`r`n`r`n"
    Send-Chunk $first "[$note,`r`n"
    Send-Chunk $first "$ok]"
    Send-Wire $first "0`r`nX-Trailer: end`r`n`r`n"
    if ((Read-Frame $Child).method -cne 'notifications/initialized') { throw 'Missing notification in reply' }
    if ((Read-Frame $Child).id -ne 7) { throw 'Missing chunked result' }
    $first.Connection.Dispose()
    Send-Line $Child $ping
    $empty = Receive-Post $Listener $ping
    Send-Wire $empty "HTTP/1.1 202 Accepted`r`nContent-Type: text/event-stream`r`nContent-Length: 0`r`n`r`n"
    $empty.Connection.Dispose()
}

function Test-IPv6 {
    if (![Net.Sockets.Socket]::OSSupportsIPv6) { return }
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::IPv6Loopback, 0)
    $listener.Start()
    $child = Start-Bridge "http://[::1]:$($listener.LocalEndpoint.Port)/mcp"
    try {
        Send-Line $child $ping
        $post = Receive-Post $listener $ping
        if ($post.Fields.Host -cne "[::1]:$($listener.LocalEndpoint.Port)") { throw 'Invalid IPv6 Host header' }
        Send-Reply $post $ok
        if ((Read-Frame $child).id -ne 7) { throw 'Missing IPv6 answer' }
        $child.StandardInput.Close()
        Assert-Exit $child
        Write-Host 'ok IPv6 loopback'
    } finally {
        $listener.Stop()
        Close-Bridge $child
    }
}

function Test-Privacy($Child, $Listener) {
    Send-Line $Child $ping
    Send-Reply (Receive-Post $Listener $ping) $ok.Replace('{}', "`"$secret`"")
    Assert-ErrorFrame $Child 7 -32603
    Send-Line $Child $ping.Replace('7', "`"$secret`"")
    Assert-ErrorFrame $Child $null -32700
}

Test-Startup
Test-IPv6
Invoke-Case 'negotiation and notifications' ${function:Test-Session}
Invoke-Case 'late replies from an older session' ${function:Test-LateReplies}
Invoke-Case 'late discovery after initialization' ${function:Test-LateDiscovery}
Invoke-Case 'discovery during an active session' ${function:Test-ActiveDiscovery}
Invoke-Case 'initialization replies in reverse order' ${function:Test-LateInitialize}
foreach ($status in 404, 200) {
    Invoke-Case "ping HTTP $status during initialization" { param($client, $server) Test-PingDuringInitialize $client $server $status }
}
foreach ($mode in 'open', 'closed', 'late', 'payload') {
    Invoke-Case "server request on a stream ($mode)" { param($client, $server) Test-ServerReplyRoute $client $server $mode }
}
Invoke-Case 'reuse of a server request id across sessions' ${function:Test-SameId}
foreach ($mode in 'open', 'closed') {
    foreach ($echoHeaders in $false, $true) {
        Invoke-Case "numeric zero with stream $mode and header echo $echoHeaders" {
            param($client, $server)
            Test-ServerReplyRoute $client $server $mode '-0' '0' $echoHeaders
        }
    }
}
Invoke-Case 'negative zero in the reply' { param($client, $server) Test-ServerReplyRoute $client $server 'open' '0' '-0' }
Invoke-Case 'reuse of numeric zero across sessions' ${function:Test-ReusedZero}
Invoke-Case 'separate numeric and string routes' ${function:Test-DistinctIds}
Invoke-Case 'rejected second initialization' ${function:Test-RejectedInitialize}
Invoke-Case 'server request during a rejected initialization' ${function:Test-ProvisionalSession}
Invoke-Case 'session expiry' ${function:Test-SessionExpiry}
Invoke-Case 'chunked JSON and an empty accepted reply' ${function:Test-Chunked}
Invoke-Case 'stateless MCP headers' ${function:Test-Stateless}
Invoke-Case 'full duplex SSE' ${function:Test-Stream}
foreach ($framing in 'sized', 'chunked', 'close') {
    Invoke-Case "trailing event in a $framing stream" { param($client, $server) Test-TrailingEvent $client $server $framing }
}
Invoke-Case 'event in a later chunk after stdin EOF' ${function:Test-LaterEvent}
Invoke-Case 'complete and broken stream EOF' ${function:Test-StreamEnd}
Invoke-Case 'HTTP failures and recovery' ${function:Test-Failures}
Test-Unreachable
Invoke-Case 'invalid input and recovery' ${function:Test-InvalidInput}
Invoke-Case '16 MiB and overflow recovery' ${function:Test-LineBound}
Invoke-Case 'concurrent atomic output' ${function:Test-Overlap}
Invoke-Case 'delayed answer after stdin EOF' ${function:Test-Drain}
Invoke-Case 'credential protection' ${function:Test-Privacy}
