# 02 Wire protocol

## Purpose

The wire protocol exposes one server to clients. Clients open an access session and read state from snapshots and ordered update streams. Clients send commands over HTTP and get replies or typed errors. Slice 1 uses one local client and one loopback server. Slice 2 adds Network mode, remote sessions and access management.

## Scope and out of scope

In scope for Slice 1:

- Loopback HTTP and WebSocket transport, envelope, framing and limits.
- Local desktop session, connection pass, local scopes and socket channel.
- Catalog stream, thread update channel, snapshots, updates and cursor resume.
- Replay bounds, snapshot fallback, thread history page, error tags and environment card route.

In scope for Slice 2:

- Network mode calls, remote sessions, proof tokens, session renewal and own session read.
- Connection pass and socket for a remote session, `sessions-read` and `sessions-manage` scopes.
- Access invitation create and revoke, access session revoke, revoke other sessions, the end of the own session and the access stream.

Waiting for later specs and areas:

- Device approval, browser sessions, cookies, command line sessions, media passes, other session methods and calls between environments wait for `18-environments-and-access.md`.
- An invitation that only one possession key can redeem waits for area 18 in `18-environments-and-access.md`.
- Sign-in for outside tool clients, OAuth for outside clients and the tool endpoint wait for `22-tool-gateway-and-secrets.md`.
- Later area scopes and operations wait for `17-terminals-and-previews.md`, `19-git-and-checkpoints.md`, `20-pull-requests-and-issues.md`, `23-scheduling-and-workflows.md`, `24-usage-accounting.md` and `25-observability-and-policy.md`.
- HTTP snapshots, conditional caching, compact payloads and deferred history windows wait for a later part of this area.
- An update that carries only the changes of the provider records waits for a later part of this area.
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
- Frame. One HTTP body, one WebSocket text message or one WebSocket ping or pong frame.
- Local scope set. Scopes the server grants to a local session.
- Error tag. Stable kebab-case error name.
- Command id. Envelope `id` of a state-changing command. A retry reuses it.
- Subscription id. Envelope `id` of a subscribe frame.

`00-overview.md` defines shared terms Snapshot, Cursor, Local desktop session, Remote session, Invitation code, Possession key and Proof token.

## Behaviour

### Transport and envelope

- B1. The server serves HTTP/1.1 and WebSocket on one loopback listener under `/v1/`. Slice 2 extends the listener to Network mode under B38.
- B2. Each HTTP body and WebSocket text frame holds one UTF-8 JSON envelope with `version`, `kind`, `id`, `name` and `payload`. The form of the frames of a split snapshot under B184 is a build choice.
- B3. Version is 1. Another version gets tag `version-unsupported`, HTTP 426 and a closed socket. A close frame carries no code or reason that a client acts on. It has no meaning beyond the error frame.
- B4. Clients ignore unknown fields.
- B5. HTTP bodies are at most 1 MiB and socket frames at most 8 MiB. Oversize gets tag `payload-too-large`, HTTP 413 or a closed socket. The close follows B3. The bound for an HTTP body holds for a request. A reply can be larger, such as a history page under B200 and B201, and B223 gives its bound. The size of a request and the larger reply are baseline behaviour.
- B6. Malformed JSON gets tag `invalid-request`. A malformed socket frame closes the socket. The close follows B3.
- B7. Each subscription has its own output window of at most 1,000 waiting items and 8 MiB of serialized item bytes. The window counts live updates only. The snapshot, the replay and the marker do not count in it. B183 to B187 state the rules for them. The limits cover one subscription. B171 to B177 limit the sum for the whole socket and state the error. An item counts from when the server queues it for that subscription until the socket takes its frame. The baseline counts an item until the client has taken it. This protocol has no such reply, so the end point is a build choice of Raktar Code. An item that would put waiting items above 1,000 or waiting bytes above 8 MiB fails that subscription with a resumable error. The item that would overflow is not sent. A newer catalog row for the same project or thread replaces an older waiting row for it. The older row stops counting, and an older row never replaces a newer one. The socket stays open and other subscriptions continue.
- B8. Commands and reads use HTTP. Subscriptions, snapshots and updates use the WebSocket channel.
- B9. A state-changing command is HTTP POST `/v1/commands` with kind `command`. Its envelope `id` is its command id.
- B10. A command gets one reply or error with the same `id` and `name`. A reply carries the cursor after commit.
- B11. Repeat safety follows `03-durable-state.md`. An accepted ordinary thread command repeats its stored reply. A stored rejection repeats its error. Other targets get `conflict`. `03-durable-state.md` B47 gives one exception, for an accepted command id with another command name.
- B12. Domain areas name command operations and payloads.

### Environment card

- B13. HTTP GET `/v1/environment/card` returns status 200 with a reply envelope holding the environment card. It needs no session.
- B14. Early startup returns status 503 with `Retry-After: 1` and tag `unavailable`.

### Local desktop session and connection pass

- B15. Session start is HTTP POST `/v1/session/start`. The payload carries the area 01 startup token.
- B16. The server validates the token under area 01 and creates one local desktop session with the local scope set.
- B17. The reply carries session token, scopes and expiry. The session token is a Bearer credential. A remote session token is bound to its possession key under B45.
- B18. A local desktop session lasts 30 days.
- B19. A new session replaces the active session. The old token fails with `unauthenticated` and old sockets close. This rule covers only the local desktop session in Slice 2.
- B20. Pass request is HTTP POST `/v1/session/pass` with `Authorization: Bearer`. The reply has `pass` and `expires_at`. A pass lasts five minutes. A remote session pass request uses its session token and a proof token under B85.
- B21. WebSocket `/v1/socket` needs a valid pass for a valid session. A bad pass or session gets HTTP 401 `unauthenticated`. A remote session socket open also needs a proof token under B88. The refusal of a socket open is an error envelope, as on each other HTTP route. Its name is `socket` and its id is null. This form is a build choice of Raktar Code.
- B22. A pass binds the socket to its session and scopes. One pass can open more than one socket until it expires or its session ends. The handshake adds no scope. A remote session pass also binds its possession key under B87. An expired pass opens no new socket, and an open socket stays open. B23 says when a socket closes.
- B23. Session expiry or replacement closes its sockets and refuses its token with `unauthenticated`. The close follows B3.

### Scopes

- B24. Every operation names its scopes. The server checks them before a command or subscribe.
- B25. A missing scope gets tag `scope-denied` and names the scope. Nothing changes and no stream opens.
- B26. The local desktop session holds every scope the server grants.
- B27. Slice 1 calls need `state-read`, `state-operate`, `settings-update`, `providers-configure` and `files-read`.

### Streams and cursors

- B28. Subscribe carries a unique subscription id, stream name and optional cursor. The streams are `catalog` and `thread`, and `thread` carries a thread id. Slice 2 adds the `access` stream under B132. A Slice 1 clarification adds the environment profile stream named `environment` under B148.
- B29. A snapshot comes first, then updates in ascending cursor order. Cursor equals the last event sequence in the message. The `access` stream uses a revision instead of a cursor under B132.
- B30. Catalog snapshot has cursor, projects, active threads and retired threads. B209 says which retired threads the list holds. Updates report project or thread change or removal, and B210 gives the location of a thread. A catalog update may have no change. When a change moves the cursor but changes no visible row field, the server may send a cursor only update in place of the row. The choice between the two forms is a build choice, and a client accepts both.
- B31. Thread snapshot has cursor, projection, optional older_page_token and has_older_items. Thread updates carry one committed thread event.
- B32. The server sends text chunks only when `stream_text` is set. A chunk has cursor, target_kind, target_id, offset, chunk and recorded_at. Optional fields are final, updated_at and pair_updated_at. The server makes the chunks from the full text of each step. A chunk holds only the new part. Its offset is the length of the text that the client has, in UTF-16 code units. When the new text does not continue that text, the server sends the item as an update.
- B33. Resume sends the last cursor. Thread resume replays missed updates above it then continues live. Catalog resume may send current rows for changed items instead of updates. If replay cannot fill the gap, the server sends a fresh snapshot then live updates.
- B34. Unsubscribe stops a stream with no reply. A stream error ends the subscription, keeps the socket open and uses the same id and name.
- B35. The server bounds catalog replay by 1,000 events and 8 MiB. It may send current rows for changed items, else a fresh snapshot. The server bounds thread replay by 128 events and 1 MiB, else a fresh snapshot.
- B36. HTTP GET `/v1/threads/{thread_id}/history` with an opaque cursor returns items, next_cursor and has_older_items. next_cursor is null when no older items remain.
- B37. A session holds at most 64 live connection passes. A pass request above that limit gets `conflict` with `details.reason` of `too-many-passes` and issues no pass. This limit is a hardening rule of Raktar Code, not baseline behaviour. A normal client asks for one pass for each socket connect, so it does not reach the limit within the five-minute pass life.

