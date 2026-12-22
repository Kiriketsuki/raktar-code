# 18 Environments and access

## Purpose

This area covers the environments a person connects to and the addresses a local server reports. It covers the exposure mode of a local server, access invitations and access sessions. A person on a second machine adds an environment with an access invitation. The person also manages the environment list, invitations and access sessions.

## Scope and out of scope

In scope for Slice 2:

- An environment list saved on a client and routes over local network addresses and addresses on the tailnet.
- The exposure modes of a local server and the network addresses that it reports.
- Access invitations, the invitation link and the typed invitation code.
- The access session list and the revoke actions.
- Adding an environment on a second machine.

Waiting for later parts and areas:

- Device approval waits for a later part of this area.
- HTTPS through the tailnet proxy waits for a later part of this area.
- SSH launch, tunnels and the hosted relay wait for a later part of this area.
- Partner environment links, partner threads and environment moves wait for a later part of this area.
- Public network addresses and VPN addresses wait for a later part of this area.
- The command line and services wait for a later part of this area.
- An invitation that only one possession key can redeem waits for a later part of this area.
- QR codes for invitation links wait for `26-mobile-app.md`.
- The browser client and browser-only access wait for `28-browser-only-access.md`.
- The type of the machine in an environment row waits for a later part of this area.
- The server update mark in an environment row waits for `08-desktop-shell-and-frame.md`.
- The switch that turns the local environment off waits for a later part of `01-environment-runtime.md`, `08-desktop-shell-and-frame.md` and this area.
- The control that shows the scopes of the own session on another environment waits for a later part of this area.
- The Unsupported state and version checks wait for a later part of `14-interface-state-and-sync.md`.
- Managed policy waits for `25-observability-and-policy.md`.
- The layout, controls and disabled states of the settings page belong to `15-settings-and-preferences.md`.

Out of scope for this area:

- Server start, state home, environment identity, environment card fields and bind hosts belong to `01-environment-runtime.md`.
- Wire paths, payloads, reply fields, proof tokens, token lifetimes and error tags belong to `02-wire-protocol.md`.
- Connection states, route choice, saved records, the order of the routes, fallback and the credential rule belong to `14-interface-state-and-sync.md`.
- The settings page and the display name rules belong to `15-settings-and-preferences.md`.
- The environment mark and the rows of connected environments belong to `09-sidebar-and-threads.md`.
- The draft project picker belongs to `10-thread-creation-and-composer.md`.
- The tool endpoint, tool access level and session tool credential belong to `22-tool-gateway-and-secrets.md`.
- This area uses no outside protocol.

## Actors

- Person. User at the desktop app who adds environments, changes the exposure mode, creates invitations and revokes sessions.
- Client. Program that speaks the wire protocol. The desktop app is first. A second machine has its own client.
- Desktop app. Client that shows the environment list, the access page, connection states and invitation links.
- Desktop shell. Native layer that stores the exposure mode on the machine that runs the local server and restarts it.
- Server. One server process for one environment. It reports network addresses and stores access invitations and access sessions.
- No outside tool takes part in this area.

## Terms

Use the terms in `00-overview.md` and `14-interface-state-and-sync.md`. This spec adds these local terms.

- Environments page. The view of the settings page that shows the environment list.
- Access page. The view of the settings page that shows access invitations and access sessions.
- Environment list. The list of environment entries on the environments page.
- Access invitation list. The list of open access invitations on the access page.
- Access session list. The list of active access sessions on the access page.
- Invitation link. A URL with an environment address, the path `/join` and the invitation code in its fragment.
- Plain connection. An HTTP connection that is not HTTPS.
- Standard grant. The default list of scopes of a new access invitation.
- Address on the tailnet. A name ending with `.ts.net`, an IPv6 address in `fd7a:115c:a1e0::/48` or an address of class `tailnet`.
- Reachable address. An address of the local environment that the desktop app finds and offers for an invitation link.

## Behaviour

### Exposure mode

