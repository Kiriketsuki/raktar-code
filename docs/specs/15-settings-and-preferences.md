# 15 Settings and preferences

## Purpose

The settings area owns the settings screen, basic preferences, look settings, shortcut overrides and the provider onboarding entry. In Slice 2 it also owns the pages for environments and access. A person changes settings there. The area defines which settings live on a device and which live on a server. It also defines what a failed save shows.

## Scope and out of scope

In scope for Slice 1:

- The settings screen as a modal with a close control, grouped left navigation and search.
- The basic preferences page with interface language and clock format.
- The look settings page with the System, Light and Dark appearance modes.
- The environment display name setting.
- The composer preferences page with the send shortcut.
- The keyboard bindings page with the new thread shortcut override and its conflict warning.
- The providers page with the provider onboarding entry.
- Saving device preferences and reporting a save failure.
- The restore device defaults action on the basic preferences page.

In scope for Slice 2:

- The placement and order of the Environments page and the Access page in the settings screen.
- The environment list layout, row states, row actions and route list controls.
- The network exposure control, its confirmation, busy state and failure state.
- The reachable address list and the default link address saved on the device.
- The new access invitation form, its preset controls, scope check boxes, notices, warning and busy state.
- The share panel after invitation create, invitation rows, rows for access sessions and their order.
- The revoke invitation, revoke session and revoke other sessions controls.
- Loading, empty, live update and failure states of the access lists.
- The controls that a session with fewer scopes sees.

Waiting for later parts of this area:

- Project and shared scopes wait for a later part of this area.
- Inheritance and the conflict display for scoped values wait with those scopes.
- All other settings pages wait for a later part of this area.
- Project and worktree page content belongs to `07-projects-workspaces.md` and `19-git-and-checkpoints.md`.
- File, terminal, preview, source control, pull request, tool and secret page content belongs to areas 16 to 22.
- Environment sharing waits for a later part of this area. Partner environment links belong to `18-environments-and-access.md`.
- Tunnels, HTTPS through the tailnet proxy and SSH settings wait for a later part of this area.
- Hosted relay settings wait for a later part of this area.
- Device approval, and the confirmation before a person ends a device that it added, wait for a later part of this area.
- The map view and the type of the machine with its icon wait for a later part of this area.
- The environment icon control, version row, update actions, load balancing and pull request routing wait for later parts.
- The disclosure of the permissions of the current connection waits for a later part of this area.
- The switch that turns the local environment off waits for a later part of `01-environment-runtime.md`, `08-desktop-shell-and-frame.md` and this area.
- QR codes for invitation links wait for `26-mobile-app.md`.
- WSL backend settings wait for a later part of this area.
- The preview tunnel row waits for `17-terminals-and-previews.md`.
- The outside tool client entry waits for `22-tool-gateway-and-secrets.md`.
- The local tool endpoint address and the menu entry that copies it wait for `22-tool-gateway-and-secrets.md`.
- The menu entry that copies a trace id waits for `25-observability-and-policy.md`.
- A direct link to the Access page of one environment waits for a later part of this area.
- Managed policy notices wait for `25-observability-and-policy.md`.
- Maintenance and cleanup wait for a later part of this area. Cleanup belongs to `03-durable-state.md` and diagnostics to `25-observability-and-policy.md`.
- Experimental features wait for a later part of this area. Each feature belongs to its owning area.
- Archive waits for a later part of this area. Behavior belongs to `09-sidebar-and-threads.md` and `13-thread-operations-and-status.md`.
- Version and legal views wait for a later part of this area. Updates belong to `08-desktop-shell-and-frame.md`.
- The appearance editor, custom themes and the theme library beyond the three appearance modes wait for a later part of this area.
- Typography waits for a later part of this area.
- Other keybinding commands, condition editing and unknown variable warnings wait for a later part of this area.
- Confirmation preferences and quit shortcut options wait for a later part of this area. The quit action belongs to `08-desktop-shell-and-frame.md`.

Outside this area:

