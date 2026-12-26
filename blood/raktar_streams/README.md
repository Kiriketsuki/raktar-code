# Socket streams

Keep one `SocketStreams` per socket.
Pass a decoded client envelope, the session scopes and a fresh snapshot ID to each subscribe call.
Use a different snapshot ID for each transfer, even after a retry.
The subscription ID must be unique on the socket until that subscription ends.

## Start a subscription

Use `subscribe_state` for `catalog` and `thread`.
Wrap the request queue reader in `QuerySource`.
Its reader implements `raktar_queries.StoreReader`.
The query package requires the clock, file and standard stream grants.
This package uses no host operations.

Register for live changes before the read.
Keep later commits in order while the call reads the committed view.
After the call, submit those commits with `catalog_update` or `thread_update`.
The subscription ignores positions at or below its cursor.
Call `recover` if the feed reports a loss.
It reads events after the last queued cursor and applies the live limits.
Keep the feed active during recovery.

Thread updates can skip global sequences from other streams.
The event at the cursor gives the prior thread position.
If the server cannot verify a nonempty replay, it sends a fresh snapshot.
If it cannot verify a gap during recovery, it ends that subscription with `window-full`.

Pass all visible environment parts to `subscribe_environment`.
Use `update_environment` for a change.
Supply every provider record together.
For a display name change, supply both settings and the resolved profile.
Call `resolve_addresses` once with the result of the later address lookup.
An omitted address list disables this step.

Use `subscribe_access` with open invitations and active sessions.
Mark the session of the caller with `current`.
Supply public records or removal IDs to `update_access`.
Each subscription starts at revision one.

## Write frames

Call `take` when the socket can accept a frame.
It returns one encoded frame or no value when the queues are empty.
Only this call advances a split transfer.
Send the returned text unchanged.
Keep ping and pong frames in the transport.

Read `window` for one subscription and `waiting_bytes` for the whole socket.
An error from a failed subscription waits outside both limits.
If the caller receives an error from a method, check the supplied envelope and stream type.
Call `unsubscribe` with the subscription ID to discard its queue without a reply.

## Read history

Pass the opaque `older_page_token` from a thread snapshot to `history_page`.
Send the returned status and envelope over HTTP.
Use each `next_cursor` until it is null.
The query package owns the item order and page bounds.
