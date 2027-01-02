# 18 Environments and access

## Purpose

This area covers the environments a person connects to and the addresses a local server reports. It covers the exposure mode of a local server, access invitations and access sessions. A person on a second machine adds an environment with an access invitation. The person also manages the environment list, invitations and access sessions.

## Scope and out of scope

In scope for Slice 2:

- An environment list saved on a client and routes over addresses of each class of `14-interface-state-and-sync.md` B172.
- The exposure modes of a local server and the network addresses that it reports.
- Access invitations, the invitation link and the typed invitation code.
- The access session list and the revoke actions.
- Adding an environment on a second machine.
- The texts that the invitation dialog shows beside each scope and beside both presets.

Waiting for later parts and areas:

- Device approval waits for a later part of this area.
- HTTPS through the tailnet proxy waits for a later part of this area.
- SSH launch, tunnels and the hosted relay wait for a later part of this area.
- Partner environment links, partner threads and environment moves wait for a later part of this area.
- The VPN address of the own machine in the reachable address list waits for a later part of this area.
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
- The report of a public address by the server. The server closes each connection over such an address under `01-environment-runtime.md` B52.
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
- Address on the tailnet. A name ending with `.ts.net`, an IPv6 address in `fd7a:115c:a1e0::/48` or an address to which the server or the desktop shell gives the class `tailnet`.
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
- B15. In Network mode the server reports each network address that B16 allows. Each one is an HTTP base address with the server port.
- B16. The server reports only private IPv4 addresses. These are the addresses in `0.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `100.64.0.0/10` and `198.18.0.0/15`. It omits loopback addresses, link-local addresses and public addresses. This is baseline behaviour.
- B17. The server reports no IPv6 address in Slice 2.
- B18. The server omits the interfaces of containers, of virtual machines and of Kubernetes. It knows such an interface by the start of its name, and the letter case counts. The starts are `docker`, `veth`, `virbr`, `vmnet`, `vboxnet`, `vEthernet`, `podman`, `cni`, `flannel`, `cali`, `tunl`, `kube-ipvs`, `lxcbr` and `lxdbr`. Two more names count on each system. One is `br-` with exactly 12 lowercase hexadecimal digits. The other starts with `bridge` and three digits, and the first digit is no zero. On Linux, the starts `ve-`, `vb-` and `vz-` count too. The server looks at no other mark of an interface, except in B19 and B20. This is baseline behaviour.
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
- B30. After the later resolution of B28, a network address change starts no server again and sends no update on an open stream. A new subscription reads the current list.
- B31. A snapshot or update that omits `reported_addresses` leaves the reported routes of the app unchanged as in `14-interface-state-and-sync.md` B87.

### Plain connections and address kinds

- B32. In Slice 2 a person may add an environment at an address of each class of `14-interface-state-and-sync.md` B172.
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
- B42. In Network mode the list starts with the loopback address. One local network address follows, when one exists. Each tailnet IPv4 address of the machine comes after that. Each one is an HTTP address with the server port.
- B43. The local network address is a usable network address of `01-environment-runtime.md`. It is not an address on the tailnet and not in `100.64.0.0/10`. The app looks for it in three steps. Each step takes the first address in the interface order and the address order of the operating system. The three steps are baseline behaviour. A public address is no usable network address, so the app shows none here. It offers none as the base address of an invitation link. This is a rule of Raktar Code, not baseline behaviour. The baseline can show a public address here.
- B44. Step one looks at the interfaces that are no virtual interface and whose name does not start with `br-`. When it finds none, step two looks at all interfaces that are no virtual interface. When it finds none, step three looks at every interface.
- B45. The app knows a virtual interface by the start of its name. The names are `bridge` and a digit, `utun`, `ipsec`, `ppp`, `tun`, `tap`, `wg`, `docker`, `veth`, `virbr`, `vmnet`, `vboxnet`, `VirtualBox` or `VMware`. A name of `br-` and 12 lowercase hexadecimal digits is also a virtual interface.
- B46. In Loopback mode the list is empty.

### Access invitations

- B47. A caller with `sessions-manage` creates an access invitation through Access invitation create of `02-wire-protocol.md`. It needs no `sessions-read` scope.
- B48. The caller may put only scopes it holds into the invitation.
- B49. The caller may give the invitation an optional label. `02-wire-protocol.md` B218 to B220 give the form, the bound and the characters of this label. The app trims the label, and it sends none when the text is blank. This is baseline behaviour.
- B50. The standard grant holds `state-read`, `state-operate`, `settings-update`, `providers-configure`, `files-read`, `sessions-read` and `sessions-manage`.
- B51. When the create call omits `scopes`, the server takes the standard grant as the list. `02-wire-protocol.md` B102 says what a caller gets that lacks one scope of this grant.
- B52. The app offers two presets for the scopes of a new invitation: read only and standard.
- B53. The read only preset selects `state-read` and `files-read` when the caller holds them.
- B54. The standard preset selects every scope of the standard grant that the caller holds.
- B55. The app lists one check box for each scope that the caller holds. The person changes the selected scopes before create.
- B56. The app disables create while the selected scope list is empty. It tells the person to select at least one permission.
- B57. The app warns when `sessions-manage` is selected. It says that the client can create or revoke access for other devices.
- B58. A new invitation lasts five minutes from its creation.
- B59. An invitation code is one-time. A successful Remote session start spends it.
- B60. The code appears only in the create reply to the client that made the invitation.
- B61. The creating client holds the code in memory only for the current access page view. It shows the link and code from that copy. A client without `sessions-read` has no row for the new invitation, so it shows no link and no code. `15-settings-and-preferences.md` B102 says it too. Another environment in the picker of `15-settings-and-preferences.md` B66 ends this view too, so the code is then gone.
- B62. Another client sees the invitation record without the code. It tells the person to create a new invitation to share from that client.
- B63. A caller with `sessions-manage` revokes an open invitation through Access invitation revoke. A revoked invitation starts no session.
- B64. Revoking an invitation ends no access session that was opened from it.
- B65. Revoking an access session changes nothing about an invitation that was already used.
- B66. An invitation is open until a Remote session start spends its code, a caller revokes it or its expiry passes.
- B67. An invitation that is spent, revoked or expired is not in the access invitation list.
- B68. The app hides an invitation when its expiry time passes, even before any update arrives. The clock of the device decides this.
- B69. Access invitation revoke moves an expired unused invitation to Revoked under `02-wire-protocol.md` B108. It changes no unknown, spent or revoked invitation under `02-wire-protocol.md` B107.
- B70. The server opens no remote session from an access invitation without a proof token from the possession key. This is a rule of Raktar Code, not baseline behaviour. The baseline also accepts a client with no key.
- B71. The server stores only a digest of each invitation code, not the code itself. This is a rule of Raktar Code, not baseline behaviour. The baseline stores the code itself, and it keeps the stored code after use and after expiry.
- B72. The server compares a typed invitation code by digesting it and matching the stored digest. This is a rule of Raktar Code, not baseline behaviour.
- B73. The invitation code never appears in stored state, a log, an error reply, an access stream record or another read reply. Storing only the digest is a rule of Raktar Code, not baseline behaviour.
- B139. Beside the scope `files-read`, the app shows a text. It says that the holder can read files inside the project folders of this environment. It says that this scope opens no other file.
- B140. Beside the read only preset, the app shows a text. It says that the holder can read the threads. It says that the holder can read the content of files inside the project folders only. It says that the holder can see the names of the changed files in the Git repository of a project. It says that some of these files can be outside the project folder. It says that the holder can start no agent.
- B141. Beside the standard preset, the app shows a text. It says that the holder can start an agent. It says that an agent can read each file that the account of the server can read, also outside the project folders. B146 adds one ability to this text.
- B142. The dialog of `15-settings-and-preferences.md` for a new invitation shows these texts all the time, whatever the selection is. When the caller does not hold a scope of a preset, the text of the preset leaves out what this scope allows. The exact words are a build choice.
- B143. The limit in the text of B139 and the texts of B140 and B141 are rules of Raktar Code, not baseline behaviour. The baseline also shows a short text beside each scope, as B150 says. It shows none beside a preset. Its text for file reads names no limit, because the baseline has none.
- B144. A holder of `state-operate` can also add a project with another folder. This folder then counts as an Allowed workspace folder, unless it is a root under `07-projects-workspaces.md` B29. So the limit of `16-work-panel-and-files.md` B43 does not stop a holder of `state-operate`.
- B145. Beside the scope `providers-configure`, the app shows a text. It says that the holder can make the server run a program of their choice. It says that this program runs under the account of the server. The reason is that the holder can save another executable, its arguments and the enabled flag of the local agent. The ready check after the save then starts this executable, as `06-provider-onboarding.md` B11 and B50 say. B157 adds the settings of the local agent to this text.
- B146. The standard preset selects `providers-configure` when the caller holds it. Then the text of B141 also says that the holder can make the server run a program of their choice. It says that this program runs under the account of the server. The preset names this ability on its own, because such a program needs no agent and no permission mode limits it. The read only preset never selects this scope, so its text stays as B140 says.
- B147. B142 holds for the texts of B145 and B146 too. When the caller does not hold `providers-configure`, the dialog has no check box for it under B55. Then no text of the dialog names this ability.
- B148. What the texts of B145 and B146 say about a program is a rule of Raktar Code, not baseline behaviour. The baseline also shows a short text beside this scope, as B150 says. That text is about the work with providers and with sources of usage data. It does not say that the holder can run a program.
- B149. The texts of B145 and B146 change no right of a session. A save of a local agent setting needs only `providers-configure`, as in the baseline. The ready check after the save needs no scope, as `06-provider-onboarding.md` B50 says.
- B150. Beside each scope check box of B55, the app shows a short text. It says what a holder of this scope can do. Each scope has one text. The dialog shows it all the time, also while the scope is not selected. The exact words are a build choice. B151 to B157 give the meaning of each text in this slice. This is baseline behaviour.
- B151. The text of `state-read` says that the holder can read the projects and the threads of this environment. It says that the holder can read the status and the settings of this environment. It says that the holder can see the branch name and the names of the changed files in the Git repository of a project. It says that some of these files can be outside the project folder. `19-git-and-checkpoints.md` B1 to B8 and B45 state this read. The sentences on the repository are rules of Raktar Code, not baseline behaviour. The text of the baseline names no files.
- B152. The text of `state-operate` says that the holder can start an agent, send it messages and stop it. It says that the holder can answer the approval requests of an agent. It says that the holder can change and delete threads. It says that an agent can read each file that the account of the server can read, also outside the project folders. It says that the holder can add a project with another folder. B141 and B144 give the reasons for the sentences on files and on a project. Both sentences are rules of Raktar Code, not baseline behaviour. The text of the baseline names neither.
- B153. The text of `settings-update` says that the holder can change the display name and the keyboard bindings of this environment.
- B154. The text of `sessions-read` says that the holder can see the open access invitations and the access sessions of this environment.
- B155. The text of `sessions-manage` says that the holder can create and revoke access invitations and end other access sessions.
- B156. The warning of B57 does not replace the text of B155. The text shows all the time. The warning shows in addition, only while `sessions-manage` is selected. This is baseline behaviour.
- B157. The scope `files-read` has the text of B139, and the scope `providers-configure` has the text of B145. Neither scope has a second text. The text of B145 also says that the holder can change the settings of the local agent. The baseline names this work in its text too.

### Slice 2: Warning beside the scope that starts agents

- B158. The app also warns while `state-operate` is selected. The warning says that the holder can set each thread to Unrestricted. It says that an agent can then run commands with no question. It has the form and the place of the warning of B57, and it shows in addition to the text of B152. This is a rule of Raktar Code, not baseline behaviour. The baseline has no such warning.

### Slice 2: Note on connections from the internet

- B159. The access page shows a note beside the setting of the exposure mode, in both modes. It says that Network mode serves the home network and a private network, such as a tailnet. It says that the server closes each connection from the internet, as `01-environment-runtime.md` B52 says. So a forwarded port of a router does not work, and the note says this too. A person can still use a machine with a public address only, and the note names two ways in plain words. One is a private network, such as a tailnet. The other is a tunnel that the person makes to this machine, such as an SSH tunnel. The note gives the reason for the rule. An agent on this machine can change files and run commands, so no host on the internet may reach the server. `01-environment-runtime.md` B54 gives the limits of this rule. This is a rule of Raktar Code, not baseline behaviour. The baseline has no such note.

### Slice 2: Checks before an add

- B160. Before the app reads the card, it checks that the secure storage of `14-interface-state-and-sync.md` B112 is there. Without this storage the app sends nothing, and the invitation stays open. The dialog says that this device cannot save an environment. This is a rule of Raktar Code, not baseline behaviour. The baseline spends the code first, and then the save fails.
- B161. The checks before the code come in this order. The first one is the secure storage of B160. Next the dialog checks that the address field is not empty. It then checks the code field or a full link for a code, as B85 says. Then the app checks the form of the address under B95. Then come the card under B96 and the identity under B91, B92 and B94. The first check that fails gives the message, and the app sends no code. The place of B160 and B94 is a rule of Raktar Code. The rest is baseline behaviour.

### Slice 2: Added route, lost replies and refused routes

- B162. The dialog for a new route has the two fields of B86, and both are empty. Each new route needs an invitation code of its own. The checks are the ones of B161 without B91. B92 holds for another identity. After a good call at a new address the app saves the route with a token entry of its own, from the new access session. At the address of a route of this entry, `14-interface-state-and-sync.md` B61 holds. The other routes keep their token entries, and their access sessions stay. This is baseline behaviour.
- B163. The calls for invitations and for access sessions have no repeat key. Each of these calls has a time limit of 8 seconds. The app sends one call for each press. After a lost reply or the time limit it sends no second one on its own. The one repeat of `14-interface-state-and-sync.md` B103 stays, because the server refused that first call. When no reply arrives for a new invitation, an error shows and the dialog stays open. The app never shows the code of this invitation. A second press creates one more invitation. A client with the scope `sessions-read` shows both in its list, and the person can end the first one there. When no reply arrives for a revoke, an error shows too. The list still follows the access updates, so an ended row goes away. This is baseline behaviour.
- B164. The second mark of B104 shows only while the environment is connected over another route. The app sets it when the server refused the credential or the rights of this device over this route. A clock difference, a failed network and a wrong setting give no mark. The mark holds for this one route, also when other routes use the same token entry. It goes away when the route connects, when the route goes away and at the next start of the app. This is baseline behaviour.

### Invitation link and typed code

- B74. An invitation link has the form `<base address>/join#code=<invitation code>`. The code sits in the fragment part, not in the request.
- B75. The base address of an invitation link is the scheme, host and port of an environment address.
- B76. In Network mode the app offers each reachable address as the base address of an invitation link for the local environment.
- B77. In Loopback mode the app makes no invitation link and offers the code only.
- B78. On the access page of an environment on another machine the app makes no invitation link and offers the code only.
- B79. The code has 12 characters from 32 symbols. The symbols are digits 2 to 9 and letters A to Z without I and O.
- B80. The server accepts a typed code in upper case or lower case.
- B81. The server ignores white space and dashes in a typed code before the check.
- B82. The app accepts a full invitation link in the environment address field. It fills the address and code fields from the link.
- B83. The environment address field accepts an http, https, ws or wss address. An address without a scheme uses https.
- B84. The app removes the path, query and fragment from an environment address. It keeps the host and the port. It turns ws into http and wss into https.
- B85. A full link with no code in its fragment is not an invitation link. The app asks for a code.

