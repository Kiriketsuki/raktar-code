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

- Connections, routes, identity check, credential rule and saved state.

Waiting after Slice 1:

- Offline pause, version checks, shared cache, multi tab sync and client commands: this area after Slice 2.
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
- Stored route. Stored address.
- Route class. Loopback, local network or tailnet.
- Reported address. Server address.
- Token entry. Saved session token.

## Behaviour

Connection:

- B1. The app opens one local connection at start and keeps it for the run. B31 replaces this rule in Slice 2.
- B2. The app shows Connecting, Connected, Reconnecting or Failed. It shows the failure reason. B32 replaces this rule in Slice 2.
- B3. The app closes a connection with no frame for 15 seconds and reconnects.
- B4. A first failure waits 1 to 2 seconds, doubling to five minutes. A live drop retries in 125 to 250 milliseconds. A failure after a live drop waits 2 to 4 seconds.
- B5. A connection up for 30 seconds or a manual retry resets the delay.
- B6. A blocking failure puts the connection in Failed with its reason. The app starts no backoff retry.
- B7. The person can retry from the connection banner while the connection reconnects or fails.
- B8. While the connection is not ready, both views stay on screen. B46 replaces this rule in Slice 2.
- B9. The composer shows the banner after two seconds without a ready connection. A failure shows it at once. B47 replaces this rule in Slice 2.
- B10. An active thread row shows the connection status instead of work status. B48 replaces this rule in Slice 2.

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

### Slice 2: Remote connections

- B31. The app opens a connection for each enabled entry at start and closes on switch off, removal or quit. Each entry has one connection and a route change restarts it. One failure changes no other.
- B32. A connection state is not connected, connecting, connected, reconnecting or failed. The app shows the reason for reconnecting and failed. Off entries are not connected. A blocking failure ends retry.
- B33. A blocking failure stops retry unless another route failed temporarily. Causes include an ended or revoked session, missing scope, wrong environment and bad token entry. Fix with new entry or invitation. Failed shows the reason and retry repeats it.
- B34. A temporary failure shows reconnecting with the reason and retries with backoff. Network, timeout, transport, no answer and server authorization errors are temporary. Silent machines are temporary. Other routes still try.
- B35. Route classes are loopback, local network and tailnet. Stored routes keep saved order. Learned routes go after faster classes. New routes go first among their class. A reorder forgets the last connected route.
- B36. The app checks all routes with a 2.5 second card read. Checks share a 500 millisecond head start, and a preferred route keeps one. It connects one route at a time with same kind checks racing. A failed route passes to the next. Silent routes try later and rotate.
- B37. The app remembers the last connected route and tries it first at the next start unless it cooled down. A better route that fails to connect cools down five minutes. A route that drops within 30 seconds or fails as switch target also cools down five minutes.
- B38. On a later route, the app looks for a better route every minute. It also looks on network change, wake, a better address or remembered route. A better route must answer and pass the check. The app reconnects over it. A silent better route is checked every 120 seconds up to 30 minutes. A transport failure checks the current address every five seconds and switches if silent.
- B39. The app learns reported addresses from a non local connected environment. Snapshot and discovery updates apply. Empty lists clear learned routes, omitted lists keep them. It skips loopback, saved addresses and blocked routes. A silent current address asks for addresses once. Other addresses become learned routes borrowing the active credential. It drops when unreported or its source goes.
- B40. Before a route carries a credential, the app compares its public card identity with the entry. It checks before redeeming an invitation code. No credential leaves before this check. A mismatch skips the route. With no match the connection fails configuration and the person adds the entry again. A mismatched first server update also fails, with no row or cache.
- B41. The owning route, HTTPS and tailnet plain HTTP may carry the token. Another route may carry it only if the token came over plain HTTP on a local network or public address. A token from HTTPS, loopback or the tailnet goes over no other plain HTTP route outside the tailnet. The app skips blocked routes.
- B42. A remote connection keeps B3 to B6. Each route gets 15 seconds of setup and 75 seconds after synchronization. Network change ends a retry wait without resetting the delay. An app return resets it.
- B43. The app renews a key bound token 60 seconds before expiry. It renews once on an authentication refusal, unless the host revoked the session or rejected the proof. A temporary failure keeps the old token and retries every five seconds near expiry, then every minute after expiry while the socket stays open. A blocked credential or ended renewal period fails it with that reason. The person starts a new session. Only key bound tokens renew.

### Slice 2: Saved environment entries

- B44. The app saves the entry and token entries in Slice 2 Data. The label follows the live server name. The shell encrypts the catalog with system secure storage. The possession key stays in the device key store. Without secure storage the app reads and writes no catalog. A token never appears in a view, reply, error or log. A missing or bad catalog starts empty and keeps a copy.
- B45. Removing an entry closes its connection and deletes its record, routes, profiles, credentials, cache and drafts. Removing one route deletes its profile, credential and borrowing learned routes. The last route removes it.

