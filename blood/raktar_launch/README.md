# Private launch streams

The shell writes one local launch message to the private launch stream.
It can later send a stop request on the same stream.
The server reports migration progress and readiness on the private control stream.

Each encoder returns one UTF-8 JSON object without a line ending.
Pass it to `Child.send_control` or `write_control` in `raktar_host`. The host appends one LF.
Each decoder accepts the message bytes from the host or one line with LF or CRLF.
The limit of 65,536 bytes counts JSON escapes and excludes the line ending.

| Stream | `kind` | Other required fields |
| --- | --- | --- |
| Launch | `local_launch` | `home_path`, `bind_host`, `port`, `startup_secret`, `startup_token` |
| Launch | `stop_request` | None |
| Control | `migration_start_report` | None |
| Control | `migration_step_report` | `step_number`, `step_count`, `is_long_step` |
| Control | `migration_finish_report` | None |
| Control | `readiness_report` | `protocol_version`, `state` |

The decoders ignore unknown fields. An empty byte slice means `StreamClosed`.
The host rejects blank lines and reports a closed stream as `Frame.Closed`.
Only `StopRequest` requests a stop. A missing or closed stream at startup selects the server defaults.

Use the default `Slice1` policy for loopback only. Pass `Slice2` explicitly to allow `0.0.0.0`.
Both policies map localhost and IPv6 loopback to `127.0.0.1` and preserve IPv4 loopback addresses.

## Startup credentials

1. Call `new_startup_secret` once per app run with a live random source. Keep the result in memory.
2. Call `signed_launch` for each start with the same secret and the current Unix time in seconds.
3. Pass the result to `encode_launch` as `LaunchMessage.LocalLaunch`. Send the bytes only on the private launch stream.
4. Decode the launch with `decode_launch`. Require `LocalLaunch` for a server start from the shell.
5. Use `verify_startup_token` to check a candidate against the secret and the current Unix time in seconds.
   The check accepts the current twelve-hour window and the windows immediately before and after it.

The codec checks the presence of both credentials. Token verification is a separate step.
Use `expose()` only at the local session boundary. Never log the borrowed values or the encoded launch line.
The message, credentials and errors have safe diagnostic text.

## Control reports

Use `encode_control` and `decode_control` for reports. A step number starts at one and cannot exceed the step count.
For a new database, send start and finish reports without a step.
Equal reports carry the same progress. Only a readiness report with a positive version and state `ready` signals readiness.