- B1. The exposure mode is a setting of the desktop app for the machine that runs the local server. It is not a server setting.
- B2. The saved exposure mode defaults to Loopback mode.
- B3. The desktop app saves the exposure mode on that machine for later launches.
- B4. Only the desktop app on the machine that runs the local server may change the exposure mode. Its local desktop session makes the change.
- B5. The desktop app shows the exposure control only for the local environment, on the machine that runs its server.
- B6. A client on another machine cannot change the exposure mode.
- B7. When the person selects Network mode, the app asks for confirmation. The confirmation says that other devices can connect, that an invitation grants access and that the app restarts.
- B8. When the person selects Loopback mode from Network mode, the app asks for confirmation. The confirmation says that devices on the local network disconnect and that the app restarts.
- B9. A change of exposure mode saves the new mode and relaunches the desktop app under `01-environment-runtime.md` B44.
- B10. A change of exposure mode closes the sockets of connected clients. Clients follow the reconnect rules of `14-interface-state-and-sync.md`.
- B11. A change of exposure mode revokes no remote session. Remote sessions stay active until expiry or revoke.
- B12. The access page shows the mode in which the local server runs. After the loopback fallback of `01-environment-runtime.md` B40, it shows Loopback mode, although the saved mode is Network mode.
- B13. In Loopback mode the access page says that only this machine can connect. In Network mode it shows one reachable address and the other reachable addresses on request.

### Reported network addresses

- B14. In Loopback mode the server reports an empty `reported_addresses` list.
- B15. In Network mode the server reports each usable network address as an HTTP base address with the server port.
- B16. The server reports only private IPv4 addresses. It omits loopback addresses, link-local addresses and public addresses.
- B17. The server reports no IPv6 address in Slice 2.
- B18. The server omits container, virtual machine and Kubernetes interfaces. It also omits bridge interfaces of containers and virtual machines.
- B19. On Linux the server omits a bridge with no port that leads to a hardware device.
- B20. The server omits a Windows host-only adapter whose MAC address starts with `0a:00:27` or `00:50:56:c0:00`.
- B21. An interface is a Tailscale interface when its name starts with `tailscale` ignoring case or it holds a tailnet IPv6 address.
- B22. The server gives each reported address of a Tailscale interface the class `tailnet`. It gives every other reported address the class `local network`.
- B23. The server orders reported addresses by the interface order and address order of the operating system. It removes duplicates and keeps the first.
- B24. The server sends reported addresses only on the environment profile stream of `02-wire-protocol.md`.
- B25. A client with `state-read` gets `reported_addresses` in the snapshot and in updates of the environment profile stream.
- B26. The `reported_addresses` list holds one record for each reported address with the fields of Data.
- B27. An empty `reported_addresses` list means that the server has no address to report.
- B28. The snapshot carries the address list at the start of the subscription. The server resolves its addresses again after the subscription starts.
- B29. When the later resolution differs from the list in the snapshot, the server sends one update with the full new list.
- B30. A network address change while the server runs starts no server again and sends no update on an open stream. A new subscription reads the current list.
- B31. A snapshot or update that omits `reported_addresses` leaves the reported routes of the app unchanged as in `14-interface-state-and-sync.md` B87.

### Plain connections and address kinds

- B32. In Slice 2 a person may add an environment at a loopback address, a local network address or an address on the tailnet.
- B33. A plain connection over a local network outside the tailnet stays allowed.
- B34. The app shows a warning about a plain connection when the person turns on Network mode. This is a rule of Raktar Code, not baseline behaviour.
- B35. The warning says that the connection is not encrypted. It says that others on the same network can read what it carries and can take control of the machine. It says that a trusted VPN or a tailnet is safer. This is a rule of Raktar Code, not baseline behaviour.
- B36. The app shows the same warning when the person creates or shares an invitation link for an address outside the tailnet. This is a rule of Raktar Code, not baseline behaviour.
- B37. The warning does not block the step. The person may continue or cancel. This is a rule of Raktar Code, not baseline behaviour.
- B38. For this warning, a plain HTTP address on a local network counts as outside the tailnet. A loopback address, an address on the tailnet and an HTTPS address get no such warning. This is a rule of Raktar Code, not baseline behaviour.
- B39. The baseline app shows no warning about a plain connection. Its Network mode confirmation says only that other devices can connect, that an invitation grants access and that the app restarts.
- B40. The baseline terminal warning appears only for a command line server at an address that is neither HTTPS nor loopback. It says that anyone on the same network can read the token and control the machine.

### Reachable addresses