- Provider onboarding logic belongs to `06-provider-onboarding.md`. Area 06 owns detection, install, sign in, model list and ready check.
- The provider onboarding entry in the welcome gate belongs to `07-projects-workspaces.md`.
- Local storage mechanics and sync between windows belong to `14-interface-state-and-sync.md`.
- Wire framing, routes and call encoding belong to `02-wire-protocol.md`.
- Composer send behavior belongs to `10-thread-creation-and-composer.md`.
- New thread creation belongs to `04-orchestration-core.md` and `09-sidebar-and-threads.md`.
- Desktop shortcut handling and menus belong to `08-desktop-shell-and-frame.md`.
- The rules of environments, exposure modes, reachable addresses, invitations, sessions and revokes belong to `18-environments-and-access.md`.
- The saved environment entries, routes, connection states and credential rule belong to `14-interface-state-and-sync.md`.
- The wire calls, scopes, proof tokens and session lifetimes belong to `02-wire-protocol.md`.
- The bind hosts, restart after an exposure change and startup flow belong to `01-environment-runtime.md` and `08-desktop-shell-and-frame.md`.

## Actors

- Person. User at the desktop app who opens settings and changes values or access.
- Desktop app. Client that shows the settings screen, device preferences, look settings and the environments and access pages.
- Desktop shell. Native layer that applies the resolved appearance to window chrome, keeps device preferences and stores the exposure mode of the local server.
- Client. Program that reads and changes server settings and access records over the wire protocol.
- Server. Environment process that stores keyboard bindings, reports network addresses and stores access invitations and access sessions.
- Provider. Outside agent runtime that provider onboarding configures.

## Terms

Use the terms in `00-overview.md`. This spec also uses the terms of `18-environments-and-access.md` and `14-interface-state-and-sync.md`. It adds these local terms.

- Device preference. A setting kept on one client device and applied to that device.
- Server setting. A setting kept on one environment server and shared by its clients.
- Appearance mode. The choice among System, Light and Dark.
- Primary modifier. Command on macOS and Control on other operating systems.
- Send shortcut. The setting that chooses which key combination sends a prompt.
- Keyboard binding. A key chord assigned to one named action.
- Shortcut override. A saved keyboard binding that replaces a default binding.
- Provider onboarding entry. The control on the providers page that starts provider onboarding.
- Environments page. The settings page view that shows the environment list.
- Access page. The settings page view that shows the exposure mode, access invitations and access sessions of one environment.
- Access lists section. The part of the Access page that shows the access invitation list and the access session list.
- Default link address. The network address that the client chooses first for an invitation link.

## Behaviour

- B1. Settings opens as a modal screen over the current thread.
- B2. The settings screen has a close control.
- B3. The settings screen has a left navigation of pages grouped under headings.
- B4. The Slice 1 navigation includes basic preferences, look settings, composer preferences, keyboard bindings and providers.
- B5. Settings search matches page names, setting names and setting descriptions.
- B6. Selecting a search result opens its page and moves to the matching setting.
- B7. The providers page contains the provider onboarding entry.
- B8. The provider onboarding entry opens the provider onboarding flow for the local environment.
- B9. The look settings page offers the appearance mode values System, Light and Dark.
- B10. The default appearance mode is System.
- B11. Light shows the light palette and Dark shows the dark palette.
- B12. System follows the operating system appearance and updates when that appearance changes.
- B13. The desktop window chrome follows the resolved appearance.
- B14. The basic preferences page offers interface language values System default and each supported language.
- B15. The default interface language is English.
- B16. System default interface language follows the operating system or browser language.
- B17. The basic preferences page offers clock format values System default, 12 hour and 24 hour.
- B18. The default clock format is System default.
- B19. System default clock format follows the operating system or browser clock preference.
- B20. The composer preferences page offers these send shortcut values: Enter, primary modifier plus Enter for multiline prompts and primary modifier plus Enter always.
- B21. The default send shortcut is Enter.
- B22. With the Enter value, Enter sends a prompt.
- B23. With the multiline value, Enter sends a single line prompt.
- B24. With the multiline value, primary modifier plus Enter sends a multiline prompt.
- B25. With the always value, primary modifier plus Enter sends a prompt and Enter inserts a new line.
- B26. Appearance mode, interface language, clock format and send shortcut are device preferences for one device.
- B27. A device preference change applies immediately and saves when its control changes.
- B28. Device preferences persist across app restarts.
- B29. Keyboard bindings and shortcut overrides are server settings for one environment.
- B30. The server shares keyboard bindings and overrides with every client of that environment.
- B31. The new thread action has default bindings primary modifier plus N and primary modifier plus Shift plus O.
- B32. The default new thread bindings apply only when a terminal does not have focus.
- B33. Saving an edit to a new thread binding replaces that binding with the saved chord.
- B34. A separate default binding of the new thread action stays after the person replaces one binding.
- B35. A keyboard binding edit saves when the person selects Save.
- B36. A reset action restores the default binding for the new thread action.
- B37. A conflict warning appears when another active binding has the same chord on this platform. The conditions are the same or one binding always applies.
- B38. A conflict warning does not block saving the binding.
- B39. The basic preferences page offers restore device defaults when a device preference differs from its default.
- B40. Restore device defaults asks for confirmation and lists changed device settings before restoring defaults.
- B41. The environment display name is a server setting with an empty default.
- B42. The server trims the display name at both ends before it checks and stores the value. The trimmed characters are tab, line feed, vertical tab, form feed and carriage return. The set also holds Unicode space separators of category Zs. It also holds the line separator U+2028, the paragraph separator U+2029 and the byte order mark U+FEFF. The server does not trim U+0085. This set is the ECMAScript white space and line terminator set. Docs: https://tc39.es/ecma262/#sec-white-space.
- B43. After the trim, the display name holds at most 64 characters counted as UTF-16 code units.
- B44. The server allows an empty value after the trim. An empty value means the server shows a name it derives from the host machine. Area 01 owns how the server derives that name.
- B45. A display name change applies at once. The environment card and profile show the new name on the next read.