### Slice 2: Network mode and calls without a valid session

- B38. In Network mode the server accepts calls from any client that can reach a network address of the environment. Area 01 owns the bind host.
- B39. Call rights and scope rights do not depend on the caller address. The tool endpoint has its own rule for the address in `22-tool-gateway-and-secrets.md` B132.
- B40. Environment card request, Session start, Remote session start, Session renewal and Own session read need no valid session.
- B41. Every other call without a valid session gets HTTP 401 `unauthenticated`.

### Slice 2: Remote session start

- B42. Remote session start is HTTP POST `/v1/session/remote-start` with operation name `remote-session-start`.
- B43. The Remote session start payload carries `invitation_code`, optional `scopes`, `label`, `device_kind` and `operating_system`.
- B44. The Remote session start reply carries `session_token`, `scopes` and `token_expires_at`.
- B45. The new remote session binds to the possession key of the proof token.
- B46. A new remote session replaces no other access session.
- B47. The server opens no remote session without a proof token. A call with no scope fault and no proof token gets HTTP 401 `unauthenticated` with `details.reason` of `proof-required` and spends no code. This is a rule of Raktar Code, not baseline behaviour.
- B48. Remote session start checks the requested scope names first, then the proof token, then the invitation code.
- B49. A present scope list that is empty or has no valid scope name gets HTTP 400 `invalid-request` with `details.reason` of `bad-scope`.
- B50. The start spends the invitation code when the code and the requested scope overlap pass.
- B51. The server records the proof id as used after it spends the invitation code.
- B52. When the call omits `scopes`, the session gets every scope of the invitation.
- B53. When the call names `scopes`, the session gets the named scopes that the invitation also grants, without duplicates.
- B54. The server drops a scope that the invitation lacks.
- B55. The server drops a name that is not a scope name when a valid scope name remains.
- B56. If the call names at least one valid scope and the invitation grants none of them, the start fails. It gets HTTP 400 `invalid-request` with `details.reason` of `scope-outside-grant`. It creates no session and leaves the code usable.
- B57. A failed scope name check leaves a usable invitation code usable. So does a proof check that fails before the server spends the code. A failed code check spends nothing. B59 states the one exception.
- B58. A spent invitation code stays spent.
- B59. The server records the proof id only after it has spent the invitation code under B50. So a call with a repeated proof that passes B50 spends its code too, also a fresh one. It gets HTTP 401 `unauthenticated` with `details.reason` of `proof-replayed`, and no session starts.

### Slice 2: Proof tokens and remote session life

- B60. A client sends a proof token with Remote session start and Session renewal.
- B61. A client sends a proof token with every HTTP call of a remote session and every socket open of a remote session.
- B62. The local desktop session uses its Bearer session token and sends no proof token.
- B63. A proof token binds the HTTP method and the request address without query or fragment.
- B64. A proof token binds the possession key and a unique proof id.
- B65. A proof token binds a time within 300 seconds of the server clock.
- B66. A proof token for a remote HTTP call also binds the digest of the session token.
- B67. A proof token for a socket open also binds the digest of the connection pass.
- B68. A proof token for Remote session start or Session renewal binds no token digest.
- B69. A bad proof never falls back to a plain token. A remote session token sent as a plain Bearer credential gets HTTP 401 `unauthenticated` with `details.reason` of `wrong-proof`. Own session read answers such a call as B131 says.
- B70. A proof token proves that the client holds the possession key bound to the session.
- B71. The private part of the possession key stays on the client.
- B72. A remote session token lasts one hour.
- B73. A remote session ends 30 days after its start or its last renewal. Ordinary use does not move the end.
- B74. Session renewal issues a new one-hour token for the same session and moves the session end to 30 days later.
- B75. The old remote session token works until its own `token_expires_at`.
- B76. A local desktop session keeps its 30-day life and does not renew.
- B77. Session renewal is HTTP POST `/v1/session/renew` with operation name `session-renewal`.
- B78. The Session renewal payload carries an expired or valid `session_token` and a proof token, with no `scopes`.
- B79. The Session renewal reply carries the new `session_token`, the same `scopes` and `token_expires_at`.
- B80. Renewal succeeds only for an active remote session and the possession key bound to it.
- B81. Renewal leaves open sockets open with the same scopes.
- B82. An open socket stays open after the one-hour session token ends.
- B83. The server checks the token, the possession key, a revoke and the end of the session. It uses up the proof id of a renewal only after those checks pass. A renewal that fails one of these checks changes no session end and uses up no proof id.
- B84. A renewal that fails after that step can use up the proof id, so a client sends a new proof token with each try.

### Slice 2: Remote pass, socket and secrets

- B85. A remote session requests a pass with its session token and a proof token.
- B86. The pass lasts five minutes.
- B87. The pass binds the session, its scopes and the possession key.
- B88. A socket open for a remote session carries the pass and a fresh proof token from the session possession key.
- B89. The proof token for a socket open binds the GET method and the socket address.
- B90. One pass can open more than one socket, and each open needs a fresh proof token.
- B91. A bad or missing proof opens no socket under E27.
- B92. A session token and an invitation code never appear in a request address.
- B93. The form of an invitation link belongs to `18-environments-and-access.md`.
- B94. The connection pass appears in the socket request address as the `pass` query parameter.
- B95. A proof token may travel in a header or in the request address, as a build choice of Raktar Code.
- B96. The server never logs an invitation code, session token, pass or proof token.
- B97. The server returns an invitation code, a session token and a pass only in their issuing replies.

### Slice 2: Access calls and access stream

- B98. Access invitation create is HTTP POST `/v1/access/invitations` with operation name `access-invitation-create` and scope `sessions-manage`.
- B99. The Access invitation create payload may carry `label` and `scopes`.
- B100. The Access invitation create reply carries `invitation_id`, `invitation_code`, `expires_at` and optional `label`.
- B101. The caller may put only scopes it holds into a new invitation.
- B102. When the caller omits `scopes`, the server takes the standard grant of `18-environments-and-access.md` B50 as the list. B103 holds for this list too. So the call fails when the caller lacks one scope of the grant. This is baseline behaviour.
- B103. Access invitation create with a scope the caller does not hold gets HTTP 403 `scope-denied` with `details.required_scope`. The field names the first scope of the list that the caller does not hold. When the call names no list, the order is that of the standard grant.
- B104. An empty scope list, a duplicate scope or an unknown scope gets HTTP 400 `invalid-request` with `details.reason` of `bad-scope`. The server makes this check before the check of B103.
- B105. Access invitation revoke is HTTP POST `/v1/access/invitations/revoke` with operation name `access-invitation-revoke` and scope `sessions-manage`.
- B106. The Access invitation revoke payload carries `invitation_id` and its reply carries a `revoked` boolean.
- B107. Access invitation revoke of an unknown, used or revoked invitation returns `revoked` false.
- B108. Access invitation revoke of an expired invitation that nobody used returns `revoked` true.
- B109. A revoked invitation code starts no session.
- B110. The access stream removes an invitation when a caller revokes it and when Remote session start spends its code.
- B111. Access session revoke is HTTP POST `/v1/access/sessions/revoke` with operation name `access-session-revoke` and scope `sessions-manage`.
- B112. The Access session revoke payload carries `access_session_id` and its reply carries a `revoked` boolean.
- B113. Access session revoke replies `revoked` true when the call revokes at least one session that was not revoked before. An expired session that nobody revoked counts. It becomes Revoked, and B125 holds for it. Otherwise it replies `revoked` false, for example for an unknown session.
- B114. A caller cannot revoke its own session. That call gets HTTP 409 `conflict` with `details.reason` of `own-session` and the session stays active.
- B115. A caller with `sessions-manage` can revoke the local desktop session.
- B116. Access session revoke with the same possession key as the session of the caller ends only the target session.
- B117. Access session revoke with another possession key ends every access session with that possession key.
- B118. Access session revoke of a session with no possession key, such as the local desktop session, ends only that session.
- B119. Other access sessions revoke is HTTP POST `/v1/access/sessions/revoke-others` with operation name `other-access-sessions-revoke` and scope `sessions-manage`.
- B120. The Other access sessions revoke payload is empty and its reply carries `ended_count`, the number of sessions that the call revokes. An expired session that nobody revoked counts too.
- B121. Other access sessions revoke ends every access session except the session of the caller, including sessions with the same possession key.
- B122. Other access sessions revoke revokes every open invitation.
- B123. A revoke closes the sockets of each revoked session at once.
- B124. A revoke refuses the token of each revoked session.
- B125. Open access streams receive a removal update for each revoked session.
- B126. The next call of a revoked session gets HTTP 401 `unauthenticated` with `details.reason` of `revoked-access`.
- B127. A socket of a revoked session closes with the session and its stream ends.
- B128. Own session read is HTTP GET `/v1/session/own` with operation name `own-session-read` and no scope.
- B129. With a valid session, Own session read replies `authenticated` true, `access_session_id`, `scopes` and `token_expires_at`.
- B130. Without a valid session, Own session read replies `authenticated` false.
- B131. Own session read returns false for a missing, expired or revoked session and for a bad proof token.
- B132. The access stream is socket subscription stream `access` with scope `sessions-read`.
- B133. The access stream has no cursor and starts with a snapshot.
- B134. The access snapshot carries `revision`, `invitations` and `sessions` for open invitations and active sessions.
- B135. A session record in the access snapshot carries `current`, true for the session of the caller.
- B136. Access updates carry `revision`, `kind` of `invitation` or `session`, `type` of `added`, `changed` or `removed`, and the record or id. An update of the type `added` or `changed` holds the whole record in `record`. An update of the type `removed` holds no record, and its `id` is the invitation id or the access session id.
- B137. Access updates report an invitation added or removed, and an access session added, changed or removed.
- B138. No access snapshot, update or record carries an invitation code, session token, pass, proof token or possession key.

