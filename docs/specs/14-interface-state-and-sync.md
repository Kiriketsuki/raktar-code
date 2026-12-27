# 14 Interface state and sync

## Purpose

Interface state and sync keeps the desktop app connected to each environment entry. It holds one connection for each entry. It runs the catalog and thread subscriptions, applies snapshots and updates from a cursor, and reconnects from the last cursor. It saves sidebar and draft state on the client device.

## Scope and out of scope

In scope for Slice 1:

- One local environment connection and the connection states a person sees.
- The catalog stream subscription and the thread update channel subscription.
- Snapshots, updates, text deltas and the update cursor for both streams.
- Gaps, fresh snapshots and reconnect from the last cursor.
- Saved local interface state for the sidebar and drafts.

In scope for Slice 2:

- More than one environment connection and the state of each connection.
- The order of the routes, one connection attempt and the last used route.
- Reported addresses and reported routes.
- The environment identity check and the credential rule.
- Environment entries, secrets and removal.
- Per environment views, cursors, sidebar state, drafts, banner and thread rows.

Waiting after Slice 1:

- Offline pause, the Unsupported state, version checks, shared cache, sync between windows and client commands: this area after Slice 2.
- Device approval and its retry wait: `18-environments-and-access.md`.
- The search for a better route while connected and route rest wait for a later part of this area. The current address check after a transport failure and silent route rotation between attempts also wait.
- Two more reasons for a fresh snapshot wait with their parts. One is a subagent at work in a thread. The other is a server that leaves older rows out of the catalog.
- HTTPS routes, SSH routes, tunnels and hosted relay: `18-environments-and-access.md`.
- Environment list, exposure and invitations: `18-environments-and-access.md`. Version data: `01-environment-runtime.md` and `02-wire-protocol.md`.
- Other subscriptions: settings and providers (`05-provider-engine.md`, `15-settings-and-preferences.md`). Clones (`07-projects-workspaces.md`). Repository and worktrees (`19-git-and-checkpoints.md`). Terminals and previews (`17-terminals-and-previews.md`). Pull requests (`20-pull-requests-and-issues.md`). Workflows and attention queues (`23-scheduling-and-workflows.md`). Resource data (`25-observability-and-policy.md`).
- Other local interface state: this area and feature areas. Windows and navigation: `08-desktop-shell-and-frame.md`. Search history: `09-sidebar-and-threads.md`. Parked prompt and composer extras: `10-thread-creation-and-composer.md`. Settings and themes: `15-settings-and-preferences.md`. Work panel: `16-work-panel-and-files.md`. Terminals and previews: `17-terminals-and-previews.md`. Closed views and popouts: this area after Slice 1.
- The thread update channel of a running local thread that no view shows: this area after Slice 2. The baseline app keeps it open, so that a switch to the thread is instant.

Out of scope for this area:

- Wire rules, connection passes, scopes, replay limits and error tags: `02-wire-protocol.md`.
- Durable server state: `03-durable-state.md`.
- Environment launch and profiles: `01-environment-runtime.md`.
- Project and thread content: `04-orchestration-core.md`, `05-provider-engine.md`, `07-projects-workspaces.md`, `09-sidebar-and-threads.md`, `11-conversation-timeline.md` and `12-requests-and-approvals.md`.
- Desktop shell windows and routes: `08-desktop-shell-and-frame.md`.
- Draft lifecycle and composer input: `10-thread-creation-and-composer.md`. This spec covers the saved copy.
- Settings values and storage: `15-settings-and-preferences.md`.
- Agent Client Protocol: `05-provider-engine.md` and `06-provider-onboarding.md`.
- Place, time and close of a notice: `08-desktop-shell-and-frame.md` B49 and B50.

## Actors

- Person. User who sees connection state, sidebar and drafts.
- Desktop app. Client that holds the local connection and each remote connection, streams and cursors.
- Desktop shell. Native layer that starts the local server and holds app data.
- Server. Process for one environment with snapshots, updates and its card. Wire rules belong to area 02.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It adds these local terms.

- Local connection. The one connection to the local environment.
- Catalog view. The app copy of the catalog.
- Thread view. The app copy of one thread.
- Update cursor. Last applied sequence on one stream.
- Connection banner. Composer notice of a missing connection with retry.
- Saved sidebar state. Local state that restores the sidebar.
- Saved draft. Local state that restores a draft.
- Stored route. A stored route holds one environment address, its route class and its token entry.
- Route class. A route class is loopback, local network, tailnet, VPN or public. B172 gives the class of an address.
- Reported address. A reported address is one address that a server reports.
- Reported route. A reported route is a route that the app makes from a reported address.
- Token entry. A token entry holds one session token and its expiry.
- Environment profile stream. The environment profile stream is the stream of `02-wire-protocol.md` with the stream name `environment`.
- Last used route. The last used route is the route that connected most recently for an environment entry.
- Away environment. An away environment is an environment entry whose connection is not in the Connected state.
- Off entry. An off entry is an environment entry that the person switched off.

## Behaviour

Connection:

- B1. The app opens one local connection at start and keeps it for the run. B31 replaces this rule in Slice 2.
- B2. The app shows Connecting, Connected, Reconnecting or Failed. It shows the reason for a failure. B35 replaces this rule in Slice 2.
- B3. The app closes a connection with no frame for 15 seconds and reconnects. B139 to B141 clarify this rule.
- B4. A first failure waits 1 to 2 seconds, doubling to five minutes. A live drop retries in 125 to 250 milliseconds. A failure after a live drop waits 2 to 4 seconds, and each further one doubles this time up to five minutes. B165 says when the local connection starts an attempt after its server process ended.
- B5. A connection up for 30 seconds or a manual retry resets the delay.
- B6. A blocking failure puts the connection in Failed with its reason. The app starts no backoff retry.
- B7. The person can retry from the connection banner while the connection reconnects or fails.
- B8. While the connection is not ready, both views stay on screen. B126 replaces this rule in Slice 2.
- B9. The composer shows the banner after two seconds without a ready connection. A failure shows it at once. `10-thread-creation-and-composer.md` B77 gives the place of the banner. B127 and B130 replace this rule in Slice 2.
- B10. An active thread row shows the connection status instead of work status. B133 replaces this rule in Slice 2.

Catalog stream:

- B11. The app opens one catalog stream subscription when the first view reads the catalog. It closes it 30 seconds after the last view leaves.
- B12. The app loads a catalog snapshot, replaces the view and sets the cursor to its sequence.
- B13. The app applies catalog updates above the cursor in order and advances it. It ignores updates at or below.
- B14. A catalog update changes project and thread rows. A cursor only update changes no row.
- B15. On reconnect, the app resumes from its cursor with a snapshot under 12 hours for the same server version and migration head. Otherwise it loads a fresh snapshot. This holds for the catalog. With each snapshot the app keeps the time of its arrival, the server version and the migration head from the environment profile. A thread view resumes from its cursor with no such check. The environment profile always starts with a fresh snapshot. This is baseline behaviour.
- B16. When replay from the cursor fails, the app keeps rows and loads a fresh snapshot. It continues from the new cursor. An update that carries only the changed fields of a thread that the view does not hold gives the same result. The updates of `02-wire-protocol.md` carry a full row or an id, so this case waits for a later part of that area.

Thread update channel:

