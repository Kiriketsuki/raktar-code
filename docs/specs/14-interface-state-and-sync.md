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

- Remote connection state, route order, attempt, reported routes, identity check, credential rule, saved state, interface state.

Waiting after Slice 1:

- Offline pause, version warnings and update actions, shared cache, multi tab sync and client commands: this area after Slice 2.
- Better route search, route rest, transport failure recheck and silent route rotation: this area after Slice 2.
- HTTPS routes, SSH routes, tunnels, hosted relay and device approval: `18-environments-and-access.md`.
- Environment list, exposure and invitations: `18-environments-and-access.md`. Version data: `01-environment-runtime.md` and `02-wire-protocol.md`.
- Other subscriptions: settings and providers (`05-provider-engine.md`, `15-settings-and-preferences.md`). Clones (`07-projects-workspaces.md`). Repository and worktrees (`19-git-and-checkpoints.md`). Terminals and previews (`17-terminals-and-previews.md`). Pull requests (`20-pull-requests-and-issues.md`). Workflows and attention queues (`23-scheduling-and-workflows.md`). Resource data (`25-observability-and-policy.md`).
- Other local interface state: this area and feature areas. Windows and navigation: `08-desktop-shell-and-frame.md`. Search history: `09-sidebar-and-threads.md`. Parked prompt and composer extras: `10-thread-creation-and-composer.md`. Settings and themes: `15-settings-and-preferences.md`. Work panel: `16-work-panel-and-files.md`. Terminals and previews: `17-terminals-and-previews.md`. Closed views and popouts: this area after Slice 1.

Out of scope for this area:

- Wire rules, connection passes, scopes, replay limits and error tags: `02-wire-protocol.md`.
- Durable server state: `03-durable-state.md`.
- Environment launch and profiles: `01-environment-runtime.md`.
- Project and thread content: `04-orchestration-core.md`, `05-provider-engine.md`, `07-projects-workspaces.md`, `09-sidebar-and-threads.md`, `11-conversation-timeline.md` and `12-requests-and-approvals.md`.
- Desktop shell windows and routes: `08-desktop-shell-and-frame.md`.
- Draft lifecycle and composer input: `10-thread-creation-and-composer.md`. This spec covers the saved copy.
- Settings values and storage: `15-settings-and-preferences.md`.
- Agent Client Protocol: `05-provider-engine.md` and `06-provider-onboarding.md`.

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
- Stored route. A stored route holds one environment address, its class and token entry.
- Route class. A route class is loopback, local network or tailnet.
- Reported address. A reported address is one address a server reports.
- Reported route. A reported route comes from a reported address.
- Token entry. A token entry holds one session token and its expiry.
- Away environment. An away environment is an entry not in the Connected state.
- Off entry. An off entry is an entry the person switched off.

## Behaviour

Connection:

- B1. The app opens one local connection at start and keeps it for the run. B31 replaces this rule in Slice 2.
- B2. The app shows Connecting, Connected, Reconnecting or Failed. It shows the failure reason. B35 replaces this rule in Slice 2.
- B3. The app closes a connection with no frame for 15 seconds and reconnects.
- B4. A first failure waits 1 to 2 seconds, doubling to five minutes. A live drop retries in 125 to 250 milliseconds. A failure after a live drop waits 2 to 4 seconds.
- B5. A connection up for 30 seconds or a manual retry resets the delay.
- B6. A blocking failure puts the connection in Failed with its reason. The app starts no backoff retry.
- B7. The person can retry from the connection banner while the connection reconnects or fails.
- B8. While the connection is not ready, both views stay on screen. B110 replaces this rule in Slice 2.
- B9. The composer shows the banner after two seconds without a ready connection. A failure shows it at once. B111 and B114 replace this rule in Slice 2.
- B10. An active thread row shows the connection status instead of work status. B117 replaces this rule in Slice 2.

Catalog stream:

- B11. The app opens one catalog stream subscription when the first view reads the catalog. It closes it 30 seconds after the last view leaves.
- B12. The app loads a catalog snapshot, replaces the view and sets the cursor to its sequence.
- B13. The app applies catalog updates above the cursor in order and advances it. It ignores updates at or below.
- B14. A catalog update changes project and thread rows. A cursor only update changes no row.
- B15. On reconnect, the app resumes from its cursor with a snapshot under 12 hours for the same version and migration. Otherwise it loads a fresh snapshot.
- B16. When replay from the cursor fails, the app keeps rows and loads a fresh snapshot. An update for a missing thread gives the same result. It continues from the new cursor.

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

- B25. The app saves sidebar view state on the client device: project expansion, project order and thread last visit times.
- B26. The app saves a local draft on the client device. It holds draft id, environment, project, created time, text, configured provider, model, permission mode and promotion target.
- B27. The app writes sidebar changes after 500 milliseconds and draft changes after 300 milliseconds. It flushes pending writes on window unload.
- B28. Saved sidebar state and drafts survive a restart or reload. They stay on that device only.
- B29. The app removes a saved draft on send or clear. After a send it links the draft to the new thread until the server thread shows the message or a run. It then removes the record and moves remaining text.
- B30. The app does not keep a draft with no text and no stored choice.

### Slice 2: Connections and states

- B31. The app opens one connection per enabled environment entry at start.
- B32. The app keeps the connection until switch off, entry removal or quit.
- B33. A saved route change closes and reopens the connection.
- B34. One connection failure changes no other, including local.
- B35. Each connection shows one state: Not connected, Connecting, Connected, Reconnecting or Failed.
- B36. Reconnecting shows reason and waits to retry.
- B37. Failed shows reason and starts no backoff. A manual retry starts an attempt.
- B38. A blocking failure stops retry when no other route fails temporarily.
- B39. The session ended. Failed shows that reason. A new invitation starts a session.
- B40. The host revoked it. Failed shows that reason. A new invitation starts a session.
- B41. The token lacks scope. Failed shows access reason. A new invitation with scope helps.
- B42. A route has another identity or no address record. Failed shows configuration reason. The person removes and adds the entry or route.
- B43. A token entry is missing or the host rejects token or proof. Failed shows authentication reason. A new invitation or correct clock helps.
- B44. One route refuses while another fails temporarily. The connection retries with that reason.
- B45. A temporary failure shows Reconnecting with reason. The app retries with backoff.
- B46. A network error is a temporary failure.
- B47. A timeout is a temporary failure.
- B48. A transport error is a temporary failure.
- B49. A route with no answer is a temporary failure.
- B50. A server authorization error is a temporary failure.

### Slice 2: Route order and connection attempt

- B51. Route classes rank in order: loopback, local network, tailnet.
- B52. Stored routes keep saved order.
- B53. A route added at a new address goes first in its class.
- B54. A route added at an occupied address replaces that route.
- B55. A reported route goes after faster classes and its class.
- B56. A reorder replaces saved order.
- B57. An attempt starts all route checks together.
- B58. A route check reads the public environment card with a 2.5 second limit.
- B59. The app waits up to 500 milliseconds for an earlier route before a later answered one.
- B60. A remembered route gets its own 500 millisecond wait before same class routes.
- B61. The app connects one route at a time. A failed route passes next.
- B62. The app tries no-answer routes after answering routes fail, in saved order.
- B63. Each route gets 15 seconds of setup. Reaching synchronization adds 75 seconds.
- B64. An incompatible server ends the attempt at once. Every route reaches that server.

### Slice 2: Last connected route

- B65. A connected route becomes the last connected route for the entry.
- B66. At next start, the app tries the last connected route first.
- B67. It forgets the route on reorder, route add, replace or removal, or entry removal.

### Slice 2: Reported addresses

- B68. A connected remote connection receives reported addresses in configuration and discovery updates.
- B69. The app skips loopback reported addresses.
- B70. The app skips a reported address already stored.
- B71. The app skips a reported address whose route breaks the credential rule.
- B72. Other reported addresses become reported routes with the active token entry.
- B73. An empty reported list clears reported routes.
- B74. An omitted reported list keeps reported routes.
- B75. A reported route goes when its address leaves the report.
- B76. A reported route goes when its token entry route goes.

