# 15 Settings and preferences

## Purpose

The settings area owns the settings screen, basic preferences, look settings, shortcut overrides and the provider onboarding entry. In Slice 2 it also owns the pages for environments and access. A person changes settings there. The area defines which settings live on a device and which live on a server. It also defines what a failed save shows.

## Scope and out of scope

In scope for Slice 1:

- The settings screen as a modal with a close control, grouped left navigation and search.
- The basic preferences page with interface language and clock format.
- The clock preference of a Linux system.
- The look settings page with the System, Light and Dark appearance modes.
- The environment display name setting of the server. Its control waits.
- The composer preferences page with the send shortcut.
- The keyboard bindings page with the new thread shortcut override and its conflict warning.
- The providers page with the form of the local agent and the control for a new check.
- The note in this form while a run of the agent is in flight.
- Saving device preferences and reporting a save failure.
- The restore device defaults action on the basic preferences page.
- The reset action for a rejected settings file.
- The storage of a sensitive environment value of the local agent.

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
- The environment that the providers page and the keyboard bindings page show and change.

Waiting for later parts of this area:

- Project and shared scopes wait for a later part of this area.
- Inheritance and the conflict display for scoped values wait with those scopes.
- The second interface language waits for a later part of this area.
- All other settings pages wait for a later part of this area.
- More parts of the providers page wait for a later part of this area. They are the control that adds an agent, the choice of a registry agent, the accent color and the choices on the model list.
- The control for the environment display name waits. In the baseline it stands on the environments page, which comes in Slice 2.
- The reset control of a single setting and the extra search words of a setting wait for a later part of this area.
- Project and worktree page content belongs to `07-projects-workspaces.md` and `19-git-and-checkpoints.md`.
- File, terminal, preview, source control, pull request, tool and secret page content belongs to areas 16 to 22.
- Environment sharing waits for a later part of this area. Partner environment links belong to `18-environments-and-access.md`.
- Tunnels, HTTPS through the tailnet proxy and SSH settings wait for a later part of this area.
- Hosted relay settings wait for a later part of this area.
- Device approval, and the confirmation before a person ends a device that it added, wait for a later part of this area.
- The map view and the type of the machine with its icon wait for a later part of this area.
- The control for the icon of an environment, the version row, update actions, load balancing and pull request routing wait for later parts. This holds for the menu of the local environment too.
- More parts of the failure details wait. They are the list of the steps of a connection with a mark for each one, the kind of the route and the trace id. The choice of a connection method in the add environment dialog waits with SSH.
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
- A control that removes an unreadable keyboard binding rule waits for a later part of this area. In the baseline a person removes it from the stored keyboard binding rules.
- Reading a changed settings file while the server runs waits for a later part of this area.
- The choice between chords with different keys that fit one key press waits for a later part of this area. It needs rules for keyboard layouts.
- Confirmation preferences and quit shortcut options wait for a later part of this area. The quit action belongs to `08-desktop-shell-and-frame.md`.
- The menu for a project in the line of B230 waits for a later part of this area.
- A control that opens the stored keyboard bindings in an editor waits for a later part of this area.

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
- Place, time and close of a notice belong to `08-desktop-shell-and-frame.md` B49 and B50.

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
- Settings file. The stored record on one environment server with the environment display name and the configured provider records. These records hold the local agent settings. The saved keyboard binding rules and the access records are not in it. The saved provider record of `06-provider-onboarding.md` is not in it either, because it holds the result of a ready check.
- Sensitive value. The value of an environment variable with the sensitive flag in a configured provider record.
- Value record. The one record of the server that holds a sensitive value.
- Appearance mode. The choice among System, Light and Dark.
- Primary modifier. Command on macOS and Control on other operating systems.
- Send shortcut. The setting that chooses which key combination sends a prompt.
- Keyboard binding. A key chord assigned to one named action.
- Shortcut override. A saved keyboard binding that replaces a default binding.
- Provider onboarding entry. The part of the providers page in which a person sets the local agent. It is the form of B206.
- Environments page. The settings page view that shows the environment list.
- Access page. The settings page view that shows the exposure mode, access invitations and access sessions of one environment.
- Access lists section. The part of the Access page that shows the access invitation list and the access session list.
- Default link address. The network address that the client chooses first for an invitation link.

## Behaviour

- B1. Settings opens as a modal screen over the open view. This view is a thread, a draft or the empty home view. For the welcome gate, `07-projects-workspaces.md` B51 holds.
- B2. The settings screen has a close control. B215 says how the person closes the screen.
- B3. The settings screen has a left navigation of pages grouped under headings. B217 gives the order of the pages and the headings.
- B4. The Slice 1 navigation includes basic preferences, look settings, composer preferences, keyboard bindings and providers.
- B5. Settings search matches page names, setting names and setting descriptions. The key that moves the focus to the search is a build choice.
- B6. Selecting a search result opens its page and moves to the matching setting. The search text and the results stay. Where the search opens over the page under B218, the search closes and its text goes away. This is baseline behaviour.
- B7. The providers page contains the provider onboarding entry. The entry is the form of the local agent under B206.
- B8. The form of B206 sets the local agent of the environment of the page. In Slice 1 this is the local environment, and B232 gives it for Slice 2. The flows that install an agent or sign in wait for a later part of `06-provider-onboarding.md`.
- B9. The look settings page offers the appearance mode values System, Light and Dark.
- B10. The default appearance mode is System.
- B11. Light shows the light palette and Dark shows the dark palette.
- B12. System follows the operating system appearance and updates when that appearance changes.
- B13. The desktop window chrome follows the resolved appearance.
- B14. The basic preferences page offers interface language values System default and each supported language.
- B15. The default interface language is English.
- B16. System default interface language follows the language of the operating system. Slice 1 has English only, so System default shows English there. This rule starts to count with the second language.
- B17. The basic preferences page offers clock format values System default, 12 hour and 24 hour.
- B18. The default clock format is System default.
- B19. System default clock format follows the clock preference of the operating system. B238 to B241 and E29 give the rules on Linux.
- B20. The composer preferences page offers these send shortcut values: Enter, primary modifier plus Enter for multiline prompts and primary modifier plus Enter always.
- B21. The default send shortcut is Enter.
- B22. With the Enter value, Enter sends a prompt. The primary modifier plus Enter then does nothing in Slice 1. The baseline has other send actions on it, and they wait.
- B23. With the multiline value, Enter sends a single line prompt.
- B24. With the multiline value, primary modifier plus Enter sends a multiline prompt.
- B25. With the always value, primary modifier plus Enter sends a prompt and Enter inserts a new line.
- B26. Appearance mode, interface language, clock format and send shortcut are device preferences for one device.
- B27. A device preference change applies immediately and saves when its control changes.
- B28. Device preferences persist across app restarts.
- B29. Keyboard bindings and shortcut overrides are server settings for one environment.
- B30. The server shares keyboard bindings and overrides with every client of that environment. B236 says which keyboard bindings the app uses on a device.
- B31. The new thread action has default bindings primary modifier plus N and primary modifier plus Shift plus O.
- B32. The default new thread bindings apply only when a terminal does not have focus.
- B33. Saving an edit to a new thread binding replaces that binding with the saved chord. The new binding keeps the condition of the binding that it replaces. A binding that the person adds has no condition. This is baseline behaviour. The baseline can also take the shortcut of an action away. A new shortcut for this action then gets the default condition again. This part waits.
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
- B44. The server allows an empty value after the trim. An empty value means the server shows a name it derives from the host machine. `01-environment-runtime.md` B49 says how the server gets that name.
- B45. A display name change applies at once. The environment card and profile show the new name on the next read.

### Slice 2: Settings pages and environment list

- B46. The settings navigation places the Environments page and the Access page in one group, in that order. The place of this group in the navigation of B4 is a build choice.
- B47. The Environments page shows one section, the environment list. While the app has no environment entry, the list shows a text that says so. This text tells the person to add an environment with the action of B48. This is baseline behaviour.
- B48. The environment list section has an add environment action. The action opens the add environment dialog of area 18.
- B49. When pinned entries exist, the list starts with a heading for pinned entries. A second heading marks where the remaining entries begin.
- B50. A change to a saved environment entry or its connection state updates the environment list at once.
- B51. Each environment row shows a small environment icon before the display name. The route and connection details of area 18 sit below the name.
- B52. The row subtitle holds a route control. With two or more routes it shows their number.
- B53. A row shows a pin control, a switch and an actions menu on its right side in that order.
- B54. A switched off environment row dims its icon, display name and subtitle. Its controls keep full contrast.
- B55. A row with a connection failure shows a failure summary below its subtitle. A details control opens the failure details and the retry action of area 18. B223 to B225 say what both hold.
- B56. The actions menu lists pin or unpin, rename, routes or hide routes, and remove in that order.
- B57. While a remove action runs, the pin control, switch and actions menu of that row are disabled. The remove action shows a busy label.
- B58. The rename action opens a rename dialog with a name field, a cancel control and a save control.
- B59. The rename dialog disables save in three cases. The trimmed name equals the current name, is longer than the limit of B43, or a blocking reason of area 18 applies.
- B60. While a rename save runs, the name field and the save control are disabled, and save shows a busy label.
- B61. The route control of B52 and the routes entry of the actions menu both open the route list of the environment entry.
- B62. The route list shows one row for each route of the environment entry, saved and reported, in the route order of `14-interface-state-and-sync.md`. Each row shows the route fields of area 18. It marks the active route as in use. It marks a route whose credential the server rejected. Below a refused route, a line says that the server refused this device there. It tells the person to add this address again with the add route action. A row shows no other mark for its state. This is baseline behaviour.
- B63. Each route row has a reorder control. A saved route row has a remove control when another saved route remains. A reported route has no remove control. Removing a route asks for confirmation. The question names the class and the address of the route.
- B64. The route list ends with an add route action. The action opens the add route dialog of area 18.

### Slice 2: Access page layout and scope