- B17. The app opens one thread update channel subscription per open thread. Views share it and one thread view. It closes when the last view closes.
- B18. The app keeps a closed thread view in memory for five minutes. A reopen shows it at once and catches up from its cursor.
- B19. The app replaces the thread view with a snapshot and sets the cursor to its sequence. It takes a fresh snapshot when resume fails or a delta mismatches.
- B20. The app applies thread updates above the cursor in order and advances it. It ignores updates at or below.
- B21. A text delta applies only when its target exists and text length equals the offset. Otherwise the app requests a fresh snapshot. After two mismatches it uses full updates.
- B22. The app skips an unknown event type and advances the cursor.
- B23. The timeline end shows a loading or syncing note while messages load or catch up. A failed note shows on failure. Notes appear after 400 milliseconds and stay 400 milliseconds.
- B24. A deletion update drops the thread view and marks the thread deleted.

Saved local interface state:

- B25. The app saves sidebar view state on the client device: project expansion, project order and thread last visit times. The server gives the last visit time of each thread, also when no visit exists, and this value counts. The app uses a saved time only for a server that gives no such field. So a row changes only when the server reports the new time. While a visit is on its way, while the connection is away and after a refused visit, the row stays unread. This is baseline behaviour.
- B26. The app saves a local draft on the client device. It holds draft id, environment, project, created time, text, configured provider, model, permission mode and promotion target. It also saves the agent and the model that the person chose last, for `10-thread-creation-and-composer.md` B88.
- B27. The app writes sidebar changes after 500 milliseconds and draft changes after 300 milliseconds. It writes pending changes at once when the main window closes and when the app quits.
- B28. Saved sidebar state and drafts survive a restart of the app. They stay on that device only.
- B29. The app removes a saved draft on send or clear. After a send it links the draft to the new thread until the server thread shows the message or a run. It then removes the record and moves remaining text. B167 says what the record keeps until then.
- B30. The app does not keep a draft with no text and no stored choice.

### Slice 2: Connection lifecycle and states

- B31. At its start, the app opens the local connection and one connection for each environment entry that is on. It also opens a connection when a person adds an environment entry and when a person switches one on.
- B32. The app keeps a connection until the person switches the entry off, removes the entry or quits the app.
- B33. A change to the saved routes of an environment entry closes the connection and opens a new one.
- B34. A failure of one connection changes no other connection, including the local connection.
- B35. The app shows one state for each connection: Not connected, Connecting, Connected, Reconnecting or Failed.
- B36. The Not connected state means that the person switched the environment entry off. The entry stays off after a new start of the app, and the app then opens no connection for it. This is baseline behaviour.
- B37. The Connecting state is the first attempt for the environment entry.
- B38. The Connected state means that the session is ready.
- B39. The Reconnecting state means that a temporary failure stopped the attempt and the app waits to retry.
- B40. The Reconnecting state shows a reason for a failure only after a failed attempt.
- B41. The Failed state means that a blocking failure stopped the backoff retry. A connection in the Failed state shows its reason for a failure, and the app starts no backoff retry. A manual retry, a network change or a return to the app starts a new attempt.
- B42. The retry of a remote connection follows B3 to B6 without change.
- B43. Except for versions that do not fit, a blocking failure on one route leaves the other routes free. The other routes in the same attempt can connect or fail for a time.
- B44. The connection enters the Failed state only when no route connected and no answering route failed for a time.
- B45. A network failure is a temporary failure. The connection enters the Reconnecting state with the reason network failure.
- B46. A time limit is a temporary failure. The connection enters the Reconnecting state with the reason time limit.
- B47. A connection break is a temporary failure. The connection enters the Reconnecting state with the reason connection break.
- B48. No answer from any route is a temporary failure. The connection enters the Reconnecting state with the reason no answer.
- B49. A server error is a temporary failure. The connection enters the Reconnecting state with the reason server error.
- B50. No credential is a blocking failure, and the Failed state shows the reason no credential.
- B51. An expired session is a blocking failure, and the Failed state shows the reason expired session.
- B52. A revoked session is a blocking failure, and the Failed state shows the reason revoked session.
- B53. A rejected credential is a blocking failure, and the Failed state shows the reason rejected credential.
- B54. A clock difference is a blocking failure, and the Failed state shows the reason clock difference.
- B55. A session with no scope `state-read` is a blocking failure, and the Failed state shows the reason missing scope. With another missing scope the connection stays Connected. Only the call, the stream or the view that needs this scope fails. This is baseline behaviour.
- B56. A route with an environment mismatch is a blocking failure with the reason environment mismatch.
- B57. Versions that do not fit are a blocking failure. The Failed state shows the reason versions do not fit, and no retry starts.

### Slice 2: Order of the routes and one connection attempt

- B58. The app places a new route by its class. The classes rank first to last as loopback, local network, tailnet and public. VPN has the same rank as the tailnet. A route that the person adds goes before the first route of its own class or of a later rank. Otherwise it goes at the end.
- B59. Stored routes keep their saved order.
- B60. A route that the person adds at a new address goes first among the routes of its class.
- B61. A route that the person adds at an address that already has a route replaces that route. The new token takes the place of the old one in the same token entry, so the reported routes of this entry use it too. The order of the routes stays the same. The connection closes and opens again. The old access session stays on the server until it ends. This is baseline behaviour.
- B62. A reported route goes before the first route of a later rank. Without such a route it goes at the end.
- B63. A reorder by the person replaces the saved order.
- B64. With one route, the app connects at once and makes no separate check of the route.
- B65. With more than one route, the attempt starts the check of every route at the same moment.
- B66. A check of a route reads the public environment card with a time limit of 2.5 seconds.
- B67. One waiting period of 500 milliseconds starts with the attempt and holds for the whole attempt.
- B68. Inside the waiting period, the app follows the saved order. Neighbouring routes of one class form a group. In a group, the app takes the first route that answers.
- B69. A group with no answer yet holds back the later groups until the waiting period ends.
- B70. After the waiting period, the app takes routes in the order of their answers.
- B71. The app connects over one route at a time. A route that fails passes the attempt to the next route in the order.
- B72. A route with no answer after its 2.5 second check comes last, in the saved order.
- B73. The app does not try a route with no answer when another route of the attempt failed for a time.
- B74. The time limit of one attempt is 15 seconds multiplied by the number of routes in the environment entry.
- B75. Each route that reaches synchronization adds 75 seconds to the time limit of the attempt.
- B76. An incompatible server ends the whole attempt at once. Every route reaches the same server.
- B77. In the first attempt after the app starts, the last used route comes before every other route of the environment entry.
- B78. In that attempt, the app waits for the answer of the last used route alone, until it answers or the waiting period of B67 ends. In a later attempt, the last used route has no special place.
- B79. When a route connects, the app saves that route as the last used route of the environment entry.
- B80. The app forgets the last used route when the person reorders the routes and when the person removes the environment entry. It also forgets the last used route when that route leaves the environment entry. Adding or replacing another route keeps the last used route.

### Slice 2: Reported addresses

- B81. A connected remote connection receives reported addresses on the environment profile stream of `02-wire-protocol.md`. Area 18 owns the records of the reported addresses.
- B82. The app skips a reported address that is a loopback address.
- B83. The app skips a reported address that already belongs to a stored route.
- B84. The app skips a reported address when the route would break the credential rule.
- B85. Each other reported address becomes a reported route that uses the same token entry as the active route. The reported route keeps this token entry when another route becomes the active one. An address that the server reports later uses the token entry of the route that is active then. This is baseline behaviour.
- B86. An empty reported address list clears the reported routes of the environment entry.
- B87. An omitted reported address list keeps the reported routes of the environment entry.
- B88. A reported route goes away when its address leaves the reported address list.
- B89. A reported route goes away when the route that owns its token entry goes away.

### Slice 2: Environment identity check

