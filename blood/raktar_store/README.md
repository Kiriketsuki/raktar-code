# Durable state

Call `open(path, now_ms, mut session)` once for each state home.
Pass the database file path and the current time in milliseconds.
The caller holds the state home lock and owns the bounded request queue.

## Session

Implement `Session` to connect the queue to the database.

1. `report` receives migration start, each newly applied step and migration completion.
2. `action_error` checks the kind and body of each pending or running action.
   The store fails actions with inconsistent flags before it cancels work from the old process.
   Return an error for unreadable work or `None` for work the server can run.
3. `publish` receives a snapshot after recovery and after each new accepted commit.
4. `ready` receives the verified connection settings and recovery counts.
5. `next` returns one owned request. Return `None` to close the database.
6. `reply` receives one result per request. A failed request leaves the session available for the next request.

The session uses the same writer for all database calls on both systems.
Readers call `snapshot.share()` during publication to keep a generation while the writer works.
Use `Snapshot.release(move snapshot)` when the reader finishes.
Each generation holds its own cursor and shares unchanged pages with earlier generations.

## Requests

- Keep event payloads, records, replies and action bodies as owned text. The caller chooses their format.
- Use the thread ID as the thread stream key. A command without events records the latest sequence of its target stream.
- Use `Commit` for accepted commands and `Reject` for final rejections.
  Leave a temporary refusal outside the store so the next request can check the conditions again.
- Event ranges exclude the start and include the end. A page of thread records excludes the cursor and orders places from highest to lowest.
- A stop can pass a pending steer and leave it pending.
  When a stop passes a running steer, the claim cancels that steer and clears its owner in the same transaction.
- Use seconds for proof expiry and milliseconds for action times.
  A spent proof stays in the database until a purge reaches its expiry time.

## Settings redaction

Use `RedactEvent` only for event types with the `settings.` prefix and a nonempty suffix.
Use `RedactReply` only for an accepted environment command that saved server settings or a provider configuration.
The store returns `RedactionDenied` for unrelated records and leaves them unchanged.

Each replacement and its cleanup marker commit together.
The session compacts the database and truncates the write-ahead log before a clean close.
Standalone redaction functions do this before they return.
If cleanup fails, the replacement stands and the store returns an error.
The next open retries cleanup before it accepts requests.
