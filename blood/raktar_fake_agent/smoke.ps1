param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$limitMs = 10000
$utf8 = [Text.UTF8Encoding]::new($false)
$scratch = Join-Path ([IO.Path]::GetTempPath()) ('fake-acp-' + [guid]::NewGuid().ToString('N'))
$folder = [IO.Directory]::CreateDirectory($scratch)
$log = Join-Path $folder.FullName 'requests.jsonl'
$scriptPath = Join-Path $folder.FullName 'turns.json'
$init = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}'
$new = '{"jsonrpc":"2.0","id":"new","method":"session/new","params":{"cwd":"/test","mcpServers":[{"name":"raktar-code","command":"fixture","args":[],"env":[]}]}}'
$prompt = '{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"s","prompt":[{"type":"text","text":"Hello"}]}}'
$cancel = '{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s"}}'

function Start-Peer([string[]]$Arguments, [hashtable]$Settings = @{}) {
    $info = [Diagnostics.ProcessStartInfo]::new($Binary)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardInputEncoding = $utf8
    $info.StandardOutputEncoding = $utf8
    $info.WorkingDirectory = $folder.FullName
    foreach ($name in 'SCENARIO', 'SCRIPT', 'LOG') {
        [void]$info.Environment.Remove("RAKTAR_FAKE_AGENT_$name")
    }
    foreach ($key in $Settings.Keys) { $info.Environment[$key] = $Settings[$key] }
    foreach ($word in $Arguments) { $info.ArgumentList.Add($word) }
    return [Diagnostics.Process]::Start($info)
}

function Read-Frame($Peer) {
    $line = $Peer.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromMilliseconds($limitMs)).GetAwaiter().GetResult()
    if (!$line) { throw 'The peer closed stdout before the next frame' }
    $frame = $line | ConvertFrom-Json -AsHashtable -Depth 100
    if ($frame.jsonrpc -cne '2.0') { throw 'Expected a JSON-RPC frame' }
    return $frame
}

function Assert-Exit($Peer, [int]$Code, [string]$Tail = '') {
    if (!$Peer.WaitForExit($limitMs)) { throw 'The peer did not exit in time' }
    if ($Peer.ExitCode -ne $Code) { throw "Unexpected exit code $($Peer.ExitCode)" }
    if ($Peer.StandardOutput.ReadToEnd() -cne $Tail) { throw 'Unexpected trailing output' }
    if ($Peer.StandardError.ReadToEnd()) { throw 'Unexpected stderr output' }
}

function Close-Peer($Peer) {
    if (!$Peer.HasExited) {
        $Peer.Kill($true)
        $Peer.WaitForExit()
    }
    $Peer.Dispose()
}

function Test-Exchange {
    $peer = Start-Peer @('--log', $log)
    try {
        $peer.StandardInput.WriteLine("$init`n$new`n$prompt")
        $peer.StandardInput.Close()
        $hello = Read-Frame $peer
        $session = Read-Frame $peer
        $update = Read-Frame $peer
        $done = Read-Frame $peer
        if ($hello.id -ne 1 -or $hello.result.protocolVersion -ne 1) { throw 'Bad initialize reply' }
        if ($session.id -cne 'new' -or $session.result.sessionId -cne 's') { throw 'Bad session reply' }
        if ($update.method -cne 'session/update' -or $update.params.update.content.text -cne 'Hello') {
            throw 'Missing message chunk'
        }
        if ($done.id -ne 3 -or $done.result.stopReason -cne 'end_turn') { throw 'Bad prompt reply' }
        Assert-Exit $peer 0
        $lines = [IO.File]::ReadAllLines($log)
        if ($lines.Count -ne 3 -or $lines[1] -cne $new) { throw 'The log lost the MCP entry' }
    } finally { Close-Peer $peer }
}

function Test-Approval {
    $peer = Start-Peer @() @{
        RAKTAR_FAKE_AGENT_SCENARIO = 'approval'
        RAKTAR_FAKE_AGENT_LOG = $log
    }
    try {
        $peer.StandardInput.WriteLine($prompt)
        $ask = Read-Frame $peer
        if ($ask.method -cne 'session/request_permission' -or $ask.id -cne 'permission-1') {
            throw 'Missing permission request'
        }
        $answer = '{"jsonrpc":"2.0","id":"permission-1","result":{"outcome":{"outcome":"selected","optionId":"allow"}}}'
        $peer.StandardInput.WriteLine($answer)
        if ((Read-Frame $peer).params.update.content.text -cne 'allowed') { throw 'Wrong approval branch' }
        if ((Read-Frame $peer).result.stopReason -cne 'end_turn') { throw 'The turn did not finish' }
        $peer.StandardInput.Close()
        Assert-Exit $peer 0
        $lines = [IO.File]::ReadAllLines($log)
        if ($lines.Count -ne 5 -or $lines[-1] -cne $answer) { throw 'Missing approval reply in the log' }
    } finally { Close-Peer $peer }
}