- B90. Before a route carries a credential, the app reads its public environment card and compares its identity with the environment entry.
- B91. For an existing environment entry, no credential or invitation code leaves the app before this compare.
- B92. A route with an environment mismatch is a blocking failure with the reason environment mismatch. The app skips the route and sends no credential. When every route has a mismatch, the condition for the Failed state in B44 applies.
- B93. After a socket opens, the app compares the identity in the first environment profile snapshot. A mismatch rejects the connection and writes no row or cached state.
- B94. A new environment entry has no identity to compare. The app reads the public environment card at the address. It uses the card identity and display name for the new entry, then redeems the invitation code. When the card names the local environment, `18-environments-and-access.md` B94 holds in place of this rule.
- B95. In the add environment dialog, the card identity can match an existing environment entry at another address. The app then stops. It redeems no invitation code and adds no route. `18-environments-and-access.md` B91 and B93 say which address counts as another one.

### Slice 2: Credential rule

- B96. The route that owns a token entry may always carry its token.
- B97. An HTTPS route may carry the token.
- B98. A tailnet plain HTTP route may carry the token only when its host is not public under B172. A reported address tagged `tailnet` whose host is public requires HTTPS under B97. It never carries a credential in clear text over plain HTTP. This check on the host is a rule of Raktar Code, not baseline behaviour.
- B99. A local network or VPN plain HTTP route that does not own the token entry may carry the token only in one case. The token came over plain HTTP on a local network or at a public address.
- B100. A loopback plain HTTP route that does not own the token entry may carry the token only in one case. The token came over plain HTTP on a local network or at a public address.
- B101. The app does not use a route that breaks this rule. It also does not make a reported route that breaks this rule.

### Slice 2: Renewal

- B102. The app renews a remote session token 60 seconds before its expiry through Session renewal.
- B103. On an authentication refusal, the app renews once and repeats the request. It skips this renewal on a revoked session or a rejected proof.
- B104. A temporary renewal failure keeps the old token. The app retries every five seconds near expiry, then every minute after expiry while the socket is open.
- B105. A refused renewal stops further renewals. An open socket stays open until the server closes it, and the connection stays Connected until then. The next connection attempt then enters the Failed state with the same reason.
- B106. When the renewal period ends, Session renewal fails with expired session. The next connection attempt then enters the Failed state with the reason expired session.

### Slice 2: Environment entries

- B107. The app saves each environment entry with the fields of Slice 2 Data.
- B108. The saved display name follows the display name on the environment profile stream of `02-wire-protocol.md`.
- B109. The desktop shell encrypts the store of environment entries with system secure storage.
- B110. The app keeps the possession key on the device. The private part of the possession key never leaves the device. The place of the possession key is a build choice.
- B111. A remote session token never appears in a view, an error or a log. The server sends it only in the replies to Remote session start and Session renewal.
- B112. Without secure storage, the app reads and writes no store of environment entries.
- B113. When the store of environment entries does not exist, the app starts with no entries.
- B114. When the app cannot read the store file, it starts with no environment entries and does not write over the file. A later save keeps a copy of the file before it replaces it.
- B115. When the environment entry store holds damaged content, the app starts with no entries. It keeps a copy of the old content before it replaces the store.
- B116. Removing one route deletes that stored route, its token entry and every reported route that uses the token entry of that route.
- B117. Removing the last route removes the environment entry.
- B118. Removing an environment entry closes its connection and deletes its entry record, routes, token entries, cached views, query data and drafts. It also deletes the unsent text of the threads of this environment. It keeps the saved sidebar state with the last visits, the state of the work panel and the possession key of the device. This is baseline behaviour. The baseline also keeps a record that a person removed this environment. The hosted relay needs it, so this part waits with the relay.

### Slice 2: Stream markers

- B119. The app asks for the completion marker on the catalog stream with `wait_for_marker`.
- B120. The app asks for the completion marker on the thread update channel with `wait_for_marker`.

### Slice 2: Per environment interface state

- B121. Each environment owns its own views, session, streams, cursors and cache.
- B122. The app keys each thread view by environment id and thread id.
- B123. Saved sidebar state keys each project and each thread by environment id.
- B124. Each saved draft belongs to one environment.
- B125. A stale cursor or an update for another environment changes no view of this environment.
- B126. While one environment is away, its held views and drafts stay on screen. Other environments stay live.
- B127. A thread of an away environment shows a composer banner that names the environment and its state. The banner shows reconnecting or offline.
- B128. The banner shows a reason for a failure only when a reason for a failure exists.
- B129. The banner shows a retry action. The retry action switches on an off environment entry or starts a retry now.
- B130. The banner appears after two seconds while the connection shows Connecting or Reconnecting. It appears at once for a failure or an off environment entry.
- B131. An environment on another machine shows a disconnect action after 20 seconds without a ready connection. The action switches the environment entry off.
- B132. The app blocks send whenever the environment of the thread is not Connected, even before the banner shows. When the person tries to send, the app shows a notice that the message was not sent.
- B133. A working thread in an away environment shows connection status instead of work status.
- B134. A thread is at work while it has an in-flight run or a queued run.
- B135. The thread row shows Connecting, Reconnecting or Offline. Offline covers the Failed state. An off entry has no rows in the sidebar, as in `09-sidebar-and-threads.md`.
- B136. A pending approval mark stays before the connection status.
- B137. Other thread rows keep their work status, time or unread label. Connected environment rows keep work status.
- B138. The local connection does not depend on the store of environment entries. When the app cannot read the store file, the local connection still opens and the app shows a notice. This is a rule of Raktar Code, not baseline behaviour. In the baseline, no connection opens and the person sees no error.
- B169. After the action of B131 the app opens the home route in place of the thread. When the person opened another route in the meantime, the app stays there. The action is disabled while the switch off runs. When the switch off fails, an error notice gives the reason, and the thread stays. The 20 seconds start again when the connection becomes ready and when the person opens a thread of another environment. This is baseline behaviour.
- B170. The local connection can fail with the reason revoked session, as `18-environments-and-access.md` B128 says. Its note then tells the person to start the app again and names no invitation. This is a rule of Raktar Code, not baseline behaviour. The baseline asks for a new invitation there, and this does not help.
- B171. Each command, read and subscription for a thread, a draft or a project goes to the server of its environment. It uses the session of the app there, so the scopes of this session count. This holds for the answer to an approval request, for the queue, for the contents of a file and for a file diff too. This is baseline behaviour.

### Slice 2: Class of an address, kept tokens and the own scopes

- B172. The host of an address gives the class of its route, so the scheme does not count. Letter case, dots at the end and the brackets of an IPv6 address do not count either. The app tries the classes in the order of this rule, and the first class that fits holds. Loopback is `localhost`, `127.0.0.0/8` and `::1`. Tailnet is a name that ends with `.ts.net` and an IPv6 address in `fd7a:115c:a1e0::/48`. VPN is an IPv4 address in `100.64.0.0/10`. Local network is each address in `0.0.0.0/8`, `10.0.0.0/8`, `169.254.0.0/16`, `172.16.0.0/12`, `192.168.0.0/16`, `198.18.0.0/15`, `fc00::/7` and `fe80::/10`. It is also the address `::`. An IPv4-mapped IPv6 address is local network when its IPv4 part is in one of these ranges, in `127.0.0.0/8` or in `100.64.0.0/10`. A name with no dot and no colon is local network too. So is the name `home.arpa` and each name that ends with `.local`, `.lan`, `.localhost` or `.home.arpa`. Each other address is public. A reported address with the class `tailnet` gives a route of class `tailnet` only when its host is not public. When its host is public, the app ignores the reported class `tailnet` and gives the route class `public`. For each other reported address its host decides. In the baseline, any reported address with the class `tailnet` gives a route of that class. Keeping a reported address with a public host in class `public` is a rule of Raktar Code, not baseline behaviour.
- B173. The token entry stays after its access session expired or ended. So the next attempt over this route fails with the same reason. An attempt still tries each other route that has a token entry of its own. A new invitation for the same address replaces the token under B61, and the removal of the route deletes it under B116. This is baseline behaviour.
- B174. The app reads the scopes of its own access session with Own session read of `02-wire-protocol.md`. It does so after each new connection and after each new session token. It keeps the scopes in memory only. Until it knows them, each control that needs a scope is disabled or does not show. This is baseline behaviour.