- B65. The Access page shows the access data of one selected environment.
- B66. When more than one environment is available, the Access page shows an environment picker above the environment section. The picker offers the local environment and every environment entry that the person switched on. Each option shows the environment name and an offline mark when it is not connected.
- B67. The chosen environment lasts only while the Access page stays open. The app saves no choice.
- B68. The Access page selects the environment that the person chose. When the person chose none, or that environment is no longer in the picker, the page selects the local environment.
- B69. The selected environment section shows the environment header first. The network exposure part comes after the header. The access lists section comes after the network exposure part.
- B70. The access lists section header opens and closes the list. The list is closed when the page opens. The app does not save this state.
- B71. The environment header has a menu with pin or unpin and rename controls. The person can pin the local environment too, and `18-environments-and-access.md` B116 says what this does. This is baseline behaviour.
- B72. The network exposure part appears only when area 18 allows the exposure control for the selected environment.
- B73. The Access page shows the access lists section only when the session holds sessions-read or sessions-manage.
- B74. Until the app has read the scopes of its session, the page treats every scope as missing.
- B75. With sessions-read and without sessions-manage, the page shows the lists and hides the create invitation control and the control to revoke other access sessions. Row revoke controls are disabled.
- B76. With sessions-manage and without sessions-read, the page shows the create invitation control and the control to revoke other access sessions. The list area shows a note that the session cannot view invitations and sessions.
- B77. With neither scope, the Access page hides the access lists section.

### Slice 2: Exposure mode control

- B78. The network exposure part has one switch control and a description of the shown exposure mode. `18-environments-and-access.md` B159 gives the note that stands beside them.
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
- B97. The empty selection notice, the disabled create control and the two warnings of area 18 (B57 and B158) follow the current selection.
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
- B121. A row revoke control is disabled while its call runs and shows a busy label. B242 to B245 give the results of a revoke.
- B122. The control to revoke other access sessions sits in the access lists section header before the create invitation control.
- B123. The control to revoke other access sessions shows a busy label while its call runs. It is disabled while its call runs and when a loaded access session list has no session other than the session of the caller.
- B124. When the revoke of other access sessions succeeds, the app shows a success notice with the number of ended sessions. The notice shows even when the count is zero. It says other clients need a new invitation link to reconnect.

### Slice 2: Live access lists and loading states

- B125. The access lists follow the access stream for the selected environment when the session holds sessions-read. An invitation or session change from another client updates the lists at once.
- B126. The access lists section header shows the count of rows for access sessions. It adds the count of invitation rows when at least one exists. Before the snapshot arrives, the count shows zero.
- B127. While the access stream loads, the expanded list shows no rows and no empty message.
- B128. When the person expands a snapshot with no invitations and no sessions, the list shows an empty message.

### Slice 1 clarification: Actions of a keyboard binding

- B129. The server knows a closed list of actions. In Slice 1 it has five actions. The table of keyboard actions in Data gives their names and default bindings.
- B130. The keyboard bindings page of Slice 1 edits the new thread action only. The other four actions wait in that page, as the scope part says.

### Slice 1 clarification: Checks of a keyboard binding save

- B131. A keyboard binding save goes through four checks. The order is the trim, the lengths, the action and the count. The scope check of `02-wire-protocol.md` B24 comes before them.
- B132. The server trims white space at both ends of the chord and of the condition. It does not trim the action.
- B133. After the trim, a chord has 1 to 64 characters. A condition has 1 to 256 characters when it is present.
- B134. The action must be in the list of B129 with exact letter case.
- B135. The checks of B132 to B134 also hold for the rule that the save replaces.

### Slice 1 clarification: Saved list of keyboard binding rules

- B136. The server keeps the saved rules of one environment in one ordered list. A new rule goes to the end of the list.
- B137. A save first takes the rule that it replaces out of the list. It also takes out a saved rule that is equal to the new one. So a repeat of a save moves the rule to the end and adds no second copy.
- B138. Two rules are equal when their action is the same and their chord and condition have the same parts. Letter case in a chord, the order of modifiers and extra brackets in a condition make no difference. Letter case covers every letter of Unicode, so `Ö` and `ö` are one key. The order of the names in a condition makes one.
- B139. The saved list holds at most 256 rules. When B142 gives no default binding and a save would go over this number, the server drops rules from the start of the list. The save succeeds, and the server writes a warning to its log.
- B140. The oldest rule under B139 is the first rule of the list. The time of the save does not count.
- B141. A saved rule of an action takes the place of all default bindings of that action in the effective list. So the first saved rule of an action also saves the other default bindings of that action. The server puts them at the start of the list in their default order. In this way a separate default binding stays under B34.
- B142. The other default bindings of B141 are the ones that are in the effective list before the save. The default binding that the save replaces is not one of them. A default binding that is equal to the new rule is not one of them either.
- B143. When B142 gives a default binding, the saved rules, these default bindings and the new rule must fit into 256 rules together. When they do not fit, the save fails under E22 and changes nothing. The server drops no rule in this case. When B142 gives no default binding, B139 holds and the save succeeds.
- B144. A reset is a save of a default binding that replaces the edited rule. All rules of a save hold for it. So the edited rule leaves the list, and the default binding goes to its end. The default bindings that an earlier save added stay in the list.
- B145. An edited rule does not record which default binding it replaced. For a reset, the app takes the first default binding of the action that is not in the effective list. The order is the order of the table in Data. When every default binding of the action is there, the app takes the first one.
- B146. The server saves no default binding on its own, so the default bindings do not count in the 256 rules. The baseline saves all its default bindings at the first start of its server, and they count there. A person sees the same bindings in both forms. The form of the saved list is a build choice of Raktar Code.
- B147. The default bindings of the running version of the app apply. When a later version changes a default binding, the new one applies to each action with no saved rule. A saved rule stays as it is. This is a rule of Raktar Code, not baseline behaviour. In the baseline a saved default binding stays, apart from a few named changes of a later version.

### Slice 1 clarification: Effective list of keyboard bindings

- B148. The effective list starts with the default bindings of each action that has no saved rule. The saved rules follow in the order of the saved list.
- B149. The effective list holds at most 256 bindings. When it is longer, the bindings at its start fall away. So default bindings fall away before saved rules.
- B150. When several bindings with the same key fit one key press, the last one in the effective list applies. The names of their modifiers can differ, for example the primary modifier and Control on Windows. The choice between chords with different keys, such as a brace and its bracket, waits for a later part of this area.

### Slice 1 clarification: Unreadable keyboard binding rule

- B151. The server can read a chord with exactly one key and any number of modifiers. The modifiers are the primary modifier, Command, Control, Shift and Alt.
- B152. The server can read a condition that joins names with and, or, not and brackets. It reads at most 64 nested brackets and at most 64 times not in a row. The text form of a chord and of a condition is a build choice of Raktar Code.
- B153. A save does not check the form of B151 and B152. The server stores a rule that it cannot read, and the save succeeds.
- B154. The server leaves an unreadable rule out of the effective list. It does not count as a saved rule of its action, so the default bindings of the action still apply within B149. A save of an unreadable rule adds no default binding under B141.
- B155. An unreadable rule stays in the saved list and counts in the 256 rules. A save or a reset that names it does not take it out, so a repeat of its save adds a second copy. Its place can change, because a save can take out a rule before it or add default bindings at the start. It can drop from the start of the list under B139.
- B156. A saved rule with an action that the running version does not know is unreadable too. It works again when a later version knows the action.
- B157. The server reports one keyboard binding problem for each unreadable rule. The keyboard bindings part of the environment profile stream carries the effective list and the list of problems. The reply to a save and to a reset carries both lists too.
- B158. The server writes one warning to its log for each unreadable rule when it builds the effective list.
- B159. When a snapshot or an update of the local environment carries a problem, the app shows a warning notice. The notice shows the message of the first problem. After a reconnect, a snapshot with the same message shows no second notice.

### Slice 1 clarification: Rejected settings file

- B160. When the server cannot read one value of the settings file at its start, it rejects the whole file. All settings of the file go back to their default values together. The display name is empty, and the local agent has its default settings. A stored display name outside the bound of B43 counts as such a value. B166 to B174 say what counts and what does not.
- B161. The server keeps a rejected settings file unchanged and writes a warning to its log. A later save of a setting of this file fails under E24 and changes nothing, so the old content stays. The app shows a save error. Only the reset of B175 ends this while the server runs.
- B162. The form of the settings file is a build choice. A store with one record for each setting follows B160 too. One unreadable value then sends all settings of the file back to their default values.
- B163. While the server holds a rejected settings file, it reports one settings file problem. The server settings part of the environment profile stream carries it, in the snapshot and in each update of this part. The problem ends when a later start of the server can read the file, or when the server accepts a reset under B177. This is a rule of Raktar Code, not baseline behaviour. The baseline reports the problem only in its log, in a failed save and in the server diagnostic check command.
- B164. When a snapshot or an update of the local environment carries a settings file problem, the app shows a warning notice. The notice says that the server rejected the stored settings and that default settings apply. The app shows it one time while the problem stays, and again at each start of the app. A reconnect shows no second notice, also when the server started again. A snapshot or an update without the problem takes the notice away. The notice stays until then, or until the person closes it. After that, a later problem shows the notice again. This is a rule of Raktar Code, not baseline behaviour. The baseline shows no notice at the start.
- B165. In this slice the server reads the settings file only at its start. The baseline also reads a changed file while the server runs. That waits for a later part of this area.
- B166. A stored text outside its bound counts as a value that the server cannot read. The server does not cut it and does not use it. For the display name, the server applies the trim of B42 first and then the bound of B43. For the id, the driver, the display name and the accent color of a configured provider record, `05-provider-engine.md` B159 holds. For the name of an environment variable of the local agent, `06-provider-onboarding.md` E11 holds.
- B167. A value of another kind counts too, such as a number in place of a text. The same holds for a configured provider record with no driver and for an environment variable with no name. The server also rejects a settings file that is empty, is cut off or has another form. In a store with one record for each setting, this holds for each record.
- B168. An absent setting or an absent optional value does not reject the file, and its default value applies. An absent enabled flag has the value true, and an absent sensitive flag has the value false. An environment variable with no value has an empty value. How the store marks an absent value is a build choice. A settings file that does not exist is no rejected file, and all its settings have their default values.
- B169. The server ignores a setting or a field that the running version does not know. It does not reject the file.
- B170. A bad value in the driver configuration does not reject the file. The driver configuration also holds the executable and the arguments of the local agent. Only this provider becomes unavailable, under `05-provider-engine.md` B159. The same holds for a driver that the running version does not know, and the error then names the driver.
- B171. A store can keep each setting as events in the event log. The server then ignores an event of a setting that the running version does not know. The start goes on, and the server does not reject the file. For an event of a setting, this rule holds in place of `03-durable-state.md` E12. The baseline keeps no setting in its event log.
- B172. Each event of a setting shows that it belongs to a setting, also to a version that does not know this setting. How it shows this is a build choice.
- B173. An event that the server ignores under B171 stays in the log and keeps its place there. So an unknown setting comes back when a later version that knows it runs again. This is a rule of Raktar Code, not baseline behaviour. In the baseline a later save drops an unknown setting from the file.
- B174. In a store with events, the last event of a setting holds its stored value. An earlier event of the same setting never rejects the file, because the settings file holds only the current values.

