# 02 Wire protocol

## Purpose

The wire protocol exposes one server to clients. Clients open an access session and read state from snapshots and ordered update streams. Clients send commands over HTTP and get replies or typed errors. Slice 1 uses one local client and one loopback server.

## Scope and out of scope

In scope for Slice 1:

- Loopback HTTP and WebSocket transport, envelope, framing and limits.
- Local desktop session, connection pass, local scopes and socket channel.
- Catalog stream, thread update channel, snapshots, updates and cursor resume.
- Replay bounds, snapshot fallback, thread history page, error tags and environment card route.

Waiting for later specs and areas:

- Access invitations, device approval, proof tokens, other session methods and remote routes wait for `18-environments-and-access.md`.
- OAuth for outside clients and the tool endpoint wait for `22-tool-gateway-and-secrets.md`.
- Later area scopes and operations wait for `17-terminals-and-previews.md`, `19-git-and-checkpoints.md`, `20-pull-requests-and-issues.md`, `23-scheduling-and-workflows.md`, `24-usage-accounting.md` and `25-observability-and-policy.md`.
- HTTP snapshots, conditional caching, compact payloads and deferred history windows wait for a later part of this area.
- Client cursor handling, reconnect, cache and local state wait for `14-interface-state-and-sync.md`.

Out of scope for this area:

- Startup, state home, card fields and startup token validation belong to `01-environment-runtime.md`.
- Event log, projections and repeat-safe command records belong to `03-durable-state.md`.
- Domain operations and payloads belong to their area specs.
- No outside protocol runs here. The Agent Client Protocol belongs to areas 05 and 06.

## Actors

- Person. User at the desktop app.
- Client. Program that speaks the wire protocol. The desktop app is first.
- Desktop app. Local client that opens the session and runs the streams.
- Server. One process for one environment. It serves HTTP, WebSocket and streams.
- Provider. Outside agent runtime reached through areas 05 and 06. It does not use this protocol.

## Terms

Use the terms in `00-overview.md`. This spec also uses these terms.

- Envelope. JSON object with `version`, `kind`, `id`, `name` and `payload`.
- Frame. One HTTP body or one WebSocket text message.
- Local scope set. Scopes the server grants to a local session.
- Error tag. Stable kebab-case error name.
- Command id. Envelope `id` of a state-changing command. A retry reuses it.
- Subscription id. Envelope `id` of a subscribe frame.

`00-overview.md` defines shared terms Snapshot, Cursor and Local desktop session.

## Behaviour

### Transport and envelope

- B1. The server serves HTTP/1.1 and WebSocket on one loopback listener under `/v1/`.
- B2. Each HTTP body and WebSocket text frame holds one UTF-8 JSON envelope with `version`, `kind`, `id`, `name` and `payload`.
- B3. Version is 1. Another version gets tag `version-unsupported`, HTTP 426 and a closed socket.
- B4. Clients ignore unknown fields.
- B5. HTTP bodies are at most 1 MiB and socket frames at most 8 MiB. Oversize gets tag `payload-too-large`, HTTP 413 or a closed socket.
- B6. Malformed JSON gets tag `invalid-request`. A malformed socket frame closes the socket.
- B7. A slow subscription stalls at its output window. An overflow fails that subscription with a resumable error. The socket stays open.
- B8. Commands and reads use HTTP. Subscriptions, snapshots and updates use the WebSocket channel.
- B9. A state-changing command is HTTP POST `/v1/commands` with kind `command`. Its envelope `id` is its command id.
- B10. A command gets one reply or error with the same `id` and `name`. A reply carries the cursor after commit.
- B11. Repeat safety follows `03-durable-state.md`. An accepted ordinary thread command repeats its stored reply. A stored rejection repeats its error. A queue-start command may start queued work. Other targets get `conflict`.
- B12. Domain areas name command operations and payloads.

### Environment card

- B13. HTTP GET `/v1/environment/card` returns status 200 with a reply envelope holding the environment card. It needs no session.
- B14. Early startup returns status 503 with `Retry-After: 1` and tag `unavailable`.

### Local desktop session and connection pass