### Slice 1 clarification: Stream completion marker

- B139. A client asks for a marker with `wait_for_marker` true in the subscribe payload.
- B140. The server sends no marker without that request.
- B141. Only the `catalog` and `thread` streams send a marker. The `access` stream sends no marker. The environment profile stream named `environment` sends no marker.
- B142. After the snapshot or the replay, and before live updates, the server sends a `marker` frame.
- B143. A catalog marker after a replay carries `cursor` equal to the verified end sequence.
- B144. A catalog marker after a snapshot carries no `cursor`.
- B145. A thread marker carries no `cursor`.
- B146. A resume at the cursor with nothing to replay gets a bare marker.
- B147. Catch up is complete at the marker.

### Slice 1 clarification: Environment profile stream

- B148. The environment profile stream has the stream name `environment`.
- B149. The environment profile stream needs the scope `state-read`.
- B150. The environment profile stream sends a snapshot first.
- B151. The snapshot carries the environment profile of area 01.
- B152. The snapshot carries the server settings and keyboard bindings of area 15.
- B153. The snapshot carries the provider records and the local agent settings of area 06.
- B154. In Slice 2 the snapshot also carries the reported addresses of area 18.
- B155. After the snapshot, the server sends an update when one of these parts changes. The reported addresses are an exception. They have one late update at most, as `18-environments-and-access.md` B29 and B30 say.
- B156. The update names the part and carries its new value.
- B157. An update of the provider records carries all provider records of the environment, not only the changed ones.
- B158. The form of an environment profile update is a build choice of Raktar Code.
- B159. The environment profile stream has no cursor and no replay.
- B160. After a reconnect, the client subscribes again and gets a fresh snapshot.
- B161. The environment profile stream sends no completion marker.
- B162. In the environment profile snapshot and update, a sensitive environment variable of the local agent shows its name, its sensitive flag and its redacted flag. Its value is secret and never shows.
- B163. In the environment profile snapshot and update, a plain environment variable in the local agent settings keeps its visible value.
- B164. The output window of B7 holds for the environment profile stream. This is a rule of Raktar Code, not baseline behaviour.
- B165. A change of the display name sends an update for the server settings and one for the environment profile. The baseline sends a fresh snapshot instead, so these two updates are a build choice of Raktar Code.
- B166. The environment profile stream also carries the startup report of area 07. It is in the snapshot when the server has made it, and it arrives as an update when the server makes it later.
- B167. The baseline sends the startup report on a stream of its own, so its place on this stream is a build choice of Raktar Code.

### Slice 1 clarification: Keep-alive

- B168. The server answers each ping at once with a pong.
- B169. The server sends a frame on its own when it has written nothing for 20 seconds.
- B170. The form of a ping and a pong is a build choice of Raktar Code. Raktar Code uses the ping and pong frames of the WebSocket protocol. The standard is RFC 6455 at https://www.rfc-editor.org/rfc/rfc6455. A ping frame and a pong frame each count as a frame. A ping frame and a pong frame carry no envelope. The baseline uses small messages of its own socket protocol in their place.

### Slice 2: Limit of the waiting data of one socket

- B171. The frames that wait on one socket hold at most 64 MiB together. This is 67,108,864 bytes. The sum counts the snapshot, the replay and the live updates of each subscription. A frame counts from when the server queues it until the socket takes it. This is a rule of Raktar Code, not baseline behaviour. The baseline has no limit for this sum.
- B172. The limits of B7, B184 and B193 hold for each subscription at the same time, and the server checks them first. One subscription has at most 8 MiB of waiting frames of its snapshot or its replay, and 8 MiB of live updates. A larger snapshot has one waiting frame at a time under B193. So a socket with four subscriptions or fewer never goes above the limit of B171.
- B173. A frame that would put the sum above 64 MiB ends its own subscription. The server does not send this frame. No other subscription ends.
- B174. When a subscription ends under B7 or B173, the server drops its waiting frames. They no longer count. The client loses nothing, because it goes on from the last item that it got. This is a build choice of Raktar Code.
- B175. The subscription ends with an error frame of tag `internal-error`, and `retryable` is true. Its `details.reason` is `window-full` under B7 and `socket-window-full` under B173.
- B176. An error frame, a marker, a ping and a pong count neither for B7 nor for B171. So an error frame always goes out.
- B177. The socket and all other subscriptions stay open. The client subscribes again and resumes from its cursor under B33. On a stream with no cursor it gets a fresh snapshot.

### Slice 2: Limit of the open sockets of one session

- B178. One session has at most 32 open sockets. This holds for the local desktop session and for a remote session. This is a rule of Raktar Code, not baseline behaviour. The baseline has no such limit. The app opens one socket for each connection, so a person does not reach the limit in normal use.
- B179. The server checks this limit at the socket open, after the checks of the pass, the session and the proof token. A socket open above the limit gets HTTP 409 `conflict` with `details.reason` of `too-many-sockets`. The reply comes before the upgrade, so no socket opens.
- B180. The other sockets of the session stay open. The pass stays valid until its own end. A remote session needs a fresh proof token for the next try, because the refused open used up the proof.
- B181. A socket holds its place from the accepted open until it ends. The place becomes free at the moment when the server closes the socket or notices the end of its connection. A client can then open a new socket at once.
- B182. A client that disappears without a close holds its place until the network of the server machine reports the end. This can take some minutes.

### Slice 1 clarification: First frames of a subscription

- B183. The first frames of a subscription are its snapshot or its replay, never both, and then the marker under B139 to B142. The server sends them all before the first live update of this subscription.
- B184. A snapshot of at most 8 MiB is one frame under B5. The server sends a larger one in several frames of at most 8 MiB, and the client shows it after the last one. How the server splits it and how the client joins it is a build choice. The baseline also splits a long message. A replay keeps the bound of B35. A replay of 1,000 events with its marker always fits.
- B185. The server can commit a live update while first frames still wait. The client gets this update after the last first frame, one time, in cursor order and with no gap. On a stream with no cursor the order is the order of the changes.
- B186. Under B7 a newer row can replace an older waiting live row. This is no gap. The replacement holds for live updates only, so a live update never replaces a row of the first frames.
- B187. The updates of B185 count in the window of B7. When they do not fit, the subscription ends under B7 and B175. The client subscribes again. It then gets a replay or a fresh snapshot under B33 and B35.

### Slice 1 clarification: Lag inside the server

