# Local ACP readiness

`raktar_onboarding` checks one local ACP provider over standard streams.
The server owns one `Onboarding` value per provider.

1. Resolve sensitive variables in the settings store before you call `Settings.check`.
   At startup, use `load_settings` and log any warning it returns.
   If settings fail validation, keep the file and use the defaults for the whole file.
2. Provide `Native` and call `Onboarding.start` with the absolute server start folder, home folder, settings and optional saved record.
   Use `defer monitor.stop()?` to reap the process on every return path.
3. Call `poll` from the server loop.
   Each call handles at most one exchange step.
   Send each changed record to subscribers with `state-read`.
   Write the optional exit line to the server log.
4. Use `snapshot` for reads and `request` for client checks.
   Each caller waits for the publication with its ticket.
   A shared ticket gives all its callers the same result.
   Untargeted requests share one running or queued check.
   Each targeted request starts a fresh check when its turn comes.
   Ticket zero marks an automatic check.
5. After a settings save, call `configure`.
   The server checks `providers-configure` before the save.
   Disabling the provider stops its process and preserves the previous check time.
   Use the result of `configure` to answer the active ticket.
   Later calls to `poll` return the disabled record for each queued ticket.
   Enabling the provider schedules one new automatic check.

A restart clears the cache.
The saved record stays visible until the first result.
The ready check sends no tools, file access, terminal access or sign-in request.
For sign-in failures, the record names the first safe method or uses a safe method ID if no name is safe.

On Windows, detection checks the exact filename in each folder before it tries the extensions in `PATHEXT` in order.
It ignores extensions that would change the folder or select a file stream.
It reads the PE headers and section table in small blocks.
It checks the machine type, alignment and file bytes at the entry point.
It skips incompatible programs, truncated programs and libraries.
It reports batch files separately.

If a file is missing, inaccessible or in an unsupported format at launch, a PATH search tries the next candidate.
An explicit path selects only one program.
After the process starts, a session failure ends the check.

## Tests

Run `blood test raktar_onboarding` from `blood/`.
Set `RAKTAR_ONBOARDING_PEER` to the absolute path of the test peer to reuse one build.
The provider and onboarding tests share one build of `raktar_fake_agent.main` in CI.
The native tests include a real 60-second timeout.
The clock tests cover exact deadlines without waiting.