### Slice 1 clarification: Reset of a rejected settings file

- B175. A person can reset a rejected settings file in the app. The reset takes the stored settings of this file out of use, and their default values stay in force. B175 to B188, E25 and E26 are rules of Raktar Code, not baseline behaviour. The baseline has no such action. There, a person repairs the file or removes it by hand, and a save in the app never replaces it. One command of its command line changes only the display name in the file. It works also while the server rejects the file because of one value that it cannot read.
- B176. The server never resets the file on its own, at no start and after no failed save. A reset needs a call of a client, and the session of the caller needs the scopes `settings-update` and `providers-configure`. It needs both, because the file holds the display name and the configured provider records. The local desktop session holds both. No tool of `22-tool-gateway-and-secrets.md` starts a reset.
- B177. The server accepts a reset only while it holds a rejected settings file. At any other time the call fails under E25 and changes nothing. So a reset never touches settings that are in use. Under B165, the server decides only at its start if it rejects the file. So a reset also drops a repair that a person made by hand after this start.
- B178. A reset takes each setting of the settings file back to the state of a setting that nobody saved. B168 gives its default value. This includes a setting that the running version does not know, so B173 does not bring it back. The reset changes nothing else. The keyboard binding rules, the access records, the device preferences, the projects and the threads stay.
- B179. The server keeps the old content of the file and never reads it as settings again. In a store with events, the old events stay in the event log and keep their places there. In another store, the form of the kept copy is a build choice. No control of this slice brings the old content back.
- B180. In a store with events, the server adds one event of the reset to the log. This event counts as an event of a setting under B172. At each later start, only the events of settings after the last reset count. So B174 holds for these events only, and an old value cannot reject the file again.
- B181. A reset takes effect at once, with no new start of the server. The settings file problem of B163 ends, and a save of a setting works again. The values in use do not change, because the default values apply since the start. So the provider record of the local agent stays as `06-provider-onboarding.md` B7 says.
- B182. A reset works as a whole or not at all. After a failed reset, the server still holds the rejected file. E24 and the problem of B163 then stay.
- B183. A repeat of an accepted reset with the same command id returns the stored reply and changes nothing. This holds also after a new start of the server and when a client saved new settings after the reset.
- B184. After a reset, each client that follows the environment profile stream gets an update of the server settings part. This update carries the default values and no settings file problem, so B164 takes the notice away in the app. When two clients send a reset, the server accepts the first one. The other one fails under E25.
- B185. The notice of B164 has a control that starts the reset. While the problem stays, the providers page shows the same text and the same control. So a person who closed the notice finds the reset there. In this slice, the app offers the reset for the local environment only. The providers page of another environment shows the text with no control. While B212 holds, the page shows only the note of B212.
- B186. The app asks for a confirmation before it sends the call. The dialog says that the environment loses its stored display name and the stored settings of its local agent. It says that the app cannot bring them back, and that projects, threads and keyboard bindings stay. When the person cancels, the app sends no call. The words are a build choice.
- B187. While the call runs, the confirm control shows a busy label, and both controls of the dialog are disabled. When the call succeeds, the app closes the dialog and shows a success notice. This notice says that default settings apply and that a save works again. When the problem is gone and no call runs, the app closes the dialog with no success notice.
- B188. The server writes one line to its log for each accepted reset. No log line, reply, update or notice of a reset carries a value of the old content, because such a value can be a secret.

### Slice 1 clarification: Sensitive values

- B189. The server keeps each sensitive value in one value record in the state home. It never writes a sensitive value into the settings file, an event of a setting, a stored reply or a projection. The form of a value record is a build choice, such as a file or a row of the database. It needs no encryption, as in the baseline. The baseline has no event of a setting, no stored reply and no projection of a setting. So the rule for these three is a rule of Raktar Code.
- B190. Only the account of the server can read a value record. In this slice, the server gives a sensitive value only to the search of the executable and to the agent process. No reply, update, error or log line of the server holds a sensitive value. The file that holds a value record is a protected server file under `16-work-panel-and-files.md` B55, so no file read of a client returns it.
- B191. The agent process gets the value. So text of the agent can hold it, such as the output of a command. B189 and B190 do not cover this text, and the server does not search it for the value. The baseline has the same limit.
- B192. A save with a new value for a sensitive variable replaces the stored value. This counts as a change of the settings, also when nothing else changes. When the client sends a sensitive variable with the redacted flag, the stored value stays, and the server ignores a value beside the flag. When the value record is absent, the value is empty and the redacted flag stays. This holds for a save and for a start, as in the baseline.
- B193. A save deletes the value record when it removes the variable or its configured provider record. It also deletes it when it takes the sensitive flag away or sends an empty value with no redacted flag. A rename removes the old name, so its value goes too. The server never gives a stored value to a plain variable or to another name. So no client can make a stored value visible in this way.
- B194. After a save that replaces or deletes a value, no value record, event of a setting or stored reply holds the old value. At the latest after the next clean stop of the server, no file of the state home holds it, apart from the text of B191. This includes the free space of the database file. The baseline keeps no such value in its database, so the part on the free space is a rule of Raktar Code. B202 to B205 say what holds after a hard stop and after a failed delete.
- B195. A save changes the settings and the value records together or not at all. After a failed save, each value record is as before. B202, B203 and B205 state the limits, for a hard stop and for a failed delete.
- B196. An event of a setting holds the name of a sensitive variable and its sensitive flag. In place of a value that is not empty, it holds the redacted flag, and B168 does not make this value empty. The reply to the client and the stored reply hold the same. None of the three holds a part, the length or a digest of the value. The baseline has no event of a setting and no stored reply, so the rule for these two is a rule of Raktar Code.
- B197. A save can make a variable sensitive that had a plain value in an earlier save. The server then also takes each earlier value of this variable out of the older events of settings and stored replies. These are all earlier values under the same configured provider id and the same variable name. This holds also when the variable was absent in between. B194 holds for these copies too. In the baseline nothing of them stays, because its settings file holds only the current values. The change of an older event or stored reply is a rule of Raktar Code.
- B198. A reset under B175 deletes each value record, so the old content of B179 holds no sensitive value. A failed reset deletes none. These two are rules of Raktar Code, not baseline behaviour. While the server rejects the settings file, it keeps the value records and uses none of them.
- B199. A store of an earlier build can hold sensitive values in the settings file, events of settings, stored replies and projections. A migration under `03-durable-state.md` B34 cleans this store one time. It moves each sensitive value that applies now into a value record. In a store with events, this is the value in the last event of the setting after the last reset. It does so also when the server then rejects the settings file. It takes every other sensitive value out, and each earlier value of a variable that is sensitive now. The redacted flag takes the place of each value. B194 holds for these copies too. This is a rule of Raktar Code, not baseline behaviour.
- B200. The app shows a sensitive variable with its name. For the redacted flag, it shows a mark that the server holds a value. It never shows the value. A new variable has the sensitive flag until the person takes it away. While a variable has the redacted flag, the person must type a new value first. Only then does the app let them rename the variable or take the sensitive flag away.
- B201. The migration under B199 cannot check a record that it cannot read. This can be an event of the local agent settings or a stored reply of their save. It replaces the content of this record with a mark and writes one warning to the log. The event stays unreadable, so B160 holds for it as before. For such an event, this rule comes before B161. This is a rule of Raktar Code, not baseline behaviour.
- B202. The server process can end in the middle of a save, for example after a power loss. Such an end is a hard stop. After the commit, the save stands. B203 then deletes each value record that the save could not delete. Before the commit, the settings are as before. No event and no stored reply exist then, and the client gets no reply. The save can already have changed a value record at this point. The next start deletes the value record of a new variable under B203. The value record of a stored variable holds the new value, and the agent gets it after the next start. No value record holds the old value, so B194 holds. The baseline has the same limit for a stored variable.
- B203. A value record belongs to a sensitive variable with the redacted flag. A sensitive variable with an empty value and no redacted flag has no value record. At each start and at each clean stop, the server deletes each value record that belongs to no such variable of the settings. So a value does not stay after a hard stop or after a failed delete. This is a rule of Raktar Code, not baseline behaviour. The baseline has no such delete.
- B204. The server replaces a value record only with a complete new one, as in the baseline. So the earlier value record stays whole when a hard stop comes during the write. The half written one can stay beside it. The delete of B203 also takes each half written value record, so no part of a value stays. The form of such a file is a build choice. This delete is a rule of Raktar Code, not baseline behaviour.
- B205. The delete of a value record can fail after the commit of a save, at a start or at a clean stop. The save then stands, the start goes on and the clean stop goes on. The server writes a warning to the log. It tries the delete again at the next clean stop or start. While the server rejects the settings file, it runs no delete of B203 and B204, as B198 says. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Form of the local agent