### Adding an environment

- B86. A person adds an environment on another machine from the environments page. The dialog has an address field and a code field.
- B87. The person enters the address and invitation code, or pastes a full invitation link in the address field.
- B88. Before it sends the invitation code, the app reads the public environment card at the address.
- B89. The card request has a time limit of ten seconds.
- B90. The app checks the environment identity of the card against the existing environment entries.
- B91. This rule holds in the add environment dialog only. When the card identity matches an existing environment entry and no route of this entry has the entered address, the app stops. It sends no code and adds no route. It tells the person that the environment is already saved and to add a route from its settings.
- B92. When the person adds a route to an existing environment and the card identity differs, the app stops before it sends the code. It adds no route and tells the person that the address reaches a different machine. It says to add that machine as an environment.
- B93. When the card identity matches an existing environment entry and one of its routes has the entered address, the app replaces that route credential. It adds no second entry, and `14-interface-state-and-sync.md` B61 says what stays. The compare ignores the letter case of the host, a slash at the end and a default port. The scheme counts. This is baseline behaviour.
- B94. When the address reaches the local environment, the card of B88 names its identity. The app then stops before it sends the code, and it adds no environment entry. No session starts, and the invitation stays open. The dialog says that this address is the machine of the person, and it stays open. This is a rule of Raktar Code, not baseline behaviour. The baseline spends the code, leaves an unused access session on the server and shows its success notice.
- B95. When the address is missing or invalid, the app shows a message that the address is missing or invalid. It sends no code.
- B96. When the address does not answer with an environment card, the app shows a message that no environment answered at the address. It sends no code. The address can be a public address of `01-environment-runtime.md` B53. The message then also says that a server closes each connection from the internet. It names a private network, such as a tailnet, as the way that works. This part of the message is a rule of Raktar Code, not baseline behaviour.
- B97. When the invitation code is unknown, expired, used or revoked, the app shows that the code is not valid. The same message shows for a second press after a lost reply, because the first call spent the code.
- B98. A failed add leaves no new entry, route or token entry.
- B99. A successful add saves the new environment entry and opens its connection as in `14-interface-state-and-sync.md` B31.
- B100. The Add route dialog says that the app connects to the machine over another address, such as a tailnet name. It says that the address joins the existing routes and adds no second environment.