### Slice 2: Settings pages and environment list

- B46. The settings navigation places the Environments page and the Access page in one group, in that order. The place of this group in the navigation of B4 is a build choice.
- B47. The Environments page shows one section, the environment list.
- B48. The environment list section has an add environment action. The action opens the add environment dialog of area 18.
- B49. When pinned entries exist, the list starts with a heading for pinned entries. A second heading marks where the remaining entries begin.
- B50. A change to a saved environment entry or its connection state updates the environment list at once.
- B51. Each environment row shows a small environment icon before the display name. The route and connection details of area 18 sit below the name.
- B52. The row subtitle holds a route control. With two or more routes it shows their number.
- B53. A row shows a pin control, a switch and an actions menu on its right side in that order.
- B54. A switched off environment row dims its icon, display name and subtitle. Its controls keep full contrast.
- B55. A row with a connection failure shows a failure summary below its subtitle. A details control opens the failure details and the retry action of area 18.
- B56. The actions menu lists pin or unpin, rename, routes or hide routes, and remove in that order.
- B57. While a remove action runs, the pin control, switch and actions menu of that row are disabled. The remove action shows a busy label.
- B58. The rename action opens a rename dialog with a name field, a cancel control and a save control.
- B59. The rename dialog disables save in three cases. The trimmed name equals the current name, is longer than the limit of B43, or a blocking reason of area 18 applies.
- B60. While a rename save runs, the name field and the save control are disabled, and save shows a busy label.
- B61. The route control of B52 and the routes entry of the actions menu both open the route list of the environment entry.
- B62. The route list shows one row for each route of the environment entry, saved and reported, in the route order of `14-interface-state-and-sync.md`. Each row shows the route fields of area 18. It marks the active route as in use. It marks a route whose credential the server rejected.
- B63. Each route row has a reorder control. A saved route row has a remove control when another saved route remains. A reported route has no remove control. Removing a route asks for confirmation.
- B64. The route list ends with an add route action. The action opens the add route dialog of area 18.

### Slice 2: Access page layout and scope