### Slice 1 clarification: Keep-alive and time limits

- B139. The app sends a ping when no frame has arrived for 10 seconds. When no frame arrives after the ping, the app closes the connection under B3 and B141, so it sends no second ping.
- B140. Every frame that arrives counts for B3, including the answer to a ping. The 15 seconds of B3 run from the last frame that arrived.
- B141. After the app sends its first ping, the app waits at least 5 seconds before it closes the connection. This guard holds when the 15 seconds of B3 are already over. The guard protects a good connection after the computer slept.
- B142. Remote session start, Session renewal and Connection pass to an environment on another machine each have a time limit of 10 seconds.
- B143. When Session start gets status 503 or no answer, the app tries it again every 500 milliseconds. The app stops these tries after 15 seconds. B164 holds for these tries, so the app makes them only after the readiness report.
- B144. Each try of Send message has a time limit of 60 seconds. When the limit ends, the app tells the person that the server did not confirm the message. When the connection breaks before the answer, the app sends the same command id again, at most two more times.
- B145. Every other command has no time limit of its own. In the baseline, commands run over the socket and end when the socket closes. In Raktar Code commands run over HTTP, so the app ends an open call when B3 closes the connection or the connection drops. This is a build choice of Raktar Code.
- B146. The time limit of one attempt in B74 and B75 also holds for the local connection in Slice 1. The local connection has one route, so the app gives its setup 15 seconds. When the socket is open and the app waits for its first live data, the attempt gets 75 seconds more.
- B147. An open socket alone does not make the connection Connected. The connection shows Connecting or Reconnecting while the socket is open and the first environment profile snapshot has not arrived. The connection shows Connecting on the first attempt and Reconnecting after a failure. The connection enters Connected when the first snapshot of the environment profile stream has arrived and its identity fits. This moment ends the attempt. For the local connection, the identity fits when it is the same as the identity of B154. For a remote connection, the identity fits when it is the same as the identity of the environment entry, as in B93.
- B148. Own session read has a time limit of 6 seconds. After a timeout, the app tries again with twice the last limit, up to 60 seconds.

### Slice 2: Limits of the wire protocol

- B149. A socket open that the server refuses with `too-many-sockets` is a temporary failure. The connection enters the Reconnecting state with the reason connection limit and follows B3 to B6. This is a rule of Raktar Code, not baseline behaviour. The baseline has no such limit.
- B150. When a subscription ends with `window-full` or `socket-window-full`, its rows or messages stay on screen. The app subscribes again with the waits of E8 and E9. The connection stays Connected.
- B151. The app accepts a snapshot at any time of a subscription. It replaces the rows or the thread view and sets the cursor, as in B12 and B19.

### Slice 1 clarification: Catalog update for an unknown row

- B152. A catalog update can carry the full row of an active thread or of a project that the view does not hold. The app adds this row and loads no snapshot.
- B153. A removal of a thread or of a project that the view does not hold changes no row. An update with the location `retired` moves the row of a thread to the retired threads. When the view does not hold this thread, the app adds the row to them. In these cases no other active row changes, the cursor still advances, and the app loads no snapshot.

### Slice 1 clarification: Identity of the local connection

- B154. The local environment has no environment entry, as in `18-environments-and-access.md` B116. So at its start the app reads the public environment card at the address of the local server. The identity in this card becomes the identity of the local connection.
- B155. The identity of B154 holds for the run of the app while the local server keeps its address. B160 covers a new address. The app reads the identity new at each start and compares it with no identity of an earlier run. So a replaced state home causes no mismatch at the next start of the app.
- B156. The first attempt uses the read of B154. When this read fails, the next attempt makes it again. Each later attempt of the local connection reads the card again, before the session token leaves the app and before the socket opens. The app compares the identity in the card with the identity of B154. Each read has a time limit of 3 seconds and belongs to the setup of B146.
- B157. When the card holds another identity than the one of B154, the app sends no session token and opens no socket. When the first snapshot holds another identity, the app closes the socket. In both cases, the app writes no row or cached state.
- B158. A mismatch under B157 is a blocking failure. The local connection enters Failed at once with the reason environment mismatch, and B6 and B7 hold. In Slice 2, B41 holds too.
- B159. A retry compares with the same identity of B154. So it fails again while the server at this address reports another identity. After a restart of the app, B154 gives the identity of that server, and the local connection can connect.
- B160. When the local server gets another address while the app runs, the app closes the old connection and reads the card at the new address. The identity in this card becomes the identity of the local connection, and a new attempt starts. This is no mismatch. The rule holds in the Failed state too.
- B161. A server with the same state home reports the same identity at its new address, so the cached views and the drafts stay. The card at the new address can hold another identity. Then the app deletes the cached views, the query data and the drafts of the old identity, as in B118.
- B162. For a mismatch of the local connection, the app shows a note that another environment answers at the local address. The note tells the person to restart the app. This is a rule of Raktar Code, not baseline behaviour. The advice of the baseline does not help here, because the person cannot remove the local environment.
- B163. The app sends no session token with a read of the card. This is a rule of Raktar Code, not baseline behaviour.
- B164. The app contacts the local server only while the desktop shell holds the readiness report of the running server process. At any other time, the app sends no startup token and no session token to the address of the server. The rule covers a local server that the desktop shell started. A later part can add a server that another program starts, and that part then needs its own rule. A token that is on its way when the process ends can still reach another program, and this is a limit of the rule. This is a rule of Raktar Code, not baseline behaviour.
- B165. While the desktop shell holds no readiness report, the app waits for the next one. When the server process ends, the app stops its attempts at once. Before the first report of the run, the connection shows Connecting. After it, the connection shows Reconnecting while the app waits. A retry of the person waits for the report too. When a report arrives, the app starts an attempt at once. In the Failed state, B6, B7 and B160 hold instead. When the server does not start, the desktop shell tells the person, as in `01-environment-runtime.md` E5, E7 and E8. The connection then keeps its state. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Unsent text of a started thread

- B166. The app also saves the unsent text of the composer for each started thread on the client device. The text comes back when the person opens the thread again, also after a restart. The delays of B27 hold for it. The app deletes the saved text when the person clears it, discards it under `09-sidebar-and-threads.md` B72 or deletes the thread. This is baseline behaviour.
- B167. At a send in a started thread the composer gets empty, but the app keeps a saved copy of the text with the message id. The app deletes this copy after the server accepted the message. It also deletes the copy in three other cases. The text is back in the composer under `10-thread-creation-and-composer.md` B25, the person closed the notice of that rule, or the person deleted the thread. The saved record of a draft keeps its text in the same way while the draft has the state Promoting. The app chooses the ids of the message and of a new thread itself, and saves them before the send. This is a rule of Raktar Code, not baseline behaviour. The baseline deletes the saved text at the send, so it loses the text when the app ends before the reply.
- B168. After a restart the app can find such a copy, or a draft in the state Promoting. It then waits for the live data of the environment. When the server holds the message of the copy or the new thread of the draft, the app deletes the copy or the draft. In the other case a draft goes back to Saved with its text. The text of a copy goes back into an empty composer of its thread. The app then deletes the copy, because B166 keeps the text from then on. When the composer holds another text, the notice of `10-thread-creation-and-composer.md` B25 offers the copied text. This is a rule of Raktar Code, not baseline behaviour.