### Environment list and its actions

- B101. The environment list shows one row for each environment entry. The local environment has no row.
- B102. A row shows the display name and the connection state. With one route it shows the address of the route. With more than one route it shows the class of the route in use, or of the first route when none is in use. A public route shows its host name in place of the class. This is baseline behaviour.
- B103. A row shows the route count, a pin control, a switch and an actions menu.
- B104. The routes of an entry show each route by class and address. A route has at most two marks for its state. One says that it is in use, and the other says that the server refused this device there. A reported route has one more mark, which says that the app found it automatically. This is baseline behaviour.
- B105. A paused environment entry has its connection closed and keeps its saved routes, token entries and cached views. The server keeps its session and the environment runs unchanged. It stays paused after a new start of the app.
- B106. Switching a paused environment entry on opens a connection at once.
- B107. The rename action changes the server display name of the environment through Server settings save of `15-settings-and-preferences.md`. It needs a connected environment and the `settings-update` scope.
- B108. When the app cannot rename, it disables save and states the reason. The reasons are no connection or no `settings-update` scope.
- B109. A rename changes the display name for every client after the server saves it. The app then shows the new name on this device too. A rename changes no route address and no order of the routes.
- B110. Remove asks for confirmation. The confirmation says that the app forgets its credential and cached threads on this device and that switching off keeps the entry. While the environment is not connected, it also says that the access session of this device stays in the list on that machine. This last text is a rule of Raktar Code, not baseline behaviour.
- B111. On confirmation the app removes the environment entry, its routes, token entries, cached views and drafts as in `14-interface-state-and-sync.md` B118.
- B112. Before the app removes the entry of a connected environment, it sends Own session end of `02-wire-protocol.md` B222 one time. This holds for the removal of the last route too, under `14-interface-state-and-sync.md` B117. So each access session of this device ends on that server. The app does not wait for the reply, and a failed call shows no error. When the app then cannot delete its local data, `15-settings-and-preferences.md` E12 holds, and the access session has already ended. While the environment is not connected, the app sends nothing, and the server keeps the access session until it ends. The environment keeps running in both cases. This is a rule of Raktar Code, not baseline behaviour. The baseline makes no call and leaves the access session on the server.
- B113. The retry action starts a new connection attempt at once and resets the delay as in `14-interface-state-and-sync.md` B5 and B41. The server state does not change.
- B114. A retry action appears in the connection details of an enabled environment entry after a connection failure.
- B115. The person can pin an environment entry. The environment list lists pinned entries before unpinned entries. Inside each of these two groups the entries keep the order in which the person added them, so a new entry stands last. This is baseline behaviour.
- B116. The local environment has no environment entry. The person cannot pause, remove or retry it as an entry. The person can pin it, and the app saves this mark on the device. A pinned environment stands before the others in each picker that lists environments. The place of the local environment among the others is a build choice. This is baseline behaviour, except for the build choice.
- B117. The display name of the local environment is a server setting of its local server as in `15-settings-and-preferences.md` B41 to B45.