- B65. The Access page shows the access data of one selected environment.
- B66. When more than one environment is available, the Access page shows an environment picker above the environment section. The picker offers the local environment and every environment entry that the person switched on. Each option shows the environment name and an offline mark when it is not connected.
- B67. The chosen environment lasts only while the Access page stays open. The app saves no choice.
- B68. The Access page selects the environment that the person chose. When the person chose none, or that environment is no longer in the picker, the page selects the local environment.
- B69. The selected environment section shows the environment header first. The network exposure part comes after the header. The access lists section comes after the network exposure part.
- B70. The access lists section header opens and closes the list. The list is closed when the page opens. The app does not save this state.
- B71. The environment header has a menu with pin or unpin and rename controls.
- B72. The network exposure part appears only when area 18 allows the exposure control for the selected environment.
- B73. The Access page shows the access lists section only when the session holds sessions-read or sessions-manage.
- B74. Until the app has read the scopes of its session, the page treats every scope as missing.
- B75. With sessions-read and without sessions-manage, the page shows the lists and hides the create invitation control and the control to revoke other access sessions. Row revoke controls are disabled.
- B76. With sessions-manage and without sessions-read, the page shows the create invitation control and the control to revoke other access sessions. The list area shows a note that the session cannot view invitations and sessions.
- B77. With neither scope, the Access page hides the access lists section.

### Slice 2: Exposure mode control

- B78. The network exposure part has one switch control and a description of the shown exposure mode.
- B79. The switch shows the mode in which the server runs. After the loopback fallback of `01-environment-runtime.md` B40, the switch shows Loopback mode.
- B80. The switch is checked in Network mode. It is disabled while the exposure state loads, while a change runs, or when the state is unavailable.
- B81. The description follows the shown exposure mode rules of area 18. While the state loads, the description shows a loading text.
- B82. Selecting the switch opens a confirmation dialog instead of changing the mode. The dialog uses the confirmation content of area 18.
- B83. The Network mode confirmation includes the plain connection warning of area 18. This is a rule of Raktar Code, not baseline behaviour.
- B84. The confirm control shows a busy label while the change runs. The confirm and cancel controls are disabled while the change runs.
- B85. After a successful change the app restarts through the startup flow of area 08. Meanwhile the person sees the boot screen or the connection state of `08-desktop-shell-and-frame.md` B3.

### Slice 2: Network addresses and default link address

- B86. The network exposure description shows the default link address when one exists. A control shows the full reachable address list of `18-environments-and-access.md` when more than one address exists.
- B87. The address list shows one row for each reachable address. A row shows the address, its class, and a default mark or a set as default control.
- B88. Selecting set as default makes the class of that address the saved default link address for that device.
- B89. The app chooses the first reachable address of the saved class as the default link address. When the app has saved no class, or no reachable address has that class, the app chooses the local network address. When there is none, it chooses the first reachable address that is not the loopback address.
- B90. The app saves the default link address as local interface state on the client device under area 14. It is not a server setting and applies to that device only.
- B91. The default link address survives an app restart.

### Slice 2: New access invitation form

- B92. The access lists section header has a create invitation control when the session holds sessions-manage.
- B93. The create invitation control opens a dialog with a label field, a permissions section, a cancel control and a create control in that order.
- B94. The label field is optional and receives focus when the dialog opens.
- B95. The permissions section has a read only preset control, a standard preset control and the scope check boxes of area 18. The dialog opens with the scopes of the standard preset selected.
- B96. Activating a preset control replaces the scope selection with the result of area 18 for that preset. Toggling a scope check box changes the selection at once.
- B97. The empty selection notice, the disabled create control and the sessions-manage warning of area 18 follow the current selection.
- B98. The create control shows a busy label while a create call runs. The label field, preset controls, scope check boxes, cancel control and create control are disabled during the call.
- B99. Pressing Enter in the label field starts the create call when at least one scope is selected. Enter during text composition does nothing.
- B100. The create invitation dialog shows the plain connection warning of area 18 when the app can make an invitation link. It shows it when the default link address is outside the tailnet. For an environment on another machine the app makes no link, so the dialog shows no warning. This is a rule of Raktar Code, not baseline behaviour.
- B101. When create succeeds, the dialog closes. On a client with sessions-read the new invitation row opens its share panel at once. The row shows under the section header while the section stays closed.
- B102. On a client without sessions-read, the create dialog closes and the page shows no invitation row or code.
- B103. The share panel shows the invitation link of the chosen address. It offers a control that copies the link and a control that copies the code.
- B104. When area 18 makes no invitation link, the row offers the code only. The app shows no share control or share panel.
- B105. The share panel offers every reachable address as a radio choice, including the loopback address. A choice changes the link of the panel only. It starts at the saved default link address.
- B106. The share panel shows the plain connection warning of area 18 when its selected link address is outside the tailnet. This is a rule of Raktar Code, not baseline behaviour.
- B107. A copy control shows a copied mark after a successful copy. Only the control for that value shows the mark. The mark goes away after two seconds.
- B108. A row without the in-memory invitation code shows the note of area 18. It shows no share or copy control.