- B206. The providers page shows the form of the local agent as soon as it opens. The form has a switch for on and off. It has fields for the display name, the executable, the arguments and the environment variables. The page also shows the provider record of the agent, as `06-provider-onboarding.md` B38 says. This is baseline behaviour. The order and the look of these parts are a build choice.
- B207. A text field saves when the person leaves it or presses Enter in it. A text that did not change saves nothing. The switch saves at once. This is baseline behaviour. `06-provider-onboarding.md` B31 starts a ready check after a save.
- B208. The form shows one row for each argument, in launch order. One control adds a row at the end, and each row has a control that removes it. Both save at once, so a new row is an empty argument until the person types one. This is baseline behaviour.
- B209. The form shows one row for each environment variable, with its name, its value and its sensitive flag. One control adds a row at the end, and each row has a control that removes it. B200 says how a sensitive variable shows. The control that removes a row and the control for the sensitive flag save at once. A new row that the person did not change does not count, and the form does not save it. While another row has no name, or a name with characters that `06-provider-onboarding.md` refuses, the form saves no change of the variables. It marks the name field of this row. This is baseline behaviour.
- B210. A session without the scope `providers-configure` sees the form and can change nothing in it. A note on the page says so. This is baseline behaviour.
- B211. The header of the providers page has a control that sends the check request of `06-provider-onboarding.md` B34. The request goes to the server of the environment of the page, and the scopes count on the session there. The control shows the time since the last check. While its check runs, it says so and is disabled. This is baseline behaviour. It is disabled too in a session without the scope `state-operate`. This is a rule of Raktar Code, not baseline behaviour. A session without the scope `state-read` has no connection under `14-interface-state-and-sync.md` B55, so the note of B235 shows in place of the page.
- B212. While the environment of the page is not connected, the providers page shows a note in place of the form. The note names the environment and asks the person to reconnect it. The keyboard bindings page shows a note too, and its controls are off. The settings that the app saves on the device still work. This is baseline behaviour.

### Slice 1 clarification: Frame of the settings screen

- B213. In a window that is 640 logical pixels wide or wider, the settings screen stands in the middle of the window. The rest of the window gets dim. The screen is at most 1,280 logical pixels wide and 960 high. A margin of at least 24 logical pixels stays free on each side. In a window that is 1,024 logical pixels wide or wider, this margin is at least 40. The screen leaves the window buttons free. This is baseline behaviour.
- B214. In a window less than 640 logical pixels wide, the settings screen fills the window below the strip of the window buttons. A drag on this strip still moves the window. This is baseline behaviour.
- B215. The close control stands at the right end of the header of the screen. Escape closes the screen too. A repeat of a held Escape key does not close it. A press that starts and ends on the dim part of the window also closes it. An open menu, list or dialog takes Escape first, as `08-desktop-shell-and-frame.md` B48 says. A text field of B207 saves at the close, and the screen does not wait for the reply. When the server refuses this save, an error notice shows over the view. The typed text is gone then. A new shortcut that the person did not save goes away. This is baseline behaviour.
- B216. The settings screen opens on the basic preferences page, also when the person closed it on another page. The control of `07-projects-workspaces.md` B51 and the control of `10-thread-creation-and-composer.md` B10 open the providers page instead. This is baseline behaviour.
- B217. The navigation has two groups. The first group holds basic preferences, look settings, composer preferences and keyboard bindings, in this order. It has no visible heading, and a screen reader gets one. The second group holds the providers page under a visible heading for agents. This is baseline behaviour. The baseline has more pages. They hold no setting of this slice, so they do not show. The form of the setting controls and of the page header is a build choice.
- B218. The navigation is 240 logical pixels wide. In a window less than 768 logical pixels wide, it is a strip of 56 logical pixels with one icon for each page. The search is an icon there too. Selecting it opens the search over the page. This is baseline behaviour.
- B219. Selecting the shortcut of a row on the keyboard bindings page starts a recording. The next key press fills the shortcut and ends the recording. A press of only a modifier key does not count. Escape with no modifier ends the recording, brings the old shortcut back and leaves the settings screen open. The Save control of B35 shows only after a change. This is baseline behaviour.

### Slice 1 clarification: Clock format and keyboard focus

- B220. The clock format of B17 holds for each time of day in the timeline, such as the time of a message and its hint. The sidebar shows relative times, and the format does not change them. This is baseline behaviour.
- B221. The settings screen takes the keyboard focus when it opens, and no key reaches the composer behind it. After a close with the keyboard, the focus goes back to the control that opened the screen. When this control is gone, the focus goes to the main area, to the composer when there is one. When a hidden sidebar holds this control by then, the place of the focus is a build choice. A confirm dialog gives the focus back to the element that had it before. This is baseline behaviour.
- B222. While the settings screen is open, the shortcut of `08-desktop-shell-and-frame.md` B22 still shows and hides the sidebar behind it. The shortcuts for the work panel, a new thread, the close of a tab and Stop do nothing. This is baseline behaviour.

### Slice 2: Failure summary and failure details

- B223. The failure summary gives the reason in words. While the app waits for its next attempt, the summary counts down the whole seconds until then. It gives the number of the attempt too, from the first failed one. The details control stands beside them and opens and closes the details. This is baseline behaviour.
- B224. The failure details open inside the row. They first say what helps, in the order in which the person tries it. The column What helps of the table Reason for a failure in `14-interface-state-and-sync.md` gives the content. When no server answers, the details also tell the person to check that the server runs on the other machine. Then follow the facts that the app has. These are the cause, the HTTP status, the number of the attempt and the time of the next one. The version of the app, the version of the server and the error text are facts too. A fact that the app does not have does not show. This is baseline behaviour.
- B225. The failure details have two controls. One starts an attempt at once under `18-environments-and-access.md` B113. The other one copies the name of the environment and the text of the details. `14-interface-state-and-sync.md` B111 holds for this text too, so it holds no session token. When the copy fails, an error notice shows. This is baseline behaviour.

### Slice 2: Add environment and add route dialogs

- B226. While the call of the add environment dialog or of the add route dialog runs, its fields and its action are disabled. The action shows a busy label. This is baseline behaviour.
- B227. When the call fails, the dialog stays open and keeps the address and the code. An error text in the dialog gives the reason of `18-environments-and-access.md`, and an error notice gives it too. The next try takes the error text away. This is baseline behaviour.
- B228. After a good call the dialog closes, and a notice names the result. For an environment, the notice says that the app saved it and connects to it at each start. For a route, it names the environment and says that there is one more way to connect. This is baseline behaviour.
- B229. The person can close the dialog while its call runs. The call then goes on, and the app keeps its result. A good result shows no notice, and a failure shows the notice of B227. This is baseline behaviour.

### Slice 2: Environment of a settings page

- B230. The providers page and the keyboard bindings page hold settings of a server. On each of them a line above the content says for which environment the settings count. The line holds a menu with the environments. No other page of this slice shows this line, because it holds settings of the device or, like the Access page, has its own picker. This is baseline behaviour. The baseline has a second menu there for a project, and it waits.
- B231. The menu lists each environment that the app knows, in the order of `18-environments-and-access.md` B115. One that is not connected has an offline mark, and the person can choose it too. On the keyboard bindings page the menu starts with an entry for all environments. The providers page has no such entry. This is baseline behaviour.
- B232. The providers page shows the form and the provider record of one environment, and each save goes there. This is the local environment at first. When a control of a draft or of a thread opens the page, it is the environment of this draft or thread. `10-thread-creation-and-composer.md` B10 and B58 name this control. The save needs the scope `providers-configure` of `02-wire-protocol.md` on the session there. This is baseline behaviour.
- B233. The keyboard bindings page starts with the entry for all environments. The page then shows the keyboard bindings of the local environment, or of the first connected one when the local one is away. A save goes to each connected environment, and it needs `settings-update` on each of them. When one lacks it, E5 holds for the page. When one server refuses the save, the others keep it, and an error notice gives the reason. With one environment chosen, the page shows and changes this one only. This is baseline behaviour.
- B234. The choice in the menu holds for both pages while the settings screen stays open. The next time the screen opens, B232 and B233 give the first choice again. This is baseline behaviour.
- B235. When the chosen environment is not connected, a note takes the place of the page. The note names the environment and asks the person to reconnect it. The line with its menu stays, so the person can choose another environment. This is baseline behaviour.
- B236. The app uses the keyboard bindings of the local environment in each view, also in a thread of another environment. Until the app has read them, the default bindings apply. The keyboard bindings of another environment change nothing on this device. This is baseline behaviour.

### Slice 1 clarification: Note while a run is in flight

- B237. While a run of the local agent is in flight in the environment of the page, the form shows a note. The note says that a change here ends this run, and it names the number of such runs. The app takes this number from the thread rows of the catalog. The note stands there the whole time, and not only after a change, because B207 and B208 save at once. A change of the display name ends no run, as `05-provider-engine.md` B206 says. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Clock preference of a Linux system

- B238. On Linux, the clock preference of B19 has two sources, the GNOME desktop and the locale. In a GNOME session, the time format in the settings of GNOME decides, whatever the locale is. A GNOME session is one in which the list of `XDG_CURRENT_DESKTOP` holds the name GNOME, in any letter case. The locale decides in each other session. It also decides when GNOME gives no answer within 2 seconds, or an answer that is neither 12 nor 24 hours. The app reads both sources at its start. This is baseline behaviour. The way to read the setting of GNOME is a build choice. A new read while the app runs is a build choice too. Docs: https://help.gnome.org/gnome-help/clock-set.html and https://specifications.freedesktop.org/desktop-entry/latest/recognized-keys.html.
- B239. The locale is the value of the first of `LC_ALL`, `LC_TIME` and `LANG` that is not empty. Only its language and its territory count, as in `de_DE`. The character set after a dot and the modifier after an at sign do not count, as in `de_DE.UTF-8@euro`. The name alone counts, so the system need not have this locale. This is baseline behaviour. Docs: https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap08.html.
- B240. The time data in the public locale data of Unicode (CLDR) gives the preferred hour form of a language in a territory. So `en_US` and `en_CA` give 12 hours, and `en_GB`, `de_DE` and `fr_CA` give 24 hours. A locale can have no territory, or one that the data does not know. Then the main territory of the language counts, so `en` gives 12 hours and `de` gives 24 hours. This is baseline behaviour. The territory decides for a small language too, so `wa_BE` gives 24 hours. This sentence is a rule of Raktar Code. The baseline shows 12 hours for a language that its library does not know. The version of the data is a build choice. Docs: https://www.unicode.org/reports/tr35/tr35-dates.html#Time_Data.
- B241. The names `C` and `POSIX` stand for no language and no territory. A character set after them changes nothing, as in `C.UTF-8`. In `LC_ALL` and in `LANG` these names give 12 hours. In `LC_TIME` they pass the choice to `LANG`, and they give 12 hours when `LANG` has no value. The app writes no log line for them, because this is a normal state of a system. This is baseline behaviour.