### Slice 2: Environment identity check

- B77. Before a credential leaves, the app reads its public environment card and compares identity with the entry.
- B78. For a known entry, no credential or invitation code leaves before this compare.
- B79. A mismatch skips the route with no credential.
- B80. Every mismatch enters Failed with configuration reason. The person removes and adds the entry.
- B81. The first server update identity must match. A mismatch rejects the connection without row or cache.
- B82. A new entry has no identity to compare. The app reads its public card and uses its identity and label. It then redeems the code.
- B83. A card identity matching an existing entry elsewhere stops before the code. The app adds no route.

### Slice 2: Credential rule

- B84. The owning route may always carry the token.
- B85. An HTTPS route may carry the token.
- B86. A tailnet plain HTTP route may carry the token.
- B87. A local network plain HTTP route may carry the token in one case. The token came over plain HTTP on a local or public network.
- B88. A loopback plain HTTP route may carry the token in one case. The token came over plain HTTP on a local or public network.
- B89. The app skips routes breaking this rule and makes no such reported route.

### Slice 2: Renewal

- B90. The app renews a remote session token 60 seconds before expiry.
- B91. On an authentication refusal, the app renews once and retries. It skips this on revocation or rejected proof.
- B92. A temporary renewal failure keeps the old token. The app retries every five seconds near expiry, then each minute after expiry while the socket is open.
- B93. A refused renewal stops it. Failed shows the refusal reason. The person starts a new session.
- B94. At renewal period end, the host refuses renewal as ended session. Failed shows that reason. The person starts a new session.

### Slice 2: Saved environment entries

- B95. The app saves each entry with Slice 2 Data fields.
- B96. The saved label follows the live server name.
- B97. The desktop shell encrypts the catalog with system secure storage.
- B98. The app keeps the possession key pair in the device key store.
- B99. A session token never appears in a view, reply, error or log.
- B100. Without secure storage, the app reads and writes no catalog.
- B101. A missing or unreadable catalog starts empty and keeps a copy before replacing.
- B102. Removing one route deletes its stored route, token entry and reported routes using it.
- B103. Removing the last route removes the entry.
- B104. Removing an entry closes it and deletes its record, routes, tokens, cache and drafts.

### Slice 2: Per environment interface state

- B105. Each environment owns its views, session, streams, cursors and cache.
- B106. The app keys thread views by environment id and thread id.
- B107. Saved sidebar state keys projects and threads by environment id.
- B108. Each saved draft belongs to one environment.
- B109. A stale cursor or other environment update changes no view.
- B110. An away environment keeps held views and drafts on screen. Others stay live.
- B111. A thread of an away environment shows a composer banner with its name and state. The banner shows reconnecting or offline.
- B112. The banner shows the failure reason and a retry action.
- B113. The retry action switches on an off entry or retries now.
- B114. The banner waits two seconds while connecting or reconnecting. It appears at once for failure or off.
- B115. A remote environment shows a disconnect action after 20 seconds without a ready connection. It switches the entry off.
- B116. Send is blocked while the composer shows the connection banner.
- B117. A working thread in an away environment shows connection status instead of work status.
- B118. A thread is at work with an active run or background work.
- B119. The row shows Connecting, Reconnecting or Offline. Offline covers Failed, Not connected and off.
- B120. A pending approval mark stays before the connection status.
- B121. Other rows keep work status, time or unread label. Connected rows keep work status.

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

- Not connected. The person switched the entry off.
- Other states follow Connection states and transitions.
- Not connected starts Connecting on start or switch on.
- Any state goes to Not connected on switch off, removal or quit.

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
- Held to Synchronizing on reconnect. App resumes or reloads.
- Any row state to Synchronizing on gap reload.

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
- Held to Synchronizing on reconnect. App resumes or reloads.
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

### Thread view

- Projection. Thread content from areas 04, 05, 11 and 12. Object, required after snapshot, visible in header and timeline.
- Update cursor. Last applied sequence. Integer, required after snapshot, not shown, sent to resume.

### Saved sidebar state