- B188. On the catalog stream and the thread update channel, a client gets each update in cursor order and with no gap. Otherwise the subscription ends with the error of B175. A snapshot in the middle of a subscription never comes from a lag inside the server. The way in which the server fills a lag is a build choice. For example, it reads the lost events from the event log, from the cursor of the subscription on. It sends them as live updates, and B187 holds for them.

### Slice 1 clarification: Length of an id

- B189. Each id that a client sends has at most 256 characters after the trim, counted as UTF-16 code units. This holds for an id in an envelope, a path, a query and a payload. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound for these ids.
- B190. A longer id fails under E6 with `invalid-request` and changes nothing. A configured provider id and a repeat id keep the bounds of their own areas. A cursor is no id.

### Slice 1 clarification: Size of a snapshot

- B191. The first page of a thread snapshot holds at most 512 KiB (524,288 bytes) of timeline rows. It always holds the newest row, also when this row alone is larger. The records beside the rows, such as runs and plans, have no such limit. B207 says why 512 KiB stands for the bound of the baseline. B204 to B208 state the other bounds of this page.
- B192. A catalog snapshot has no limit for its size, as in the baseline. It holds every active project and every active thread. The server refuses no snapshot for its size. The baseline can leave some older rows out of it and load them later. That waits for a later part of this area.
- B193. At most one frame of a snapshot above 8 MiB waits at a time. The server queues the next frame only when the socket has taken the frame before it. Each of these frames counts under B171 when the server queues it, and B173 holds for it. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Scope of the streams and the history page

- B194. The streams `catalog` and `thread` need the scope `state-read`. A subscribe without this scope gets an error frame with its subscription id and stream name. The tag is `scope-denied`, and `details.required_scope` holds `state-read`. No snapshot and no update follow. The socket stays open, as B34 says. This is baseline behaviour.
- B195. The history page of B36 needs the scope `state-read`. A request without this scope gets HTTP 403 `scope-denied` with `state-read` in `details.required_scope`. The reply holds no items. This is baseline behaviour.
- B196. The server checks this scope before it looks for the thread. So a session without `state-read` gets the same refusal for a thread that exists and for an unknown thread. E13 holds only for a session with this scope. This is baseline behaviour.

### Slice 1 clarification: Size of a history page

- B197. A history page of B36 holds the newest items that are older than its cursor, with no gap. The reply lists them in timeline order, with the oldest first. This is baseline behaviour.
- B198. The server fills a page from the newest of these items to the oldest, and it stops at the first bound. A page holds at most 1,000 items, 40 runs that a message of a person started, and 300 runs in all. B200 gives the bound in bytes. This is baseline behaviour.
- B199. A run counts on the page that holds the message that started it. So a page that stops at a bound for runs begins with such a message. A steer message that joins a run does not count. This is baseline behaviour. In Slice 1 and Slice 2 a message starts every run. The baseline also counts a run that starts with no message, and such runs wait for a later part.
- B200. The items of a page take at most 2 MiB (2,097,152 bytes) of serialized JSON. An item that would pass this bound goes to the next page. B201 gives the one exception, for an item that is larger than the bound. This is baseline behaviour.
- B201. A page holds at least one item while an older item exists. An item that is larger than the bound of B200 is alone on its page. This is baseline behaviour.
- B202. When no item older than the cursor is a message of a person that started a run, a page holds at most 150 items. The bounds for runs do not hold then. This is baseline behaviour.
- B203. A client cannot ask for a page size. The bounds are the same for every client. This is baseline behaviour.

### Slice 1 clarification: Items of the first page

- B204. The first page of a thread snapshot holds the newest items of the thread, with no gap and with the oldest first. The server fills it from the newest item to the oldest, and it stops at the first bound that the page reaches. This is baseline behaviour.
- B205. The first page holds at most 500 items, 10 runs that a message of a person started, and 150 runs in all. B191 gives the bound in bytes. B199 says where a run counts. So a page that stops at a bound for runs begins with the message that started a run. This is baseline behaviour.
- B206. One more bound comes last, after the bounds of B205 and B191. When the filled page holds no message of a person that started a run, the server keeps only its newest 75 items. This is the case inside one long run and in a thread with no message of a person. This is baseline behaviour.
- B207. An item that would pass the bound of B191 goes to the next older page. The newest item is the one exception, as B191 says. Each item counts one time, with its serialized JSON. The baseline bounds its snapshot at 1 MiB, and its snapshot holds each item two times. So 512 KiB with one count gives the same items when the other records are small. The baseline also counts the other records, for up to one half of its bound, so it never holds more items than this rule. This way to count is a build choice of Raktar Code.
- B208. The older page token of the snapshot starts at the oldest item of the first page, also after B206. So the history page of this token joins the first page with no gap. A client cannot ask for another size of the first page. This is baseline behaviour.

### Slice 1 clarification: Retired threads in the catalog

- B209. The catalog snapshot holds the 25 retired threads of the environment with the newest retired time. A thread with the same retired time as the last of them stays too. The server leaves each older retired thread out. This is baseline behaviour. The baseline keeps an older one in some cases that Slice 1 does not have. These are a pinned, snoozed or moved thread and a thread that still works. They are also a thread above a subagent or a companion thread, and a thread with tasks in another environment. These cases wait with their areas. The baseline also sends the number of the older ones for each project. This number waits with the retired thread section of `09-sidebar-and-threads.md`. The limit holds for the snapshot only. An update can add one more retired thread to the view of the app.
- B210. The location in a catalog update names the list of the thread. The location `active` is for the list `threads`, and `retired` is for the list `retired_threads`. The server sends `retired` when a thread retires, and `active` when a message brings it back. Each other update of a retired thread has the location `retired` too, also its removal. The location `archived` is for an archived thread, and no update of Slice 1 has it. The baseline keeps the active and the retired threads in one list and marks a retired thread in its row. The own list and the location `retired` are a build choice of Raktar Code.

### Slice 1 clarification: Routes of the reads

- B211. Repository state read, File diff read and File content read are no commands, because they change nothing. Each one has a route of its own, and its operation name follows the rule for `name` in Data. The method, the path and the place of the request fields are a build choice. The reply is an envelope of the kind `reply` or `error`, as on the other routes. Each other read message of an area spec that no table of this spec names is such a read too. One is the Provider record read of `06-provider-onboarding.md`. A failed read gets an error envelope. The reason of the area spec stands in `details.reason`. The tag that belongs to a reason is a build choice.

### Slice 2: Form and use of a proof token

- B212. The possession key is a key pair on the elliptic curve P-256. A proof token is a compact JSON Web Token with the type `dpop+jwt` and a signature with ES256. Its header holds the public key as a JSON Web Key and never the private part. The server refuses each other key type, signature or type with `wrong-proof`. This is baseline behaviour. Docs: https://www.rfc-editor.org/rfc/rfc9449.
- B213. The payload of a proof token holds the claims of RFC 9449 with their published names. These are `htm` for the method, `htu` for the address, `jti` for the proof id and `iat` for the time in seconds. B63 says that the address has no query and no fragment. Under B66 and B67 the payload also holds `ath`. This is the SHA-256 digest of the session token or of the pass, in base64url with no padding. The server ignores each other claim. This is baseline behaviour.
- B214. The server knows a possession key by its thumbprint. This is the SHA-256 digest of RFC 7638, in base64url with no padding. The server keeps the thumbprint with the session and compares it with the key of each proof token. It asks for no nonce, so B65 is the only time limit of a proof token. This is baseline behaviour. Docs: https://www.rfc-editor.org/rfc/rfc7638.
- B215. A remote HTTP call uses up its proof id after the checks of the session token and of the proof token. The check of the scope and the check of the payload come later. A socket open uses up its proof id after the checks of the pass, of the session and of the proof token. A call that fails in one of these first checks uses up nothing. So a new try needs a new proof token when the call failed later, such as for a missing scope. B51 and B83 say it for Remote session start and for Session renewal. This is baseline behaviour.

### Slice 2: Lost replies, end times and client details