### Slice 2: Invitation and access session display

- B109. Invitation rows come before rows for access sessions in the access lists. The list orders invitations by creation time, newest first.
- B110. An invitation row shows a status mark with the creation time as a tooltip. Its title is the label when set, or a default invitation title.
- B111. The invitation row shows the time left until expiry with the exact expiry time as a tooltip. It also shows a scope count control.
- B112. The scope count control shows the count of granted scopes. Opening it shows the granted scope names.
- B113. An invitation row with an in-memory code shows its share or copy control and its revoke control. The share control opens or closes the share panel of that row.
- B114. Rows for access sessions come after invitation rows. The row for the session of the caller comes first. Rows for connected sessions come next. The list orders the rest by start time, newest first.
- B115. A row for an access session shows a status mark with a status tooltip. The tooltip says connected for the caller session and a connected session. Otherwise it gives the last connected time when known, or says the session never connected.
- B116. When a live session has a last connected time, its status tooltip also shows the connected duration.
- B117. The title line of the session of the caller carries a mark for the caller session.
- B118. A row for an access session shows the fields of area 18 on a line after its title. The line ends with a scope count control of B112.
- B119. A row that area 18 allows a person to revoke shows a revoke control at its end.

### Slice 2: Revoke controls

- B120. In this slice no revoke action on the Access page asks for a confirmation.
- B121. A row revoke control is disabled while its call runs and shows a busy label.
- B122. The control to revoke other access sessions sits in the access lists section header before the create invitation control.
- B123. The control to revoke other access sessions shows a busy label while its call runs. It is disabled while its call runs and when a loaded access session list has no session other than the session of the caller.
- B124. When the revoke of other access sessions succeeds, the app shows a success notice with the number of ended sessions. The notice says other clients need a new invitation link to reconnect.

### Slice 2: Live access lists and loading states

- B125. The access lists follow the access stream for the selected environment when the session holds sessions-read. An invitation or session change from another client updates the lists without a reload.
- B126. The access lists section header shows the count of rows for access sessions. It adds the count of invitation rows when at least one exists. Before the snapshot arrives, the count shows zero.
- B127. While the access stream loads, the expanded list shows no rows and no empty message.
- B128. When the person expands a snapshot with no invitations and no sessions, the list shows an empty message.

## States and transitions

Settings screen:

- Closed. The settings screen is not shown.
- Open. The settings screen shows one page in a modal over the current thread.
- Searching. The search field holds a query and shows matching items.

Allowed transitions:

- Closed to Open when the person opens settings.
- Open to Closed when the person uses the close control.
- Open to Searching when the person types a query.
- Searching to Open when the person clears the query or presses Escape.

Selecting a result opens the page and keeps the query and results.

Appearance mode:

- System. The resolved appearance follows the operating system.
- Light. The light palette is active.
- Dark. The dark palette is active.

Allowed transitions:

- Any appearance mode to any other when the person selects it on the look settings page.
- System changes between light and dark when the operating system appearance changes.

New thread binding:

- Default. The built-in new thread bindings apply.
- Overridden. A saved binding replaces one default new thread binding.

Allowed transitions:

- Default to Overridden when the person edits a new thread binding and selects Save.
- Overridden to Overridden when the person saves another chord for that binding.
- Overridden to Default when the person resets the binding.

Slice 2 network exposure control:

- Loading. The page waits for the exposure state.
- Loopback. The switch shows Loopback mode.
- Network. The switch shows Network mode.
- Confirming. A confirmation dialog waits for the person.
- Updating. A change call runs.
- Load failed. The exposure state did not load. The switch stays disabled and the row shows the error.
- Change failed. The last change did not work. The switch shows the mode in which the server runs.

Allowed transitions:

- Loading moves to Loopback or Network when the state arrives.
- Loopback or Network moves to Confirming when the person selects the switch.
- Confirming moves to the current mode when the person cancels.
- Confirming moves to Updating when the person confirms.
- Updating moves to Loading when the app restarts.
- Loading moves to Load failed on an error.
- Updating moves to Change failed on an error.
- Change failed moves to Confirming when the person selects the switch again.
- Change failed moves to Loading when the person opens the Access page again or selects another environment.
- Load failed moves to Loading when the person opens the Access page again.

Slice 2 access lists:

- Loading. No snapshot has arrived.
- Ready. A snapshot is present.
- Failed. The access stream failed.

Allowed transitions:

- Loading moves to Ready when the snapshot arrives.
- Ready stays Ready when an update arrives.
- Ready moves to Loading when the selected environment changes.
- Loading or Ready moves to Failed on a stream error.
- Failed moves to Loading when the app subscribes again or the selected environment changes.

A failed call keeps the lists Ready and shows the error line of E16 to E18.

Slice 2 access lists section:

- Closed. The page hides the access lists.
- Open. The page shows the access lists.

Allowed transitions:

- Closed moves to Open when the person selects the section header.
- Open moves to Closed when the person selects the section header.

The section starts Closed when the page opens. The app saves no section state.

Slice 2 invitation form:

- Closed. The create invitation dialog is not shown.
- Open. The dialog waits for input.
- Creating. A create call runs.

Allowed transitions:

- Closed moves to Open when the person selects create invitation.
- Open moves to Closed when the person cancels.
- Open moves to Creating when the person submits.
- Creating moves to Closed on success.
- Creating moves to Open on a failure and keeps the values of the form (E15).

## Data

### Device preference record

The device keeps these fields for its device preferences.

- Appearance mode: System, Light or Dark. Default System. Visible.
- Interface language: System default or a supported language code. Default English. Visible.
- Clock format: System default, 12 hour or 24 hour. Default System default. Visible.
- Send shortcut: Enter, primary modifier plus Enter for multiline prompts or primary modifier plus Enter always. Default Enter. Visible.

Device preferences live on the device.

### Keyboard binding rule

The server stores keyboard binding rules for one environment.

- Action: name of the action the binding runs. Required. Visible.
- Chord: key with optional modifiers. Required. Visible.
- Condition: optional expression that limits when the binding applies. Optional. Visible.

Raktar Code provides the default bindings. Saved rules replace or add to them. The client shows effective bindings as the defaults plus saved overrides.

### Provider onboarding entry

This area owns no provider data or onboarding fields. The providers page holds the entry only.

### Slice 2: Default link address record

The client device stores one default link address choice with its local interface state.

- Class: `loopback`, `local network` or `tailnet`. Optional. Visible. The class of the default address.

The record is absent until the person sets a default link address.

The record lives on the client device. Exposure mode belongs to area 18. Access invitations and access sessions belong to area 18. The reachable addresses belong to area 18. This area adds no server record.

## Messages and protocols

- Server settings read: no call from a client to the server exists for this. The client gets the server settings and the keyboard bindings on the environment profile stream of `02-wire-protocol.md`. They arrive first in the snapshot and then on each change. So this message has no operation name. Field names belong to Raktar Code.
- Device preference read and save: the desktop app reads and stores device preferences through the device layer of area 14. No server message exists.
- Keyboard binding save: a client sends the new binding and the optional binding it replaces. Each names its action, chord and optional condition. Area 02 owns the call encoding. Field names belong to Raktar Code.
- Server settings save: a client sends the settings that change to the server and gets the saved settings in reply. The operation name is `server-settings-save`. It is one common message for server settings. Every setting it omits keeps its saved value. The server checks the scope `settings-update`. A value that a rule refuses gets an error reply with tag `invalid-request` and changes nothing. It carries the display name in Slice 1. Slice 2 adds no server setting. Keyboard bindings keep their own messages. Local agent settings keep the message of `06-provider-onboarding.md`. Area 02 owns the call encoding. The transport is a build choice. Field names belong to Raktar Code.
- Keyboard binding reset: a client sends the default binding and the binding to replace. Each names its action, chord and optional condition.
- Keyboard binding update: after a save or reset, every client of the environment shows the effective bindings. The update arrives on the environment profile stream of `02-wire-protocol.md`.
- Provider onboarding entry action: the settings screen opens the provider onboarding flow of area 06. This area owns no fields.
- Access page reads and changes: the page reads the access stream. The page reads the scopes of its own session through Own session read of `02-wire-protocol.md`. The page sends Access invitation create, Access invitation revoke, Access session revoke and Other access sessions revoke. Area 02 owns the encoding, scopes and errors. This area adds no message.
- Default link address read and save: the desktop app reads and saves the default link address through the device layer of area 14. No server message exists. Field names belong to Raktar Code. The transport is a build choice.
- Exposure mode read and change: the Access page uses the exposure mode messages of area 18. This area adds no message.
- This area speaks no outside protocol. Area 06 drives the local ACP agent over the Agent Client Protocol. Docs: https://agentclientprotocol.com/.