## States and transitions

Connection states:

- Connecting. First attempt.
- Connected. Session ready.
- Reconnecting. Retry waits.
- Failed. Backoff stopped by a blocking failure.

Connection transitions:

- Connecting to Connected when ready. Streams open and resume from cursors.
- Connecting to Reconnecting on temporary failure. Retry delay starts.
- Connected to Reconnecting on drop or 15 silent seconds. Content stays.
- Reconnecting to Connected on success. Streams resume from cursors.
- Connecting or Reconnecting to Failed on blocking failure. No backoff retry.
- Failed to Connecting on retry. Delay resets.

Remote connection states and transitions:

- Not connected. The person switched the environment entry off.
- Other states follow Connection states and transitions.
- Not connected starts Connecting on switch on. At the start of the app and on entry add, an entry that is on begins in Connecting. An entry that is off begins in Not connected.
- Any state goes to Not connected on switch off. A removal and a quit end the connection.
- The Unsupported state waits for a later part of this area.

Catalog view states:

- Empty. No snapshot.
- Held. Rows shown, not live.
- Synchronizing. Snapshot or replay loads.
- Live. Marker reached on this session.

Catalog transitions:

- Empty to Synchronizing on stream open.
- Synchronizing to Live on snapshot and marker.
- Synchronizing to Empty on early failure. App retries.
- Live to Held on drop. Rows stay.
- Held to Synchronizing on reconnect. The app resumes or loads a fresh snapshot.
- Any row state to Synchronizing when the app loads a fresh snapshot after a gap.

Thread view states:

- Empty. No snapshot.
- Held. Content shown, not live.
- Synchronizing. Thread loads or catches up.
- Live. Marker reached on this session.
- Deleted. Thread missing or deleted on server.

Thread transitions:

- Empty to Synchronizing on view open.
- Synchronizing to Live on catch up with marker.
- Live to Held on drop. Content stays.
- Held to Synchronizing on reconnect. The app resumes or loads a fresh snapshot.
- Any content state to Synchronizing on resync.
- Any state to Deleted on deletion or missing thread. Content drops and view leaves.

Saved draft states:

- Saved. Holds text or a stored choice.
- Promoting. Draft links to new thread until server owns send.
- Removed. No draft record.

Draft transitions:

- New to Saved on text or a choice.
- Saved to Promoting on first send.
- Promoting to Removed when server thread shows the message or a run.
- Promoting to Saved when send fails before server ownership.
- Saved to Removed on clear.

## Data

### Catalog view

- Projects. Project rows. List, required after snapshot, visible in sidebar.
- Threads. Thread rows. List, required after snapshot, visible in sidebar.
- Update cursor. Last applied sequence. Integer, required after snapshot, not shown, sent to resume.
- Snapshot time. Timestamp, required after snapshot, not shown, used by B15.
- Server version. String, required after snapshot, not shown, used by B15. Read from the environment profile.
- Migration head. Integer, optional, not shown, used by B15. Read from the environment profile.

### Thread view

- Projection. Thread content from areas 04, 05, 11 and 12. Object, required after snapshot, visible in header and timeline.
- Update cursor. Last applied sequence. Integer, required after snapshot, not shown, sent to resume.

### Saved sidebar state

- Expanded projects. Project id to expanded or collapsed. Map, optional, visible. No entry means expanded.
- Project order. Project ids in order. List, optional, visible.
- Last visit time. Thread id to timestamp. Map, optional, visible through area 13 unread state.
- Sidebar open. True for shown and false for hidden. Boolean, optional, visible. No entry means shown. The app saves it for windows 768 logical pixels and wider. A narrower window starts with the overlay closed and saves no change.

### Saved draft

- Draft id. Text, required, visible in draft route.
- Environment id. Text, required, not shown.
- Project id. Text, required, visible as draft project.
- Created at. Timestamp, required, not shown.
- Text. Plain text, required, visible in composer. Empty text can pair with another field.
- Configured provider. Text, optional, visible in provider chooser.
- Model. Text, optional, visible in model chooser.
- Permission mode. Value, optional, visible in composer controls.
- Promotion target. Environment and thread id, optional, not shown, set after first send.

Storage rules:

- Both sets stay on the client device only.
- Writes use the delays above, and B27 says when the app writes pending changes at once. Saved state loads at start before the sidebar and drafts show.

### Unsent text of a thread

- Environment id and thread id. Text, required, not shown.
- Text. Plain text, required, visible in the composer of the thread.
- Message id. Text, optional, not shown. Only the copy of B167 has it.
- Number of entries. A thread has at most one entry without a message id, for the text of the composer. Each copy of B167 is an entry of its own.

### Slice 2: Environment entry

- Environment id. Text, required, visible.
- Display name. Text, required, visible.
- Enabled. Boolean, required, visible.
- Pinned. Boolean, optional, visible.
- Order. Number, required, not shown. It is the order in which the person added the entries.
- Routes. Ordered route ids, required, visible.
- Last used route. Text, optional, not shown.
- Token entries. Map, optional, not shown.

### Slice 2: Stored route

- Route id. Text, required, not shown.
- Class. Loopback, local network, tailnet, VPN or public. Required, visible.
- Address. Text, required, visible.
- Token entry id. Optional text, not shown.
- Reported. Boolean, optional, not shown.

### Slice 2: Token entry

- Token entry id. Text, required, not shown.
- Token. Text, required, secret, not shown.
- Expires at. Optional timestamp, not shown.

### Slice 2: Reason for a failure

| Reason | Cause | Temporary or blocking | What the person sees | What helps | Reply of area 02 |
|:---|:---|:---|:---|:---|:---|
| network failure | The network fails. | Temporary | A note that the network failed. | The app retries. | none, the app finds it |
| time limit | A time limit ends. | Temporary | A note that a time limit ended. | The app retries. | none, the app finds it |
| connection break | The connection breaks. | Temporary | A note that the connection broke. | The app reconnects. | none, the app finds it |
| no answer | No route answers. | Temporary | A note that no route answered. | The app retries. | none, the app finds it |
| server error | The server reports an error. | Temporary | A note that the server reported an error. | The app retries. | `unavailable`, `internal-error` |
| connection limit | The session has too many open sockets. | Temporary | A note that the session has too many open connections. | The app retries. A place becomes free when an old socket ends. | `too-many-sockets` |
| no credential | No route has a token entry. | Blocking | A note that the credential is not available. | The person starts a new remote session with a new invitation. | none, the app finds it |
| expired session | The session expired. | Blocking | A note that the session expired. | The person starts a new remote session with a new invitation. | `expired-session` |
| revoked session | The server revoked the session. | Blocking | A note that the server revoked the session. | The person starts a new remote session with a new invitation. For the local connection, B170 gives the note. | `revoked-access` |
| rejected credential | The server rejects the session token or the proof token. | Blocking | A note that the credential is invalid. | The person starts a new remote session with a new invitation. | `invalid-session`, `wrong-proof`, `proof-replayed` |
| clock difference | The device clock and the server clock differ too much. | Blocking | A note that the device clock is off. | The person corrects the clock that is wrong, on the device or on the server, and retries. | `proof-time-window` |
| missing scope | The session has no scope `state-read`. | Blocking | A note that the credential lacks the required access. | The person uses an invitation that grants the scope. | `scope-denied` |
| environment mismatch | The environment card identity differs from the environment entry. For the local connection, B157 gives the cause. | Blocking | A note that the route leads to another environment. For the local connection, B162 gives the note. | The person removes the environment entry or route and adds it again. For the local connection, the person restarts the app. | none, the app finds it |
| versions do not fit | The server version and the app version do not match. | Blocking | A note that the versions do not fit. | The person uses matching versions of the app and server. | `version-unsupported` |

