# 02 Wire protocol

## Purpose

The wire protocol exposes one server to clients. Clients open an access session and read state from snapshots and ordered update streams. Clients send commands over HTTP and get replies or typed errors. Slice 1 uses one local client and one loopback server. Slice 2 adds Network mode, remote sessions and access management.

## Scope and out of scope

In scope for Slice 1:

- Loopback HTTP and WebSocket transport, envelope, framing and limits.
- Local desktop session, connection pass, local scopes and socket channel.
- Catalog stream, thread update channel, snapshots, updates and cursor resume.
- Replay bounds, snapshot fallback, thread history page, error tags and environment card route.

- Network mode calls, remote sessions, proof tokens, session renewal and own session read.
- Connection pass and socket for a remote session, `sessions-read` and `sessions-manage` scopes.
- Access invitation create and revoke, access session revoke, revoke other sessions and the access stream.

Waiting for later specs and areas:

- Device approval, browser sessions, cookies, command line sessions, media passes, other session methods and calls between environments wait for `18-environments-and-access.md`.
- Sign-in for outside tool clients, OAuth for outside clients and the tool endpoint wait for `22-tool-gateway-and-secrets.md`.
- Later area scopes and operations wait for `17-terminals-and-previews.md`, `19-git-and-checkpoints.md`, `20-pull-requests-and-issues.md`, `23-scheduling-and-workflows.md`, `24-usage-accounting.md` and `25-observability-and-policy.md`.
- HTTP snapshots, conditional caching, compact payloads and deferred history windows wait for a later part of this area.
- Client cursor handling, reconnect, cache and local state wait for `14-interface-state-and-sync.md`.

Out of scope for this area:

- Startup, state home, card fields and startup token validation belong to `01-environment-runtime.md`.
- Event log, projections and repeat-safe command records belong to `03-durable-state.md`.
- Domain operations and payloads belong to their area specs.
- Outside DPoP in Slice 2, no outside protocol runs here. The Agent Client Protocol belongs to areas 05 and 06.

## Actors

- Person. User at the desktop app.
- Client. Program that speaks the wire protocol. The desktop app is first. A client on another machine is also a client.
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

`00-overview.md` defines shared terms Snapshot, Cursor, Local desktop session, Remote session, Invitation code, Possession key and Proof token.

## Behaviour

### Transport and envelope

- B1. The server serves HTTP/1.1 and WebSocket on one loopback listener under `/v1/`. Slice 2 extends the listener to Network mode under B38.
- B2. Each HTTP body and WebSocket text frame holds one UTF-8 JSON envelope with `version`, `kind`, `id`, `name` and `payload`.
- B3. Version is 1. Another version gets tag `version-unsupported`, HTTP 426 and a closed socket. A close frame carries no code or reason that a client acts on. It has no meaning beyond the error frame.
- B4. Clients ignore unknown fields.
- B5. HTTP bodies are at most 1 MiB and socket frames at most 8 MiB. Oversize gets tag `payload-too-large`, HTTP 413 or a closed socket. The close follows B3.
- B6. Malformed JSON gets tag `invalid-request`. A malformed socket frame closes the socket. The close follows B3.
- B7. Each subscription has its own output window of at most 1,000 waiting items and 8 MiB of serialized item bytes. The limits cover one subscription, not the whole socket. An item counts from when the server queues it for that subscription until the server writes its frame to the socket. An item that would put waiting items above 1,000 or waiting bytes above 8 MiB fails that subscription with a resumable error. The item that would overflow is not sent. A newer catalog row for the same project or thread replaces an older waiting row for it. The older row stops counting, and an older row never replaces a newer one. The socket stays open and other subscriptions continue.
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
- B17. The reply carries session token, scopes and expiry. The session token is a Bearer credential. A remote session token is bound to its possession key under B39.
- B18. A local desktop session lasts 30 days.
- B19. A new session replaces the active session. The old token fails with `unauthenticated` and old sockets close. This rule covers only the local desktop session in Slice 2.
- B20. Pass request is HTTP POST `/v1/session/pass` with `Authorization: Bearer`. The reply has `pass` and `expires_at`. A pass lasts five minutes. A remote session pass request uses its DPoP session token and a proof token under B48.
- B21. WebSocket `/v1/socket` needs a valid pass for a valid session. A bad pass or session gets HTTP 401 `unauthenticated`. A remote session socket open also needs a proof token under B49.
- B22. A pass binds the socket to its session and scopes. One pass can open more than one socket until it expires or its session ends. The handshake adds no scope. A remote session pass also binds its possession key under B48.
- B23. Session expiry or replacement closes its sockets and refuses its token with `unauthenticated`. The close follows B3.