- B41. The desktop app shows the reachable addresses of the local environment on the access page. It offers them as base addresses of an invitation link. This list is separate from the reported network addresses. The server does not send it.
- B42. In Network mode the list holds the loopback address, one local network address and each tailnet IPv4 address of the machine, in this order. Each one is an HTTP address with the server port.
- B43. The local network address is a usable network address of `01-environment-runtime.md`. It is not an address on the tailnet and not in `100.64.0.0/10`. The app takes the first one in the order of the operating system. That interface is no tunnel, container, virtual machine or bridge interface. When there is none, it takes the first one on a bridge interface. Otherwise it takes the first one on any other interface.
- B44. In Loopback mode the list is empty.

### Access invitations

- B45. A caller with `sessions-manage` creates an access invitation through Access invitation create of `02-wire-protocol.md`. It needs no `sessions-read` scope.
- B46. The caller may put only scopes it holds into the invitation.
- B47. The caller may give the invitation an optional label.
- B48. The standard grant holds `state-read`, `state-operate`, `settings-update`, `providers-configure`, `files-read`, `sessions-read` and `sessions-manage`.
- B49. When the create call omits `scopes`, the invitation gets the standard grant.
- B50. The app offers two presets for the scopes of a new invitation: read only and standard.
- B51. The read only preset selects `state-read` and `files-read` when the caller holds them.
- B52. The standard preset selects every scope of the standard grant that the caller holds.
- B53. The app lists one check box for each scope that the caller holds. The person changes the selected scopes before create.
- B54. The app disables create while the selected scope list is empty. It tells the person to select at least one permission.
- B55. The app warns when `sessions-manage` is selected. It says that the client can create or revoke access for other devices.
- B56. A new invitation lasts five minutes from its creation.
- B57. An invitation code is one-time. A successful Remote session start spends it.
- B58. The code appears only in the create reply to the client that made the invitation.
- B59. The creating client holds the code in memory only for the current access page view. It shows the link and code from that copy.
- B60. Another client sees the invitation record without the code. It tells the person to create a new invitation to share from that client.
- B61. A caller with `sessions-manage` revokes an open invitation through Access invitation revoke. A revoked invitation starts no session.
- B62. Revoking an invitation ends no access session that was opened from it.
- B63. Revoking an access session changes nothing about an invitation that was already used.
- B64. An invitation is open until a Remote session start spends its code, a caller revokes it or its expiry passes.
- B65. An invitation that is spent, revoked or expired is not in the access invitation list.
- B66. The app hides an invitation when its expiry time passes, even before any update arrives.
- B67. Access invitation revoke moves an expired unused invitation to Revoked under `02-wire-protocol.md` B108. It changes no unknown, spent or revoked invitation under `02-wire-protocol.md` B107.
- B68. The server opens no remote session from an access invitation without a proof token from the possession key. This is a rule of Raktar Code, not baseline behaviour. The baseline also accepts a client with no key.
- B69. The server stores only a digest of each invitation code, not the code itself. This is a rule of Raktar Code, not baseline behaviour. The baseline stores the code itself, and it keeps the stored code after use and after expiry.
- B70. The server compares a typed invitation code by digesting it and matching the stored digest. This is a rule of Raktar Code, not baseline behaviour.
- B71. The invitation code never appears in stored state, a log, an error reply, an access stream record or another read reply. Storing only the digest is a rule of Raktar Code, not baseline behaviour.

### Invitation link and typed code

- B72. An invitation link has the form `<base address>/join#code=<invitation code>`. The code sits in the fragment part, not in the request.
- B73. The base address of an invitation link is the scheme, host and port of an environment address.
- B74. In Network mode the app offers each reachable address as the base address of an invitation link for the local environment.
- B75. In Loopback mode the app makes no invitation link and offers the code only.
- B76. On the access page of an environment on another machine the app makes no invitation link and offers the code only.
- B77. The code has 12 characters from 32 symbols. The symbols are digits 2 to 9 and letters A to Z without I and O.
- B78. The server accepts a typed code in upper case or lower case.
- B79. The server ignores white space and dashes in a typed code before the check.
- B80. The app accepts a full invitation link in the environment address field. It fills the address and code fields from the link.
- B81. The environment address field accepts an http, https, ws or wss address. An address without a scheme uses https.
- B82. The app removes the path, query and fragment from an environment address. It keeps the host and the port. It turns ws into http and wss into https.
- B83. A full link with no code in its fragment is not an invitation link. The app asks for a code.