function Test-Interrupt {
    $data = '{"turns":[{"messages":[{"text":"ready"},{"delayMs":60000,"text":"late"}]},{"stopReason":"refusal"}]}'
    [IO.File]::WriteAllText($scriptPath, $data, $utf8)
    $peer = Start-Peer @() @{ RAKTAR_FAKE_AGENT_SCRIPT = $scriptPath }
    try {
        $peer.StandardInput.WriteLine($prompt)
        if ((Read-Frame $peer).params.update.content.text -cne 'ready') { throw 'Missing ready chunk' }
        $peer.StandardInput.WriteLine($cancel)
        if ((Read-Frame $peer).result.stopReason -cne 'cancelled') { throw 'The delay blocked cancellation' }
        $peer.StandardInput.WriteLine($prompt)
        if ((Read-Frame $peer).result.stopReason -cne 'refusal') { throw 'Incorrect second turn' }
        $peer.StandardInput.Close()
        Assert-Exit $peer 0
    } finally { Close-Peer $peer }
}

function Test-LongErrorCode {
    $code = '1' + ('0' * 128)
    $data = '{"turns":[{"error":{"code":' + $code + ',"message":"long code"}}]}'
    [IO.File]::WriteAllText($scriptPath, $data, $utf8)
    $peer = Start-Peer @('--script', $scriptPath)
    try {
        $peer.StandardInput.WriteLine($prompt)
        $peer.StandardInput.Close()
        $timeout = [TimeSpan]::FromMilliseconds($limitMs)
        $line = $peer.StandardOutput.ReadLineAsync().WaitAsync($timeout).GetAwaiter().GetResult()
        if ($line -cnotmatch ('"code":' + $code + '(?=[,}])')) { throw 'The peer lost the 129-digit code' }
        $frame = $line | ConvertFrom-Json -AsHashtable
        if ($frame.id -ne 3 -or $frame.error.message -cne 'long code') { throw 'Expected a prompt error' }
        Assert-Exit $peer 0
    } finally { Close-Peer $peer }
}

function Test-EofDuringDelay {
    $peer = Start-Peer @('--scenario', 'stream')
    try {
        $peer.StandardInput.WriteLine($prompt)
        if ((Read-Frame $peer).params.update.sessionUpdate -cne 'agent_thought_chunk') { throw 'Missing thought' }
        $first = (Read-Frame $peer).params.update.content.text
        if (!$first.StartsWith('First paragraph.')) { throw 'Missing first chunk' }
        $watch = [Diagnostics.Stopwatch]::StartNew()
        [void][Threading.Tasks.Task]::Delay(360).GetAwaiter().GetResult()
        $peer.StandardInput.Close()
        $second = (Read-Frame $peer).params.update.content.text
        $elapsed = $watch.ElapsedMilliseconds
        if (!$second.StartsWith('## Plan')) { throw 'Missing delayed chunk' }
        if ($elapsed -lt 400 -or $elapsed -ge 800) { throw "The 500 ms delay took $elapsed ms across EOF" }
        if ((Read-Frame $peer).params.update.content.type -cne 'resource_link') { throw 'Missing resource' }
        if ((Read-Frame $peer).result.stopReason -cne 'end_turn') { throw 'Missing final reply' }
        Assert-Exit $peer 0
    } finally { Close-Peer $peer }
}

function Test-SetupLog {
    $setupLog = Join-Path $folder.FullName 'setup.jsonl'
    $data = '{"logStartup":true,"logEnv":["RAKTAR_FAKE_AGENT_TEST_COLOR"]}'
    [IO.File]::WriteAllText($scriptPath, $data, $utf8)
    $peer = Start-Peer @('--script', $scriptPath, '--log', $setupLog) @{
        RAKTAR_FAKE_AGENT_TEST_COLOR = 'teal'
    }
    try {
        $calls = @(
            $new
            '{"jsonrpc":"2.0","id":2,"method":"session/load","params":{"sessionId":"s","mcpServers":[]}}'
            '{"jsonrpc":"2.0","id":3,"method":"session/resume","params":{"sessionId":"s","mcpServers":[]}}'
            '{"jsonrpc":"2.0","id":4,"method":"session/set_config_option","params":{"configId":"model","value":"large"}}'
            '{"jsonrpc":"2.0","id":5,"method":"session/set_mode","params":{"modeId":"plan"}}'
        )
        foreach ($call in $calls) {
            $peer.StandardInput.WriteLine($call)
            if (!(Read-Frame $peer).ContainsKey('result')) { throw 'Expected a setup result' }
        }
        $peer.StandardInput.Close()
        Assert-Exit $peer 0
        $lines = [IO.File]::ReadAllLines($setupLog)
        $startup = $lines[0] | ConvertFrom-Json -AsHashtable
        if ($startup.env.RAKTAR_FAKE_AGENT_TEST_COLOR -cne 'teal' -or $startup.env.Count -ne 1) {
            throw 'Incorrect startup variables'
        }
        if ([IO.Path]::GetFullPath($startup.cwd) -ne $folder.FullName) { throw 'Incorrect process folder' }
        if ($lines.Count -ne $calls.Count + 1) { throw 'Incorrect setup log size' }
        foreach ($i in 0..($calls.Count - 1)) {
            if ($lines[$i + 1] -cne $calls[$i]) { throw 'Incorrect setup log order or content' }
        }
    } finally {
        Close-Peer $peer
        [IO.File]::Delete($setupLog)
    }
}