### Slice 2: Environment interface state

- B46. Each environment owns its views, session, streams, cursors and cache. Thread views use environment and thread id. Sidebar keys use environment id. Saved drafts belong to one environment. Stale cursors and foreign updates change no other environment. An away environment keeps held views and drafts on screen.
- B47. An unready environment shows a composer banner naming it and reconnecting or offline. It shows the reason and retry. It waits two seconds while connecting or reconnecting and appears at once for failure or off. A remote environment shows a disconnect action after 20 seconds. Send is blocked.
- B48. A working thread in an away environment shows connection status instead of work status. Working means an active run or background work. The row shows Connecting, Reconnecting or Offline. A pending approval mark stays first. Other rows keep work status, time or unread label.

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

- Not connected. Entry off. Other states and transitions follow Connection states and transitions.
- Not connected to Connecting on start or switch on.
- Any state to Not connected on switch off, removal or quit.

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
- Routes. Ordered ids, required, visible.
- Last route. Text, optional, not shown.
- Token entries. Map, optional, not shown.

### Slice 2: Stored route

- Route id. Text, required, not shown.
- Kind. Loopback, local network or tailnet. Required, visible.
- Address. Text, required, visible.
- Credential id. Optional text, not shown.

### Slice 2: Token entry

- Credential id. Text, required, not shown.
- Token. Text, required, secret, not shown.
- Key bound. Boolean, required, not shown.
- Expires at. Optional timestamp, not shown.

## Messages and protocols

This area uses the wire protocol of [02-wire-protocol.md](02-wire-protocol.md) and adds no wire messages. Area 02 names wire fields, error tags and server rules.

- Catalog stream subscription. App to server. Content: environment and optional last cursor. Reply: stream of snapshot, ordered updates, cursor only updates, marker or fresh snapshot request. Fields belong to area 02.
- Thread update channel subscription. App to server. Content: thread id and optional last cursor. Reply: stream of snapshot, ordered updates, text deltas, unknown event markers and marker. Fields belong to area 02.
- Saved state read and write. App to client storage. Content: saved sidebar state or one draft. Reply: stored value or nothing. Fields belong to this area.
- No outside tool protocol.

### Slice 2: Remote connection calls

- Environment card read. App to server, HTTP. Reply: card of area 01.
- Session start and renewal. App to server, HTTP. Fields of area 02. The app stores or replaces the token.
- Live configuration. Server to app, subscription of area 02. Carries identity, label and reported addresses.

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
- E14. A route fails and another answers. The connection uses the answer.
- E15. Every route fails temporarily. Reconnecting shows the reason and retries.
- E16. A route answers with another identity. The app skips it with no credential. Failed shows configuration.
- E17. A session ends, the host revokes it or renewal ends. Renewal stops and Failed shows the reason.
- E18. A credential lacks a scope. Failed shows the reason.
- E19. A token from HTTPS, loopback or tailnet meets a plain local network report. The app refuses it. Empty reports clear learned routes.
- E20. A bad catalog starts empty with a copy. Entry removal closes its connection and deletes records, cache and drafts.
- E21. An away environment keeps open views and drafts. The banner names it and the row shows status.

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
- A18. (B31, B45, E20) Switch, remove, change routes and quit. Check open, close and deletion.
- A19. (B32, B33, B34, E15, E17, E18) Fail temporarily and block. Check states, reasons, backoff and retry stop.
- A20. (B35, B36, B37) Use all route classes. Check order, checks, rotation, memory and cooldown.
- A21. (B38, E14) Make a better route answer. Check switch and silent backoff.
- A22. (B39, E19) Report addresses. Check learned routes, empty reports and source removal.
- A23. (B40, E16) Answer with another identity. Check no credential, skip and failure.
- A24. (B41, E19) Try token sources on route classes. Check allowed and refused routes.
- A25. (B42, B43, B44, E15, E17, E20) Slow setup, drop, renew and save. Check limits, delays, reset, renewal, encryption and copy.
- A26. (B46, B47, B48, E21) Use two environments, put one away. Check views, cursors, sidebar, drafts, banner and rows.

## Open questions

- Q1. Keep the catalog stream open or close at 30 idle seconds? Owner lane: build. Blocking requirement: B11. Current default: close at 30 seconds. Status: open.
- Q2. Which permission modes can a draft save? Owner lane: spec, area 10. Blocking requirement: B26. Current default: area 10 basic mode. Status: open.
- Q3. How long does a closed thread view stay in memory? Owner lane: build. Blocking requirement: B18. Current default: five minutes. Status: open.
- Q4. Which text does the failed note show without a server message? Owner lane: build. Blocking requirement: B23 and E9. Current default: generic sync note. Status: open.