- Expanded projects. Project id to expanded or collapsed. Map, optional, visible. No entry means expanded.
- Project order. Project ids in order. List, optional, visible.
- Last visit time. Thread id to timestamp. Map, optional, visible through area 13 unread state.
- Sidebar open. True for shown and false for hidden. Boolean, optional, visible. No entry means shown. The app saves it for windows 768 pixels and wider. A narrower window starts with the overlay closed and saves no change.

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
- Writes use the delays above and flush on unload. Saved state loads at start before the sidebar and drafts show.

### Slice 2: Saved environment entry

- Environment id. Text, required, visible.
- Label. Text, required, visible.
- Enabled. Boolean, required, visible.
- Pinned. Boolean, optional, visible.
- Order. Number, required, visible.
- Routes. Ordered route ids, required, visible.
- Last route. Text, optional, not shown.
- Token entries. Map, optional, not shown.

### Slice 2: Stored route

- Route id. Text, required, not shown.
- Class. Loopback, local network or tailnet. Required, visible.
- Address. Text, required, visible.
- Token entry id. Optional text, not shown.
- Reported. Boolean, optional, not shown.

### Slice 2: Token entry

- Token entry id. Text, required, not shown.
- Token. Text, required, secret, not shown.
- Expires at. Optional timestamp, not shown.


## Messages and protocols

This area uses the wire protocol of [02-wire-protocol.md](02-wire-protocol.md) and adds no wire messages. Area 02 names wire fields, error tags and server rules.

- Catalog stream subscription. App to server. Content: environment and optional last cursor. Reply: stream of snapshot, ordered updates, cursor only updates, marker or fresh snapshot request. Fields belong to area 02.
- Thread update channel subscription. App to server. Content: thread id and optional last cursor. Reply: stream of snapshot, ordered updates, text deltas, unknown event markers and marker. Fields belong to area 02.
- Saved state read and write. App to client storage. Content: saved sidebar state or one draft. Reply: stored value or nothing. Fields belong to this area.
- No outside tool protocol.

### Slice 2: Remote connection calls

- Environment card read. App to server, HTTP. Reply: area 01 card.
- Remote session start. App to server, HTTP. Area 02 fields. App stores token, expiry.
- Session renewal. App to server, HTTP. Area 02 fields. App replaces token.
- Live configuration. Server to app, area 02 subscription. Carries identity, label, addresses.

## Errors and edge cases