### Access session list and revoke

- B118. The access session list shows every active access session of the environment to a client with `sessions-read`. It includes the session of the caller.
- B119. A session row shows a name, device kind, operating system, IP address when known and scopes. It also shows a connection status and a mark for the session of the caller.
- B120. The name of a session row is its label when set. Otherwise it is its operating system when known, or the kind of the session.
- B121. A session row shows the kind of the session, so that the person sees which row is the local desktop session.
- B122. The connection status says Connected while the session has a live socket or is the session of the caller. Otherwise it says the last connected time, or that the session never connected.
- B123. A caller with `sessions-manage` may revoke another access session. A caller without it gets a disabled revoke control.
- B124. The row of the session of the caller has no revoke control. A call to revoke it gets `conflict` with reason `own-session` as in `02-wire-protocol.md` B114.
- B125. Revoking a session whose possession key equals the key of the caller ends only that session.
- B126. Revoking a session whose possession key differs from the key of the caller ends every access session with that key.
- B127. A remote session with `sessions-manage` can end the local desktop session as in `02-wire-protocol.md` B115. The access session list shows that row with a revoke control. The local desktop session has no possession key, so the revoke ends only that session.
- B128. After the local desktop session ends, its sockets close and the next call gets `revoked-access` as in `02-wire-protocol.md` B123, B126 and E20. The person at that machine sees the local connection fail with the reason revoked session. A new desktop app start opens a new local desktop session under `02-wire-protocol.md` B19. The note of the failure asks for this new start, as `14-interface-state-and-sync.md` B170 says.
- B129. Other access sessions revoke ends every access session except the session of the caller, including sessions with the same possession key.
- B130. Other access sessions revoke from a remote session ends the local desktop session too. It counts the local desktop session in `ended_count` as in `02-wire-protocol.md` B121.
- B131. Other access sessions revoke also revokes every open invitation as in `02-wire-protocol.md` B122.
- B132. The access page shows a revoke action for each open invitation and each access session except the session of the caller.
- B133. When a revoke ends an invitation or session, the access stream sends a removal update under `02-wire-protocol.md` B110 and B125. When a revoke changes nothing, the server sends no removal update for that call. An update from an earlier change can still arrive. `15-settings-and-preferences.md` B242 to B245 give the visible results.
- B134. A person without `sessions-manage` cannot revoke an invitation or session. The revoke control is disabled or absent.
- B135. When a revoke ends the access session of the second machine, its client sees a failed connection with the reason revoked session. Its next call gets `revoked-access` as in `02-wire-protocol.md` E20.
- B136. After a session expires, the client sees a failed connection with the reason expired session. Its next call gets `expired-session` as in `02-wire-protocol.md` E20.
- B137. For a remote connection, the app tells the person to get a new access invitation and connect again. `14-interface-state-and-sync.md` B170 gives the note of the local connection.
- B138. A person with `sessions-manage` on the server creates a new access invitation for access again. The person on the second machine adds it with Add route or Add environment.