- B216. The connection can end before the reply of Remote session start arrives. The code is then spent, and the new access session stays Active until its end or a revoke. No client holds its token, so nobody can use it. The app waits for the time of `14-interface-state-and-sync.md` B142 and shows an error. It sends no second call on its own. A new try with the same code fails with `invalid-invitation`, so the person needs a new invitation. This is baseline behaviour.
- B217. The server sends no update at the moment when an invitation or an access session reaches its end. The next access snapshot leaves out an expired invitation. It leaves out an expired access session too, except while a socket of this session is still open. When the last socket of an expired session closes, the server sends a removal update for this session. When another socket of it stays open, the server sends an update of the type `changed`. The app hides an expired invitation on its own under `18-environments-and-access.md` B68. The row of an expired access session stays until the next snapshot, the removal update or a revoke. This is baseline behaviour.
- B218. The server trims white space at both ends of `label` and `operating_system`. A blank value, or a `device_kind` that is none of its five values, gets HTTP 400 `invalid-request` and changes nothing. A call can leave out each of the three fields. The desktop app sends the product name as the label, the kind `desktop` and the name of its operating system. This is baseline behaviour. In the baseline the server fills a missing kind and system from the header `User-Agent` of the call. This part waits, and a missing kind counts as `unknown`.
- B219. A `label` and an `operating_system` have at most 256 characters after the trim, in the count of `04-orchestration-core.md` B112. A longer one gets HTTP 400 `invalid-request` and changes nothing. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound for these texts.
- B220. After the trim, a `label` and an `operating_system` hold none of these characters. The first group is the control characters U+0000 to U+001F and U+007F to U+009F. The second group is the line marks U+2028 and U+2029. The third group is the direction marks U+061C, U+200E and U+200F. The marks U+202A to U+202E and U+2066 to U+2069 belong to it too. A text with one of them gets HTTP 400 `invalid-request` and changes nothing. A joiner such as U+200D stays allowed, because some names and signs need it. B218, B219 and this rule hold for the label of an invitation too. This is a rule of Raktar Code, not baseline behaviour. A person reads these texts to choose the session to end, and such a character can show a false name.
- B221. Access sessions, open invitations and used proof ids survive a new start of the server. The server keeps a used proof id for one day, so longer than the time window of B65. A pass of B20 stays valid over a new start until its five minutes end. This is baseline behaviour. The place and the form of these records are a build choice.
- B222. Own session end is HTTP POST `/v1/session/end` with operation name `own-session-end` and no scope. It needs a valid session, and its payload is empty. It revokes the session of the caller and each other access session with the same possession key. A session with no possession key ends only itself. The reply carries `ended_count` as in B120. B123 to B127 hold for each session that the call revokes. A start of a remote session with the same possession key runs before this call or after it, never beside it. A session from before ends with the call, and a session from after it stays Active. This is a rule of Raktar Code, not baseline behaviour. In the baseline no session can end itself.

### Slice 2: Limit of one HTTP reply

- B223. The app reads at most 64 MiB (67,108,864 bytes) of one HTTP reply. At a longer reply it stops the read and closes this connection. The call then fails at once, like a call with no reply, and the app shows the error of this call. The app sends it no second time on its own, so the repeat of `14-interface-state-and-sync.md` B144 does not hold here. Only the read of the environment card comes again, with the next connection attempt of `14-interface-state-and-sync.md` B156. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound there. A reply can come from the machine of another person, and a reply with no end would fill the memory of the app.

## States and transitions

Local desktop session states are Active, Replaced, Revoked and Expired. Active works. Each other state refuses the token. New to Active on a successful start. Active to Replaced on a new session. Active to Revoked on a revoke. Active to Expired at expiry. Replaced, Revoked or Expired ends bound sockets.

Remote session states are Active, Revoked and Expired. Start makes Active, revoke makes Revoked, end makes Expired. Revoked or Expired refuses the token and ends sockets. A remote session never moves to Replaced.

Connection pass states are Valid and Invalid. New to Valid on issue. Valid to Invalid at pass expiry or session end.

Subscription states are Idle, Catching Up, Live and Ended. Idle to Catching Up on subscribe. Catching Up to Live after snapshot or replay. Live or Catching Up to Ended on unsubscribe, stream error or socket close.

## Data

### Envelope

- `version`: integer, required, visible. Always 1.
- `kind`: string, required, visible. `command`, `reply`, `error`, `subscribe`, `unsubscribe`, `snapshot`, `update` or `marker`.
- `id`: string or null, required, visible. Request id, command id or subscription id.
- `name`: string, required, visible. Operation or stream name. For an operation, the name is the kebab-case form of the message name in the spec. The operation name comes from the spec of the area that owns the message. A last word `command` in a message name is not part of the operation name. Examples are `create-thread`, `send-message`, `stop-thread` and `rename-thread`. This naming rule is a build choice of Raktar Code, not baseline behaviour. The four fixed routes of Slice 1 carry such a name too: `environment-card-request`, `session-start`, `connection-pass` and `history-page`. This is a build choice of Raktar Code. Three values label an error that has no operation. The value `commands` labels an error on the command route before the server reads the operation name. The value `unknown` labels an error for an unknown route. The value `socket` labels a frame error on the socket and the refusal of a socket open. These values are a build choice of Raktar Code.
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
- `expires_at`: timestamp, required, visible. Invitation, local desktop session or pass expiry.
- `pass`: string, required, secret, visible. Short-lived socket credential.

### Stream records

- Catalog snapshot: `cursor`, `projects`, `threads` and `retired_threads`. Required and visible. B209 says which threads `retired_threads` holds.
- Catalog update: `cursor` and optional `change`. `change` has `type`, optional `location` of `active`, `retired` or `archived` under B210, and the record or id. A cursor only update has `cursor` and no `change`. The values of `type` are a build choice.
- Thread snapshot: `cursor`, `projection` and optional `older_page_token` and `has_older_items`. Visible. B191 and B204 to B208 state the first page of its items.
- Thread update: `cursor` and one `event` or one `text_chunk`.
- `text_chunk`: `target_kind` string (`message`, `activity_item` or `plan`), `target_id` string, `offset` integer, `chunk` string and `recorded_at` timestamp. Required and visible.
- `text_chunk` extras: `final` boolean marks the last chunk. `updated_at` timestamp and `pair_updated_at` timestamp mark updates for the target and its paired activity item. Optional and visible.
- History page reply: `items`, `next_cursor` and `has_older_items`. Required and visible.
- Marker record: optional `cursor` integer. Visible. Present on a catalog marker after replay. Absent on a snapshot marker and a thread marker.
- Environment profile snapshot: the environment profile of area 01 and, in Slice 2, reported addresses of area 18. It also carries server settings and keyboard bindings of area 15, provider records and local agent settings of area 06. It also carries the optional startup report of area 07 when the server has made it. Required and visible. Field names belong to those areas.
- Environment profile update: a part name and the new value of that part. Required and visible. The part is environment profile, server settings, keyboard bindings, provider records, local agent settings, startup report or reported addresses. The form is a build choice of Raktar Code.

### Slice 2: Remote session and access records

All fields below are visible and required unless marked optional.

- `invitation_code`: string, secret. Shown once in the create reply. Area 18 owns its digest rule.
- `invitation_id`: string. Access invitation id.
- `proof_token`: string, secret. Request proof, never stored or returned.
- `access_session_id`: string. Access session id.
- `token_expires_at`: timestamp. Session token end.
- `label`: string, optional, at most 256 characters under B219. B220 names the characters that it cannot hold. Invitation or client label.
- `device_kind`: string, optional. One of `desktop`, `mobile`, `tablet`, `bot` and `unknown`.
- `operating_system`: string, optional, at most 256 characters under B219. Client operating system.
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

- Environment card request: client to server, HTTP GET `/v1/environment/card`. Reply is status 200 with a reply envelope, early 503 with `Retry-After: 1` or an error envelope.
- Session start: client to server, HTTP POST `/v1/session/start` with kind `command` and `startup_token`. Reply carries `session_token`, `scopes` and `expires_at`, or an error.
- Connection pass: client to server, HTTP POST `/v1/session/pass` with `Authorization: Bearer`. Reply carries `pass` and `expires_at`, or an error.
- Socket open: client to server, WebSocket upgrade `/v1/socket` with the `pass` query parameter. Server binds the socket, or it returns 401 or 409 with an error.
- Command: client to server, HTTP POST `/v1/commands` with kind `command`, command id in `id` and operation in `name`. Reply carries the same id and name and a `cursor`, or an error.
- History page: client to server, HTTP GET `/v1/threads/{thread_id}/history` with `cursor`. Reply carries `items`, `next_cursor` and `has_older_items`. B197 to B203 state the order and the size of a page.
- Subscribe: client to server, socket kind `subscribe`, subscription id in `id` and `catalog`, `thread`, `access` or `environment` in `name`. Payload has optional `cursor`, `thread_id`, `stream_text` and `wait_for_marker`. Reply is a snapshot, update, marker or error frame.
- Unsubscribe: client to server, socket kind `unsubscribe` with the subscription id. No reply.
- Snapshot, update, marker and error: server to client, socket kinds `snapshot`, `update`, `marker` and `error` with subscription id and stream name. Snapshot carries a stream record. Update carries a change. Marker carries its record. Error carries the error record. The environment profile stream uses snapshot and update frames.