### Adding an environment

- B84. A person adds an environment on another machine from the environments page. The dialog has an address field and a code field.
- B85. The person enters the address and invitation code, or pastes a full invitation link in the address field.
- B86. Before it sends the invitation code, the app reads the public environment card at the address.
- B87. The card request has a time limit of ten seconds.
- B88. The app checks the environment identity of the card against the existing environment entries.
- B89. When the card identity matches an existing environment entry at another address, the app stops before it sends the code and adds no route. It tells the person that the environment is already saved and to add a route from its settings.
- B90. When the person adds a route to an existing environment and the card identity differs, the app stops before it sends the code. It adds no route and tells the person that the address reaches a different machine. It says to add that machine as an environment.
- B91. When the card identity matches an existing environment entry at the same address, the app replaces that route credential and adds no second entry.
- B92. When the address reaches the local environment, the app adds no environment entry, spends the invitation code and shows its success notice.
- B93. When the address is missing or invalid, the app shows a message that the address is missing or invalid. It sends no code.
- B94. When the address does not answer with an environment card, the app shows a message that no environment answered at the address. It sends no code.
- B95. When the invitation code is unknown, expired, used or revoked, the app shows that the code is not valid.
- B96. A failed add leaves no new entry, route or token entry.
- B97. A successful add saves the new environment entry and opens its connection as in `14-interface-state-and-sync.md` B31.
- B98. The Add route dialog says that the app connects to the machine over another address, such as a tailnet name. It says that the address joins the existing routes and adds no second environment.

### Environment list and its actions

- B99. The environment list shows one row for each environment entry. The local environment has no row.
- B100. A row shows the display name and the connection state. With one route it shows the address of the route. With more than one route it shows the class of the route in use, or of the first route when none is in use.
- B101. A row shows the route count, a pin control, a switch and an actions menu.
- B102. The routes of an entry show each route by class, address and state. A reported route has a mark that the app found it automatically.
- B103. A paused environment entry has its connection closed and keeps its saved routes, token entries and cached views. The server keeps its session and the environment runs unchanged.
- B104. Switching a paused environment entry on opens a connection at once.
- B105. The rename action changes the server display name of the environment through Server settings save of `15-settings-and-preferences.md`. It needs a connected environment and the `settings-update` scope.
- B106. When the app cannot rename, it disables save and states the reason. The reasons are no connection or no `settings-update` scope.
- B107. A rename changes the display name for every client after the server saves it. The app then shows the new name on this device too. A rename changes no route address and no order of the routes.
- B108. Remove asks for confirmation. The confirmation says that the app forgets its credential and cached threads on this device and that switching off keeps the entry.
- B109. On confirmation the app removes the environment entry, its routes, token entries, cached views and drafts as in `14-interface-state-and-sync.md` B118.
- B110. Removing an environment entry makes no call to the server. The server keeps its access session and the environment keeps running.
- B111. The retry action starts a new connection attempt at once and resets the delay as in `14-interface-state-and-sync.md` B5 and B41. The server state does not change.
- B112. A retry action appears in the connection details of an enabled environment entry after a connection failure.
- B113. The person can pin an environment entry. The environment list lists pinned entries before unpinned entries.
- B114. The local environment has no environment entry. The person cannot pause, remove or retry it as an entry.
- B115. The display name of the local environment is a server setting of its local server as in `15-settings-and-preferences.md` B41 to B45.

### Access session list and revoke