## Messages and protocols

This area uses the wire protocol of [02-wire-protocol.md](02-wire-protocol.md) and adds no wire messages. Area 02 names wire fields, error tags and server rules.

- Catalog stream subscription. App to server. Content: environment and optional last cursor. Reply: stream of snapshot, ordered updates, cursor only updates, marker or fresh snapshot request. Fields belong to area 02.
- Thread update channel subscription. App to server. Content: thread id and optional last cursor. Reply: stream of snapshot, ordered updates, text deltas, unknown event markers and marker. Fields belong to area 02.
- Saved state read and write. App to client storage. Content: saved sidebar state or one draft. Reply: stored value or nothing. Fields belong to this area.
- No outside tool protocol.

### Slice 2: Remote connection calls

- Environment card request. App to server. Area 01 owns this call. Reply: environment card of area 01. No content. The local connection of Slice 1 uses it too.
- Remote session start. App to server. Fields belong to area 02. The app stores the session token and its expiry in a token entry.
- Session renewal. App to server. Fields belong to area 02. The app replaces the session token and its expiry in the token entry.
- Environment profile stream. Server to app. Area 02 owns this stream. The stream name is `environment`. It carries environment identity, display name and reported addresses. Area 18 owns the records of the reported addresses. The local connection of Slice 1 uses it too.
- Stream marker request. App to server. The app sets `wait_for_marker` on the catalog stream and on the thread update channel. Area 02 owns the field.
- Area 02 owns the transport and the fields of these calls.

## Errors and edge cases

- E1. The connection drops. Views stay and Reconnecting shows. The app resumes from the last cursor.
- E2. The first attempt fails or times out. Reconnecting shows the reason. The banner waits two seconds. The app retries with backoff. B142 to B148 clarify the time limits.
- E3. A blocking cause fails the connection. Failed shows the reason and starts no backoff. The person can retry.
- E4. The server cannot replay the catalog cursor. Rows stay and a fresh snapshot loads. The app continues from the new cursor.
- E5. A catalog update patches an absent thread. The app treats it as a gap and loads a fresh snapshot.
- E6. A delta mismatches local text. The syncing note shows, a fresh snapshot loads and replaces the view. After two mismatches it uses full updates.
- E7. A thread update reports deletion. The app drops the view, marks the thread deleted and removes the row. An open view leaves.
- E8. The catalog stream ends before its marker. Rows stay and the app resubscribes. The wait starts at 250 milliseconds and caps at 30 seconds. A stream item resets it.
- E9. A thread subscription fails. Messages stay and the failed note shows. The app retries from 250 milliseconds up to 30 seconds. An authorization failure is not retried.
- E10. The app opens an absent thread. It marks the thread missing once the catalog is live and returns home.
- E11. Saved local state is missing, unreadable or corrupt. The app starts from defaults with no drafts. `07-projects-workspaces.md` E13 gives the rule for the local settings of the app, which are other data.
- E12. A save write of B25, B26 or B166 fails. The change stays in memory. The app tries the save again after a short time. When the same save fails four times in a row, the app shows one error notice. It then tries again every 30 seconds. A save that works ends this count. The saved copy can be older next start. The new tries and the notice are a rule of Raktar Code, not baseline behaviour. The length of the short time is a build choice. For a device setting, `15-settings-and-preferences.md` E1 and E2 hold.
- E13. The device reports offline. The local connection does not pause in Slice 1. Offline pause waits for later.
- E14. One route fails while another answers. The connection uses the answering route and shows no failure.
- E15. One route fails for a time while another refuses the token. The connection retries with the temporary reason.
- E16. Every route fails for a time. The connection enters Reconnecting with the temporary reason and follows B3 to B6.
- E17. A route has an environment mismatch. The app skips it with no credential. The connection enters Failed only under B44.
- E18. The network fails. The connection enters Reconnecting with the reason network failure.
- E19. A time limit ends. The connection enters Reconnecting with the reason time limit.
- E20. The connection breaks. The connection enters Reconnecting with the reason connection break.
- E21. No route answers. The connection enters Reconnecting with the reason no answer.
- E22. The server reports an error. The connection enters Reconnecting with the reason server error.
- E23. No credential is available. The connection enters Failed with the reason no credential and starts no backoff retry.
- E24. The session expired. The connection enters Failed with the reason expired session and starts no backoff retry.
- E25. The server revoked the session. The connection enters Failed with the reason revoked session and starts no backoff retry.
- E26. The server rejects the session token or the proof token. The connection enters Failed with the reason rejected credential and starts no backoff retry.
- E27. The device clock differs too much from the server clock. The connection enters Failed with the reason clock difference and starts no backoff retry.
- E28. The session has no scope `state-read`. The connection enters Failed with the reason missing scope and starts no backoff retry.
- E29. The server version and app version do not fit. The attempt ends at once and the connection enters Failed with the reason versions do not fit.
- E30. A route has an environment mismatch and every route mismatches. The connection enters Failed with the reason environment mismatch under B44.
- E31. A reported address is loopback, belongs to a stored route or breaks the credential rule. The app makes no reported route.
- E32. The reported address list is empty or omitted. An empty list clears reported routes. An omitted list keeps them.
- E33. A reported address leaves the reported list or the route that owns its token entry goes away. The reported route goes away.
- E34. A new entry card matches an existing environment entry at another address. The app stops before the invitation code and adds no route.
- E35. The first environment profile snapshot reports another identity. The app rejects the connection and writes no row or cache.
- E36. The environment entry store does not exist. The app starts with no entries.
- E37. The app cannot read the store file. It starts with no environment entries and does not write over the file. A later save keeps a copy before replacement. The local connection still opens and the app shows a notice. In the baseline, no connection opens and the person sees no error. This is a rule of Raktar Code, not baseline behaviour.
- E38. The environment entry store holds damaged content. The app starts with no entries and keeps a copy before it replaces the store.
- E39. Secure storage is unavailable. The app reads and writes no environment entry store.
- E40. The person removes an environment entry or its last route. The connection closes, and the app deletes and keeps what B118 names. `08-desktop-shell-and-frame.md` B55 says what an open thread of this environment shows.
- E41. The server refuses a renewal. Further renewals stop and the open socket stays open until the server closes it. The next attempt enters Failed with the same reason.
- E42. The renewal period ends. Session renewal fails with expired session and the next attempt enters Failed with expired session.
- E43. The environment of a thread is not Connected. Send is blocked even before the banner. A try to send shows a notice that the message was not sent.
- E44. A thread of an away environment is open. Its held views and drafts stay. The banner names the environment and the row shows its status.
- E45. The app opens the catalog stream or the thread update channel. It asks for the completion marker with `wait_for_marker` and waits for the marker.
- E46. A call reaches its limit. The app ends the call. Each try of Send message has a time limit of 60 seconds, and a new try after a break starts a new limit. When a try reaches its limit, `10-thread-creation-and-composer.md` B87 holds.
- E47. The server does not answer a ping. No frame arrives for 15 seconds and the guard of B141 holds. The app closes the connection and reconnects under B3.
- E48. The server refuses a socket open with `too-many-sockets`. The connection enters Reconnecting with the reason connection limit and retries.
- E49. The environment card or the first snapshot of the local connection holds another identity than the one of B154. The connection enters Failed with the reason environment mismatch and starts no backoff retry. The app writes no row or cached state. The note of B162 tells the person to restart the app.
- E50. The process of the local server ends. The app stops its attempts and sends no token to the address of the server. B165 gives the state of the connection and the start of the next attempt.

