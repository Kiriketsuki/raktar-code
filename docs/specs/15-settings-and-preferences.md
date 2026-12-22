# 15 Settings and preferences

## Purpose

The settings area owns the settings screen, basic preferences, look settings, shortcut overrides and the provider onboarding entry. A person changes settings there. The area defines which settings live on a device and which live on a server. It also defines what a failed save shows.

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

Waiting for later parts of this area:

- Project and shared scopes wait for a later part of this area.
- Inheritance and the conflict display for scoped values wait with those scopes.
- All other settings pages wait for a later part of this area.
- Project and worktree page content belongs to `07-projects-workspaces.md` and `19-git-and-checkpoints.md`.
- File, terminal, preview, source control, pull request, tool and secret page content belongs to areas 16 to 22.
- Environments, access and sharing wait for a later part of this area. Their content belongs to `18-environments-and-access.md`.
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

## Actors

- Person. User at the desktop app who opens settings and changes values.
- Desktop app. Client that shows the settings screen, device preferences and look settings.
- Desktop shell. Native layer that applies the resolved appearance to window chrome and keeps device preferences.
- Client. Program that reads and changes server settings over the wire protocol.
- Server. Environment process that stores keyboard bindings and shares them with clients.
- Provider. Outside agent runtime that provider onboarding configures.

## Terms

Use the terms in `00-overview.md`. This spec also uses these terms.

- Device preference. A setting kept on one client device and applied to that device.
- Server setting. A setting kept on one environment server and shared by its clients.
- Appearance mode. The choice among System, Light and Dark.
- Primary modifier. Command on macOS and Control on other operating systems.
- Send shortcut. The setting that chooses which key combination sends a prompt.
- Keyboard binding. A key chord assigned to one named action.
- Shortcut override. A saved keyboard binding that replaces a default binding.
- Provider onboarding entry. The control on the providers page that starts provider onboarding.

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

## Messages and protocols

- Server settings read: no call from a client to the server exists for this. The client gets the server settings and the keyboard bindings on the environment profile stream of `02-wire-protocol.md`. They arrive first in the snapshot and then on each change. So this message has no operation name. Field names belong to Raktar Code.
- Device preference read and save: the desktop app reads and stores device preferences through the device layer of area 14. No server message exists.
- Keyboard binding save: a client sends the new binding and the optional binding it replaces. Each names its action, chord and optional condition. Area 02 owns the call encoding. Field names belong to Raktar Code.
- Server settings save: a client sends the settings that change to the server and gets the saved settings in reply. The operation name is `server-settings-save`. It is one common message for server settings. Every setting it omits keeps its saved value. The server checks the scope `settings-update`. A value that a rule refuses gets an error reply with tag `invalid-request` and changes nothing. It carries the display name in Slice 1. Slice 2 adds no server setting. Keyboard bindings keep their own messages. Local agent settings keep the message of `06-provider-onboarding.md`. Area 02 owns the call encoding. The transport is a build choice. Field names belong to Raktar Code.
- Keyboard binding reset: a client sends the default binding and the binding to replace. Each names its action, chord and optional condition.
- Keyboard binding update: after a save or reset, every client of the environment shows the effective bindings. The update arrives on the environment profile stream of `02-wire-protocol.md`.
- Provider onboarding entry action: the settings screen opens the provider onboarding flow of area 06. This area owns no fields.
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

## Open questions

- Q1. Which interface languages Slice 1 ships beyond English? Owner lane: build, area 15. Blocking requirements: B14 and B15. Current default: System default and English. Status: open.
- Q2. Should the theme library appear on the look settings page in Slice 1? Owner lane: spec, area 15 later part. Blocking requirements: B9 and B11. Current default: no theme library in Slice 1. Status: open.
- Q3. Does Slice 1 include condition editing for shortcut overrides? Owner lane: spec, area 15 later part and area 08. Blocking requirements: B33 and B37. Current default: no condition editor in Slice 1. Status: open.
- Q4. Should the providers page list configured providers in Slice 1? Owner lane: spec, area 06. Blocking requirements: B7 and B8. Current default: entry only in Slice 1. Status: open.
