# Server runtime

Call `run(options, check)` once in the server process.
Pass an `ActionCheck` implementation to validate stored actions before recovery.
Its `validate` method receives the action kind and request body as strings.
It returns an error for unreadable work and `None` for work that can run.

Provide `RuntimeHost`, a `Server` layer and one `Control` layer.
Use `Control.Inherited` with `raktar_host.NativeIO` for the private streams.
`RuntimeHost` supplies standard error and the task pool.
The `Server` and `Control` layers and the action check must be safe to share between threads.
Keep `Control.read` independent of `Control.send` so a blocked write cannot hide a stop request.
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
Only the server that holds the lock can create a write probe.
A refusal lists all blocked paths.
If a new lock file is busy after a refusal, the runtime checks its identity before each retry.
It keeps the lock during those retries and leaves a replacement file alone.
The runtime reports cleanup errors on standard error and keeps the original refusal.
Return `Failure.exit_code()` and print `Failure.message()` on standard error.
An owned home returns 10. An incompatible migration history returns 11. Other failures return 1.

## Listener and store

1. Bind the supplied host and port in `Server.bind`. Start the listener with the supplied HTTP 503 response.
2. Use `Launch.accepts_token` at local session start with the candidate token and current Unix time in seconds.
3. Use `Server.publish` to install a `Publication`. Call `share()` to keep it and `release()` after use.
4. In `Server.accept`, check the settings and recovery counts in `StoreReady`. Return only when the listener accepts commands.
5. Return one `StoreRequest` from `Server.request`, or `None` at once if the queue is empty.
6. Handle `StoreReply.result` in `Server.reply`. The runtime keeps one request in flight.
7. Log each `Server.warning` as a lock integrity error.

After launch, the opening thread watches signals and the private stream.
A worker checks the state home, binds the listener, writes the owner record and sends reports.
A separate thread runs the store.
Only a shell launch sends migration and readiness reports.
Keep `MIGRATION_HEAD` and `LONG_STEPS` in sync with the store migrations.
A new database sends start and finish without step reports.
A current database sends only readiness.
The runtime opens the store with `pending_only` to check the migration history before it sends a start report.
For a shell launch, the store waits for the runtime to send that report before it starts the first migration transaction.
An upgrade numbers only the pending steps. Step three can rewrite the database, so its report marks it as long.

Build the environment profile from current settings and storage on every read.
Pass `machine_facts` and `query_machine` to `profile` for host name resolution.
Provide `std.sys.SystemEnv` and `raktar_host.ProcessHost` for host queries.
Keep credentials and the state home out of the public profile.

## Shutdown

Close admission and signal all workers in `Server.stop`.
Use the supplied `limits.force` for every child.
While `Server.finishing_writes` returns true, the runtime forwards store requests and replies until the force deadline.
It calls `Server.drain` with the same limits before it closes the store.
The host reserves at least 250 milliseconds for cleanup.
`Options.cleanup_reserve_ns` can bring the force deadline forward within the same five seconds.
The full server reserves 750 milliseconds to reap the workers, close storage and remove the owner record.
The runtime removes its own record and releases the lock before it reports the final phase.
If the lock changed, the runtime checks the new lock and keeps any successor record.
The first stop starts one deadline, even during a file operation or a report write.
The deadline stays active through the final phase callback on the opening thread.
The live deadline ends the server process after five seconds even if a hook blocks.