function Test-PartialExit {
    $peer = Start-Peer @('--scenario', 'mid-exit')
    try {
        $peer.StandardInput.WriteLine($prompt)
        if ((Read-Frame $peer).method -cne 'session/update') { throw 'Lost the last complete line' }
        Assert-Exit $peer 7 '{'
    } finally { Close-Peer $peer }
}

function Test-DelayedModels {
    $peer = Start-Peer @('--scenario', 'delayed-models')
    try {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $peer.StandardInput.WriteLine($new)
        $first = Read-Frame $peer
        if ($first.result.configOptions[0].options.Count -ne 1) { throw 'Expected one initial choice' }
        $update = (Read-Frame $peer).params.update
        if ($watch.ElapsedMilliseconds -lt 900 -or $update.sessionUpdate -cne 'config_option_update') {
            throw 'Missing delayed config option update'
        }
        if ($update.configOptions[0].options.Count -ne 2) { throw 'Expected two later choices' }
        $peer.StandardInput.WriteLine('{"jsonrpc":"2.0","id":4,"method":"session/delete","params":{"sessionId":"s"}}')
        if ((Read-Frame $peer).id -ne 4) { throw 'Missing session deletion reply' }
        $peer.StandardInput.Close()
        Assert-Exit $peer 0
    } finally { Close-Peer $peer }
}

function Test-StderrFlood {
    $peer = Start-Peer @('--scenario', 'stderr-flood')
    try {
        $noise = $peer.StandardError.ReadToEndAsync()
        $peer.StandardInput.WriteLine($prompt)
        $peer.StandardInput.Close()
        if ((Read-Frame $peer).result.stopReason -cne 'end_turn') { throw 'The stderr flood blocked the prompt' }
        if ($noise.WaitAsync([TimeSpan]::FromMilliseconds($limitMs)).GetAwaiter().GetResult().Length -ne 1MB) {
            throw 'Expected one MiB on stderr'
        }
        Assert-Exit $peer 0
    } finally { Close-Peer $peer }
}

function Test-LineBoundary {
    $data = '{"turns":[{"messages":[{"lineBytes":16777216},{"lineBytes":16777217}]}]}'
    [IO.File]::WriteAllText($scriptPath, $data, $utf8)
    $peer = Start-Peer @('--script', $scriptPath)
    try {
        $timeout = [TimeSpan]::FromMilliseconds($limitMs)
        $line = $prompt.PadRight(16MB)
        [void]$peer.StandardInput.WriteLineAsync($line).WaitAsync($timeout).GetAwaiter().GetResult()
        $peer.StandardInput.Close()
        foreach ($size in 16MB, (16MB + 1)) {
            $output = $peer.StandardOutput.ReadLineAsync().WaitAsync($timeout).GetAwaiter().GetResult()
            if ($output.Length -ne $size) { throw "Expected $size bytes before the line end" }
            $frame = $output | ConvertFrom-Json -AsHashtable
            if ($frame.params.update.sessionUpdate -cne 'agent_message_chunk') { throw 'Bad padded update' }
        }
        if ((Read-Frame $peer).result.stopReason -cne 'end_turn') { throw 'Missing final response' }
        Assert-Exit $peer 0
    } finally { Close-Peer $peer }
}

try {
    Test-Exchange
    Test-Approval
    Test-Interrupt
    Test-LongErrorCode
    Test-EofDuringDelay
    Test-SetupLog
    Test-PartialExit
    Test-DelayedModels
    Test-StderrFlood
    Test-LineBoundary
    Write-Host 'The ten ACP pipe checks passed.'
} finally {
    [IO.File]::Delete($log)
    [IO.File]::Delete($scriptPath)
    $folder.Delete()
}