### Slice 2: Remote sessions and access

| Message | Method and path | Session needed | Scope | Content | Reply |
|:---|:---|:---|:---|:---|:---|
| Remote session start (`remote-session-start`) | HTTP POST `/v1/session/remote-start` | No | None | `invitation_code`, optional `scopes`, `label`, `device_kind`, `operating_system`, proof token | `session_token`, `scopes`, `token_expires_at` |
| Session renewal (`session-renewal`) | HTTP POST `/v1/session/renew` | No | None | `session_token`, proof token, no `scopes` | new `session_token`, same `scopes`, `token_expires_at` |
| Own session read (`own-session-read`) | HTTP GET `/v1/session/own` | No | None | Empty | `authenticated` and when true `access_session_id`, `scopes`, `token_expires_at` |
| Own session end (`own-session-end`) | HTTP POST `/v1/session/end` | Yes | None | Empty | `ended_count` |
| Access invitation create (`access-invitation-create`) | HTTP POST `/v1/access/invitations` | Yes | `sessions-manage` | optional `label`, optional `scopes` | `invitation_id`, `invitation_code`, `expires_at`, optional `label` |
| Access invitation revoke (`access-invitation-revoke`) | HTTP POST `/v1/access/invitations/revoke` | Yes | `sessions-manage` | `invitation_id` | `revoked` |
| Access session revoke (`access-session-revoke`) | HTTP POST `/v1/access/sessions/revoke` | Yes | `sessions-manage` | `access_session_id` | `revoked` |
| Other access sessions revoke (`other-access-sessions-revoke`) | HTTP POST `/v1/access/sessions/revoke-others` | Yes | `sessions-manage` | Empty | `ended_count` |
| Access stream (`access`) | WebSocket `/v1/socket` subscribe | Yes | `sessions-read` | Empty, no cursor | Access snapshot then updates |

Every reply also carries an error envelope on failure. Proof tokens follow DPoP (RFC 9449) at https://www.rfc-editor.org/rfc/rfc9449. B212 to B214 give the form of a proof token. The paths are those of Raktar Code. Proof token transport is a build choice of Raktar Code.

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
- E11. A repeated command id for an accepted ordinary thread command returns its stored reply. A stored rejection returns its error. Other targets get `conflict`. `03-durable-state.md` B47 gives the exception of B11.
- E12. A rejected domain command returns an error envelope with a basic tag, safe message and `details.reason`. It changes no domain state. It stores a rejection record when the rules record one.
- E13. A subscription or history page for an unknown thread gets `not-found` with `details.reason` of `unknown-thread`.
- E14. An invalid older page token gets `invalid-request` with `details.reason` of `invalid-cursor`.
- E15. The client skips an unknown thread event or activity item type and advances its cursor. Later updates still apply.
- E16. A slow subscription stalls or fails with a resumable error at the B7 overflow point. Other subscriptions on the socket continue. The socket stays open. B174 to B177 state the error and what stays open.
- E17. An empty environment catalog snapshot has empty lists and cursor 0.
- E18. An idle disconnect keeps the session. Reconnect belongs to area 14.
- E19. A pass request above the session limit gets `conflict` with `details.reason` of `too-many-passes`. The server issues no pass.
- E20. A protected call with an expired session token returns HTTP 401 `unauthenticated` with `details.reason` of `expired-session`. A revoked token gets `revoked-access`. A missing or other bad token gets `invalid-session`.
- E21. A missing proof token gives `proof-required` on Remote session start, `wrong-proof` on a remote HTTP call or a socket open, and `invalid-session` on Session renewal. A malformed proof, wrong signature, wrong possession key, wrong method, wrong address or wrong token digest gets `wrong-proof`. A time outside 300 seconds gets `proof-time-window`. A repeated proof id gets `proof-replayed`. Every proof failure returns HTTP 401 `unauthenticated`, except on Own session read. This call answers each proof failure with HTTP 200 and `authenticated` false, as B131 says. On Session renewal, the proof token of another possession key gets `invalid-session` under E23. A failed scope name check leaves a usable invitation code usable. So does a proof check that fails before the server spends the code. A failed code check spends nothing. B59 states the one exception.
- E22. Remote session start with a present empty scope list or no valid scope name gets 400 `invalid-request` with `details.reason` of `bad-scope`. A request naming only scopes the invitation lacks gets 400 `invalid-request` with `details.reason` of `scope-outside-grant`. Both leave the code usable. An unknown, expired, used or revoked code gets 401 `unauthenticated` with `details.reason` of `invalid-invitation`.
- E23. Session renewal with `scopes` gets 400 `invalid-request` with `details.reason` of `bad-scope`. An unknown token, wrong possession key or local desktop session token gets 401 `unauthenticated` with `details.reason` of `invalid-session`. A revoked session gets `revoked-access`. An expired session gets `expired-session`. A repeated proof gets `proof-replayed` and no extension. B83 and B84 cover the proof id cases.
- E24. Access invitation create with a scope the caller lacks gets 403 `scope-denied` with `details.required_scope`. An empty, duplicate or unknown scope gets 400 `invalid-request` with `details.reason` of `bad-scope`. Revoking an unknown, used or revoked invitation returns HTTP 200 with `revoked` false. Revoking an expired invitation that nobody used returns HTTP 200 with `revoked` true.
- E25. Access session revoke of an unknown session returns HTTP 200 with `revoked` false, and an expired session that nobody revoked returns `revoked` true. Revoking the session of the caller gets HTTP 409 `conflict` with `details.reason` of `own-session` and leaves the session active.
- E26. Revoke other access sessions races a remote session start. The start creates no session and gets 401 `unauthenticated`, `revoked-access`. The code is spent.
- E27. A remote socket open with a bad or missing proof gets 401 `unauthenticated` under E21 and opens no socket.
- E28. A well-formed socket frame has a kind that the socket does not take, such as `command` or `reply`. The server sends an `error` frame with tag `invalid-request`, the same `id` and `name`, and keeps the socket open. Other subscriptions continue. This is a build choice of Raktar Code, not baseline behaviour.
- E29. A frame would put the waiting frames of one socket above 64 MiB. The subscription of this frame ends with `internal-error` and `details.reason` of `socket-window-full`. The socket and the other subscriptions stay open.
- E30. A session with 32 open sockets opens another one. The open gets HTTP 409 `conflict` with `details.reason` of `too-many-sockets` and no upgrade. The 32 sockets stay open.

## Acceptance criteria