## Acceptance criteria

- A1. (B1, B2, B3, E1) Break the socket. Check states, close and reconnect.
- A2. (B4, B5, E2) Fail once and drop after 30 seconds. Check delays, reset and retry.
- A3. (B6, B7, E3) Cause an authentication failure. Check Failed and no backoff, then retry from banner.
- A4. (B8, B9, B10) Reconnect with an open thread. Check content, banner delay and row status.
- A5. (B11) Read the catalog, then stop. Check one subscription and its close.
- A6. (B12, B13, B14, B15) Apply snapshot, updates, duplicate and cursor update. Check reconnect from recent and old snapshots.
- A7. (B16, E4, E5) Use an un-replayable cursor and patch an absent thread. Check fresh snapshot and kept rows.
- A8. (B17, B18) Open one thread in two views, then close. Check one subscription, shared view and reopen.
- A9. (B19, B20, B21, B22, E6) Apply snapshot, updates, duplicate, unknown event and two bad deltas. Check cursor and fallback.
- A10. (B23, E9) Open a slow thread and a failing thread. Check notes and delays.
- A11. (B24, E7) Delete a thread elsewhere. Check view drops and open view leaves.
- A12. (B25, B27, B28, E11, E12) Change sidebar state and type a draft, then restart. Check restore, delays, defaults, corrupt state and failed write. Let each save of a draft fail. Check that no notice shows after the third failure and that one shows after the fourth. Check that the app then tries again every 30 seconds. Let the saves work again. Check that the next try saves the draft with no new change of the person.
- A13. (B26) Inspect a saved draft after restart. Check fields.
- A14. (B29, B30) Send a draft and clear an empty draft. Check states and saved copy.
- A15. (E8) End the catalog stream early. Check kept rows and growing delay.
- A16. (E10) Open an absent thread. Check return home.
- A17. (E13) Report offline. Check local connection does not pause.
- A18. (B31, B32, B33, B34, B118, E40) Start the app, add an entry, switch an entry on and off, change routes, remove an entry and quit. Check each connection, deletion and isolation.
- A19. (B35, B36, B37, B38, B39, B40, B41, B42, E15, E16) Use each connection state and temporary failure. Check states, reason only after a failed attempt and retry under B3 to B6.
- A20. (B43, B44, B45, B46, B47, B48, B49, E14, E15, E16, E18, E19, E20, E21, E22) Fail routes and check the Failed condition. Check Failed only under B44. Check network failure, time limit, connection break, no answer and server error.
- A21. (B50, B51, B52, B53, B54, B55, B56, B57, E23, E24, E25, E26, E27, E28, E29, E30) Cause each blocking reason. Check no credential, expired session, revoked session, rejected credential, clock difference, missing scope, environment mismatch and versions do not fit.
- A22. (B58, B59, B60, B61, B62, B63) Add routes at new and stored addresses and report routes. Check the order of the routes. Reorder the routes so that a tailnet route comes first. Check that the attempt follows the new order.
- A23. (B64, B65, B66, B67, B68, B69, B70, B71, B72, B73) Use one route and several routes in saved order. Check the check of a route, the 2.5 second limit, the 500 millisecond wait and saved order groups. Let the first route fail and check that the attempt goes to the next route. Let one route fail for a time beside a route with no answer. Check that the app does not try the route with no answer.
- A24. (B74, B75, B76, B57, E29) Reach synchronization and meet an incompatible server. Check the pooled time limit, the 75 second addition, early attempt end and Failed versions do not fit.
- A25. (B77, B78, B79, B80) Connect, restart, reorder, add, replace and remove routes. Check the first attempt place, its own wait in B67 and no place in later attempts. Restart the app after each change and check the place of the last used route in the first attempt. Remove the entry, add it again and check that the app remembers no route.
- A26. (B81, B82, B83, B84, B85, B86, B87, B88, B89, E31, E32, E33) Report addresses on the environment profile stream. Check skip rules, reported routes, token entry and removal.
- A27. (B90, B91, B92, B93, E17, E30, E35) Answer a route with an environment mismatch and send a first profile snapshot with another identity. Check compare before credential, skip, Failed condition and no row or cache.
- A28. (B94, B95, E34) Add a new environment entry from an invitation and match an existing entry at another address. Check card identity, display name and stop before the invitation code.
- A29. (B96, B97, B98, B99, B100, B101, B172, E31) Try tokens from each allowed origin on each route class. Check allowed and refused routes. Start with a token from an HTTPS route. Report a plain HTTP address at `198.51.100.20` with class `tailnet`. Check that the app skips this reported route and sends no credential to it. Report an HTTPS address at `198.51.100.20` with class `tailnet`. Check that the app allows it under B97. Report a plain HTTP address at `100.101.102.103` with class `tailnet`. Check that the app allows it under B98.
- A30. (B102, B103, B104, B105, B106, E41, E42) Renew near expiry, refuse renewal, fail for a time and end the renewal period. Check timing, stopped renewals, open socket and the next Failed reason.
- A31. (B107, B108, B109, B110, B111, B112, B113, B114, B115, B138, E36, E37, E38, E39) Run the save, restart and store failure checks. Check the saved fields, display name, encryption, key and token replies. Make the store file unreadable and check that the local connection opens and the notice shows. Check no overwrite, empty start and kept copy on a later save. Make secure storage unavailable and check that the app reads and writes no store of environment entries.
- A32. (B116, B117, E40) Remove one route and the last route. Check stored route, token entry, reported routes and environment entry.
- A33. (B119, B120, E45) Open the catalog stream and the thread update channel. Check `wait_for_marker` and the state waiting for the marker.
- A34. (B121, B122, B123, B124, B125, B126) Use two environments, stale cursors and an away environment. Check separate state, sidebar keys, drafts and held content.
- A35. (B127, B128, B129, B130, B131, B132, E43, E44) Put an environment away with an open thread. Check banner name, state, reason only when present, retry action, waits, disconnect and blocked send.
- A36. (B133, B134, B135, B136, B137, E44) Put an environment away with a working thread and a pending approval. Check connection status with an in-flight run or queued run, Offline states, approval mark and other rows.
- A37. (B139) Open an idle connection. Check that the app sends one ping after 10 seconds of silence. Send a frame and check that the next ping comes only after 10 more seconds of silence.
- A38. (B140) Receive frames of each kind, including a pong. Check each one resets the 15 seconds of B3.
- A39. (B141, E47) Send no frame and suppress pong. Check the app waits at least 5 seconds after its first ping before close. Check after a late wake up it still waits.
- A40. (B142, B148) Slow each remote call past 10 seconds and slow Own session read past 6 seconds. Check each call ends at its limit. Check each retry doubles the limit up to 60 seconds.
- A41. (B143) Let the local server answer Session start with status 503. Check that the app tries it again every 500 milliseconds and stops at 15 seconds. Then let the server close each connection with no answer. Check the same tries and the same end.
- A42. (B144, E46) Hold the Send message answer. Check the 60 second limit and the notice. Break the connection before the answer and check that the app sends the same command id at most two more times. Check that a new try after a break starts a new 60 second limit.
- A43. (B145) Run another command with no limit while connected. Check it ends only at an answer, B3 close or drop. Check the build choice note.
- A44. (B146) Slow local setup past 15 seconds and slow the first snapshot past 75 seconds. Check each limit ends the attempt.
- A45. (B147) Open a socket and hold the first environment profile snapshot. Check the connection shows Connecting on the first attempt or Reconnecting after a failure. Deliver the snapshot with the right identity and check Connected.
- A46. (B149, B150, B151, E48) Refuse a socket open with `too-many-sockets`. Check the state Reconnecting, the reason connection limit and the waits of B3 to B6. End one subscription with `window-full` and another one with `socket-window-full`. Check that the rows and messages stay and that the app subscribes again. Check that the connection stays Connected. Send a snapshot in the middle of a catalog subscription and of a thread subscription. Check that the app replaces the view and goes on from the new cursor.
- A47. (B16, B152, B153) Send the full row of a new thread and of a new project, and check the two new rows. Send a removal of an unknown thread and of an unknown project. Check that no row changes. Send an update with the location `retired` for the new thread. Check that its row moves to the retired threads. Send such an update for an unknown thread. Check that the retired threads hold its row and that no active row changes. Check that the cursor advanced with each update and that the app loaded no snapshot.
- A48. (B147, B154, B155, B156) Use a test server as the local server, with a readiness report after each start. Let its card and its first snapshot report one identity. Hold the answer of the card and start the app. Check that the attempt ends after 3 seconds with the reason time limit and that a new attempt follows. Let the card answer and check Connected. End the server and start it again with the same address and the same identity. Check that the app reads the card before it sends the session token. Check Connected and that the rows stay. Close the app, start the server with another identity and start the app again. Check Connected.
- A49. (B157, B158, B159, B162, B165, E49) Use the test server of A48 and connect. Start the server again at the same address with another identity in its first snapshot only. Check that the app closes the socket and shows Failed with the reason environment mismatch. Check that the app changes no row and writes no cached state. Check that the note says that another environment answers at the local address. Check that the note tells the person to restart the app. Start the server again with the other identity in its card too. Check that the app starts no attempt on its own. Retry from the banner. Check that the app sends no session token, opens no socket and shows Failed again. Restart the app and check Connected. Then start the server again with the first identity in its card and its first snapshot. Check Failed. Start it again with the other identity, and retry from the banner. Check Connected.
- A50. (B160, B161) Use the test server of A48. Connect, and let the app hold cached views, query data and a draft. Start the server again at another address with the same identity. Check that the app reads the card there and shows Connected with no retry of the person. Check that the cached views and the draft stay. Start the server again at this address with another identity. Check Failed. Start the server again at one more address with this other identity. Check that the app shows Connected with no retry of the person. Check that the cached views, the query data and the draft of the old identity are gone.
- A51. (B163) Read each card request of the local connection: at the start of the app, in a later attempt and at a new address. Check that none of them carries a session token.
- A52. (B164, B165, E50) Hold the first readiness report. Check that the app sends nothing to the local server and that the connection shows Connecting. Give the report and check Connected. End the server process, and let another program answer at the same port with the same identity in its card. Check that the connection shows Reconnecting. Check that the app sends nothing there, so no startup token and no session token. Retry from the banner, and check that the app still sends nothing there. End the other program, and let the next three starts of the server fail. Check that the desktop shell reports a startup failure and that the app starts no attempt. Let the next start succeed at this port. Check that the app starts no attempt before the readiness report. Check that the app starts an attempt at once after the report and shows Connected.
- A53. (B166) Type a text into the composer of a thread and open another thread. Come back. Check the text. Restart the app and open the thread. Check the text again. Send it. Open another thread and come back. Check that the composer is empty.
- A54. (B167, B168) Keep a message from reaching the server, send it in a started thread and end the app before any reply. Start the app and open the thread. Check that the composer holds the text. Clear it and restart the app. Check that the composer stays empty. Send another message and let the server take it, but end the app before the reply arrives. Start the app and open the thread. Check that the composer is empty and that the thread shows the message one time. Keep the next message from reaching the server and keep its send waiting. Type another text in the meantime and end the app. Start the app and open the thread. Check that the composer holds the second text and that a notice offers the first one.
- A55. (B29, B167, B168) Keep the first send of a draft from reaching the server and end the app before any reply. Start the app. Check that the sidebar shows the row of the draft with its text. Send it again and let the server take it, but end the app before the reply arrives. Start the app. Check that the new thread shows the message one time and that the sidebar has no row for the draft.
- A56. (B31, B36, B85, B118, E40) Switch an environment entry off and start the app again. Check that it is still off. Check that the app opens no connection for it. Switch it on and check a connection at once. Let the active route change and let the server report a new address. Check that the older reported route keeps its token entry. Type a text in a started thread there, open a tab in its work panel and visit a second thread. Remove the entry. Add it again. Check that the text is gone. Check that the last visits, the state of the work panel and the possession key are as before.
- A57. (B131, B169, B170) Use a test build that can hold the switch off of an entry and can let it fail. Put the environment of an open thread away and wait 20 seconds. Select the disconnect action. Check that the home route shows and that the entry is off. Do the same again. Open the settings before the switch off ends. Check that the settings stay open. Hold the next switch off. Check that the disconnect action is disabled in this time. Let the switch off fail. Check an error notice. Check that the thread stays. End the local desktop session from another machine. Check that the note of the local connection asks for a new start of the app and names no invitation. Start the app again and check Connected.
- A58. (B121, B171) Use a second environment that has a thread with a pending approval request and a changed file. Answer the request in the app. Check that the run goes on there. Open the changed file and its file diff. Check that the contents come from that machine. Check that the server of the local environment got no command and no read of this check.
- A59. (B58, B172) Use a test server that answers at each address of this check with one identity. Add one environment with a route at `127.0.0.1`, one at `192.168.7.4`, one at a name that ends with `.ts.net` and one at `https://host.example`. Add them in the opposite order. Check that the list shows them in the order loopback, local network, tailnet and public. Add a route at a name that ends with `.local`. Check that its class is local network. Add a route at `100.101.102.103`. Check that its class is VPN. Check that it stands after the tailnet route and before the public one. Report `https://198.51.100.20` with class `tailnet`. Check that its class is public. Report `http://100.101.102.103` with class `tailnet`. Check that its class is tailnet.
- A60. (B55, B61, B173, B174) Use a session with no scope `state-operate`. Check that the connection is Connected. Check that Send is disabled. Use a session with no scope `state-read`. Check the Failed state with the reason missing scope. End the access session of an environment with one route. Select the retry action two times. Check the reason revoked session after each attempt. Add the same address with a new invitation. Check that the connection is Connected and that the entry has one route.

## Open questions

- Q1. Keep the catalog stream open or close at 30 idle seconds? Owner lane: build. Blocking requirement: B11. Current default: close at 30 seconds. Status: answered.
- Q2. Which permission modes can a draft save? Owner lane: spec, area 10. Blocking requirement: B26. Current default: area 10 basic mode. Status: answered. Answer: each of the four modes of `10-thread-creation-and-composer.md` B12. B15 there stores the mode of a draft.
- Q3. How long does a closed thread view stay in memory? Owner lane: build. Blocking requirement: B18. Current default: five minutes. Status: answered.
- Q4. Which text does the failed note show without a server message? Owner lane: build. Blocking requirement: B23 and E9. Current default: generic sync note. Status: answered. Answer: the words are a build choice.