- B116. The access session list shows every active access session of the environment to a client with `sessions-read`. It includes the session of the caller.
- B117. A session row shows a name, device kind, operating system, IP address when known and scopes. It also shows a connection status and a mark for the session of the caller.
- B118. The name of a session row is its label when set. Otherwise it is its operating system when known, or the kind of the session.
- B119. A session row shows the kind of the session, so that the person sees which row is the local desktop session.
- B120. The connection status says Connected while the session has a live socket or is the session of the caller. Otherwise it says the last connected time, or that the session never connected.
- B121. A caller with `sessions-manage` may revoke another access session. A caller without it gets a disabled revoke control.
- B122. The row of the session of the caller has no revoke control. A call to revoke it gets `conflict` with reason `own-session` as in `02-wire-protocol.md` B114.
- B123. Revoking a session whose possession key equals the key of the caller ends only that session.
- B124. Revoking a session whose possession key differs from the key of the caller ends every access session with that key.
- B125. A remote session with `sessions-manage` can end the local desktop session as in `02-wire-protocol.md` B115. The access session list shows that row with a revoke control. The local desktop session has no possession key, so the revoke ends only that session.
- B126. After the local desktop session ends, its sockets close and the next call gets `revoked-access` as in `02-wire-protocol.md` B123, B126 and E20. The person at that machine sees the local connection fail with the reason revoked session. A new desktop app start opens a new local desktop session under `02-wire-protocol.md` B19.
- B127. Other access sessions revoke ends every access session except the session of the caller, including sessions with the same possession key.
- B128. Other access sessions revoke from a remote session ends the local desktop session too. It counts the local desktop session in `ended_count` as in `02-wire-protocol.md` B121.
- B129. Other access sessions revoke also revokes every open invitation as in `02-wire-protocol.md` B122.
- B130. The access page shows a revoke action for each open invitation and each access session except the session of the caller.
- B131. After a revoke the access stream removes the revoked invitation or session through an access update as in `02-wire-protocol.md` B110 and B125.
- B132. A person without `sessions-manage` cannot revoke an invitation or session. The revoke control is disabled or absent.
- B133. After a revoke, the client on the second machine sees a failed connection with the reason revoked session. Its next call gets `revoked-access` as in `02-wire-protocol.md` E20.
- B134. After a session expires, the client sees a failed connection with the reason expired session. Its next call gets `expired-session` as in `02-wire-protocol.md` E20.
- B135. The app tells the person to get a new access invitation and connect again.
- B136. A person with `sessions-manage` on the server creates a new access invitation for access again. The person on the second machine adds it with Add route or Add environment.

## States and transitions

Exposure mode states are Loopback mode and Network mode. Loopback mode moves to Network mode on a confirmed selection. Network mode moves to Loopback mode on a confirmed selection. Selecting the saved mode changes nothing as in `01-environment-runtime.md` B45.

Access invitation states are Open, Spent, Revoked and Expired.

- New to Open on create.
- Open to Spent when Remote session start spends the code.
- Open to Revoked on Access invitation revoke.
- Open to Expired when its expiry time passes.
- Expired to Revoked on Access invitation revoke of an expired unused invitation.
- Spent and Revoked are final. An expired unused invitation can still move to Revoked.

Access session states are Active, Revoked and Expired as in `02-wire-protocol.md`. The access session list holds only Active sessions. A revoked or expired session refuses its token and closes its sockets. A local desktop session also ends on replacement and expiry.

Environment entry states are enabled or paused. A new entry is enabled. An enabled entry moves to paused on switch off. A paused entry moves to enabled on switch on and opens a connection. Removing the entry removes it and its local data. An entry is also pinned or unpinned. The connection state of an enabled entry follows `14-interface-state-and-sync.md`. The local environment has no entry state.

## Data

### Exposure mode setting

- Value. Loopback mode or Network mode. Required. Visible on the access page. Default Loopback mode.
- The value lives on the machine that runs the local server and is not in server settings.

### Reported address record

This record is one item of the `reported_addresses` list on the environment profile stream.

- `address`: string, required, visible. The HTTP base address with scheme, IPv4 host, port and trailing `/`.
- `class`: string, required, visible. `local network` or `tailnet`.

### Access invitation record

This record sits in the access stream snapshot and updates for an open invitation.

- `invitation_id`: string, required, visible. The invitation id.
- `label`: string, optional, visible. The label given at create.
- `scopes`: list of scope names, required, visible. The granted scopes.
- `created_at`: timestamp, required, visible. The creation time.
- `expires_at`: timestamp, required, visible. The end of the five-minute life.

The invitation code is never in this record. It has 12 characters from an alphabet of 32 symbols. The symbols are digits 2 to 9 and letters A to Z without I and O. The server stores only its digest.

### Access session record

This record sits in the access stream snapshot and updates for an active session.