## Errors and edge cases

- E1. The device write for appearance mode fails. The app shows an error notice that the theme selection was not saved and keeps the previous mode.
- E2. The device write for language, clock format or send shortcut fails. The open window keeps the new value and shows no notice. Reload restores the saved value.
- E3. A keyboard binding save fails on the server. The app shows an error notice with the cause or a not saved message.
- E4. A shortcut chord matches another active binding with the same condition or an always active condition. The row shows the conflict warning and still allows Save.
- E5. The connection lacks settings write permission. The keyboard bindings controls are read only and a notice states the connection cannot change them.
- E6. No environment is connected. Server setting pages cannot change settings and ask the person to connect an environment.
- E7. Settings search matches no item. The search area shows a message that no settings match.
- E8. A binding draft has an empty chord. The Save control stays disabled and the client sends no request.
- E9. The display name is longer than 64 characters after the trim. The server returns a validation error and changes nothing.
- E10. A switch or pin action on an environment row fails. The app shows an error notice and keeps the state.
- E11. A rename save fails. The app shows an error notice with the cause. The dialog stays open and save is enabled again.
- E12. A remove action on an environment row fails. The row stays and its controls are enabled again. The app shows an error notice.
- E13. The exposure state fails to load. The row shows the error and the switch stays disabled.
- E14. An exposure change fails. The dialog closes and the saved mode stays unchanged. The row and an error notice show the cause. Selecting Network mode on a machine with no usable address fails in this way.
- E15. A create invitation call fails. The dialog stays open and keeps its values. The app shows an error notice with the cause. All controls are enabled again.
- E16. A revoke invitation call fails. The row stays. An error line appears above the list and an error notice shows the cause. Its revoke control is enabled again.
- E17. A revoke session call fails. The row stays. An error line appears above the list and an error notice shows the cause. Its revoke control is enabled again.
- E18. A call that revokes other access sessions fails. An error line appears above the list and an error notice shows the cause. The control is enabled again.
- E19. A copy action fails. The app opens a reveal dialog with the full value and shows an error notice.
- E20. The access stream fails. An error line appears at the top of the expanded list. When no snapshot arrived before the failure, the list also shows the empty message.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Open settings from a thread. Check the modal, close control, grouped navigation and five pages.
- A2. (B5, B6, E7) Search by name and description. Check the result, the jump to the row and the empty message.
- A3. (B7, B8) Open the providers page and start the entry. Check that provider onboarding opens for the local environment.
- A4. (B9, B10, B11) Read the look settings page. Check the values, the System default and both palettes.
- A5. (B12) Change the operating system appearance while System is active. Check the live update with no restart.
- A6. (B13) Check the window chrome color against the resolved appearance for each mode.
- A7. (B14, B15, B16) Read language values and default. Select System default under two operating system languages.
- A8. (B17, B18, B19) Read clock format values and default. Change the operating system clock preference under System default.
- A9. (B20, B21, B22, B23, B24, B25) Read send shortcut values and default. Check all three values in the composer.
- A10. (B26, B27, B28) Change each device preference and restart. Check the value on the same device only.
- A11. (B29, B30) Save a new thread override from one client. Check that another client of the environment receives it.
- A12. (B31, B32) Read the default new thread bindings. Check both start a new thread and neither fires with terminal focus.
- A13. (B33, B34, B35, B36) Edit one new thread binding and select Save. Check the chord, the kept default and reset.
- A14. (B37, B38, E4) Enter a chord used by another active action. Check the warning names it and Save remains allowed.
- A15. (E1) Make the appearance mode device write fail. Check the error notice and the unchanged mode.
- A16. (E2) Make the language device write fail. Check the window value, no notice and the old value after reload.
- A17. (E3) Make a keyboard binding save fail. Check the error notice and the previous binding.
- A18. (E5, E6) Open server setting pages without write permission and with no environment. Check the notices and no save.
- A19. (E8) Clear the binding chord. Check that Save is disabled and the client sends no request.
- A20. (B39, B40) Change a device preference and use restore device defaults. Check the confirmation list and restored values.
- A21. (B41, B42, B43, B44, B45, E9) Check the empty default display name. Check that padded values store trimmed. Check that 64 code units save and a longer value fails with a validation error. Check that the card and profile show the new name on the next read. Check that an empty value shows the host-derived name.
- A22. (B41, B42, B43, B44, B45, E9) Save the display name with Server settings save. Check the operation name, the changed setting only, the saved reply and the `settings-update` scope. Check that another setting keeps its value. Check that a refused value gets `invalid-request` and no change.
- A23. (B46, B47, B48) Open the Environments page from settings. Check navigation group, one list section and add environment action.
- A24. (B49, B50, B51, B52, B53, B54, B55, B56, E10) Open the Environments page with saved entries. Check headings, row layout, controls, failure summary, menu order and failure.
- A25. (B57, B58, B59, B60, E11, E12) Test rename and remove on an environment row. Check dialogs, disabled and busy states and failures.
- A26. (B61, B62, B63, B64) Open the route list from the route control and the menu. Check order, fields, marks, reorder, remove and add route.
- A27. (B65, B66, B67, B68, B69, B70, B71, B72) Open the Access page with several environments. Check picker, choice lifetime, selection fallback, order, section open and close, menu and exposure part.
- A28. (B73, B74, B75, B76, B77) Open the Access page with each scope combination. Check visibility, note, hidden controls and disabled revoke controls.
- A29. (B78, B79, B80, B81, B82, B83, B84, B85, E13, E14) Test exposure control load, loopback fallback and Network states. Check running mode, description, confirmation, warning, busy state, restart and failures.
- A30. (B86, B87, B88, B89, B90, B91) Open Network mode with several addresses. Check summary, rows, default choice, class fallback and saved device state after restart.
- A31. (B92, B93, B94, B95, B96, B97, B98, B99, B100, E15) Open the create invitation dialog. Check fields, focus, initial standard scopes, presets, check boxes, notices, disabled create, warning, busy state, Enter and failure.
- A32. (B101, B102, B103, B104, B105, B106, B107, B108, E19) Create an invitation on two clients and open the page for an environment on another machine. Check share panel, no-link state, loopback choice, warning, copy states, mark timeout, other client and failures.
- A33. (B109, B110, B111, B112, B113) Open the access lists with several invitations. Check invitation order, row display, tooltips, scope count, share and revoke controls.
- A34. (B114, B115, B116, B117, B118, B119) Open the access lists with current, connected and other sessions. Check order, row layout, marks, tooltips, scope count and revoke placement.
- A35. (B120, B121, B122, B123, B124, E16, E17, E18) Use each revoke action with permission. Check no confirmation, control order, disabled and busy states, success notice and failures.
- A36. (B125, B126, B127, B128, E20) Open the access lists before and after a snapshot from another client. Check live update, summary count, loading state, empty message and failure.

## Open questions

- Q1. Which interface languages Slice 1 ships beyond English? Owner lane: build, area 15. Blocking requirements: B14 and B15. Current default: System default and English. Status: open.
- Q2. Should the theme library appear on the look settings page in Slice 1? Owner lane: spec, area 15 later part. Blocking requirements: B9 and B11. Current default: no theme library in Slice 1. Status: open.
- Q3. Does Slice 1 include condition editing for shortcut overrides? Owner lane: spec, area 15 later part and area 08. Blocking requirements: B33 and B37. Current default: no condition editor in Slice 1. Status: open.
- Q4. Should the providers page list configured providers in Slice 1? Owner lane: spec, area 06. Blocking requirements: B7 and B8. Current default: entry only in Slice 1. Status: open.