- A1. (B1, B2, B3, B4, E9) Test path prefix, envelope, unknown fields and wrong version. Confirm status 426 and a closed socket.
- A2. (B5, B6, B7, E7, E8, E16) Test large bodies, large frames, malformed JSON and a slow subscription. Confirm tags, 413, closed sockets, a stalled or failed subscription and an open socket.
- A3. (B8, B9, B10, B11, B12, E6, E11, E12) Send HTTP commands and inspect replies. Confirm cursor, stored reply, stored rejection, conflict and domain errors.
- A4. (B13, B14) Send an Environment card request before and after readiness. Confirm 503 with retry-after one and 200 with the environment card.
- A5. (B15, B16, B17, E1) Start sessions with good and bad startup tokens. Confirm one session, scopes, expiry and 401.
- A6. (B18, B19, B23, E4) Start a second session with the first socket open. Confirm old token fails and old socket closes.
- A7. (B20, B21, B22, E2, E3) Open two sockets with one pass. Try bad passes and tokens. Confirm lifetime, binding and 401.
- A8. (B24, B25, B26, B27, E5) Call operations with a full and narrowed session. Confirm full session scopes, slice call scopes, details and no state change.
- A9. (B28, B29, B30, B31, E13) Subscribe to catalog and one thread. Confirm snapshot, records, cursors and unknown-thread.
- A10. (B32) Subscribe with and without `stream_text`. Confirm chunks arrive only when asked with the listed fields. Check the offset in UTF-16 code units. Send a text that does not continue the earlier one. Check an item update in place of a chunk.
- A11. (B33, B35, E10) Resume from last and old cursors. Confirm replay and snapshot fallback.
- A12. (B34) Unsubscribe and force a stream error. Confirm no unsubscribe reply, error frame and open socket.
- A13. (B36, E14, E15, E17, E18) Test history pages, an unknown thread event or activity item type, an empty catalog and an idle disconnect. Confirm errors, skip, cursor 0 and session life.
- A14. (B37, E19) Open 64 live passes for one session and request one more. Confirm the last request gets `conflict` with `details.reason` of `too-many-passes` and no pass.
- A15. (B38, B39, B40, B41, E20) Call a Network mode server from another address. Try an Environment card request and each other no-session call. Try a protected call with no session, expired token, revoked token and bad token. Confirm reachability, results and 401 replies.
- A16. (B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, E21, E22) Check start rules. Try good and bad start inputs. Check reply fields and no session end. Check possession key binding and no session replacement. Try missing proof, empty scope list, scope intersection, no granted scope, bad code, bad proof and repeated proof. Confirm order, code spend, code preservation and replies.
- A17. (B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, E21) Check proof token rules. Send proofs to start, renewal, remote HTTP calls and socket opens. Check every binding, digest cases, time window and replay. Confirm missing proof replies and no plain token fallback. Check the private part of the possession key stays on the client. Call the server from a local desktop session with its Bearer token and no proof token. Check that the call works.
- A18. (B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, E23) Check session life and renewal. Renew before and after token expiry. Check one-hour token, 30-day end, no move on use and moved end on renewal. Check old token, local desktop rule, open socket, scopes field, bad renewal and proof id use.
- A19. (B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, E27) Check pass, socket and secrets. Request passes and open sockets with a remote session. Check five-minute pass, possession key binding and fresh proof. Check multiple sockets on one pass, bad proof, request addresses, invitation link ownership, logs and issuing replies.
- A20. (B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, E24) Check invitation calls. Create and revoke invitations. Check payload, reply, caller scope rules, default grant and bad scope replies. Try revoke of unknown, used, revoked and expired unused invitations. Check code use and access stream removal.
- A21. (B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, E25, E26) Check revoke rules. Revoke one session and own session. Revoke a session for each possession key case. Check revoke all others, count, sockets, stream updates and next call reason. Check the race with a remote session start.
- A22. (B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138) Check own session read and access stream. Read own session with and without a valid session and with bad proof. Subscribe to the access stream with invitation and session changes. Check replies, snapshot, updates, `current` and no secrets.
- A23. (B139, B140, B141, B142, B143, B144, B145, B146, B147) Check marker rules. Subscribe to catalog and thread with and without `wait_for_marker`. Check the access stream and the environment profile stream send no marker. Confirm order, `cursor` cases, bare resume and completion at the marker.
- A24. (B30) Apply a catalog cursor only update and a normal catalog row update. Check both forms, cursor advance, no row change on cursor only and no visible row change.
- A25. (E28) Send a well-formed socket frame with a kind the socket does not take. Confirm `invalid-request`, same id and name, one open socket and other subscriptions continuing.
- A26. (B148, B149, B150, B151, B152, B153, B154, B166, B167) Check the environment profile stream name `environment` and scope `state-read`. Subscribe to it and check the snapshot first. Check all snapshot parts, provider records, local agent settings and reported addresses in Slice 2. Subscribe before and after the server has made the startup report and check it arrives once in each case.
- A27. (B155, B156, B157, B158, B164, B165) Check live updates. Change each part, including the local agent settings, and check the part name and new value. Check provider updates carry all records. Check the update form and the output window of B7. Change the display name and check both updates.
- A28. (B159, B160) Check no cursor and no replay. Reconnect, subscribe again and check a fresh snapshot.
- A29. (B161) Check the environment profile stream sends no completion marker.
- A30. (B162, B163) Check sensitive and plain environment variables in the local agent settings in the snapshot and update.
- A31. (B168) Send a ping on an open socket. Check the server answers at once with a pong.
- A32. (B169) Write nothing on an open socket for 20 seconds. Check the server sends a frame on its own. Write a frame before 20 seconds and check the server waits.
- A33. (B170) Use the wire form in the section. Check ping and pong are RFC 6455 control frames that carry no envelope. Check both count as a frame for B3.
- A34. (B171, B172, B173, B174, B175, B176, B177, E29) Open nine subscriptions on one socket and read their first frames. Then stop reading. Fill eight windows with exactly 8 MiB of live updates each. Check that no subscription ends at a sum of exactly 64 MiB. Queue one more live update on the ninth subscription. Check that only this subscription ends, with tag `internal-error` and reason `socket-window-full`. Open one more subscription. Check that its snapshot does not fit and that this subscription ends with the same reason. Let the client read again. Check that the other eight deliver all their items and that the ninth resumes with no gap. Fill one window alone above its limit and check the reason `window-full`.
- A35. (B178, B179, B180, B181, B182, E30) Open 32 sockets for one session. Check that the 33rd open gets HTTP 409 `conflict` with reason `too-many-sockets` and no upgrade. Check that the 32 sockets stay open and that a second session can open a socket. Close one socket and open a new one at once with the same pass. For a remote session, try one more open at 32 sockets and keep its proof token. Close one socket. Send the same proof token again and check the refusal. Check that a fresh proof token opens a socket with the same pass. Cut the network of a client with no close. Check that its place becomes free when the server notices the end.
- A36. (B183, B184) Resume the catalog with a gap of exactly 1,000 events and ask for a marker. Use a client that reads nothing at first. Check that the subscription stays open. Let the client read. Check that the replay arrives, and then the marker with the end cursor of the gap.
- A37. (B185, B186) Resume the catalog with a gap of exactly 1,000 events, with a client that reads nothing at first. Commit two updates of a thread that has an older row in the replay. Check that the subscription stays open. Let the client read. Check the older row in the replay, then the marker, and then the newest row one time. Check that the cursor never goes back.
- A38. (B187) Hold the first frames of a catalog subscription and commit updates of 1,001 different threads. Check that the subscription ends with tag `internal-error` and reason `window-full`. Check that the socket and the other subscriptions stay open. Let the client subscribe again with its last cursor. Check that it gets a fresh snapshot, because the gap is over the bound of B35. Do the same on the thread update channel with 1,001 events that replace no other one.
- A39. (B188) Use a test feed that drops events when the sending task falls behind. Do this for the catalog and for a thread. Check that the client gets each update in cursor order, with no gap, no copy and no snapshot. Repeat it with more lost events than the window takes. Check the reason `window-full`.
- A40. (B189, B190) Send a command id, a thread id, a project id, a message id, a run id and a request id. Use 256 characters and then 257 characters for each. Check that the bound itself passes this check. Check that each longer id gets `invalid-request` and changes nothing. Do the same with the thread id of a subscribe.
- A41. (B191, B192) Read a thread with many rows of 100 KiB. Check that the first page holds the newest rows and at most 512 KiB of rows. Read a thread whose newest row is larger than 512 KiB. Check that the first page holds this row. Check that runs and plans arrive in both cases. Read a catalog with many active projects, many active threads and long titles. Check that every active project and every active thread arrives with its full title.
- A42. (B171, B172, B173, B184, B193) Subscribe to a catalog whose snapshot is larger than 8 MiB and ask for a marker. Use a client that reads slowly. Check that the client gets the snapshot complete and in order, and the marker after its last frame. Check that never more than one frame of it waits. Do the same with a thread snapshot larger than 8 MiB and with a catalog snapshot larger than 64 MiB. Check that the subscription stays open.
- A43. (B194, B195, B196, E5) Use a thread with older items and the id of an unknown thread. Open a session with only the scope `files-read`. Subscribe to `catalog` in this session. Check an error frame with the subscription id, the tag `scope-denied` and `state-read` in `details.required_scope`. Check that no snapshot follows. Subscribe to `thread` with the id of the thread and then with the unknown id. Check the same error for both. Check that the socket stays open. Read a history page for both ids in this session. Check HTTP 403 `scope-denied` with `state-read` in `details.required_scope` for both. Check that no reply holds an item. Open a session with only the scope `state-read`. Subscribe to both streams and read a history page of the thread. Check a snapshot for each stream and a page with older items. Subscribe to `thread` with the unknown id. Check `not-found`.
- A44. (B197, B198, B199, B200, B201, B202, B203) Read each thread of this check from the older page token of its snapshot. First use 200 runs of a person, each with the message and three more items of 10 KiB. Read all older pages. Check that each page lists its oldest item first. Check that the pages together hold each older item one time. Check that each page but the last begins with a message of a person and holds 40 of them. Read one of these pages in a second session and check the same items. Use one run of a person with 5,000 items of 1 KiB. Check that the first older page holds 1,000 items. Use one run of a person and then 900 runs of an agent thread, each with the message and two more items of 1 KiB. Check that the first older page holds 300 messages. Use 2,000 items of 1 KiB with no message of a person. Check that the first older page holds 150 items. Use one run with ten assistant messages of 900 KiB. Check that the first older page holds two items. Use an assistant message of 3 MiB between small items. Check that it is alone on its page.
- A45. (B191, B204, B205, B206, B207, B208) Read the snapshot of each thread of this check. The items have less than 1 KiB, except where a step says more. Use 200 runs of a person, each with the message and three more items. Check that the first page holds the newest 40 items, with the oldest first. Use 20 runs of a person with 100 items each. Check that the first page holds the newest 500 items. Use one run of a person with 500 items in all. Check that the first page holds all of them and that no older page exists. Use one run of a person with 501 items in all. Check that the first page holds the newest 75 items. Read the history page of its token. Check that this page ends directly before the oldest item of the first page. Use 2,000 items with no message of a person. Check that the first page holds the newest 75 items. Use 300 runs of two items each. A person started the 100th newest run, and an agent thread started all others. Check that the first page holds the newest 150 runs. Use one run of a person with ten assistant messages of 150 KiB. Check that the first page holds the newest three. Read one of these snapshots in a second session and check the same items.
- A46. (B30, B209) Retire 27 threads, each one at another time. Load a catalog snapshot. Check that `retired_threads` holds the 25 newest ones. Check that `threads` holds none of the 27 threads.
- A47. (B30, B210) Retire a thread. Check that the update has the location `retired` and the row of this thread. Rename the thread. Check that this update has the location `retired` too. Send a message to this thread. Check that the next update of its row has the location `active`.
- A48. (B22, B211) Open a socket and wait until its pass has expired. Rename a thread. Check that the socket gets this update. Open another socket with this pass. Check HTTP 401. Read the content of a file, a file diff and the repository state. Check that each reply names its operation.
- A49. (B63, B64, B65, B66, B212, B213, B214) Make each proof token of this check with a library that follows RFC 9449. Start a remote session. Check that the start works. For the next steps, use a call whose scope the session holds. Do not use Own session read. Send the call with a proof token that has another signature algorithm. Check `wrong-proof`. Send one with the private part of the key in its header. Check `wrong-proof`. Send one with another type in its header. Check `wrong-proof`. Send one with one more claim that no rule names. Check that the call works.
- A50. (B21, B83, B131, B215, E21, E23) Send a call for which the session lacks the scope. Check `scope-denied`. Send the same proof token again. Check `proof-replayed`. Renew a session with the proof token of another key. Check `invalid-session`. Read the own session with a proof token that the server has seen before. Check HTTP 200 with `authenticated` false. Read the own session with its token as a plain Bearer credential. Check the same reply. Open a socket with a bad pass. Check HTTP 401 with an error envelope that has the name `socket`.
- A51. (B102, B103, B104) Use a session that holds only `state-read` and `sessions-manage`. Create an invitation with no `scopes`. Check HTTP 403 `scope-denied` and `state-operate` in `details.required_scope`. Check that no invitation exists. Name `files-read` and then `sessions-read` in the list. Check that the failure names `files-read`. Name `files-read` and a scope that does not exist. Check HTTP 400 `bad-scope`.
- A52. (B216) Start a remote session from the app and drop the reply on its way. Check that the app shows an error after 10 seconds and sends no second call. Read the access session list in another client. Check that it shows the new session. Try the same code again. Check `invalid-invitation`.
- A53. (B113, B120, B125, B217) Keep an access stream open. Let an invitation and an access session with no socket reach their end. Check that no update arrives. Subscribe again. Check that the snapshot holds neither of them. Let a session with one open socket reach its end. Check that a removal update arrives. Let two more sessions with no socket expire. Call Access session revoke for one of them. Check that `revoked` is true. Check that a removal update arrives. Call Other access sessions revoke. Check that `ended_count` counts the other one.
- A54. (B136, B137) Keep an access stream open. Create an invitation. Check that the update holds the whole record. Revoke it. Check that the update holds its id and no record.
- A55. (B218, B219) Create a new invitation for each start of this check. Start a remote session with white space around its `label` and its `operating_system`. Check that the record holds both with no white space at their ends. Send a blank `label`. Check HTTP 400. Send a blank `operating_system`. Check HTTP 400. Send the device kind `watch`. Check HTTP 400. Send both texts with 256 characters each. Check that the start works. Send a `label` of 257 characters. Check HTTP 400. Send an `operating_system` of 257 characters. Check HTTP 400. Check after each refused call that its invitation is still open.
- A56. (B155, B211) Use test interfaces and subscribe to the environment profile stream. Add a network address between the snapshot and the later resolution of the addresses. Check one update with the full new list. Add one more address. Check that no update arrives. Read a file outside its folder. Check an error envelope with the reason `path-outside-folder` in `details.reason`.
- A57. (B220) Create a new invitation for each start of this check. Start a remote session with a line break inside its `label`. Check HTTP 400. Start one with U+202E in its `label`. Check HTTP 400. Start one with U+2066 in its `label`. Check HTTP 400. Start one with U+0085 inside its `operating_system`. Check HTTP 400. Check after each refused call that its invitation is still open. Start one with U+200D between two signs of its `label`. Check that the start works. Create an invitation with U+200F inside its `label`. Check HTTP 400. Check that no new invitation exists.
- A58. (B51, B57, B59, B221) Create three invitations. Start a remote session with a proof token and the first code. Send a second start with the same proof token and the second code. Check `proof-replayed`. Send a third start with the second code and a new proof token. Check that the code is not valid any more. Start the server again. Send a call with the session token from before and a fresh proof token. Check that it works. Send the same call with the same proof token. Check `proof-replayed`. Start a session with the third code. Check that it works.
- A59. (B222) Start two remote sessions with one possession key and a third one with another key. Open a socket with the second one and an access stream with the third one. Send Own session end with the first one. Check that `ended_count` is 2. Check that the socket of the second one closes. Check that the access stream reports two removals. Send a protected call with the first token. Check `revoked-access`. Send one with the second token. Check `revoked-access`. Send one with the third token. Check that it works. Start a remote session with the possession key of the first one. Check that it works.
- A60. (B5, B223) Let a test server answer the read of a history page with 65 MiB of text. Check that the app shows the error of a failed page. Check that it reads no more than 64 MiB. Check that the app sends no second call on its own. Let the server answer the next call with a page that holds one item of 3 MiB. Select the control for a new try. Check that the page shows.