### Scopes

- B24. Every operation names its scopes. The server checks them before a command or subscribe.
- B25. A missing scope gets tag `scope-denied` and names the scope. Nothing changes and no stream opens.
- B26. The local desktop session holds every scope the server grants.
- B27. Slice 1 calls need `state-read`, `state-operate`, `settings-update`, `providers-configure` and `files-read`.

### Streams and cursors

- B28. Subscribe carries a unique subscription id, stream name and optional cursor. The streams are `catalog` and `thread`, and `thread` carries a thread id. Slice 2 adds the `access` stream under B59.
- B29. A snapshot comes first, then updates in ascending cursor order. Cursor equals the last event sequence in the message. The `access` stream uses a revision instead of a cursor under B59.
- B30. Catalog snapshot has cursor, projects, active threads and retired threads. The list is present and empty in Slice 1. Updates report project or thread change or removal with location. A catalog update may have no change. With sparse catalog rows, the server sends a cursor only update when a change moves the cursor but changes no visible row field.
- B31. Thread snapshot has cursor, projection, optional older_page_token and has_older_items. Thread updates carry one committed thread event.
- B32. The server sends text chunks only when `stream_text` is set. A chunk has cursor, target_kind, target_id, offset, chunk and recorded_at. Optional fields are final, updated_at and pair_updated_at.
- B33. Resume sends the last cursor. Thread resume replays missed updates above it then continues live. Catalog resume may send current rows for changed items instead of updates. If replay cannot fill the gap, the server sends a fresh snapshot then live updates.
- B34. Unsubscribe stops a stream with no reply. A stream error ends the subscription, keeps the socket open and uses the same id and name.
- B35. The server bounds catalog replay by 1,000 events and 8 MiB. It may send current rows for changed items, else a fresh snapshot. The server bounds thread replay by 128 events and 1 MiB, else a fresh snapshot.
- B36. HTTP GET `/v1/threads/{thread_id}/history` with an opaque cursor returns items, next_cursor and has_older_items. next_cursor is null when no older items remain.
- B37. A session holds at most 64 live connection passes. A pass request above that limit gets `conflict` with `details.reason` of `too-many-passes` and issues no pass. This limit is a hardening rule of Raktar Code, not baseline behaviour. A normal client asks for one pass for each socket connect, so it does not reach the limit within the five-minute pass life.

### Slice 2: Network mode and remote session start

- B38. In Network mode any reachable client calls the server. Area 01 owns the bind host. Call and scope rights do not depend on caller address.
- B39. Remote session start is HTTP POST `/v1/session/remote-start`, operation `remote-session-start`, with no session. Payload has `invitation_code`, optional `scopes`, `label`, `device_kind`, `operating_system` and a proof under B40. Reply has `session_token`, `scopes`, `token_expires_at`, `expires_at`. It binds the proof key and replaces no session.
- B40. The server opens no remote session without a proof token. A call without one gets 401 `unauthenticated` with `details.reason` of `proof-required` and spends no code. This is a rule of Raktar Code, not baseline behaviour.
- B41. Start checks scopes, proof, then code. It spends the code when code, key binding and scope overlap pass. It records the proof id after spend. A repeat fails under E21 and leaves the code spent.
- B42. Omitted `scopes` grants all invitation scopes. Named scopes grant the invitation intersection, without duplicates. The server drops ungranted and unknown names. If none remains, E22 applies.
- B43. Environment card, Session start, Remote session start and Own session read need no session. Own read returns `authenticated` false without a session. Other calls without a session get 401 `unauthenticated`.