- `access_session_id`: string, required, visible. The access session id.
- `kind`: string, required, visible. `local desktop session` or `remote session`. The baseline shows a subject name instead. This field is a build choice of Raktar Code.
- `label`: string, optional, visible. The client label given at start.
- `device_kind`: string, optional, visible. The client device kind.
- `operating_system`: string, optional, visible. The client operating system.
- `ip_address`: string, optional, visible. The client address when known.
- `scopes`: list of scope names, required, visible. The granted scopes.
- `connected`: boolean, required, visible. True while at least one socket is open for the session.
- `last_connected_at`: timestamp, optional, visible. Absent when the session never connected.
- `current`: boolean, required, visible. True for the session of the caller.
- `issued_at`: timestamp, required, visible. The start time of the session.
- `expires_at`: timestamp, required, visible. The end time of the session as in `02-wire-protocol.md` B73.

The session record never holds a session token, pass, proof token or possession key as in `02-wire-protocol.md` B138.

### Environment entry fields

The fields of an environment entry belong to `14-interface-state-and-sync.md`. This area uses the display name, enabled state, pinned state and route list.

### Invitation link form

An invitation link has the form `<base address>/join#code=<invitation code>`. The base address is an http or https origin of the environment. The code sits in the fragment part only.

## Messages and protocols

This area uses the wire protocol of `02-wire-protocol.md`. That spec owns every path, payload field, reply and error tag. The message names below use the names of that spec.

- Exposure mode read and change. Sender is the desktop app and receiver is the desktop shell. Content is the exposure mode value. Reply is the saved exposure mode or an error. Field names belong to Raktar Code. The transport is a build choice.
- Access invitation create. Client to server. Content is the optional label and optional scopes. Reply carries the invitation id, code, expiry and optional label. The code appears in this reply only.
- Access invitation revoke. Client to server. Content is the invitation id. Reply carries `revoked`.
- Access session revoke. Client to server. Content is the access session id. Reply carries `revoked`.
- Other access sessions revoke. Client to server. Content is empty. Reply carries `ended_count`.
- Remote session start. Client to server. Content carries the invitation code, optional scopes and client details. Reply carries the session token, scopes and token expiry. The app reads the environment card before this call.
- Access stream. Server to client on a socket subscription with stream name `access`. Content is the snapshot and updates of the invitation and session records in Data.
- Environment profile stream. Server to client on a socket subscription with stream name `environment`. Snapshot and updates carry `reported_addresses` with the records in Data. Area 02 owns the stream rules.
- Invitation link. This is a client form, not a wire message. The app parses a full link in the address field and builds a link for a chosen base address.
- This area speaks no outside protocol.

## Errors and edge cases