## States and transitions

Exposure mode states are Loopback mode and Network mode. Loopback mode moves to Network mode on a confirmed selection. Network mode moves to Loopback mode on a confirmed selection. Selecting the saved mode changes nothing as in `01-environment-runtime.md` B45.

Access invitation states are Open, Spent, Revoked and Expired.

- New to Open on create.
- Open to Spent when Remote session start spends the code.
- Open to Revoked on Access invitation revoke.
- Open to Expired when its expiry time passes.
- Expired to Revoked on Access invitation revoke of an expired unused invitation.
- Spent and Revoked are final. An expired unused invitation can still move to Revoked.

Access session states are Active, Revoked and Expired as in `02-wire-protocol.md`. The access session list holds each Active session. It also holds an expired one while a socket of it is open, as `02-wire-protocol.md` B217 says. A revoked or expired session refuses its token and closes its sockets. A local desktop session also ends on replacement and expiry.

Environment entry states are enabled or paused. A new entry is enabled. An enabled entry moves to paused on switch off. A paused entry moves to enabled on switch on and opens a connection. Removing the entry removes it and its local data. An entry is also pinned or unpinned. The connection state of an enabled entry follows `14-interface-state-and-sync.md`. The local environment has no entry state.

## Data

### Exposure mode setting

- Value. Loopback mode or Network mode. Required. Visible on the access page. Default Loopback mode.
- The value lives on the machine that runs the local server and is not in server settings.

### Reported address record

This record is one item of the `reported_addresses` list on the environment profile stream.

- `address`: string, required, visible. The HTTP base address with scheme, IPv4 host, port and trailing `/`.
- `class`: string, required, visible. `local network` or `tailnet`.

### Reachable address record

This record is one item of the reachable address list of the desktop shell.

- `address`: string, required, visible. The HTTP base address with scheme, IPv4 host and port.
- `class`: string, required, visible. `loopback`, `local network` or `tailnet`. The desktop shell gives this class, and it is no route class.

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

- Exposure mode read and change. Sender is the desktop app and receiver is the desktop shell. Content is the exposure mode value. Reply is the mode in which the local server runs, or an error. Field names belong to Raktar Code. The transport is a build choice.
- Reachable address read. Sender is the desktop app and receiver is the desktop shell. Content is empty. Reply carries the list of reachable addresses with the record in Data, or an error. Field names belong to Raktar Code. The transport is a build choice.
- Access invitation create. Client to server. Content is the optional label and optional scopes. Reply carries the invitation id, code, expiry and optional label. The code appears in this reply only.
- Access invitation revoke. Client to server. Content is the invitation id. Reply carries `revoked`.
- Access session revoke. Client to server. Content is the access session id. Reply carries `revoked`.
- Other access sessions revoke. Client to server. Content is empty. Reply carries `ended_count`.
- Own session end. Client to server. Content is empty. Reply carries `ended_count`.
- Remote session start. Client to server. Content carries the invitation code, optional scopes and client details. Reply carries the session token, scopes and token expiry. The app reads the environment card before this call.
- Access stream. Server to client on a socket subscription with stream name `access`. Content is the snapshot and updates of the invitation and session records in Data.
- Environment profile stream. Server to client on a socket subscription with stream name `environment`. Snapshot and updates carry `reported_addresses` with the records in Data. Area 02 owns the stream rules.
- Invitation link. This is a client form, not a wire message. The app parses a full link in the address field and builds a link for a chosen base address.
- This area speaks no outside protocol.