### Results of a revoke on the Access page in Slice 2

- B242. For both an invitation and an access session, a reply with `revoked` false means the call succeeded without a change. See `02-wire-protocol.md` B107 and B113. As with `revoked` true, the busy label goes away. If the row stays and the person still has permission, the revoke control works again. For either reply, the app adds no error line and shows no success or error notice. It sends no second revoke on its own. This is baseline behaviour.
- B243. A revoke reply alone never removes or restores a row. The lists follow the access stream under B125 and invitation expiry under `18-environments-and-access.md` B68. While an invitation row stays, the reply leaves its code and any open share panel in place. This is baseline behaviour.
- B244. When any revoke starts, the Access page clears the error line from the last revoke. If the call fails, one error notice gives the cause. A line above the expanded access lists gives the same cause when the person can read the lists. An interruption alone ends the busy state without an error line or notice. This is baseline behaviour.
- B245. If the person leaves the Access page or closes Settings, the revoke continues. The app shows any notice from B124 or B244 over the current view. The notice follows `08-desktop-shell-and-frame.md` B49 and B50. A successful row revoke still shows no notice. The result never reopens Settings. On a new visit, the Access page shows no busy label or error line from the old call. This is baseline behaviour.

## States and transitions

Settings screen:

- Closed. The settings screen is not shown.
- Open. The settings screen shows one page in a modal over the current thread.
- Searching. The search field holds a query and shows matching items.

Allowed transitions:

- Closed to Open when the person uses the settings control of `09-sidebar-and-threads.md` B65, or a control that opens one of its pages.
- Open to Closed when the person uses the close control.
- Open to Searching when the person types a query.
- Searching to Open when the person clears the search text or presses Escape. Escape clears the text first, and the next Escape closes the settings screen. Where the search opens over the page, the second Escape closes the search and a third one closes the screen.

Selecting a result opens the page and keeps the search text and the results. Where the search opens over the page, it closes and its text goes away.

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

Settings file of the server:

- Accepted. The server holds no rejected settings file.
- Rejected. The server holds a rejected settings file under B160.

Allowed transitions:

- Each start of the server sets Accepted or Rejected under B160.
- Rejected to Accepted when the server accepts a reset.
- No save of a setting changes the state.

Dialog of the settings file reset:

- Closed. The dialog is not shown.
- Open. The dialog waits for the person.
- Resetting. The call of the reset runs.

Allowed transitions:

- Closed to Open when the person selects the control of B185.
- Open to Closed when the person cancels, or when the settings file problem is gone.
- Open to Resetting when the person confirms.
- Resetting to Closed when the call succeeds or fails under E25.
- Resetting to Open when the call fails under E26.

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

When the lists are Ready, a revoke reply or a lost reply leaves them Ready. Only a failure of the access stream moves them to Failed under E20.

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
- Chord: key with optional modifiers. 1 to 64 characters. Required. Visible.
- Condition: optional expression that limits when the binding applies. 1 to 256 characters. Optional. Visible.

Raktar Code provides the default bindings. Saved rules replace or add to them. The client shows the effective list of B148.

### Slice 1 clarification: Keyboard actions

| Name | Purpose | Default chords | Condition | Area |
|:---|:---|:---|:---|:---|
| `sidebar_show_hide` | Show and hide the sidebar | primary modifier plus B | None | 08 |
| `work_panel_show_hide` | Show and hide the work panel | primary modifier plus Alt plus B | None | 16 |
| `close_panel_tab` | Close the active panel tab | primary modifier plus W | No terminal has focus | 16 |
| `stop_work` | Stop | Escape | Neither a terminal nor the work panel has focus. Focus is outside an editable field, or it is in the empty composer. | 08 |
| `new_thread` | New thread | primary modifier plus N, primary modifier plus Shift plus O | No terminal has focus | 08 |

The send shortcut is a device preference and is not an action of this list.

### Slice 1 clarification: Keyboard binding problem

The server reports one keyboard binding problem for each unreadable rule.

- Kind: value `unreadable-rule`. Required. Visible.
- Place: whole number. The place of the rule in the saved list, starting at 0. Required. Visible.
- Message: safe text. It names the action and the chord, and it says which part the server cannot read. Required. Visible.

The content of the message is a rule of Raktar Code, not baseline behaviour. The baseline sends the detail of its parser. The words are a build choice.

### Slice 1 clarification: Settings file problem

The server reports it while it holds a rejected settings file.

- Kind: value `settings-file-rejected`. Required. Visible.
- Message: safe text. It says that the server rejected the stored settings, that default settings apply and that a save of these settings fails. It can name the setting that the server cannot read. It holds no stored value, because a value can be a secret. It holds no path, because each client with the scope `state-read` gets it. Required. Visible.

The record is a rule of Raktar Code, not baseline behaviour. The words of the message are a build choice.

### Slice 1 clarification: Value record

The server keeps one value record for each sensitive value that is not empty.

- Configured provider id: text. Required. Internal.
- Variable name: text. Required. Internal.
- Value: text. Required. Secret. No client gets it.

### Provider onboarding entry

This area owns no provider data. The providers page holds the form of B206. `05-provider-engine.md` and `06-provider-onboarding.md` own the fields, their defaults and their bounds.

### Slice 2: Default link address record

The client device stores one default link address choice with its local interface state.

- Class: `loopback`, `local network` or `tailnet`. Optional. Visible. The class of the default address.

The record is absent until the person sets a default link address.

The record lives on the client device. Exposure mode belongs to area 18. Access invitations and access sessions belong to area 18. The reachable addresses belong to area 18. This area adds no server record.

## Messages and protocols

- Server settings read: no call from a client to the server exists for this. The client gets the server settings and the keyboard bindings on the environment profile stream of `02-wire-protocol.md`. They arrive first in the snapshot and then on each change. So this message has no operation name. Field names belong to Raktar Code. The server settings part also carries the settings file problem of B163.
- Device preference read and save: the desktop app reads and stores device preferences through the device layer of area 14. No server message exists.
- Keyboard binding save: a client sends the new binding and the optional binding it replaces. Each names its action, chord and optional condition. The server checks the scope `settings-update`, as in the baseline. Area 02 owns the call encoding. Field names belong to Raktar Code. The reply carries the effective list and the list of problems. The call is a command under `02-wire-protocol.md` B9.
- Server settings save: a client sends the settings that change to the server and gets the saved settings in reply. The operation name is `server-settings-save`. It is one common message for server settings. Every setting it omits keeps its saved value. The server checks the scope `settings-update`. A value that a rule refuses gets an error reply with tag `invalid-request` and changes nothing. It carries the display name in Slice 1. Slice 2 adds no server setting. Keyboard bindings keep their own messages. Local agent settings keep the message of `06-provider-onboarding.md`. Area 02 owns the call encoding. The call is a command under `02-wire-protocol.md` B9. Field names belong to Raktar Code.
- Server settings reset: a client asks the server to take the content of a rejected settings file out of use. The operation name is `server-settings-reset`. The call is a command under `02-wire-protocol.md` B9. Its command id has the bound of `02-wire-protocol.md` B189. The payload is an object with no field, so the call has no other input limit. The server checks the scope `settings-update`, then the scope `providers-configure` and then the state of B177. The reply carries the server settings with their default values and no settings file problem. Area 02 owns the call encoding. The call is a rule of Raktar Code, not baseline behaviour.
- Keyboard binding reset: a client sends the default binding and the binding to replace. Each names its action, chord and optional condition. The server checks the scope `settings-update`, as in the baseline. The reply carries the effective list and the list of problems. The call is a command under `02-wire-protocol.md` B9.
- Keyboard binding update: after a save or reset, every client of the environment shows the effective list. The update arrives on the environment profile stream of `02-wire-protocol.md`. The update carries the effective list and the list of problems.
- Save of the form of the local agent: the app sends the message of `06-provider-onboarding.md` for the local agent settings. The server checks the scope `providers-configure`, as B50 of that spec says. This area owns no fields.
- Access page reads and changes: the page reads the access stream. The page reads the scopes of its own session through Own session read of `02-wire-protocol.md`. The page sends Access invitation create, Access invitation revoke, Access session revoke and Other access sessions revoke. Area 02 owns the encoding, scopes and errors. This area adds no message.
- Default link address read and save: the desktop app reads and saves the default link address through the device layer of area 14. No server message exists. Field names belong to Raktar Code. The transport is a build choice.
- Exposure mode read and change: the Access page uses the exposure mode messages of area 18. This area adds no message.
- This area speaks no outside protocol. Area 06 drives the local ACP agent over the Agent Client Protocol. Docs: https://agentclientprotocol.com/.

## Errors and edge cases