### Slice 2: Proof tokens and session life

- B44. Start, renewal, remote HTTP calls and remote socket opens carry a proof token. Local desktop sends its Bearer token only. The proof binds method, address without query, key, unique id and time within 300 seconds. Renewal and remote HTTP calls bind the session token hash. Socket open binds the pass hash. Start binds no hash. The private key stays on the client.
- B45. A bad proof never falls back to a plain token. A remote token as plain Bearer gets 401 `unauthenticated` with `details.reason` of `wrong-proof`. Proof failures are in E21 and E23.
- B46. A remote token lasts one hour. A remote session ends 30 days after start or renewal. Use does not move the end. Renewal extends the session by 30 days with a new one-hour token. Old tokens last until their own end. Local desktop keeps 30 days and no renewal.
- B47. Session renewal is HTTP POST `/v1/session/renew`, operation `session-renewal`. Payload has `session_token` and a proof, no `scopes`. The token may be expired. Reply has new `session_token`, same `scopes`, `token_expires_at`, `expires_at`. It needs an active remote session and its bound key.
- B48. Renewal keeps open sockets open with the same scopes. Sockets stay open after the one-hour token ends. Failed renewal changes no end and consumes no proof id.

### Slice 2: Remote pass, socket and secrets

- B49. A remote session gets a pass from B20 with its token and a proof. The pass lasts five minutes and binds session, scopes and key.
- B50. Remote socket open carries the pass and a fresh proof from the session key. It binds GET, socket address and pass hash under B44. One pass opens many sockets with fresh proofs. Bad proof opens no socket per E21.
- B51. Session token and invitation code never appear in an address. The pass appears as `pass`. A proof may travel in a header or address, a build choice of Raktar Code. The server never logs an invitation code, session token, pass or proof token. Each appears only in its issuing reply.

### Slice 2: Access calls and stream

- B52. Access invitation create is HTTP POST `/v1/access/invitations`, operation `access-invitation-create`, scope `sessions-manage`. Payload may carry `label`, `scopes`, `bind_to_caller_key` true. Reply has `invitation_id`, `invitation_code`, `expires_at`, optional `label`. The code appears only here.
- B53. Invitation scopes must be ones the caller holds. Failures follow E24. Omitted `scopes` grants the area 18 default. With `bind_to_caller_key` true only the caller key redeems the code. A wrong key leaves a bound code usable.
- B54. Access invitation revoke is HTTP POST `/v1/access/invitations/revoke`, operation `access-invitation-revoke`, scope `sessions-manage`. Payload has `invitation_id`. Reply has `revoked` boolean. E24 covers unknown, used, expired or revoked. Revoke stops code use and removes it from the access stream.
- B55. Access session revoke is HTTP POST `/v1/access/sessions/revoke`, operation `access-session-revoke`, scope `sessions-manage`. Payload has `access_session_id`. Reply has `revoked` boolean. E25 covers unknown ends and self revoke. A caller with `sessions-manage` may revoke the local desktop session. Another key ends all sessions with that key and its unspent bound invitations. Other targets end only that session.
- B56. Other access sessions revoke is HTTP POST `/v1/access/sessions/revoke-others`, operation `other-access-sessions-revoke`, scope `sessions-manage`. Empty payload. Reply has `ended_count`. It ends all sessions except the caller and revokes open invitations not bound to the caller key.
- B57. Revoke closes ended sockets at once and refuses tokens. Open access streams get removal updates. An ended session next call gets 401 `unauthenticated`, `revoked-access`. The socket closes with its stream.
- B58. Own session read is HTTP GET `/v1/session/own`, operation `own-session-read`, no scope. A valid session returns `authenticated` true, `access_session_id`, `scopes`, `expires_at`. Otherwise it returns false, including bad proof.
- B59. Access stream is subscription stream `access`, scope `sessions-read`, no cursor, snapshot first. Snapshot has `revision`, `invitations`, `sessions` of open invitations and active sessions. A session record has `current`, true for the caller. Updates have `revision`, `kind` `invitation` or `session`, `type` `added`, `changed` or `removed`, and record or id. No message carries invitation code, session token, pass, proof token or key.

