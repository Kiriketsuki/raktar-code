# Environment engine

Use one writer for each locked state home.
The writer owns the committed state, the action queue and access decisions.
Supply a fresh source ID for every startup, observation and access operation.
Pass owned commands, times in Unix milliseconds and checked host facts.
Keep listeners, provider calls and unrelated file reads outside the writer.

## Connect the server

Use `store_channel(startup)` when the runtime already owns the database.
Pass the attachment to `attach` on the writer thread.
Forward migration reports on the runtime side.
Keep the bridge on the runtime side.
Use `action_error` for the runtime action check.

1. Call `bridge.offer` with each store snapshot, including the initial snapshot.
2. Pass the store settings and recovery counts to `bridge.begin`.
3. Forward each request from `bridge.poll` to the runtime.
4. Pass the result to `bridge.respond` after the matching snapshot, if any.
5. Wait for `Observer.ready` before accepting client commands.

The runtime must forward requests during startup so the writer can replay events and commit recovery before readiness.
Release the bridge on shutdown or failure.
Release an unused attachment if the writer cannot start.

For a standalone store, call `open` with the database path in `Startup`.
This starts one store thread and forwards migration reports.
Set `pending_only` to skip progress reports for a current schema.
Provide `LiveStorage`, the clock and thread services.
Use `provider_directory` to protect the private files from client reads.

## Submit work

Create a bounded queue with `Inbox.new`.
Give each producer a `Sender` from `Inbox.sender` and each submission a ticket.
Use `send` to wait for space or `try_send` to recover the submission when the queue is full.
The queue counts requests that the writer holds while checking concurrent access changes.
Use `decision_facts` and `provider_facts` to supply the inputs.
Run `Engine.serve` or call `Engine.step` once per submission.
Implement `Observer` and `Responses` with short callbacks that queue the results for delivery.

- Use `Command` with the authenticated session ID. The writer checks the active session and scopes again.
- Keep `Engine.command` for trusted internal work. Use `Engine.session_command` for direct client calls.
- Use `Admit` with the credential record ID and assigned IDs. Finish each admission once.
  Use `WithdrawCall` if the caller disconnects before a `write_to_thread` commit. Use `CommitCall` for a connected caller.
  Always submit `CommitCall` for an admitted `begin_thread` or `halt_thread`, even after a disconnect.
  A withdrawal removes the send and promotes the next waiting caller. Committed messages stay.
  Concurrent calls with one credential, operation and repeat ID share the first remaining result.
  The writer checks each caller against current limits before returning that result.
  Only a later call can add the first message.
- Send provider facts through `Observe`. Use `Claim` to dispatch work and `Resolve` with the same owner to report its outcome.
- Use `Access` for session changes and proof checks. Generate credentials outside the writer.
- Submit remote starts with `Ordered`. The writer checks queued requests for an authorized request to revoke other sessions.
  It can look past unrelated work. It stops at an intervening request that can change access.
- Use `AccessSnapshot` or `SubscribeAccess` to read access state in order.
- Call `read_provider` between steps only for executable lookup and worker launch. Keep its result private.

## Publish and close

Use `Generation.share` to retain a committed view for queries.
Pass its `snapshot` to `raktar_queries.read_snapshot` and release the view after use.
Forward events and access updates in order.
Close sockets for every ID in `close_sessions` immediately.
An access refusal can still publish a spent invitation.
Log one line for each committed settings reset and each warning.
Keep credentials, private values and raw requests out of logs.

Stop the server on a fatal store failure or loss of the writer.
A store refusal restores the previous private values.
If the bridge loses a commit reply or its snapshot, close the writer and reopen the store.
The next startup replays the committed state before removing unused values.
Close the inbox to drain accepted work.
Release the senders and inbox, then call `Engine.close`.
It removes unused values only when the settings file is valid and the last commit has a known outcome.