## Errors and edge cases

- E1. The address field is missing or invalid. The app shows a message that the address is missing or invalid and sends no code. It adds no entry or route.
- E2. The code field is missing or empty. The app asks for a code and sends no code. It adds no entry or route.
- E3. The address does not answer with an environment card within ten seconds. The app shows a message that no environment answered at the address and sends no code. It adds no entry or route.
- E4. In the add environment dialog the card identity matches an existing environment entry, and none of its routes has the entered address. The app stops. It sends no code and adds no route. It says the environment is already saved and to add a route from its settings.
- E5. The person adds a route to an existing environment and the card identity differs. The app stops before it sends the code and adds no route. It says the address reaches a different machine and to add it as an environment.
- E6. The address reaches the local environment. The app adds no environment entry and sends no code. The invitation stays open, and the dialog says that this address is the machine of the person.
- E7. The address matches an existing route of the same environment. The app replaces that route credential and adds no second entry.
- E8. The invitation code is unknown, expired, used or revoked. Remote session start returns HTTP 401 `unauthenticated` with `details.reason` of `invalid-invitation` under `02-wire-protocol.md` E22. The app says the code is not valid and adds no entry or route.
- E9. Access invitation revoke names an unknown, spent or revoked invitation. It changes no invitation as in `02-wire-protocol.md` E24. An expired unused invitation moves to Revoked.
- E10. Once a client spends an invitation code, a revoke of that invitation returns `revoked` false and leaves the new session active. If the invitation row still shows, the update for the spent code removes it. That update can arrive before or after the revoke reply. Revoking the session changes nothing about the invitation.
- E11. An invitation revoked before use starts no session. Sessions already opened from the invitation stay active.
- E12. Revoke names the session of the caller. The call gets HTTP 409 `conflict` with `details.reason` of `own-session` under `02-wire-protocol.md` E25. The session stays active and its row has no revoke control.
- E13. A remote session with `sessions-manage` revokes the local desktop session. The call replies `revoked` true and ends only the local desktop session. Its sockets close and the next call of the local desktop app gets HTTP 401 `unauthenticated` with `details.reason` of `revoked-access` under `02-wire-protocol.md` E20. The person at that machine sees the local connection fail with the reason revoked session. The note asks the person to start the app again, as `14-interface-state-and-sync.md` B170 says.
- E14. A remote session calls Other access sessions revoke. The local desktop session ends with every other session and counts in `ended_count` as in `02-wire-protocol.md` B121. The person at that machine sees the local connection fail with the reason revoked session.
- E15. A client uses a revoked access session. Its sockets close and its next call gets HTTP 401 `unauthenticated` with `details.reason` of `revoked-access`. The app connection shows Failed with the reason revoked session and advises a new invitation.
- E16. A client uses an expired access session. Its sockets close and its next call gets HTTP 401 `unauthenticated` with `details.reason` of `expired-session`. The app connection shows Failed with the reason expired session and advises a new invitation.
- E17. The person pauses an environment entry. The connection closes and saved routes, token entries and cached views stay. The server session and the environment stay unchanged.
- E18. The person removes an environment entry that is not connected. The entry and its local data go with no call to the server. The server session stays active.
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
- E29. The device has no secure storage. The app sends nothing and adds no entry. The dialog says that this device cannot save an environment.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Open the access page on the server machine and on another client. Check the setting is on the server machine, defaults to Loopback and only the local desktop session changes it.
- A2. (B5, B6) View the access page for the local environment and for an environment on another machine. Try to change the mode from another machine. Confirm the control shows only for the local environment and another machine cannot change it.
- A3. (B7, B8) Select Network mode and then Loopback mode. Check both confirmations state the connect or disconnect text, the invitation check and the app restart.
- A4. (E28) Select Network mode on a machine with no usable network address. Confirm the failure of `01-environment-runtime.md` E17, the kept shown mode and the shown reason.
- A5. (B9, B10, B11, B12, B13, E24) Change the mode with a client connected and read the page. Test the loopback fallback from `01-environment-runtime.md` B40. Confirm the relaunch, closed sockets, active remote sessions, shown mode, reachable address count and shown texts.
- A6. (B14, B15, B16, B17) Start the server in both modes with test interfaces. Confirm no addresses in Loopback and only private IPv4 addresses with the port in Network mode. Confirm no loopback, link-local, public or IPv6 address.
- A7. (B18, B19, B20, B21, B22) Add container, virtual machine, Kubernetes, isolated bridge, host-only adapter and Tailscale interfaces. Confirm the omissions and the `tailnet` or `local network` class.
- A8. (B23, B24, B25, B26, B27, B28, B29, B30, B31) Poll addresses with test interfaces and subscribe with and without `state-read`. Confirm order, deduplication, stream scope, snapshot, late update, empty list, omitted list, no live update and new subscription.
- A9. (B32, B33, B34, B36) Add an address of each class of `14-interface-state-and-sync.md` B172. Turn on Network mode and create links from loopback, local network and tailnet addresses. Confirm plain local network allowed, warning on enable and warning for the local network link only.
- A10. (B35, B37, B38, B39, B40) Read the warning and try to continue and cancel. Test loopback, tailnet, local network and HTTPS addresses. Confirm wording, non-blocking, boundary, baseline wording and the marks as ours.
- A11. (B41, B42, B46) Read the reachable list in Network mode with a local network address and a tailnet address. Read it with a tailnet address only and in Loopback mode. Confirm contents, order, separate list, no server list and empty Loopback list.
- A12. (B43, B44, B45) Test an ordinary interface next to a virtual one and a `br-` interface of your own. Test a machine with only a virtual interface. Confirm the three steps, first address order and virtual names.
- A13. (B47, B48, B49, B50, B51, E20, E21) Create invitations with and without scopes and a label. Try create without `sessions-manage` or with a scope the caller lacks. Send an empty, duplicate or unknown scope and check the invalid-request reply. Confirm the scope subset rule, standard grant, default grant, label, no `sessions-read` need and scope error.
- A14. (B52, B53, B54, B55, B56, B57) Open the create dialog with mixed caller scopes. Try each preset and empty selection. Confirm the checks, empty disable message and `sessions-manage` warning.
- A15. (B58, B59, B60, B61, B62, B63) Create one invitation and wait for expiry. Redeem it twice and view it from another client. Confirm five-minute life, one use, creator memory, other client record and revoke.
- A16. (B64, B65, B66, B67, B68, B69, E9, E10, E11, E23) Spend, revoke and expire invitations and revoke sessions. Confirm list membership, hidden row, expired code refusal, revoke states and active sessions opened from invitations.
- A17. (B70, B71, B72, B73, E22) Start a remote session without a proof token and inspect storage, logs, stream and replies. Confirm the error, no code spend, digest storage and no code text.
- A18. (B74, B75, B76, B77, B78) Build links in Network and Loopback mode on the local access page and on another machine. Confirm link form, fragment code, base address, reachable choices and no link in Loopback or on another machine.
- A19. (B79, B80, B81, B82, B83) Enter codes in each case, with spaces and dashes, a full link and each address scheme. Confirm code symbols, both cases, stripping, field fill, scheme accept and https default.
- A20. (B84, B85, E25) Paste ws, wss, http and https addresses with paths and a link without code. Confirm host and port kept, path query fragment removed, ws to http and wss to https, and the code asked.
- A21. (B86, B87, B88, B89, B90, B99, B100) Add by code and by full link on a second machine. Confirm dialog fields, card read before code, time limit, identity check, success connection and route dialog text.
- A22. (B91, B92, B93, E4, E5, E7) Add an existing environment at another address, add a route to a wrong machine and add the same address. Confirm both stops and messages, route replacement and no second entry.
- A23. (B94, B95, B96, B97, B98, E1, E2, E3, E6, E8) Add the local environment, a missing or invalid address and an empty code. Then add with no card answer, an old code and a failed add. Confirm that the local environment gets no entry and spends no code. Confirm both messages, code asked, invalid code message, no code sent and no new entry.
- A24. (B101, B102, B103, B104) Open the environment list with saved entries and routes. Confirm one row each, no local row, display name, route in use, state, controls, route fields and found mark.
- A25. (B105, B106, B107, B108, B109, E17, E19) Pause and switch on an entry and rename it online and offline. Confirm pause on this device only, open connection, blocked reasons, server name, new local name, route address and route order kept, and every client.
- A26. (B110, B111, B112, B113, B114, E18) Remove an entry that is not connected, with confirmation. Let the connection of another entry fail. Select its retry action. Confirm forgotten local data, no server call, active server session, immediate retry, server state and retry placement.
- A27. (B115, B116, B117) Pin entries and inspect the local environment. Confirm pinned order, no local entry, no pause remove or retry and the local server name.
- A28. (B118, B119, B120, B121, B122, E27) Open the session list from local and remote sessions. Open the access stream with no invitations and with no sessions. Confirm all active sessions, the caller row, row fields, name fallback, kind mark, status text and both empty lists present.
- A29. (B123, B124, B125, B126, B132, B134, E12, E26) Open the list with and without `sessions-manage`. Try own revoke and same and different key revokes. Subscribe to the access stream without `sessions-read`. Confirm disabled controls, conflict, end scope, revoke controls and the denied subscription.
- A30. (B127, B128, B129, B130, B131, B133, E13, E14) End the local desktop session from a remote session and call revoke others. Confirm the reply, local app failure, new session, count, ended invitations and stream removal.
- A31. (B135, B136, B137, B138, E15, E16) Revoke and expire a remote session. Confirm the second machine sees Failed reason and next call tag, reads the advice and gets access again with a new invitation.
- A32. (B139, B140, B141, B142, B143) Open the dialog. Check the three texts and their meaning. Clear the selection and check that the texts stay. Open the dialog in a session that holds only `state-read` and `sessions-manage`. Check that the text of the read only preset names the changed files and no content of a file. Check that the text of the standard preset names no agent.
- A33. (B144) A remote session with the standard preset adds a project for another folder that is no root. It then reads a file in that folder and gets the contents.
- A34. (B145, B146, B147, B148, B149) Open the dialog in a session that holds every scope of the standard grant. Check the text beside the scope `providers-configure` and its meaning. Check that the text of the standard preset names the same ability. Check that the text of the read only preset does not name it. Clear the selection and check that these texts stay. Open the dialog in a session that holds only `state-read`, `state-operate` and `sessions-manage`. Check that the dialog has no check box for `providers-configure`. Check that the text of the standard preset names the start of an agent. Check that no text of the dialog names a program of the holder. Open a remote session that holds only `providers-configure`. Save another executable and the enabled flag of the local agent in this session. Check that the server accepts the save and that the ready check starts this executable.
- A35. (B150, B151, B152, B153, B154, B155, B156, B157) Open the dialog in a session that holds every scope of the standard grant. Check that it has seven scope check boxes with one text each. Check the meaning of each text against B139, B145, B151 to B155 and B157. Clear the selection. Check that the seven texts stay and that the warning of B57 does not show. Select `sessions-manage`. Check that its text stays and that the warning shows too. Take this selection away. Check that the text stays and that the warning goes. Open the dialog in a session that holds only `state-read` and `sessions-manage`. Check that it has two scope check boxes with one text each.
- A36. (B61, B158) Open the dialog in a session that holds every scope of the standard grant. Check that a warning on Unrestricted shows, because the dialog opens with the standard preset. Check that it says that an agent can then run commands with no question. Check that the text of the scope `state-operate` shows too. Take the selection of `state-operate` away. Check that this warning goes away and that the text of the scope stays. Create an invitation in a session with `sessions-manage` and without `sessions-read`. Check that the page shows no code and no link.
- A37. (B16, B18, B43) Give the machine one address in each range of B16, one public address and one link-local address. Check that the server reports only the ones in the ranges of B16. Add an interface with the name `br-0123456789ab` and one with the name `br0`, each with a private address. Check that the server reports only the address of `br0`. Leave the machine with a public address only. Check that the access page shows no public address and offers none in an invitation link. Select Loopback mode and then Network mode. Check that the second change fails and that the page shows the reason.
- A38. (B96, B159) Open the access page in Loopback mode and in Network mode. Check that the note shows each time. Check that it says that a forwarded port does not work. Check that it names a private network and a tunnel as the ways to a machine with a public address only. Add a new environment with the address `198.51.100.20` and an invitation code of another environment. Check that the message says that no environment answered. Check that it also says that a server closes each connection from the internet. Do the same with a private address where no server runs. Check that the message says only that no environment answered.
- A39. (B94, B160, B161, E6, E29) Create an invitation on the local environment. Add the address of this machine with its code. Check that the dialog stays open and says that this is the machine of the person. Check that the access session list has no new row. Use the same invitation from a second machine. Check that the add works there. Create another invitation on the local environment. Take the secure storage away and add this address with its code. Check the message. Check that the server got no request. Check that the invitation is still open.
- A40. (B61, B104, B105, B115, B116) Add an environment. Create an invitation, select the added environment in the picker and come back. Check that the row shows no code. Add two more environments and pin the second one. Check that it stands first and that the other two keep their order. Pause one and start the app again. Check that it is still paused. Pin the local environment. Check that it stands before the unpinned ones in the picker of the Access page.
- A41. (B32, B91, B93, B162) Add an environment with two routes. Enter the address of its second route with a capital letter and a slash at the end. Use a new invitation code. Check that no second entry exists. Check that the order of the routes is as before. Enter a third address of this machine in the add environment dialog. Check that the app sends no code. Check that the message names the settings of this environment. Open the add route dialog. Check that both fields are empty. Add the third address with a new code. Check three routes and one more access session on the server.
- A42. (B97, B104, B163, B164) Open the add environment dialog. Hold the reply to the start of the remote session back. Check the error text in the dialog. Press the action again. Check that the message says that the code is not valid. Open the Access page in a session with `sessions-manage` and `sessions-read`. Hold the reply to the create of an invitation back. Check an error and an open dialog. Press the action again. Check that the list shows two invitations. Use an environment with two routes. End the access session of its first route from a second client. Break the connection. Check that the app connects over the second route. Check the mark at the first route.
- A43. (B110, B112) Use a second client that shows the access session list of each machine of this check. Press Remove for a connected environment. Check that the question names no session that stays. Confirm it. Check that the list of that machine has no row for this device. Stop the server of a second environment. Press Remove for this environment. Check that the question says that the access session of this device stays there. Confirm it. Start this server again. Check that its list still has the row of this device.
- A44. (B69, B133, E9, E10) Keep an access stream open. Use an invitation and read its removal update. Revoke that invitation. Check `revoked` false, no further removal and an active session. Revoke a session that shares no possession key with any other session. Read its removal update and revoke it again. Check `revoked` false and no further removal. `15-settings-and-preferences.md` A80 and A81 cover a delayed update.

## Open questions

- Q1. Should the server have its own certificate, with its fingerprint in the invitation link for the app to check? Owner lane: Owner. Blocking requirements: B33, B74 and B82. Current default: plain local network connections stay allowed with the warning of B34 to B36. This is a proposal for later, not baseline behaviour. A typed code cannot carry the fingerprint. Status: answered. Answer: not in Slice 2. A plain connection on a local network stays as in the baseline, with the warning of B34 to B36. A certificate with its fingerprint in the invitation link is a possible later feature.