## Open questions

- Q1. What byte limit should one WebSocket frame have? Owner lane: build. Blocking requirements: B5, E8. Current default: 8 MiB. Status: answered.
- Q2. Should the catalog snapshot include retired threads? Area 09 waits for the retired thread section. Owner lane: spec lane for area 09. Blocking requirement: B30. Current default: an empty list. Status: answered. Answer: yes, the 25 newest ones under B209.
- Q3. Should the local desktop session use the 30 day lifetime? Owner lane: Owner. Blocking requirement: B18. Current default: 30 days. Status: answered.
- Q4. Should the replay bounds keep these values? Owner lane: build. Blocking requirement: B35. Current default: 1,000 events and 8 MiB for catalog, 128 events and 1 MiB for thread. Status: answered.
- Q5. Does the client bound the size of one HTTP reply? Owner lane: spec and Owner. Blocking requirement: B5, B200 and B201. Current default: no bound, as in the baseline. A bound must stay above the largest legal history page, and B201 allows a page with one item of any size. `04-orchestration-core.md` B8 bounds a message of a person at 120,000 code units. `05-provider-engine.md` B178 and B180 bound what a person sees of the output and the input of a tool. No rule bounds the whole text of one agent message or one thought. Status: answered. Answer: yes, 64 MiB under B223.