- B15. Session start is HTTP POST `/v1/session/start`. The payload carries the area 01 startup token.
- B16. The server validates the token under area 01 and creates one local desktop session with the local scope set.
- B17. The reply carries session token, scopes and expiry. The session token is a Bearer credential.
- B18. A local desktop session lasts 30 days.
- B19. A new session replaces the active session. The old token fails with `unauthenticated` and old sockets close.
- B20. Pass request is HTTP POST `/v1/session/pass` with `Authorization: Bearer`. The reply has `pass` and `expires_at`. A pass lasts five minutes.
- B21. WebSocket `/v1/socket` needs a valid pass for a valid session. A bad pass or session gets HTTP 401 `unauthenticated`.
- B22. A pass binds the socket to its session and scopes. One pass can open more than one socket until it expires or its session ends. The handshake adds no scope.
- B23. Session expiry or replacement closes its sockets and refuses its token with `unauthenticated`.

### Scopes

- B24. Every operation names its scopes. The server checks them before a command or subscribe.
- B25. A missing scope gets tag `scope-denied` and names the scope. Nothing changes and no stream opens.
- B26. The local desktop session holds every scope the server grants.
- B27. Slice 1 calls need `state-read`, `state-operate`, `settings-update`, `providers-configure` and `files-read`.

### Streams and cursors

- B28. Subscribe carries a unique subscription id, stream name and optional cursor. The streams are `catalog` and `thread`, and `thread` carries a thread id.
- B29. A snapshot comes first, then updates in ascending cursor order. Cursor equals the last event sequence in the message.
- B30. Catalog snapshot has cursor, projects, active threads and retired threads. The list is present and empty in Slice 1. Updates report project or thread change or removal with location.
- B31. Thread snapshot has cursor, projection, optional older_page_token and has_older_items. Thread updates carry one committed thread event.
- B32. The server sends text chunks only when `stream_text` is set. A chunk has cursor, target_kind, target_id, offset, chunk and recorded_at. Optional fields are final, updated_at and pair_updated_at.
- B33. Resume sends the last cursor. Thread resume replays missed updates above it then continues live. Catalog resume may send current rows for changed items instead of updates. If replay cannot fill the gap, the server sends a fresh snapshot then live updates.
- B34. Unsubscribe stops a stream with no reply. A stream error ends the subscription, keeps the socket open and uses the same id and name.
- B35. The server bounds catalog replay by 1,000 events and 8 MiB. It may send current rows for changed items, else a fresh snapshot. The server bounds thread replay by 128 events and 1 MiB, else a fresh snapshot.
- B36. HTTP GET `/v1/threads/{thread_id}/history` with an opaque cursor returns items, next_cursor and has_older_items. next_cursor is null when no older items remain.
- B37. A session holds at most 64 live connection passes. A pass request above that limit gets `conflict` with `details.reason` of `too-many-passes` and issues no pass. This limit is a hardening rule of Raktar Code, not baseline behaviour. A normal client asks for one pass for each socket connect, so it does not reach the limit within the five-minute pass life.

## States and transitions

Local desktop session states are Active, Replaced and Expired. Active works. Replaced and Expired revoke the session. New to Active on a successful start. Active to Replaced on a new session. Active to Expired at expiry. Replaced or Expired ends bound sockets.

Connection pass states are Valid and Invalid. New to Valid on issue. Valid to Invalid at pass expiry or session end.

Subscription states are Idle, Catching Up, Live and Ended. Idle to Catching Up on subscribe. Catching Up to Live after snapshot or replay. Live or Catching Up to Ended on unsubscribe, stream error or socket close.

## Data

### Envelope

- `version`: integer, required, visible. Always 1.
- `kind`: string, required, visible. `command`, `reply`, `error`, `subscribe`, `unsubscribe`, `snapshot` or `update`.
- `id`: string or null, required, visible. Request id, command id or subscription id.
- `name`: string, required, visible. Operation or stream name. For an operation, the name is the kebab-case form of the message name in the spec. The operation name comes from the spec of the area that owns the message. A last word `command` in a message name is not part of the operation name. Examples are `create-thread`, `send-message`, `stop-thread` and `rename-thread`. This naming rule is a build choice of Raktar Code, not baseline behaviour.
- `payload`: object, required, visible. Message body.

### Error payload