- E1. The device write for appearance mode fails. The app shows an error notice that the theme selection was not saved and keeps the previous mode.
- E2. The device write for language, clock format or send shortcut fails. The open window keeps the new value and shows no notice. The next start of the app shows the saved value again.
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
- E16. An invitation revoke fails, for example because the server refuses it. B244 gives the error. If the row stays, its busy label goes away. The revoke control works again if the person still has permission.
- E17. An access session revoke fails, for example because the server refuses it. B244 gives the error. If the row stays, its busy label goes away. The revoke control works again if the person still has permission.
- E18. A call to revoke other access sessions fails. B244 gives the error. The busy label goes away and B123 applies again.
- E19. A copy action fails. The app opens a reveal dialog with the full value and shows an error notice.
- E20. The access stream fails. An error line appears at the top of the expanded list. When no snapshot arrived before the failure, the list also shows the empty message.
- E21. A keyboard binding save or reset breaks a rule of B132 to B135. The server replies with HTTP 400 `invalid-request` and changes nothing. The app shows the notice of E3.
- E22. The saved list has no room under B143. The server replies with HTTP 409 `conflict` with `details.reason` of `binding-list-full` and changes nothing. The app shows the notice of E3.
- E23. The saved list holds an unreadable rule. The rule does not apply, and the clients get the problem of B157. The other bindings work.
- E24. A client saves a setting of a rejected settings file. The server replies with HTTP 409 `conflict` with `details.reason` of `settings-file-rejected` and changes nothing. This check comes after the scope check and before the check of the value. The app shows a save error.
- E25. A client sends a reset while the server holds no rejected settings file. The server replies with HTTP 409 `conflict` with `details.reason` of `settings-file-not-rejected` and changes nothing. The app closes the dialog and tells the person that the server does not reject the settings any more.
- E26. A reset fails for another reason, such as a missing scope, a failed commit or a lost connection. The app shows an error notice with the cause. The dialog stays open, and its controls work again. After a lost connection, the next snapshot shows if the reset worked. When it worked, B187 closes the dialog.
- E27. The server cannot read a value record. An absent value record is no such case, and B192 holds for it. The start of the server goes on, and the server does not reject the settings file. It starts no agent without the value. The detection fails under `06-provider-onboarding.md` B22, and the message names the variable. A save with a new value replaces the record. In the baseline no provider shows in this case and a save of a new value fails, so this is a rule of Raktar Code.
- E28. The server refuses a save of the form of the local agent. The app shows an error notice with the reason. A single text field and the switch show their stored value again. The lists of the arguments and of the environment variables stay as the person left them. This holds for a changed, an added and a removed row and for a changed flag. This is baseline behaviour. The list with the refused save also shows a note. The note says that the changes of this list are not saved, and it gives the reason. It goes away when the server accepts a save of this list. When the person leaves the page and comes back, the form shows the stored values and no note. The note is a rule of Raktar Code, not baseline behaviour.
- E29. On Linux the app finds no hour form. The three variables of B239 have no value, or the app cannot read the locale. Examples are `en_USA`, only spaces and a value that is not valid text. The app then shows 12 hours, and no notice shows. It does not look at the next variable. This is baseline behaviour. The app also writes one line to its log in each such start. The line can name the variable, and it never holds the value. This line is a rule of Raktar Code, not baseline behaviour.
- E30. The app loses a revoke reply or waits 8 seconds without a reply under `18-environments-and-access.md` B163. The app shows the cause under B244 and ends the busy state as in E16 to E18. It sends no second call on its own. The server may have made the change. A removal update takes effect even if the error shows first.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Open settings from a thread, from a draft and from the empty home view. Check the modal, the close control, the grouped navigation and the five pages each time.
- A2. (B5, B6, E7) Search by name and description. Check the result, the jump to the row and the empty message.
- A3. (B7, B8, B206) Open the providers page. Check that it shows the form of the local agent with its switch and its fields. Check that it shows the provider record of this agent.
- A4. (B9, B10, B11) Read the look settings page. Check the values, the System default and both palettes.
- A5. (B12) Change the operating system appearance while System is active. Check the live update with no restart.
- A6. (B13) Check the window chrome color against the resolved appearance for each mode.
- A7. (B14, B15, B16) Read language values and default. Select System default and check that the app shows English. With a second language, select it under two operating system languages.
- A8. (B17, B18, B19) Read clock format values and default. Change the operating system clock preference under System default. On Linux, do A78 and A79 for this change.
- A9. (B20, B21, B22, B23, B24, B25) Read send shortcut values and default. Check all three values in the composer.
- A10. (B26, B27, B28) Change each device preference and restart. Check the value on the same device only.
- A11. (B29, B30) Save a new thread override from one client. Check that another client of the environment receives it.
- A12. (B31, B32) Read the default new thread bindings. Check both start a new thread and neither fires with terminal focus.
- A13. (B33, B34, B35, B36) Edit one new thread binding and select Save. Check the chord, the kept default and reset.
- A14. (B37, B38, E4) Enter a chord used by another active action. Check the warning names it and Save remains allowed.
- A15. (E1) Make the appearance mode device write fail. Check the error notice and the unchanged mode.
- A16. (E2) Make the language device write fail. Check the window value, no notice and the old value after a restart of the app.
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
- A35. (B120, B121, B122, B123, B124, B242, E16, E17, E18) Use each revoke action with permission. Check no confirmation, control order, disabled and busy states and failures. Check that only the action for other access sessions gives a success notice.
- A36. (B125, B126, B127, B128, E20) Open the access lists before and after a snapshot from another client. Check live update, summary count, loading state, empty message and failure.
- A37. (B129, B130, B148, B149, B150) Read the effective list with no saved rule. Check the five actions and their default bindings against the table. Open the keyboard bindings page and check that it edits the new thread action only. Read the list with one saved rule. With 253 saved rules of the stop action, check that three default bindings remain. They are primary modifier plus W, primary modifier plus N and primary modifier plus Shift plus O. At 256 stop rules, no default binding remains. Press one chord that two saved rules share and check that the last one applies. On Windows, save one rule with the primary modifier and one with Control and the same key. Check that the last one applies.
- A38. (B131, B132, B133, B134, B135, E21) Save a chord of 64 characters and a chord of 65 characters. Save a condition of 256 characters and a condition of 257 characters. Use a character of two UTF-16 code units at each limit and check that it counts as two. Save a chord and a condition with spaces around them and check the trimmed values. Save a chord of spaces only, an unknown action and a known action in another letter case. Save a good rule with a replaced rule that breaks a limit. Check that each refused save returns HTTP 400 `invalid-request`, changes nothing and shows the notice of E3. Save a chord of 65 characters while the saved list is full and check the same reply. Send a bad chord without the scope `settings-update` and check `scope-denied`. Send a keyboard binding reset without this scope and check the same refusal.
- A39. (B136, B137, B138, B139, B140) Save two rules and check their order. Save the same rule twice and check one copy at the end. Save a replacement for one saved rule and check that the replaced rule is gone. Save a rule again with another letter case, another order of modifiers and extra brackets, and check one copy. Do the same with `Ö` and `ö` as the key. Swap the two names of a condition and check two rules. With 255 saved rules of one action, save a new rule of that action. Check 256 rules and no drop. With 256 saved rules of one action, save a new rule of that action. Check that the first rule drops, that 256 rules remain and that the server logs one warning.
- A40. (B141, B142, B143, E22) From an empty saved list, save a new rule of the new thread action with no replaced rule. Check that both default bindings come first in the order of the table and that the new rule comes last. Start again with 254 saved rules of the stop action. Change primary modifier plus N to use primary modifier plus K instead. Check 256 rules, with primary modifier plus Shift plus O first and the new rule last. Make the same save at 255 saved rules of the stop action. Check HTTP 409 `conflict` with `details.reason` of `binding-list-full`, no change and the notice of E3. Make the same save at 256 saved rules of the stop action. Check that it succeeds, adds no default binding and drops the first rule. The list still has 256 rules.
- A41. (B144, B145, B146, B147) With no saved rule, check that no default binding is in the saved list. Edit primary modifier plus N to primary modifier plus K. Check the saved list. It holds primary modifier plus Shift plus O first and primary modifier plus K second. Edit primary modifier plus Shift plus O to primary modifier plus L. Check the saved list. It holds primary modifier plus K first and primary modifier plus L second. Reset primary modifier plus K. Check the saved list. It holds primary modifier plus L first and primary modifier plus N second. Reset primary modifier plus L. Check the saved list. It holds primary modifier plus N first and primary modifier plus Shift plus O second. Save both default bindings and a third rule of the new thread action. Reset the third rule. Check the saved list. It holds primary modifier plus Shift plus O first and primary modifier plus N second. In a build with another default binding, check that the new one applies to each action with no saved rule. Check that a saved rule stays.
- A42. (B151, B152, B153) Save a chord with all five modifiers and one key and check that it applies. Save a condition with and, or, not and brackets and check that it works. Save a chord with two keys and a chord with no key. Save a condition with one name inside 64 nested brackets and inside 65. Save a condition with 64 times not in a row and with 65. Check that each save succeeds. Check that the two bad chords, the 65 brackets and the 65 times not are unreadable. Check that all others are readable.
- A43. (B157, B158, B159, E23) Hold two unreadable rules at the places 1 and 2. Check two problems in this order, with the kind `unreadable-rule` and the place. Check that each message names the action, the chord and the unreadable part. Check them in the snapshot, in an update and in the reply to a save and to a reset. Check two warnings in the log when the server builds the effective list. Check that the notice shows the message of the first problem. Reconnect with the same message and check no second notice. Check that the other bindings still work.
- A44. (B141, B154, B155, B156) From an empty saved list, save an unreadable rule of the new thread action. Check that the saved list holds only this rule and that both default bindings of the action still apply. Save a readable rule of this action. Check the saved list. It holds both default bindings, then the unreadable rule and then the new rule. Check that the place of its problem changes from 0 to 2. Make a save and a reset that name the unreadable rule and check that it stays. Repeat the save of the unreadable rule and check a second copy at the end. Put it first in a list of 256 rules and save one more rule of an action with saved rules. Check that the unreadable rule drops and that 256 rules remain. Load a saved rule with an unknown action and check that it is unreadable. Load it in a version that knows the action and check that it applies.
- A45. (B160, B161, B162, B163, B164, B165, E24) Save a display name and local agent settings. Change one stored value to a bad one and start the app again. Check all defaults, the warning in the log and the kept file. Check the settings file problem in the snapshot of the environment profile stream. Check that its message holds no stored value and no path. Check that the app shows one notice, and that it names the rejected settings and the default settings. Let the app reconnect, and then let the server start again. Check that no second notice shows. Save a display name, a display name that is too long and a local agent setting. Check that each save gets the reply of E24, the save error and the kept file. Start the app again and check that the notice shows again. Repair the value while the server runs and check that nothing changes. Start the server again. Check that the stored settings apply, that the snapshot carries no problem, that the notice goes away and that a save works. Change the value to a bad one again and start the server again. Check that the notice shows again.
- A46. (B160, B166, B167) Start the server with each stored value of this check, one at a time. Keep a good value in each other setting. Store a display name of 65 UTF-16 code units, one of 33 characters with two units each, and a number. Store a configured provider record with no driver and one with a driver of 65 characters. Store one with a bad id, one with a blank display name and one with a blank accent color. Store an environment variable with no name and one with a name that starts with a digit. Use an empty settings file, a file that is cut off and a file that holds a list in place of the settings. In a store with one record for each setting, empty one record and cut one record off. Check each time that the server starts with the result of B160 and keeps the stored content.
- A47. (B171, B172, B173, B174) Use a store with events. Save a display name. Then add an event of a setting that the server does not know. Start the server again. Check that it reports ready, that the display name applies and that the snapshot carries no settings file problem. Save another display name and start the server again. Check that the new name applies. Check that the event of the unknown setting is still in the log with the same event sequence and the same stream position. Check that the event of the new name comes after it. Start a version that knows the setting and check that the setting applies. Go back to the first version. Add an event with a display name of 65 units and then one with a good display name. Start the server again. Check that the good name applies and that the server does not reject the file. Add an event with a display name of 65 units as the last one. Start the server again and check the result of B160. In a new store, add an unknown event that belongs to no setting. Check that the read at the server start fails under `03-durable-state.md` E12.
- A48. (B166, B168, B169, B170) Start the server with each stored value of this check, one at a time. Keep a good value in each other setting. Check each time that the server does not reject the file and that the other settings apply. Store a display name of 64 units with white space at both ends and check the trimmed name. Store a display name of white space only, and then take the display name away. Check the name from the host machine both times. Take the enabled flag away from a configured provider record and check that the provider is enabled. Take the sensitive flag away from an environment variable and check that its value stays visible. Take the value away from an environment variable and check that it has an empty value. Add a setting that the server does not know, and then a field of a configured provider record that it does not know. Store a number as the executable. Check that only this provider is unavailable and that its error names the invalid configuration. Store a driver that the server does not know. Check that only this provider is unavailable and that its error names the driver. Then take the whole settings file away. Check that the snapshot carries no settings file problem and that each setting has its default value.
- A49. (B175, B181, B185, B186, B187) Save a display name and local agent settings. Change one stored value to a bad one and start the app again. Close the notice. Open the providers page. Check that it shows the text of the notice and the reset control. Select the control and cancel the dialog. Check that the app sends no call. Select the control again. Check that the dialog names the display name and the local agent settings as lost. Check that it names projects, threads and keyboard bindings as kept. Confirm, and hold the reply. Check that the confirm control shows a busy label. Check that both controls are disabled. Let the reply go on. Check that the dialog closes and that the success notice shows. Check that the providers page shows the text no longer. Save a display name. Check that it applies with no new start of the server.
- A50. (B176, B177, B182, B183, B188) Let the server hold a rejected settings file. Send Server settings reset in a session with neither scope. Check `scope-denied` with `settings-update` in `details.required_scope`. Send it in a session with only `settings-update`. Check `scope-denied` with `providers-configure`. Start the server again. Check that it still reports the problem. Make the commit fail and send the call. Check that the reply is an error and that the problem stays. Let the commit work and send the call. Check that the reply carries an empty display name and no settings file problem. Check that the log has one line for this reset, with no stored value. Save a display name. Repeat the call with the same command id. Check that the reply is the same and that the saved name stays. Start the server again and repeat the call once more. Check the same result. Send the call with a new command id. Check the reply of E25 and that the saved name stays.
- A51. (B184, B187, E25, E26) Connect two clients to a server that holds a rejected settings file. Open the dialog in both. Confirm in the first client. Check that the second client gets an update with no settings file problem. Check that its notice goes away and that its dialog closes with no success notice. Let the server reject the file again, and open the dialog in both clients. Hold the updates to the second client. Confirm in the first client and then in the second one. Check that the second client gets the reply of E25. Check that it closes the dialog and tells the person that the server does not reject the settings any more. Let the server reject the file again. Make the commit fail and confirm. Check that the error notice shows and that the dialog stays open with both controls enabled. Let the commit work. Confirm, and drop the connection after the commit and before the reply. Check that the error notice shows. Let the app connect again. Check that the dialog closes.
- A52. (B177, B178, B179, B180) Use a store with events. Save a display name, local agent settings, a keyboard binding and a project. Add an event of a setting that the server does not know. Then add an event with a display name of 65 units and start the server again. Check that the server rejects the file. Reset the file. Check that the log still holds each old event with the same event sequence. Check that the keyboard binding and the project stay. Start the server again. Check that the snapshot carries no settings file problem and that each setting has its default value. Start a version that knows the unknown setting. Check that this setting has its default value. Go back to the first version. Save a display name and start the server again. Check that this name applies. Store a display name of 65 units as the last value and start the server again. Check the result of B160. Change this stored value to a good one while the server runs. Reset the file and start the server again. Check that the display name is empty.
- A53. (B189, B190, B191, B196) Save a sensitive variable with a long random text as its value. Check that the reply, the snapshot and the update hold its name and both flags, and no value. Start an agent that compares the variable with this text and prints only the result. Check that the agent got the value. Search the payload of every event and every stored reply for the text. Check that there is no hit. Search the settings file, the projections and the log files. Check that there is no hit. Repeat the save with the same command id. Check that the reply is the same. Read the file that holds the value record through a file read of a client. Check the error `path-outside-folder` and no data. On Linux and macOS, check that only the account of the server can read this file.
- A54. (B192, B193, B194) Use an agent that reports a digest of each variable that it gets. Save a new value for a sensitive variable. Check that the agent gets the new value. Save the variable with the redacted flag and another value beside it. Check that the agent still gets the stored value. Do the next four steps one at a time. Start each step with a second sensitive variable and a new random text. Remove this variable. Save it with the redacted flag and no sensitive flag. Rename it and send the redacted flag. Save an empty value with no redacted flag. After each step, check that no reply and no update holds the text. Check also that the agent does not get the text. Stop the server cleanly. Search every file of the state home for every value of this check. Check that only the value that applies now has a hit.
- A55. (B192, B195, B198, E27) Save a sensitive variable. Make the commit of the next save fail, once with a new value and once with a removal. Check that the agent still gets the first value. Store a display name of 65 units and start the server again. Check that the value record stays and that no agent gets the value. Make a reset fail. Check that the value record stays. Reset the file. Check that the value record is gone. Save the variable again and make its value record unreadable. Start the server again. Check that it reports ready and that the snapshot carries no settings file problem. Check that the provider record has status error and that its message names the variable. Save a new value. Check that the agent gets it. Stop the server, remove the value record and start the server again. Check that the server reports ready. Check that the agent gets an empty value. Check that the snapshot still holds the redacted flag.
- A56. (B197, B199, B201) Take a store of an earlier build. It has two events of the setting and two stored replies, with an old and a current sensitive value. Start the server. Check that the agent gets the current value. Search the payload of every event, every stored reply and the projections for both values. Check that there is no hit. Start the server again. Check that the store does not change. Save a plain variable. Save it again with the sensitive flag and another value. Search the same places for both values. Check that there is no hit. Save a second plain variable. Remove it in the next save. Add it again in a third save, with the sensitive flag and another value. Search the same places for both values of this variable. Check that there is no hit. Take the first store again. Make its older event of the setting unreadable, with the old value still in it. Start the server. Check one warning in the log. Search the event log for the old value. Check that there is no hit. Check that the agent gets the current value.
- A57. (B200) Open the form of the local agent settings and add a variable. Check that it has the sensitive flag. Save it with a value and open the form again. Check that the form shows the name and the mark and no value. Check that the name and the flag cannot change. Type a new value. Check that both can change.
- A58. (B194, B195, B202, B203, B204) Use an agent that reports a digest of each variable that it gets. Do each of the four steps with a new store that holds one sensitive variable with a random text as its value. End the server process by force in the middle of a save, and start the server again. In the first step, save a new value. End the process after the change of the value record and before the commit. Check that the settings are as before and that the agent gets the new value. Check that no event and no stored reply exists for this save. In the second step, add another sensitive variable. End the process at the same point. Check that the settings do not name this variable. Check that no value record holds its value. In the third step, remove the variable. End the process after the commit and before the delete of the value record. Check that the settings do not name the variable and that the agent does not get it. Check that no value record holds its value. In the fourth step, save a new value. End the process while the server writes the value record. Check that the agent gets the first value. Search every file of the state home for a part of the new value. Check that there is no hit.
- A59. (B194, B203, B205) Save a sensitive variable. Make the delete of its value record fail. Remove the variable. Check that the save stands, with one warning in the log. Check that the agent does not get the value. Let the delete work again and stop the server cleanly. Check that the value record is gone. Take a store with a value record that belongs to no variable. Make its delete fail and start the server. Check that the server reports ready, with one warning in the log. Stop the server cleanly, with the delete still failing. Check that the stop ends, with one more warning in the log. Let the delete work again and start the server again. Check that the value record is gone. Take such a store again. Store a display name of 65 units and start the server. Check that the value record stays.
- A60. (B206, B207, B208, B209, E28) Use a new state home and open the providers page. Type the path of a local agent into the executable field and press Enter. Check that the server has the value. Check that the provider record shows a ready agent after the check. Add two arguments with a text each. Remove the first one. Check that the agent gets only the second one. Add a variable with a name and a value. Check that the agent gets it. Add a variable with a value and no name. Change the first variable. Check that the server keeps the old variables. Check that the form marks the empty name field. Remove the row with no name. Check that the server gets the changed variable. Turn the agent off. Check that the provider record has status disabled. Make the server refuse the next save. Type another executable and leave the field. Check that an error notice gives the reason. Check that the field shows the stored value again.
- A61. (B210, B211) Open the providers page and select the check control. Check that it is disabled while its check runs. Check that it then shows the time since this check. Use a session without `providers-configure`. Check that the form shows, that no part of it can change and that a note says so. Use a session without `state-read`. Check that the note of B235 shows in place of the page. Use a session without `state-operate`. Check that the check control is disabled.
- A62. (B212) Open the providers page and end the connection. Check that a note in place of the form asks the person to reconnect the environment. Open the keyboard bindings page. Check that its controls are off. Change the appearance mode. Check that the app saves the change. Connect again. Check that the providers page shows the form.
- A63. (B213, B214) Open the settings in a window of 1,600 by 1,200 logical pixels. Check that the screen is 1,280 by 960 logical pixels and stands in the middle. Make the window 1,100 by 780 logical pixels. Check a margin of 40 logical pixels at the left and at the right. Make the window 1,000 logical pixels wide. Check a margin of 24 logical pixels at the left and at the right. Check that the window buttons work. Make the window 639 logical pixels wide. Check that the screen fills the window below the window buttons. Drag the strip of the window buttons. Check that the window moves.
- A64. (B215) Open the settings and press the close control. Check that the screen is gone. Open it and press Escape. Check that it is gone. Open it and press the dim part. Check that it is gone. Open it, press inside the screen and end the press on the dim part. Check that it stays. Open a list on a page and press Escape. Check that only the list closes. Type a new executable on the providers page and press Escape. Open the page again. Check that the server has the new value. Record another shortcut and close the screen without Save. Open the page again. Check that the old shortcut shows.
- A65. (B216, B217, B218) Open the settings, select the look settings and close the screen. Open it again. Check that the basic preferences show. Check the order of the five pages and the one visible heading. Make the window 767 logical pixels wide. Check a strip of five icons and the search icon. Select the search icon. Check that the search opens over the page.
- A66. (B219) Select the shortcut of the new thread action. Press Shift alone. Check that the recording goes on. Press Escape. Check the old shortcut, the open settings screen and that Save does not show. Select the shortcut again and press another chord. Check that the row shows this chord and that Save shows.
- A67. (B6, B215, B218) Open the settings screen and type a text into its search. Press Escape. Check that the text is gone. Press Escape again. Check that the screen is gone. Open the settings screen again and make the window 767 logical pixels wide. Select the icon of the search and type a text. Select a result. Check that the search is closed. Select the icon again. Check that the search holds no text.
- A68. (B221, B222) Let an agent work and open the work panel with one tab. Open the settings from the sidebar. Type a letter. Check that the composer holds no new text. Press the shortcut of the sidebar. Check that the sidebar behind the screen hides. Press the shortcut of the work panel. Check that the panel does not change. Press the shortcut of a new thread. Check that no draft opens. Press the shortcut that closes a tab. Check that the tab stays. Press the shortcut of the sidebar again. Close the screen with Escape. Check that the run goes on. Check that the settings control has the focus.
- A69. (B17, B220) Send a message in the afternoon. Check that the thread row in the sidebar shows a relative time. Open the settings screen, select the 24 hour format and close the screen. Check that the time of the message has the 24 hour form. Check that its hint has this form too. Open the settings screen, select the 12 hour format and close the screen. Check that the time of the message has the 12 hour form. Check that the thread row still shows a relative time.
- A70. (B185, B212, B215, E28) Give the local agent one argument and one environment variable with the sensitive flag off. Open the providers page. Let the server refuse each save of the form. Change the switch. Check that it shows its stored value. Add an environment variable with a name and a value. Check that its row stays. Check that the list of the variables shows the note with the reason. Change the flag of the first variable. Check that the flag stays changed. Change the argument. Check that its row keeps the new text. Check that the list of the arguments shows a note too. Let the server accept each save again. Change the value of the new variable. Check that the server has this variable. Check that the note at the variables is gone. Check that the note at the arguments still shows. Open another page of the settings and come back. Check that the argument has its stored text. Check that no note shows. Let the server refuse each save again. Type a new executable and close the screen with Escape. Check that an error notice shows over the view. Reject the settings file and end the connection. Open the providers page. Check that it shows only the note on the connection.
- A71. (B47, B48, B62, B63, B71) Open the Environments page with no entry. Check a text that asks for the add environment action. Add an entry with two routes, and end its session on the server. Check that the refused route has a line with the add route action. Remove one route. Check that the question names its class and its address. Pin the local environment on the Access page. Check that the control then offers unpin.
- A72. (B55, B223, B224, B225) Stop the server of an environment entry. Check a summary with the reason, a countdown in seconds and the number of the attempt. Open the details. Check that they first say what helps. Check that they give the cause, the time of the next attempt and the version of the app. Check that no fact shows without a value. Copy the details. Check that the text has the name of the environment and no session token. Select the control for a new attempt. Check that an attempt starts at once.
- A73. (B226, B227, B228, B229) Add an environment with an address that does not answer. Check disabled fields and a busy label while the call runs. Check that the dialog then stays open with the address and the code. Check one error text in it and one notice. Correct the address and try again. Check that the error text goes away. Check that the dialog closes and that a notice names the result. Start a second add and close the dialog while the call runs. Check that the new entry stands in the list and that no notice shows.
- A74. (B8, B230, B231, B232, B234) Connect a second environment. Open the settings. Check that basic preferences, look settings, composer preferences, Environments and Access show no line for the environment. Open the providers page. Check that the line names the local environment and that its menu has no entry for all. Choose the second environment and turn its local agent off. Check that the agent of the local environment stays on. Open the keyboard bindings page. Check that the line names the second environment. Close the settings and open the providers page again. Check that the line names the local environment.
- A75. (B29, B30, B233, B236) Connect a second environment with another binding for the new thread action. Check that a new thread opens with the binding of the local environment, also from a thread of the second one. Open the keyboard bindings page and save a new binding for all environments. Check that both servers hold it. Take `settings-update` away on the second one. Check that the page is read only and says why. Choose the local environment. Check that a save works and that the second server keeps its bindings.
- A76. (B212, B235) Choose the second environment on the providers page and end its connection. Check a note with its name in place of the form. Check that the menu still shows. Choose the local environment. Check that the form shows.
- A77. (B237) Open the form of the local agent while no run is in flight. Check that it shows no note. Start a run in two threads. Check that the note shows and names two runs. Change nothing. Check that the note stays. Save another argument. Check that both runs end as failed and that the note goes away.
- A78. (B19, B239, B240, B241, E29) On Linux, use a session without GNOME and a thread with a message from the afternoon. Select System default. Start the app with `LANG` only, once with each value. Check that the time of the message has the 12 hour form with `en_US.UTF-8`, `en`, `C.UTF-8` and `en_USA`. Check the 24 hour form with `en_GB.UTF-8`, `fr_CA.UTF-8`, `de_DE.UTF-8@euro`, `de` and `wa_BE.UTF-8`. Check one line in the log after the start with `en_USA`. Check that this line does not hold the value. Check that the start with `C.UTF-8` writes no such line. Start the app with none of the three variables. Check the 12 hour form and one line in the log. Set `LANG` to `en_US.UTF-8` and `LC_TIME` to `de_DE.UTF-8`. Start the app and check the 24 hour form. Set `LC_ALL` to `en_US.UTF-8` too. Start the app and check the 12 hour form. Set `LANG` to `de_DE.UTF-8`, `LC_TIME` to `C` and `LC_ALL` to an empty text. Start the app and check the 24 hour form.
- A79. (B238) On Linux, use a GNOME session with `en_US.UTF-8` in `LANG`. Select System default. Set the time format in the settings of GNOME to 24 hours and start the app. Check that a message time from the afternoon has the 24 hour form. Set the time format to 12 hours and `LANG` to `de_DE.UTF-8`. Start the app and check the 12 hour form. Let the read of the setting fail and start the app. Check the 24 hour form. Check that no notice shows.
- A80. (B101, B103, B121, B125, B242, B243) In Network mode, expand the access lists on the local environment and create an invitation. Keep its share panel open. Delay the access updates and let another client use the code. Revoke the invitation. Check `revoked` false, no error line and no notice. Check that the busy label goes away and the control works again. Check that the code and share panel stay. Deliver the updates. Check that the invitation goes away and the new session stays active.
- A81. (B121, B125, B242, B243) Use three clients with separate possession keys. Delay the removal update to the first client. Let the second client revoke the session of the third. Revoke the same session from its row on the first client. Check `revoked` false, no error line and no notice. Check that the row stays with its control ready until the update removes it. Repeat with the update between the press and the reply. Check that the reply does not restore the row.
- A82. (B121, B125, B243, B244, E16, E17, E30) Try both an invitation and an access session. Let the server refuse the revoke. Check that the row stays with its control ready. Check the cause above the expanded lists and in one error notice. Close the notice and try again. Check that the line clears at once. Let the server make the change and send the removal update. Withhold the reply. Check that the row goes away. After 8 seconds, check the error line, one error notice, no automatic retry and no return of the row. Repeat with the update after the time limit. Check that the control works again until the row goes away.
- A83. (B124, B242, B245) Close Settings while each revoke runs. For both an invitation and an access session, try each value of `revoked`. Check that no notice shows. For the revoke of other access sessions, check the success notice with the count. To check zero, let the last other session end between the press and the call at the server. Check that Settings stays closed. Open the Access page and check the rows against the access stream.
- A84. (B244, B245, E16, E17, E18, E30) Close Settings while each revoke runs. Try a refusal and a lost reply for each action. Check one error notice over the current view and no return to Settings. Open the Access page and expand the lists. Check that no busy label or error line from the old call shows. Repeat with the page open again before the refusal. Check that only the error notice shows.

## Open questions

- Q1. Which interface languages Slice 1 ships beyond English? Owner lane: build, area 15. Blocking requirements: B14 and B15. Current default: System default and English. Status: answered.
- Q2. Should the theme library appear on the look settings page in Slice 1? Owner lane: spec, area 15 later part. Blocking requirements: B9 and B11. Current default: no theme library in Slice 1. Status: answered. Answer: no. The theme library waits.
- Q3. Does Slice 1 include condition editing for shortcut overrides? Owner lane: spec, area 15 later part and area 08. Blocking requirements: B33 and B37. Current default: no condition editor in Slice 1. Status: answered. Answer: no. The condition editor waits.
- Q4. Should the providers page list configured providers in Slice 1? Owner lane: spec, area 06. Blocking requirements: B7 and B8. Current default: entry only in Slice 1. Status: answered. Answer: no. The page shows the form of B206 for the one local agent.
- Q5. What does the person see when a revoke changes nothing or ends after the person leaves Settings? The spec lane answered this question for Slice 2 in B242 to B245, E16 to E18 and E30. The reply and the access update can arrive in either order.