- E1. The connection drops. Views stay and Reconnecting shows. The app resumes from the last cursor.
- E2. The first attempt fails or times out. Reconnecting shows the reason. The banner waits two seconds. The app retries with backoff.
- E3. A blocking cause fails the connection. Failed shows the reason and starts no backoff. The person can retry.
- E4. The server cannot replay the catalog cursor. Rows stay and a fresh snapshot loads. The app continues from the new cursor.
- E5. A catalog update patches an absent thread. The app treats it as a gap and loads a fresh snapshot.
- E6. A delta mismatches local text. The syncing note shows, a fresh snapshot loads and replaces the view. After two mismatches it uses full updates.
- E7. A thread update reports deletion. The app drops the view, marks the thread deleted and removes the row. An open view leaves.
- E8. The catalog stream ends before its marker. Rows stay and the app resubscribes. The wait starts at 250 milliseconds and caps at 30 seconds. A stream item resets it.
- E9. A thread subscription fails. Messages stay and the failed note shows. The app retries from 250 milliseconds up to 30 seconds. An authorization failure is not retried.
- E10. The app opens an absent thread. It marks the thread missing once the catalog is live and returns home.
- E11. Saved local state is missing, unreadable or corrupt. The app starts from defaults with no drafts.
- E12. A save write fails. The change stays in memory. The saved copy can be older next start.
- E13. The device reports offline. The local connection does not pause in Slice 1. Offline pause waits for later.
- E14. One route fails while another answers. Connection uses the answer.
- E15. Every route fails temporarily. Reconnecting shows reason and retries.
- E16. One route refuses and another fails temporarily. Retry shows temporary reason.
- E17. A route has another identity. App skips it. Every mismatch fails configuration.
- E18. Session ended. Failed shows reason without retry. New invitation starts a session.
- E19. Session revoked. Failed shows reason without retry. New invitation starts a session.
- E20. Missing scope. Failed shows access reason. Invitation with scope helps.
- E21. Token entry missing or token or proof rejected. Failed shows authentication.
- E22. Stored route lacks address record. Failed shows configuration reason.
- E23. Reported address loopback, stored or breaking rule. App makes no route.
- E24. Reported list empty or omitted. Empty clears routes. Omitted keeps.
- E25. Reported address leaves list or token owner goes. Reported route goes.
- E26. New card matches saved entry elsewhere. App stops before code.
- E27. First server update identity differs. App rejects connection with no cache.
- E28. Catalog missing or unreadable. App starts empty and keeps copy.
- E29. No secure storage. App reads and writes no catalog.
- E30. Entry or last route removed. Connection closes and deletes records, tokens and drafts.
- E31. Renewal period ends. Host refuses renewal. Failed shows ended reason.
- E32. Away thread open. Views and drafts stay. Banner names environment. Row shows status.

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
- A12. (B25, B27, B28, E11, E12) Change sidebar state and type a draft, then restart. Check restore, delays, defaults, corrupt state and failed write.
- A13. (B26) Inspect a saved draft after restart. Check fields.
- A14. (B29, B30) Send a draft and clear an empty draft. Check states and saved copy.
- A15. (E8) End the catalog stream early. Check kept rows and growing delay.
- A16. (E10) Open an absent thread. Check return home.
- A17. (E13) Report offline. Check local connection does not pause.
- A18. (B31, B32, B33, B34, B104, E30) Switch, remove, reroute and quit. Check connections and deletion.
- A19. (B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, E17, E18, E19, E20, E21, E22) Fail each way. Check states, reasons, retry and invitations.
- A20. (B45, B46, B47, B48, B49, B50, E14, E15, E16) Fail routes temporary or mixed. Check Reconnecting, backoff and fallback.
- A21. (B51, B52, B53, B54, B55, B56) Add routes and reorder. Check route order.
- A22. (B57, B58, B59, B60, B61, B62, B63, B64) Use fast, slow, silent and bad routes. Check the timings and limits.
- A23. (B65, B66, B67) Connect, restart and change routes. Check last route.
- A24. (B68, B69, B70, B71, B72, B73, B74, B75, B76, E23, E24, E25) Report addresses. Check reported routes, skips and cleanup.
- A25. (B77, B78, B79, B80, B81, E17, E22, E27) Answer wrong identity. Check card compare, skip, Failed, cache.
- A26. (B82, B83, E26) Add entry and match saved entry elsewhere. Check card and stop before code.
- A27. (B84, B85, B86, B87, B88, B89, E23) Try tokens on route classes. Check allowed and refused routes.
- A28. (B90, B91, B92, B93, B94, E31) Renew, fail, refuse and end period. Check timing, Failed and new session.
- A29. (B95, B96, B97, B98, B99, B100, B101, E28, E29) Save, corrupt catalog, remove secure storage. Check fields, storage, logs, copy.
- A30. (B102, B103, E30) Remove routes. Check route, token entry and entry.
- A31. (B105, B106, B107, B108, B109, B110) Use two environments and stale cursors. Check separate state and held content.
- A32. (B111, B112, B113, B114, B115, B116, E32) Put environment away. Check banner, retry, delay, disconnect, send.
- A33. (B117, B118, B119, B120, B121, E32) Check away rows and connected rows.

## Open questions

- Q1. Keep the catalog stream open or close at 30 idle seconds? Owner lane: build. Blocking requirement: B11. Current default: close at 30 seconds. Status: open.
- Q2. Which permission modes can a draft save? Owner lane: spec, area 10. Blocking requirement: B26. Current default: area 10 basic mode. Status: open.
- Q3. How long does a closed thread view stay in memory? Owner lane: build. Blocking requirement: B18. Current default: five minutes. Status: open.
- Q4. Which text does the failed note show without a server message? Owner lane: build. Blocking requirement: B23 and E9. Current default: generic sync note. Status: open.