- `tag`: string, required, visible. One of the error tags below.
- `message`: string, required, visible. Safe text with no secret, pass, path or prompt.
- `retryable`: boolean, required, visible. True only for `unavailable` and `internal-error`.
- `details`: object, optional, visible. Safe fields such as `required_scope`, `reason` or `supported_version`.

### Session and pass

- `startup_token`: string, required, secret, visible. The area 01 startup token.
- `session_token`: string, required, secret, visible. The Bearer session credential.
- `scopes`: list of strings, required, visible. Granted scopes.
- `expires_at`: timestamp, required, visible. Session or pass expiry.
- `pass`: string, required, secret, visible. Short-lived socket credential.

### Stream records

- Catalog snapshot: `cursor`, `projects`, `threads` and `retired_threads`. Required and visible. `retired_threads` is present and empty in Slice 1.
- Catalog update: `cursor` and `change`. `change` has `type`, optional `location` of `active` or `archived`, and the record or id.
- Thread snapshot: `cursor`, `projection` and optional `older_page_token` and `has_older_items`. Visible.
- Thread update: `cursor` and one `event` or one `text_chunk`.
- `text_chunk`: `target_kind` string (`message`, `activity_item` or `plan`), `target_id` string, `offset` integer, `chunk` string and `recorded_at` timestamp. Required and visible.
- `text_chunk` extras: `final` boolean marks the last chunk. `updated_at` timestamp and `pair_updated_at` timestamp mark updates for the target and its paired activity item. Optional and visible.
- History page reply: `items`, `next_cursor` and `has_older_items`. Required and visible.

Domain record fields come from area specs. Internal storage rows never appear in a message.

## Messages and protocols

Raktar Code names every envelope, stream and error field. Domain areas name command payload fields. Encoding is UTF-8 JSON with content type `application/json`.

- Environment card: client to server, HTTP GET `/v1/environment/card`. Reply is status 200 with a reply envelope, early 503 with `Retry-After: 1` or an error envelope.
- Session start: client to server, HTTP POST `/v1/session/start` with kind `command` and `startup_token`. Reply carries `session_token`, `scopes` and `expires_at`, or an error.
- Connection pass: client to server, HTTP POST `/v1/session/pass` with `Authorization: Bearer`. Reply carries `pass` and `expires_at`, or an error.
- Socket open: client to server, WebSocket upgrade `/v1/socket` with the `pass` query parameter. Server binds the socket or returns 401 with an error.
- Command: client to server, HTTP POST `/v1/commands` with kind `command`, command id in `id` and operation in `name`. Reply carries the same id and name and a `cursor`, or an error.
- History page: client to server, HTTP GET `/v1/threads/{thread_id}/history` with `cursor`. Reply carries `items`, `next_cursor` and `has_older_items`.
- Subscribe: client to server, socket kind `subscribe`, subscription id in `id` and `catalog` or `thread` in `name`. Payload has optional `cursor`, `thread_id` and `stream_text`. Reply is a snapshot, update or error frame.
- Unsubscribe: client to server, socket kind `unsubscribe` with the subscription id. No reply.
- Snapshot, update and error: server to client, socket kinds `snapshot`, `update` and `error` with subscription id and stream name. Snapshot carries a stream record. Update carries a change. Error carries the error record.

This area uses no outside protocol. The Agent Client Protocol belongs to areas 05 and 06.

## Errors and edge cases

Error tags:

- `unauthenticated` (HTTP 401) and `scope-denied` (HTTP 403 or socket) cover bad credentials and missing scopes.
- `invalid-request` (HTTP 400 or socket) and `not-found` (HTTP 404 or socket) cover bad input and missing records.
- `conflict` (HTTP 409 or socket) and `payload-too-large` (HTTP 413 or socket) cover state and size limits.
- `version-unsupported` (HTTP 426 or socket), `unavailable` (HTTP 503) and `internal-error` (HTTP 500 or socket).

Edges:

- E1. A missing, wrong or expired startup token returns 401 `unauthenticated` and creates no session.
- E2. An HTTP command or pass request with a bad session token returns 401 `unauthenticated`.
- E3. A socket with a missing, expired or revoked pass gets HTTP 401 `unauthenticated` and does not open.
- E4. Session expiry or replacement closes an open socket. The next request gets `unauthenticated`.
- E5. A command or subscribe missing a scope gets `scope-denied` with `details.required_scope`.
- E6. An unknown operation or malformed payload gets `invalid-request` and no state changes.
- E7. A malformed socket frame gets `invalid-request` and the server closes the socket.
- E8. An oversized HTTP body or socket frame gets `payload-too-large`, status 413 or a closed socket.
- E9. A version other than 1 gets HTTP 426 or an error frame then closed socket, with tag `version-unsupported`.
- E10. A cursor ahead of the latest sequence or older than the replay window gets a fresh snapshot and live updates. A malformed cursor gets `invalid-request`.
- E11. A repeated command id for an accepted ordinary thread command returns its stored reply. A stored rejection returns its error. A queue-start repeat may start queued work. Other targets get `conflict`.
- E12. A rejected domain command returns an error envelope with a basic tag, safe message and `details.reason`. It changes no domain state. It stores a rejection record when the rules record one.
- E13. A subscription or history page for an unknown thread gets `not-found` with `details.reason` of `unknown-thread`.
- E14. An invalid older page token gets `invalid-request` with `details.reason` of `invalid-cursor`.
- E15. The client skips an unknown thread event or activity item type and advances its cursor. Later updates still apply.
- E16. A slow subscription stalls or fails with a resumable error. The socket stays open.
- E17. An empty environment catalog snapshot has empty lists and cursor 0.
- E18. An idle disconnect keeps the session. Reconnect belongs to area 14.
- E19. A pass request above the session limit gets `conflict` with `details.reason` of `too-many-passes`. The server issues no pass.

## Acceptance criteria

- A1. (B1, B2, B3, B4, E9) Test path prefix, envelope, unknown fields and wrong version. Confirm status 426 and a closed socket.
- A2. (B5, B6, B7, E7, E8, E16) Test large bodies, large frames, malformed JSON and a slow subscription. Confirm tags, 413, closed sockets, a stalled or failed subscription and an open socket.
- A3. (B8, B9, B10, B11, B12, E6, E11, E12) Send HTTP commands and inspect replies. Confirm cursor, stored reply, stored rejection, queue-start repeat, conflict and domain errors.
- A4. (B13, B14) Read the card before and after readiness. Confirm 503 with retry-after one and 200 with the card.
- A5. (B15, B16, B17, E1) Start sessions with good and bad startup tokens. Confirm one session, scopes, expiry and 401.
- A6. (B18, B19, B23, E4) Start a second session with the first socket open. Confirm old token fails and old socket closes.
- A7. (B20, B21, B22, E2, E3) Open two sockets with one pass. Try bad passes and tokens. Confirm lifetime, binding and 401.
- A8. (B24, B25, B26, B27, E5) Call operations with a full and narrowed session. Confirm full session scopes, slice call scopes, details and no state change.
- A9. (B28, B29, B30, B31, E13) Subscribe to catalog and one thread. Confirm snapshot, records, cursors and unknown-thread.
- A10. (B32) Subscribe with and without `stream_text`. Confirm chunks arrive only when asked with the listed fields.
- A11. (B33, B35, E10) Resume from last and old cursors. Confirm replay and snapshot fallback.
- A12. (B34) Unsubscribe and force a stream error. Confirm no unsubscribe reply, error frame and open socket.
- A13. (B36, E14, E15, E17, E18) Test history pages, an unknown thread event or activity item type, an empty catalog and an idle disconnect. Confirm errors, skip, cursor 0 and session life.
- A14. (B37, E19) Open 64 live passes for one session and request one more. Confirm the last request gets `conflict` with `details.reason` of `too-many-passes` and no pass.

## Open questions

- Q1. What byte limit should one WebSocket frame have? Owner lane: build. Blocking requirements: B5, E8. Current default: 8 MiB. Status: open.
- Q2. Should the catalog snapshot include retired threads? Area 09 waits for the retired thread section. Owner lane: spec lane for area 09. Blocking requirement: B30. Current default: an empty list. Status: open.
- Q3. Should the local desktop session use the 30 day lifetime? Owner lane: Owner. Blocking requirement: B18. Current default: 30 days. Status: answered.
- Q4. Should the replay bounds keep these values? Owner lane: build. Blocking requirement: B35. Current default: 1,000 events and 8 MiB for catalog, 128 events and 1 MiB for thread. Status: open.
