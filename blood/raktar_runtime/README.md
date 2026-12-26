# Server runtime

Call `run(options, check)` once in the server process.
Pass an `ActionCheck` implementation to validate stored actions before recovery.
It returns an error for unreadable work and `None` for work that can run.

Provide `RuntimeHost`, a `Server` layer and one `Control` layer.
Use `Control.Inherited` with `raktar_host.NativeIO` and `std.sys.SystemStdio` for the private streams.
Use `Control.Manual` when the server has no launch stream.
An inherited stream that closes before the first message also selects the manual defaults.

## State home

The launch home path names the state home directly.
A manual start uses `Options.default_home`, loopback and port 28173.
Pass an absolute local path for the state home.

| Name | Use |
| --- | --- |
| `server.lock` | The host holds this lock until shutdown. |
| `owner.json` | The record holds the process ID and port after bind. Start time uses Unix milliseconds. |
| `environment-id` | The first writer to link a complete file wins. Later starts read the saved identity. |
| `raktar.db` | The store owns this database and its journal files. |
| `secrets` | The server keeps private values here. |
| `settings.json` | The settings path belongs to this environment. |
| `logs` | The server can store logs here. |

Use `StateHome.server_files()` for protected file checks.
The runtime checks write access to the directory, database and existing journal files before it creates an identity.
A refusal lists all blocked paths.
Return `Failure.exit_code()` and print `Failure.message()` on standard error.
An owned home returns 10. An incompatible migration history returns 11. Other failures return 1.

## Listener and store

1. Bind the supplied host and port in `Server.bind`. Start the listener with the supplied HTTP 503 response.
2. Use `Launch.accepts_token` at local session start with the candidate token and current Unix time in seconds.
3. Use `Server.publish` to install the committed snapshot. Call `share()` to keep it and `release()` after use.
4. In `Server.accept`, open the gate after recovery. Return only when the listener accepts commands.
5. Return one queued store request from `Server.request`, or `None` at once if the queue is empty.
6. Handle each result in `Server.reply`. The runtime keeps one request in flight.
7. Log each `Server.warning` as a lock integrity error.

The controller checks signals and the private stream while a separate thread runs the store.
Only a shell launch sends migration and readiness reports.
Keep `MIGRATION_HEAD` and `LONG_STEPS` in sync with the store migrations.
A new database sends start and finish without step reports.
An upgrade numbers only the pending steps. Step three can rewrite the database, so its report marks it as long.

Build the environment profile from current settings and storage on every read.
Pass `machine_facts` and `query_machine` to `profile` for host name resolution.
Provide `std.sys.SystemEnv` and `raktar_host.ProcessHost` for host queries.
Keep credentials and the state home out of the public profile.

## Shutdown

Close admission and signal all workers in `Server.stop`.
Use the supplied `limits.force` for every child.
The runtime closes the store and calls `Server.drain` with the same limits.
Use only the remaining time. The final 250 milliseconds allow for cleanup.
The runtime removes its owner record and releases the lock before it disarms the deadline.
The live deadline ends the server process after five seconds even if a hook blocks.