### Stream completion marker

- B60. A client asks for a marker with `wait_for_marker` true in the subscribe payload. The server sends no marker without it. Only the `catalog` and `thread` streams send a marker. After the snapshot, the replay or both, and before live updates, the server sends a `marker` frame. A catalog marker after a replay carries `cursor` as the verified end sequence. A catalog marker after a snapshot carries no `cursor`. A thread marker carries no `cursor`. A resume at the cursor with nothing to replay gets a bare marker. Catch up is complete at the marker.

## States and transitions

Local desktop session states are Active, Replaced and Expired. Active works. Replaced and Expired revoke the session. New to Active on a successful start. Active to Replaced on a new session. Active to Expired at expiry. Replaced or Expired ends bound sockets.

Remote session states are Active, Revoked and Expired. Start makes Active, revoke makes Revoked, end makes Expired. Revoked or Expired refuses the token and ends sockets. A remote session never moves to Replaced.

Connection pass states are Valid and Invalid. New to Valid on issue. Valid to Invalid at pass expiry or session end.

Subscription states are Idle, Catching Up, Live and Ended. Idle to Catching Up on subscribe. Catching Up to Live after snapshot or replay. Live or Catching Up to Ended on unsubscribe, stream error or socket close.

## Data

### Envelope

- `version`: integer, required, visible. Always 1.
- `kind`: string, required, visible. `command`, `reply`, `error`, `subscribe`, `unsubscribe`, `snapshot`, `update` or `marker`.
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
- `session_token`: string, required, secret, visible. The session credential. A local desktop session uses it as a Bearer credential. A remote session uses it with a proof token.
- `scopes`: list of strings, required, visible. Granted scopes.
- `expires_at`: timestamp, required, visible. Session or pass expiry.
- `pass`: string, required, secret, visible. Short-lived socket credential.

### Stream records

- Catalog snapshot: `cursor`, `projects`, `threads` and `retired_threads`. Required and visible. `retired_threads` is present and empty in Slice 1.
- Catalog update: `cursor` and optional `change`. `change` has `type`, optional `location` of `active` or `archived`, and the record or id. A cursor only update has `cursor` and no `change`.
- Thread snapshot: `cursor`, `projection` and optional `older_page_token` and `has_older_items`. Visible.
- Thread update: `cursor` and one `event` or one `text_chunk`.
- `text_chunk`: `target_kind` string (`message`, `activity_item` or `plan`), `target_id` string, `offset` integer, `chunk` string and `recorded_at` timestamp. Required and visible.
- `text_chunk` extras: `final` boolean marks the last chunk. `updated_at` timestamp and `pair_updated_at` timestamp mark updates for the target and its paired activity item. Optional and visible.
- History page reply: `items`, `next_cursor` and `has_older_items`. Required and visible.
- Marker record: optional `cursor` integer. Visible. Present on a catalog marker after replay. Absent on a snapshot marker and a thread marker.

### Slice 2: Remote session and access records

All fields below are visible and required unless marked optional.

- `invitation_code`: string, secret. Shown once in the create reply. Area 18 owns its digest rule.
- `invitation_id`: string. Access invitation id.
- `proof_token`: string, secret. Request proof, never stored or returned.
- `access_session_id`: string. Access session id.
- `token_expires_at`: timestamp. Session token end.
- `label`: string, optional. Invitation or client label.
- `device_kind`: string, optional. Client device kind.
- `operating_system`: string, optional. Client operating system.
- `revoked`: boolean. True when the call ended the record.
- `ended_count`: integer. Ended session count.
- `authenticated`: boolean. True when Own session read finds a valid session.
- `current`: boolean. True on the caller session record.
- `revision`: integer. Access snapshot is 1 and each update adds one.
- Access snapshot: `revision`, `invitations`, `sessions`. Empty lists when none. Area 18 defines records.
- Access update: `revision`, `kind` (`invitation` or `session`), `type` (`added`, `changed` or `removed`), `record` or `id`.