- E1. The address field is missing or invalid. The app shows a message that the address is missing or invalid and sends no code. It adds no entry or route.
- E2. The code field is missing or empty. The app asks for a code and sends no code. It adds no entry or route.
- E3. The address does not answer with an environment card within ten seconds. The app shows a message that no environment answered at the address and sends no code. It adds no entry or route.
- E4. The card identity matches an existing environment entry at another address. The app stops before it sends the code and adds no route. It says the environment is already saved and to add a route from its settings.
- E5. The person adds a route to an existing environment and the card identity differs. The app stops before it sends the code and adds no route. It says the address reaches a different machine and to add it as an environment.
- E6. The address reaches the local environment. The app adds no environment entry, spends the invitation code and shows the success notice.
- E7. The address matches an existing route of the same environment. The app replaces that route credential and adds no second entry.
- E8. The invitation code is unknown, expired, used or revoked. Remote session start returns HTTP 401 `unauthenticated` with `details.reason` of `invalid-invitation` under `02-wire-protocol.md` E22. The app says the code is not valid and adds no entry or route.
- E9. Access invitation revoke names an unknown, spent or revoked invitation. It changes no invitation as in `02-wire-protocol.md` E24. An expired unused invitation moves to Revoked.
- E10. An invitation was already used. Revoking an access session created from it changes nothing about the invitation. Revoking the invitation returns `revoked` false and leaves the session active.
- E11. An invitation revoked before use starts no session. Sessions already opened from the invitation stay active.
- E12. Revoke names the session of the caller. The call gets HTTP 409 `conflict` with `details.reason` of `own-session` under `02-wire-protocol.md` E25. The session stays active and its row has no revoke control.
- E13. A remote session with `sessions-manage` revokes the local desktop session. The call replies `revoked` true and ends only the local desktop session. Its sockets close and the next call of the local desktop app gets HTTP 401 `unauthenticated` with `details.reason` of `revoked-access` under `02-wire-protocol.md` E20. The person at that machine sees the local connection fail with the reason revoked session.
- E14. A remote session calls Other access sessions revoke. The local desktop session ends with every other session and counts in `ended_count` as in `02-wire-protocol.md` B121. The person at that machine sees the local connection fail with the reason revoked session.
- E15. A client uses a revoked access session. Its sockets close and its next call gets HTTP 401 `unauthenticated` with `details.reason` of `revoked-access`. The app connection shows Failed with the reason revoked session and advises a new invitation.
- E16. A client uses an expired access session. Its sockets close and its next call gets HTTP 401 `unauthenticated` with `details.reason` of `expired-session`. The app connection shows Failed with the reason expired session and advises a new invitation.
- E17. The person pauses an environment entry. The connection closes and saved routes, token entries and cached views stay. The server session and the environment stay unchanged.
- E18. The person removes an environment entry. The entry and its local data go with no call to the server. The server session stays active.
- E19. The person tries to rename without a connection or without `settings-update`. Save is disabled and the app states the reason.
- E20. Access invitation create lacks `sessions-manage` or names a scope that the caller lacks. It gets HTTP 403 `scope-denied` with `details.required_scope` as in `02-wire-protocol.md` E24.
- E21. Access invitation create names an empty, duplicate or unknown scope. It gets HTTP 400 `invalid-request` with `details.reason` of `bad-scope` as in `02-wire-protocol.md` E24.
- E22. Remote session start has no proof token from the possession key. It gets HTTP 401 `unauthenticated` with `details.reason` of `proof-required` and spends no code. This is a rule of Raktar Code, not baseline behaviour.
- E23. An open invitation reaches its expiry time on screen. The app hides its row at that time. The server refuses the code as in E8.
- E24. The exposure mode changes while clients are connected. Sockets close and clients reconnect under `14-interface-state-and-sync.md`. Remote sessions stay active.
- E25. The invitation link has no code in its fragment. The app asks for a code and sends nothing.
- E26. A client without `sessions-read` subscribes to the access stream. It gets `scope-denied` from `02-wire-protocol.md` and receives no snapshot.
- E27. The access stream snapshot holds no invitations or no sessions. The empty list is present and the other list keeps its contents.
- E28. The person selects Network mode and the machine has no usable network address. The change fails as in `01-environment-runtime.md` E17. The page keeps the shown mode and shows the reason.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Open the access page on the server machine and on another client. Check the setting is on the server machine, defaults to Loopback and only the local desktop session changes it.
- A2. (B5, B6) View the access page for the local environment and for an environment on another machine. Try to change the mode from another machine. Confirm the control shows only for the local environment and another machine cannot change it.
- A3. (B7, B8) Select Network mode and then Loopback mode. Check both confirmations state the connect or disconnect text, the invitation check and the app restart.
- A4. (E28) Select Network mode on a machine with no usable network address. Confirm the failure of `01-environment-runtime.md` E17, the kept shown mode and the shown reason.
- A5. (B9, B10, B11, B12, B13) Change the mode with a client connected and read the page. Test the loopback fallback from `01-environment-runtime.md` B40. Confirm the relaunch, closed sockets, active remote sessions, shown mode, reachable address count and shown texts.
- A6. (B14, B15, B16, B17) Start the server in both modes with test interfaces. Confirm no addresses in Loopback and only private IPv4 addresses with the port in Network mode. Confirm no loopback, link-local, public or IPv6 address.
- A7. (B18, B19, B20, B21, B22) Add container, virtual machine, Kubernetes, isolated bridge, host-only adapter and Tailscale interfaces. Confirm the omissions and the `tailnet` or `local network` class.
- A8. (B23, B24, B25, B26, B27, B28, B29, B30, B31) Poll addresses with test interfaces and subscribe with and without `state-read`. Confirm order, deduplication, stream scope, snapshot, late update, empty list, omitted list, no live update and new subscription.
- A9. (B32, B33, B34, B36) Add loopback, local network and tailnet addresses. Turn on Network mode and create links from loopback, local network and tailnet addresses. Confirm plain local network allowed, warning on enable and warning for the local network link only.
- A10. (B35, B37, B38, B39, B40) Read the warning and try to continue and cancel. Test loopback, tailnet, local network and HTTPS addresses. Confirm wording, non-blocking, boundary, baseline wording and the marks as ours.
- A11. (B41, B42, B43, B44) Set up two local network addresses, one on a container interface and one tailnet IPv4 address. Run in Network mode and Loopback mode and read the reachable list. Confirm the list order, local network choice, container skip, tailnet entry, separate list and empty Loopback list. Confirm the server sends no reachable list.
- A12. (B45, B46, B47, B48, B49) Create invitations with and without scopes and a label. Confirm the scope subset rule, the standard grant, the default grant, the label and no `sessions-read` need.
- A13. (B50, B51, B52, B53, B54, B55) Open the create dialog with mixed caller scopes. Try each preset and empty selection. Confirm the checks, empty disable message and `sessions-manage` warning.
- A14. (B56, B57, B58, B59, B60, B61) Create one invitation and wait for expiry. Redeem it twice and view it from another client. Confirm five-minute life, one use, creator memory, other client record and revoke.
- A15. (B62, B63, B64, B65, B66, B67) Spend, revoke and expire invitations and revoke sessions. Confirm list membership, hidden row, revoke states and active sessions opened from invitations.
- A16. (B68, B69, B70, B71) Start a remote session without a proof token and inspect storage, logs, stream and replies. Confirm the error, no code spend, digest storage and no code text.
- A17. (B72, B73, B74, B75, B76) Build links in Network and Loopback mode on the local access page and on another machine. Confirm link form, fragment code, base address, reachable choices and no link in Loopback or on another machine.
- A18. (B77, B78, B79, B80, B81) Enter codes in each case, with spaces and dashes, a full link and each address scheme. Confirm code symbols, both cases, stripping, field fill, scheme accept and https default.
- A19. (B82, B83) Paste ws, wss, http and https addresses with paths and a link without code. Confirm host and port kept, path query fragment removed, ws to http and wss to https, and the code asked.
- A20. (B84, B85, B86, B87, B88, B97, B98) Add by code and by full link on a second machine. Confirm dialog fields, card read before code, time limit, identity check, success connection and route dialog text.
- A21. (B89, B90, B91) Add an existing environment at another address, add a route to a wrong machine and add the same address. Confirm both stops and messages, route replacement and no second entry.
- A22. (B92, B93, B94, B95, B96) Add the local environment, a missing or invalid address, no card answer, an old code and a failed add. Confirm local success no entry, both messages, invalid code message, no code sent and no new entry.
- A23. (B99, B100, B101, B102) Open the environment list with saved entries and routes. Confirm one row each, no local row, display name, route in use, state, controls, route fields and found mark.
- A24. (B103, B104, B105, B106, B107) Pause and switch on an entry and rename it online and offline. Confirm pause on this device only, open connection, blocked reasons, server name, new local name, route address and route order kept, and every client.
- A25. (B108, B109, B110, B111, B112) Remove an entry with confirmation and retry after a failure. Confirm forgotten local data, no server call, active server session, immediate retry, server state and retry placement.
- A26. (B113, B114, B115) Pin entries and inspect the local environment. Confirm pinned order, no local entry, no pause remove or retry and the local server name.
- A27. (B116, B117, B118, B119, B120) Open the session list from local and remote sessions. Confirm all active sessions, the caller row, row fields, name fallback, kind mark and status text.
- A28. (B121, B122, B123, B124, B130, B132) Open the list with and without `sessions-manage`. Try own revoke and same and different key revokes. Confirm disabled controls, conflict, end scope and revoke controls.
- A29. (B125, B126, B127, B128, B129, B131) End the local desktop session from a remote session and call revoke others. Confirm the reply, local app failure, new session, count, ended invitations and stream removal.
- A30. (B133, B134, B135, B136) Revoke and expire a remote session. Confirm the second machine sees Failed reason and next call tag, reads the advice and gets access again with a new invitation.

## Open questions

- Q1. Should the server have its own certificate, with its fingerprint in the invitation link for the app to check? Owner lane: Owner. Blocking requirements: B33, B72 and B80. Current default: plain local network connections stay allowed with the warning of B34 to B36. This is a proposal for later, not baseline behaviour. A typed code cannot carry the fingerprint. Status: open.
