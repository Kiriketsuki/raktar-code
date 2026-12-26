# MCP tool helper

`raktar-tool-helper` connects standard input and standard output to the local tool endpoint.
The provider passes two private environment entries to the process.

| Public constant | Environment variable | Value |
| --- | --- | --- |
| `ENV_ENDPOINT_URL` | `RAKTAR_TOOL_ENDPOINT_URL` | A loopback HTTP URL such as `http://127.0.0.1:28173/mcp`. |
| `ENV_CREDENTIAL` | `RAKTAR_TOOL_CREDENTIAL` | The session tool credential without the Bearer prefix. |

Keep the credential out of arguments, files and logs.
The helper accepts IPv4 loopback, bracketed IPv6 loopback and `localhost`.
It maps `localhost` to `127.0.0.1` without a name lookup.
Missing, blank or invalid settings cause a short message on standard error and exit code 2.

## Input and output

Send one UTF-8 JSON-RPC 2.0 object per line.
LF and CRLF end a line. The helper also reads a final line without a line end.
Empty lines have no effect. A line of spaces or tabs counts as invalid input.
A line can contain up to 16,777,216 bytes before its line end.

The helper drains longer lines and reports error `-32700` with a null id.
It reports the same error for invalid UTF-8, unpaired surrogates and malformed messages.
The next line starts a new message.

Each message gets its own HTTP POST. The helper sends the original body and never follows redirects.
The helper records the session id and protocol version after a successful reply.
A rejected initialization or a late reply cannot replace a newer session.
An ordinary reply cannot block a pending initialization.
Discovery keeps the current session and protocol version.
An HTTP 404 ends only the session that sent the request, even if a later session uses the same id.
For `2026-07-28`, send the request metadata in `params._meta`.
The helper sends the method and target headers without a session id.

The helper writes each JSON reply or server event on one line.
It can post a response to a server request while the event stream stays open.
The response uses the session id and protocol version from the stream.
If the endpoint omits either header, the helper uses that field from the original POST.

The helper keeps the route after the stream closes and removes it when it reads the matching response.
If two sessions use the same request id, the helper matches replies in the order it wrote the requests.
The helper keeps up to 256 unanswered routes and 32 MiB of request ids and session headers.
It removes the oldest route first when it needs space.

The helper reads each stream to the end, including events that follow the result.
The transport limit of 64 MiB applies to each JSON body, event line and event payload.
An event stream has no total size limit.

A failed request gets error `-32603` with its original id.
A failed notification or response produces no output.
An empty HTTP 202 reply produces no output.

The helper sets no deadline for an answer.
When input ends, it waits for each pending call before it closes standard output.
It exits with code 0 on success or 1 on a standard stream failure.

## Build and test

Run these commands in `blood/` with Blood 0.0.23.

```sh
blood test raktar_tool_helper
blood build raktar_tool_helper.main -o ./raktar-tool-helper
pwsh -File ./raktar_tool_helper/smoke.ps1 -Binary ./raktar-tool-helper
```

On Windows, add `.exe` to the output path and the binary path.
The tests start a local TCP server and connect to the program through pipes.

## Package boundaries

The only workspace dependency is `raktar_transport`.
It supplies the reply size limit.
The helper checks each loopback address and opens its own socket without a deadline.
The helper uses the pinned MCP line framer and the JSON-RPC codec directly.
The executable needs the environment, standard streams, threads, sockets, polling and a clock.
Blood also requires the manifest to grant the filesystem, process and random capabilities of the HTTP dependencies.