Domain record fields come from area specs. Internal storage rows never appear in a message.

## Messages and protocols

Raktar Code names every envelope, stream and error field. Domain areas name command payload fields. Encoding is UTF-8 JSON with content type `application/json`.

- Environment card: client to server, HTTP GET `/v1/environment/card`. Reply is status 200 with a reply envelope, early 503 with `Retry-After: 1` or an error envelope.
- Session start: client to server, HTTP POST `/v1/session/start` with kind `command` and `startup_token`. Reply carries `session_token`, `scopes` and `expires_at`, or an error.
- Connection pass: client to server, HTTP POST `/v1/session/pass` with `Authorization: Bearer`. Reply carries `pass` and `expires_at`, or an error.
- Socket open: client to server, WebSocket upgrade `/v1/socket` with the `pass` query parameter. Server binds the socket or returns 401 with an error.
- Command: client to server, HTTP POST `/v1/commands` with kind `command`, command id in `id` and operation in `name`. Reply carries the same id and name and a `cursor`, or an error.
- History page: client to server, HTTP GET `/v1/threads/{thread_id}/history` with `cursor`. Reply carries `items`, `next_cursor` and `has_older_items`.
- Subscribe: client to server, socket kind `subscribe`, subscription id in `id` and `catalog`, `thread` or `access` in `name`. Payload has optional `cursor`, `thread_id`, `stream_text` and `wait_for_marker`. Reply is a snapshot, update, marker or error frame.
- Unsubscribe: client to server, socket kind `unsubscribe` with the subscription id. No reply.
- Snapshot, update, marker and error: server to client, socket kinds `snapshot`, `update`, `marker` and `error` with subscription id and stream name. Snapshot carries a stream record. Update carries a change. Marker carries its record. Error carries the error record.

### Slice 2: Remote sessions and access

- Remote session start: client to server, HTTP POST `/v1/session/remote-start`, operation `remote-session-start`. See B39.
- Session renewal: client to server, HTTP POST `/v1/session/renew`, operation `session-renewal`. See B47.
- Own session read: client to server, HTTP GET `/v1/session/own`, operation `own-session-read`. See B58.
- Access invitation create: client to server, HTTP POST `/v1/access/invitations`, operation `access-invitation-create`. See B52.
- Access invitation revoke: client to server, HTTP POST `/v1/access/invitations/revoke`, operation `access-invitation-revoke`. See B54.
- Access session revoke: client to server, HTTP POST `/v1/access/sessions/revoke`, operation `access-session-revoke`. See B55.
- Other access sessions revoke: client to server, HTTP POST `/v1/access/sessions/revoke-others`, operation `other-access-sessions-revoke`. See B56.
- Access stream: client to server, socket kind `subscribe` with subscription id and `access` in `name`. Payload is empty, any cursor ignored. See B59.
- Proof tokens: DPoP (RFC 9449), https://www.rfc-editor.org/rfc/rfc9449. Raktar Code uses its own field names and paths. Proof transport is a build choice of Raktar Code.

Outside the DPoP proof token standard, this area uses no outside protocol. The Agent Client Protocol belongs to areas 05 and 06.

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
- E16. A slow subscription stalls or fails with a resumable error at the B7 overflow point. Other subscriptions on the socket continue. The socket stays open.
- E17. An empty environment catalog snapshot has empty lists and cursor 0.
- E18. An idle disconnect keeps the session. Reconnect belongs to area 14.
- E19. A pass request above the session limit gets `conflict` with `details.reason` of `too-many-passes`. The server issues no pass.
- E20. An expired session token returns 401 `unauthenticated`, `expired-session`. A revoked token gets `revoked-access`. A missing or bad token gets `invalid-session`.
- E21. A proof failure gets 401 `unauthenticated`. Missing proof gets `proof-required` (B40 for start). Bad syntax, signature, key, method, address or hash gets `wrong-proof`. Time outside 300 seconds gets `proof-time-window`. A repeated id gets `proof-replayed`. All preserve the code except the repeated id under B41.
- E22. Remote start with an empty or invalid scope list gets 400 `invalid-request`, `bad-scope`. A request naming only ungranted scopes gets 400 `invalid-request`, `scope-outside-grant`. Both leave the code usable. An unknown, expired, used, revoked or wrong-key code gets 401 `unauthenticated`, `invalid-invitation`. A wrong key leaves a bound code usable by its key.
- E23. Renewal with `scopes` gets 400 `invalid-request`, `bad-scope`. An unknown token, wrong key or local desktop token gets 401 `unauthenticated`, `invalid-session`. A revoked session gets `revoked-access`. An ended session gets `expired-session`. A repeated proof gets `proof-replayed` and no extension.
- E24. Invitation create with a scope the caller lacks gets 403 `scope-denied` with `details.required_scope`. Empty, duplicate or unknown scopes get 400 `invalid-request`, `bad-scope`. Binding with no caller key gets 400 `invalid-request`, `caller-key-required`. Revoking an unknown, used, expired or revoked invitation returns 200, `revoked` false.
- E25. Access session revoke of an unknown or ended session returns 200, `revoked` false. Revoking the caller session gets 409 `conflict`, `own-session`, and stays active.
- E26. Revoke other access sessions races a remote session start. The start creates no session and gets 401 `unauthenticated`, `revoked-access`. The code is spent.
- E27. A remote socket open with a bad or missing proof gets 401 `unauthenticated` under E21 and opens no socket.
- E28. A well-formed socket frame has a kind that the socket does not take, such as `command` or `reply`. The server sends an `error` frame with tag `invalid-request`, the same `id` and `name`, and keeps the socket open. Other subscriptions continue. This is a build choice of Raktar Code, not baseline behaviour.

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
- A15. (B38, B39, B40, B41, B42, B43, E20, E21, E22) Call a Network mode server. Try no-session calls and remote starts with good and bad proofs, scopes and codes. Check replies, order, code use, scopes and reasons.
- A16. (B44, B45, E21, E27) Send proofs to start, renewal, HTTP calls and sockets. Check bindings, time window, replay, missing proof and no plain fallback.
- A17. (B46, B47, B48, E23) Renew before and after token expiry. Check token and session ends, old token, socket, bad renewal and end.
- A18. (B49, B50, B51, E27) Request passes and open sockets. Check five-minute pass, key binding, fresh proof, 401, addresses and logs.
- A19. (B52, B53, B54, B55, B56, B57, E24, E25, E26) Create and revoke invitations and sessions. Check scopes, binding, fanout, sockets, stream updates, count, race and replies.
- A20. (B58, B59) Read own session with and without a session. Subscribe to access stream. Check auth states, snapshot, updates, `current` and no secrets.
- A21. (E28) Send a well-formed socket frame with a kind the socket does not take. Confirm `invalid-request`, same id and name, and an open socket.
- A22. (B60) Subscribe to catalog and thread with and without `wait_for_marker`. Confirm no marker when absent and marker order, `cursor` and bare resume cases when present.
- A23. (B30) Apply a catalog cursor only update. Confirm the cursor advances and no row changes.

## Open questions

- Q1. What byte limit should one WebSocket frame have? Owner lane: build. Blocking requirements: B5, E8. Current default: 8 MiB. Status: open.
- Q2. Should the catalog snapshot include retired threads? Area 09 waits for the retired thread section. Owner lane: spec lane for area 09. Blocking requirement: B30. Current default: an empty list. Status: open.
- Q3. Should the local desktop session use the 30 day lifetime? Owner lane: Owner. Blocking requirement: B18. Current default: 30 days. Status: answered.
- Q4. Should the replay bounds keep these values? Owner lane: build. Blocking requirement: B35. Current default: 1,000 events and 8 MiB for catalog, 128 events and 1 MiB for thread. Status: open.
