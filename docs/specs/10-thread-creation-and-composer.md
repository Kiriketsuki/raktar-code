# 10 Thread creation and composer

## Purpose

This area owns the local draft, the provider and model chooser and the basic permission mode control. It also owns plain text entry, send, stop, queue while a run is active and first send. In Slice 2 it also owns the draft project picker and the environment of the draft or thread.

## Scope and out of scope

In scope for Slice 1:

- Draft route, local draft lifecycle, draft title and draft project heading.
- Provider and model chooser for one configured provider.
- Permission mode control and its Slice 1 default.
- Plain text entry, send, stop, queue while a run is active and first send.
- The place of the composer in a draft and in a thread.
- The order of the parts of the composer, and the notice for an agent that is not ready.

In scope for Slice 2:

- The draft project picker over the projects of every switched-on environment, with the environment mark of `09-sidebar-and-threads.md`.
- A draft move to another project in any switched-on environment.
- Provider and model chooser for the environment of the draft.
- The environment mark in the composer for a draft or thread on another machine.
- Send, stop, queue and steer for the environment of the draft or thread.
- Draft and thread rules when the environment is away, switched off or removed.
- First send repeat after a lost connection.

Waiting after Slice 1:

- Attachments, files and images: later parts of this area and `16-work-panel-and-files.md`.
- Context chips, mention menu, slash menu, rich text, parked prompt and multi model send: later parts of this area. Rich text setting: `15-settings-and-preferences.md`. Parked prompt storage: `14-interface-state-and-sync.md`.
- Work style control and plan mode UI: a later part of this area, `05-provider-engine.md` and `11-conversation-timeline.md`.
- Steer actions and alternate send modifiers: a later part of this area and `04-orchestration-core.md`.
- More composer banners: later parts of this area and areas 05, 06, 12, 13, 21 and 24. The connection banner belongs to `14-interface-state-and-sync.md`.
- Model change in an existing thread: `13-thread-operations-and-status.md` and `05-provider-engine.md`.
- Default permission mode setting, default model setting and project overrides: a later part of `15-settings-and-preferences.md`.
- Draft workspace and branch pickers, and the reset of their choices on a draft move: `07-projects-workspaces.md` and `19-git-and-checkpoints.md`.
- Permission mode limits per provider or folder, and the policy cap: `05-provider-engine.md` and `25-observability-and-policy.md`.
- Provider and model chooser extras such as search, favorites and the options of a model: later parts of this area, `06-provider-onboarding.md` and `15-settings-and-preferences.md`.
- The folded composer of a thread in a window less than 640 logical pixels wide: a later part of this area. In the baseline it shows one row while it has no focus and no text of several lines.
- The control that continues a thread after an interruption or a failure: a later part of this area and `04-orchestration-core.md`. In Slice 1 a new message does this.
- Project groups in the picker and the environment choice for one project that several environments hold: later parts of this area and `18-environments-and-access.md`.
- The automatic choice of an environment by load: a later part of this area and `18-environments-and-access.md`.
- A draft with no project and thread groups in a draft: later parts of this area, `07-projects-workspaces.md` and `09-sidebar-and-threads.md`.
- Project pin control and pin shortcut in the picker: `07-projects-workspaces.md` and `09-sidebar-and-threads.md`.
- The setting that keeps the composer strip in active threads: a later part of `15-settings-and-preferences.md`.
- The setting that shows the move of the composer as a motion: a later part of `15-settings-and-preferences.md`.
- The choice among several enabled providers: a later part of this area and `06-provider-onboarding.md`.
- The setting for the project order, with its order by creation time and its manual order: later parts of `15-settings-and-preferences.md` and `09-sidebar-and-threads.md`. This slice has the default order of B40.

Outside this area:

- Server commands and run rules for create, send, queue, steer and stop: `04-orchestration-core.md`.
- Model list, default model entry, provider record and onboarding: `06-provider-onboarding.md`.
- Draft storage, saved draft record and promotion target: `14-interface-state-and-sync.md`.
- Rows of unsent drafts and the discard of a draft: `09-sidebar-and-threads.md` B66 to B72.
- Send shortcut setting and providers settings page: `15-settings-and-preferences.md`.
- Stop control, pending stop state, unanswered stop, Emergency stop, queue edit and remove: `13-thread-operations-and-status.md`.
- Approval cards, request rows and answers: `12-requests-and-approvals.md`.
- Sidebar rows, thread header and timeline: `09-sidebar-and-threads.md` and `11-conversation-timeline.md`.
- Wire encoding, scopes and error tags: `02-wire-protocol.md`.
- Window title, route history and shortcuts: `08-desktop-shell-and-frame.md`.
- Projects, workspace roots and worktrees: `07-projects-workspaces.md`.
- Place, time and close of a notice: `08-desktop-shell-and-frame.md` B49 and B50.

## Actors

- Person. Desktop app user who writes drafts, chooses a model and sends or stops messages.
- Desktop app. Client that draws the draft route, composer, chooser and controls.
- Server. Process of one environment that owns threads, runs and replies through area 04.
- Configured provider. One configured ACP agent whose provider record the chooser reads for the environment of the draft.
- The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md) and of `04-orchestration-core.md`, `06-provider-onboarding.md`, `08-desktop-shell-and-frame.md`, `09-sidebar-and-threads.md`, `14-interface-state-and-sync.md` and `15-settings-and-preferences.md`.
It adds these local terms.

- Provider and model chooser. Composer control that shows the configured provider and selects a model from its provider record.
- Permission mode control. Composer control that selects the permission mode for a draft or thread.
- Draft project picker. Draft heading control that lists the projects of switched-on environments.
- Empty draft. A draft with no nonblank text. A chosen model or permission mode does not make it nonempty.

## Behaviour

### Draft

- B1. A new thread starts as a local draft. The draft names one project and has no server thread until first send. B33 names the environment of a draft in Slice 2.
- B2. The draft route names one draft id and shows the sidebar and the draft content.
- B3. The top bar shows a new thread label as the draft title. The draft heading names the draft project. B34 makes the project name the control that opens the draft project picker in Slice 2.
- B4. A draft keeps its draft id, environment, project, created time, text, configured provider, model, permission mode and promotion target. Area 14 stores these fields.
- B5. A saved draft returns after a restart of the app on the same device.

### Provider and model chooser

- B6. The provider and model chooser shows the configured provider name, its status and the model names from the provider record. B56 takes the provider records of the environment of the draft in Slice 2.
- B7. Each model entry shows its name. The app picks the model with the default flag first and the first model otherwise.
- B8. Choosing a model stores the draft model choice. The first send uses that model.
- B9. A started thread keeps its provider and model. Slice 1 changes no model in an existing thread. B80 says what the chooser shows in a started thread.
- B10. When no enabled provider is available, the composer shows a provider settings control and disables send. The control opens the providers page with the form of `15-settings-and-preferences.md` B206. The baseline disables this control when it has no provider that a person can set up there. The local agent always has its form there, so its control is never disabled. This is a rule of Raktar Code, not baseline behaviour. B58 gives the rule for the environment of the draft in Slice 2.
- B11. A provider record update changes the model list in the chooser.

### Permission mode

- B12. The permission modes in order of increasing freedom are Ask first, Accept edits, Routine actions and Unrestricted. The permission mode control offers the modes that the chosen provider supports, in this order. `05-provider-engine.md` B196 names the ones of the local agent. A draft or a thread can have a mode that its provider does not support. The control then shows Ask first, because the agent runs so.
- B13. In Slice 1, the app starts each draft in the Unrestricted permission mode.
- B14. Ask first asks before commands, file changes and fetches. Accept edits allows workspace file changes and asks before other actions. Under Routine actions, a provider that supports this mode approves routine actions, and a thread of another provider runs as Ask first. Unrestricted allows commands and edits without prompts unless an ask rule or provider check asks.
- B15. A change in a draft stores the draft permission mode. In a started thread, the app keeps the change in the composer. Directly before the next message it sends the command of `04-orchestration-core.md` B125. When this command fails, the app sends no message and keeps the text. This is baseline behaviour.

### Plain text entry and send

- B16. The composer accepts plain text in Slice 1. It adds no formatting, attachments, images or context references.
- B17. Text is nonblank when it holds a non-whitespace character. A send with no nonblank text does nothing.
- B18. The send shortcut in the composer starts a send when text is nonblank. Area 08 owns shortcut and line break keys. Area 15 owns the send shortcut setting.
- B19. With no in-flight run, send sends one message with automatic choice through area 04.
- B20. Send needs an enabled provider and a ready local connection. A draft send also needs an available project. B60 gives the connection rule for the environment of the draft or thread in Slice 2.
- B21. The app clears the composer text after a send starts. `14-interface-state-and-sync.md` B167 says how long the app keeps a copy of this text.
- B22. While a thread has an in-flight run, send uses the steer choice through area 04. Area 04 B16 and B22 own the steer and queue fallback rules. While an approval request waits, `12-requests-and-approvals.md` B24 to B28 say what the send does first.
- B23. Queued messages show in a list with the queued count. The list stands at the end of the timeline, after the last row and after the line of `13-thread-operations-and-status.md` B46. It scrolls with the timeline. `04-orchestration-core.md` B117 says when a queued message gets a row of its own. Area 13 owns edit and remove of a queued message. The place of the list is baseline behaviour. The form and the fold of the list are a build choice.
- B24. Text over 120,000 characters shows a notice with the excess count and sends nothing. The app trims outer white space first and then counts UTF-16 code units. The excess count uses the same unit. The baseline counts the larger of two lengths. They are the trimmed text, and the trimmed text with each citation written out in full. Citations wait for `11-conversation-timeline.md`.
- B25. When a send fails before server acceptance, an empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action. This notice stays until the person closes it.

### Stop

- B26. While a thread has an in-flight run and the composer has no nonblank text, the composer shows Stop.
- B27. Stop sends the Stop thread command of area 04 and shows the pending stop state of area 13. Area 13 owns the pending state, repeat activation guard, ten second limit and Emergency stop.

### First send promotion

- B28. The first send uses the Create thread command of area 04 with a first message. The command carries the draft project, configured provider, model, permission mode, Normal work style and first message.
- B29. The thread title comes from the first message text. The app collapses white space and cuts longer text to up to 50 characters and three dots. The app trims outer white space first. It writes the title in the composed Unicode form NFC. This limit counts Unicode code points, not UTF-16 code units. E15 uses the same count. The cut never splits an extended grapheme cluster of Unicode Standard Annex 29. White space at the end of the cut text goes away before the dots. Docs: https://www.unicode.org/reports/tr29/.
- B30. The app moves to the new thread route. The composer keeps the focus and the text that the person typed after the send. The thread route replaces history under `08-desktop-shell-and-frame.md` B37.
- B31. First send moves the draft to Promoting. The app removes the saved record when the thread shows the message or a run.
- B32. On a first send failure before server ownership, the draft returns to Saved with its choices. An empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action. This notice stays until the person closes it.

### Slice 1 clarification: Agent and model that cannot run

- B84. An agent that the person turned on counts as available under B10 and B20 while its status is not error. So with no program, or with a program that fails its check, the chooser and Send stay active. The notice of B81 names the problem, and a run then fails at its start. An agent with the status error, such as one with a wrong path, counts as available in two cases only. One is a started thread, and one is a draft whose model comes from a choice under B88. In each other draft B10 holds. This is baseline behaviour.
- B85. The chosen model of a draft can leave the model list. The draft keeps the choice, and the chooser shows this model as unavailable. The first send uses it, and `05-provider-engine.md` E20 says how the turn fails. A choice of the default model entry takes a model by B7 instead. This is baseline behaviour.

### Slice 1 clarification: Send without a reply

- B86. B62 and E19 hold in Slice 1 for the local connection too. The Create thread call has no time limit of its own. So the draft stays in Promoting while the app waits for the reply. During this time the draft stays on the screen with the early row of `11-conversation-timeline.md` B8, and no notice shows. This is baseline behaviour.
- B87. A try of Send message can reach the limit of `14-interface-state-and-sync.md` B144. The send then counts as failed. The early row of `11-conversation-timeline.md` B8 goes away. B25 holds for the text, also when the server took the message without a reply. A notice says that the server did not confirm the message. A new press of Send makes a new message with a new id. When the server took the first message, the timeline shows it when it arrives. The text that came back into the composer stays there too. This is baseline behaviour.

### Slice 1 clarification: Model of a new draft

- B88. The new thread action gives its draft the agent and the model that the open thread or draft shows. With no such view open, the draft gets the choice that the person made last in a composer. With no choice yet, B7 holds. The app keeps the last choice after a restart. This is one choice for the whole device, and B51 holds when the environment of the draft does not have it. The same order holds for an empty draft that the action opens again, so an earlier choice in this draft does not count. An empty draft that is on the screen already keeps the model that the person chose in it. The home route of `08-desktop-shell-and-frame.md` B41 gives its draft the last choice. This is baseline behaviour. In the baseline a setting for a default model comes first, and it waits.

### Slice 1 clarification: Place of the composer

- B70. A draft shows its composer in the middle of the area below the top bar. The upper edge of the composer sits 80 logical pixels above the middle of that area. The draft heading sits directly above the composer. This is baseline behaviour.
- B71. In a window with a height of 544 logical pixels or less, the composer of a draft sits lower. Its upper edge sits 192 logical pixels above the lower edge of the area. The draft heading stays directly above it. This is baseline behaviour.
- B72. The text field of the composer shows at least two lines. It grows with its text up to a height of 208 logical pixels, and longer text scrolls inside it. In a draft the composer grows down. When it has no more room below, it moves up, so that its lower edge stays in the area. In a thread the composer grows up. This is baseline behaviour.
- B73. At the first send the composer moves to the bottom of the area, before the app changes the route under B30. The draft heading goes away at the same time. The composer moves at once, with no motion. This is baseline behaviour. The baseline has a setting that shows the move as a motion, and it is off by default. That setting waits for `15-settings-and-preferences.md`.
- B74. When the first send fails under B32, the composer goes back to its place in the draft. The draft heading shows again. This is baseline behaviour.
- B75. A thread shows its composer at the bottom of the area. This also holds for a thread with no rows. This is baseline behaviour. `11-conversation-timeline.md` B46 gives the width of the composer, also for a draft.

### Slice 1 clarification: Focus and connection banner

- B76. The text field of the composer gets the keyboard focus when a draft or a thread opens. An open rename field of the sidebar and the control of the draft project picker keep their focus. This is baseline behaviour.
- B77. The connection banner of `14-interface-state-and-sync.md` B9 shows directly above the composer in a thread. In a draft it shows directly below the composer, and the composer keeps its place. In a low window of B71 the banner counts as a part of the composer for B72. This is baseline behaviour.

### Slice 1 clarification: Typed text and focus of the composer

- B89. A person can type while no text field and no control has the keyboard focus, for example after a press on the timeline. The typed sign then goes to the end of the text in the composer, and the composer gets the focus. A paste does the same. A key with the primary modifier, Control or Alt held does not go there, except the shortcut of the paste. Nothing goes there while a dialog, a menu, a list or the settings screen is open. This is baseline behaviour.
- B90. When the window becomes the active one again, the composer of the open thread or draft gets the keyboard focus. This does not hold while a text is selected. It does not hold either while another text field, a dialog, a menu, a list or the settings screen has the focus. A row of the sidebar that got the focus from a key keeps it too. This is baseline behaviour.
- B91. When the provider and model chooser or the list of the permission modes closes, the composer gets the keyboard focus. This holds with a choice and without one. This is baseline behaviour. In the baseline, the chooser stays open after a choice in it, because it also shows the options of the model. These options wait, so the moment when the chooser closes is a build choice.

### Slice 1 clarification: Parts of the composer and notice of the agent

- B78. The composer has the text field at its top. One row stands below the text field. The provider and model chooser sits at the right side of this row. Send or Stop is at the right end, after the chooser. This is baseline behaviour. The form of the chooser is a build choice.
- B79. The permission mode control always shows in the chooser. In a draft it also shows below the composer at the right end, with the name of the mode. In a thread it also shows beside the chooser while the mode is not the default of B13. This is baseline behaviour. The form of the control, also in a narrow composer, is a build choice.
- B80. The chooser of a started thread opens too. It shows the model of the thread and the permission mode control. Each other model shows as disabled, with the reason. This is a rule of Raktar Code, not baseline behaviour. In the baseline the person can pick another model of the same agent there. That change waits, as B9 says.
- B81. A notice stands under the top bar of a draft or thread while its agent has the status warning or error. The notice names the agent and gives its message. A first check has the status warning, so the notice shows then too. An agent with the status ready or disabled gets no such notice. In the baseline, an agent that needs a sign-in gets another form of this notice, which waits with the sign-in flows. This is baseline behaviour.
- B82. The notice of B81 has a control for a new check, which follows `15-settings-and-preferences.md` B211, except that it shows no time since the last check. Another control closes the notice. A closed notice stays away until the app quits. It shows again sooner when the status, the sign-in status or the message of the agent changes. This is baseline behaviour, except the rule of `15-settings-and-preferences.md` B211 for the scope `state-operate`.
- B83. The notice of B81 also has a control that opens the providers page with the form of `15-settings-and-preferences.md` B206. The baseline shows this control only for an agent with an install or sign-in flow. The local agent always has its form there, so this control always shows. This is a rule of Raktar Code, not baseline behaviour.

### Slice 2: Draft project picker

- B33. A new draft belongs to one switched-on environment. Its project is a project of that environment.
- B34. The draft heading names the project of the draft. The project name is the control that opens the draft project picker.
- B35. The draft project picker lists one entry for each project of every switched-on environment. An environment entry that the person switched off adds no entry.
- B36. Each switched-on environment offers the projects of its held catalog view while its connection is away.
- B37. Each project of each environment has an entry of its own. The picker merges no projects that share a repository or a folder path.
- B38. Each entry shows the project icon and the project display name.
- B39. An entry for a project on another environment shows the environment mark of `09-sidebar-and-threads.md` with the environment name. It shows the mark and name when the picker lists projects of more than one environment. An entry for the local environment shows no environment mark. The baseline shows only an icon with the name as its hint. The form is a build choice of Raktar Code.
- B40. The entry for the project of the draft comes first. The other entries sort by time, with the newest first. The time of an entry is the newest time among its threads. A thread counts with the time of the newest message that a person wrote in it. A thread with no such message counts with its creation time. An entry with no thread counts with the update time of its project. Equal times sort by project title, then by environment id and project workspace root.
- B41. The picker has a search field that filters entries by project display name. The search trims outer white space and ignores letter case and accent composition.
- B42. While the search field has nonblank text, the picker hides the add-project entry.
- B43. When no entry matches the search, the picker shows an empty note.
- B44. The entry for the project of the draft starts highlighted when the picker opens. Up and Down move the highlight.
- B45. Enter selects the highlighted entry. Escape closes the picker and clears the search text.
- B46. Selecting an entry closes the picker and clears the search text. Selecting the current entry changes nothing.
- B47. The picker ends with an add-project entry. The entry opens the add step of `07-projects-workspaces.md`, and B56 there says how the person chooses the environment. The environment of the open draft does not count for this choice. This is baseline behaviour.
- B48. When no switched-on environment has a project, the draft heading shows an add-project control instead of the picker. The control opens the add step of `07-projects-workspaces.md`.

### Slice 2: Move a draft to another project

- B49. Selecting another project moves the draft to the selected project when the draft has nonblank text and its first send is not in progress. The draft keeps its id, route, text and permission mode. It takes the selected project and its environment.
- B50. A draft whose provider or model the person chose keeps that choice when it moves. Otherwise the draft takes the provider and model choice of a new draft in the selected project.
- B51. The environment of the selected project can lack the configured provider of the draft. Then the chooser takes the enabled provider of that environment and a model by B7. When the provider is there and lacks only the chosen model, the draft keeps its model choice. The chooser then shows that model as unavailable. A choice of the default model entry of `06-provider-onboarding.md` B28 is the exception and takes a model by B7. The first send uses the choice that the chooser shows.
- B52. When the draft has no nonblank text, selecting another project opens the draft of that project. The app reuses an empty draft of that project or creates one. The current draft stays.
- B53. When a draft replaces the draft of the selected project, the app removes the old empty draft. An old draft with text stays saved.
- B54. When the first send is in progress, selecting another project opens a draft of that project. The sending draft keeps its Promoting state and its link to its new thread.
- B55. The permission modes of B12 to B15 apply the same in every environment. A draft with no chosen permission mode uses the default mode of B13 in every environment.

### Slice 2: Environment of the draft and chooser

- B56. The provider and model chooser reads the provider records of the environment of the draft. When a draft moves to another environment, the chooser reads the provider records of that environment. A provider record update from another environment changes no choice of the draft.
- B57. While the provider records of the environment of the draft load, the chooser shows a disabled control with no provider and no model.
- B58. When the environment of the draft has no enabled provider, B10 and E4 apply to that environment. The control opens the providers page of `15-settings-and-preferences.md` for the environment of the draft.

### Slice 2: Send and connection

- B59. The Create thread command goes to the environment of the draft. The Send message command goes to the environment of the thread.
- B60. Send needs the connection of the environment of the draft or thread in the Connected state. A draft send also needs an available project and an enabled provider of that environment.
- B61. Send needs the `state-operate` scope on the session of the environment of the draft or thread. Without it the app disables send and sends no command. The text field, the chooser of the model and the permission mode control stay usable. This is baseline behaviour.
- B62. When the connection of the environment breaks before the reply to Create thread, the app repeats the same command id after reconnect. This follows the retry rule of area 14 B144. It repeats at most two more times. The draft stays in Promoting while the reply waits. The 60 second limit of B144 applies to Send message only in the baseline. Area 02 B11 returns the stored reply for the repeated command id and creates no second thread.
- B63. B22 and B26 to B27 apply unchanged to a thread of another environment. Their commands go to the environment of the thread.

### Slice 2: Draft heading, top bar and environment changes

- B64. The draft heading and the top bar show no environment mark and no environment name. The composer shows the environment mark under B65.
- B65. When the draft has an available project in a switched-on environment on another machine, the composer shows the environment mark of `09-sidebar-and-threads.md`. For the local environment and for a switched-off environment the composer shows no mark.
- B66. A started thread shows no environment mark at the composer. The baseline has a setting that shows it there. That setting waits for `15-settings-and-preferences.md`.
- B67. The project of the draft is unavailable when it is gone from the catalog of its environment. The draft heading shows the project picker or the add-project control. The top bar shows only the draft title.
- B68. Removing the environment of a draft removes the draft under `14-interface-state-and-sync.md` B118. An open draft route returns to the home route and replaces history.
- B69. Switching off the environment of a draft keeps the draft on screen with its text and choices. The composer shows the banner of area 14 B127 to B130 and blocks send under B132.

## States and transitions

Draft states from area 14:

- Saved. The saved draft record exists on the device.
- Promoting. The first send links the draft to a new thread.
- Removed. No saved draft record exists.

Allowed transitions:

- New to Saved on new thread action.
- Saved to Promoting on first send.
- Promoting to Removed when the server thread shows the message or a run.
- Promoting to Saved when first send fails before server ownership.
- Saved to Removed on draft discard or clear.

Composer action states:

- Disabled. No nonblank text and no in-flight run, or a send blocker holds.
- Send. Nonblank text with no in-flight run.
- Steer. Nonblank text with an in-flight run.
- Stop. No nonblank text with an in-flight run.

Allowed transitions:

- Disabled to Send when nonblank text appears with no in-flight run.
- Send to Stop when a send starts a run and clears the text.
- Send to Disabled when the text becomes blank or a send blocker appears.
- Stop to Steer when nonblank text appears during the run.
- Steer to Stop when the text becomes blank during the run.
- Stop to Disabled when the run ends with blank text.
- Stop or Steer to Send when the run ends with nonblank text.
- Send and Steer to Disabled when no enabled provider or ready local connection is present. Stop stays while a run is in flight. In Slice 2 the connection of the environment of the draft or thread replaces the ready local connection.

## Data

This area adds no stored record. It changes these fields of the Saved draft record of `14-interface-state-and-sync.md`:

- Project id. Text, required. Visible as the draft project.
- Text. Plain text, required. Visible in the composer.
- Configured provider. Text, optional. Visible in the provider and model chooser.
- Model. Text, optional. Visible in the provider and model chooser.
- Permission mode. Value, optional. Visible in the permission mode control.
- Promotion target. Environment and thread id, optional. Not shown. Set after first send.

The chooser reads model entry Id, Name and Default flag from area 06. The send commands use the fields of area 04 B2 and B7.

### Slice 2: Environment of the draft

In Slice 2 the Environment id field of the Saved draft record names the environment of the draft. The provider and model choices come from the provider records of that environment.

## Messages and protocols

This area adds no server message and no wire field. The desktop app uses these commands of other areas. Raktar Code names their fields.

- Create thread command. Client to server on first send. Content: fields of area 04 B2, with the draft project, title, configured provider, model, permission mode, Normal work style and first message. Reply: thread id, thread projection, repeat flag and commit cursor.
- Send message command. Client to server on send in a thread. Content: fields of area 04 B7. The app sends automatic choice with no in-flight run and steer choice with an in-flight run. Reply: commit cursor.
- Stop thread command. Client to server on Stop. Content: thread id. Reply: commit cursor.
- Saved draft read and write. App to client storage. Content: one Saved draft record. Reply: stored value or nothing. Fields belong to area 14.
- Provider record read and update. Client to server and server to client under area 06. Content: provider records with model lists.
- No outside protocol runs in this area. The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/.

### Slice 2: Commands and provider records

- The Create thread command and the Send message command go to the environment of the draft or thread. Area 04 owns content and reply. Area 02 owns encoding, scope and repeat safety.
- A lost reply to Create thread repeats the same command id under B62.
- Provider record read and provider record update of the environment of the draft follow area 06. The update arrives on the environment profile stream of `02-wire-protocol.md`.
- The app and the server are both ours. The transport of these commands is a build choice of Raktar Code.

## Errors and edge cases

- E1. Text is empty or only white space with no in-flight run. Send is disabled and text stays in the composer.
- E2. The person presses the send shortcut with no nonblank text. The composer sends nothing and keeps the text.
- E3. Text is over 120,000 characters in the count of B24. The composer shows the excess count and sends nothing. The text stays in the composer.
- E4. No enabled provider is available. Send is disabled and the provider settings control shows. The control opens the providers page under B10. The app creates no thread or message.
- E5. The draft project is missing or unavailable. Send shows a notice and sends nothing. The draft stays.
- E6. A draft route names an unknown draft id. The app returns to the home route and replaces history.
- E7. The first send fails before server ownership. The draft returns to Saved with its choices. An empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action.
- E8. A send in a thread fails before the server accepts it. An empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action.
- E9. The local connection is not ready. The composer shows the connection banner of area 14 and blocks send. The draft text stays. E16 and area 14 B127 to B132 give the rule for the environment of the draft or thread in Slice 2.
- E10. The model list has no default flag. The app uses the first model entry.
- E11. The agent lists no model. The provider record holds one default model entry. The chooser shows that entry.
- E12. Stop gets no confirmation within ten seconds. Area 13 shows the unanswered stop notice and Emergency stop. The composer makes Stop usable again.
- E13. A Stop command arrives with no in-flight run. Area 13 E6 handles it and no run status changes.
- E14. The person changes the permission mode during an in-flight run. The active run keeps its mode and the next send uses the new mode.
- E15. The first message text is longer than 50 characters. The thread title holds up to 50 characters and three dots.
- E16. The environment of the draft or thread is not Connected. Area 14 B132 blocks the send and shows its notice. The draft text stays.
- E17. The session of the environment lacks `state-operate`. Send is disabled and sends no command. A send already preparing fails with an error that the session lacks permission to change threads.
- E18. The selected project has no enabled provider in its environment. B10 and E4 apply for that environment and send stays disabled.
- E19. The connection breaks before the reply to the first send and every repeat fails. B32 and E7 apply and the draft returns to Saved.
- E20. The person selects another project while the draft has no nonblank text. The current draft stays and the app opens a draft of the selected project.
- E21. The person removes the environment of a draft. The draft goes under area 14 B118. An open draft route applies E6.
- E22. The person switches off the environment of a draft. It is no longer a switched-on environment. The draft stays on screen. The project entries of that environment leave the picker and the composer shows the banner of area 14 B127 to B130.
- E23. The person selects another project while the first send is in progress. The app opens a draft of that project and the sending draft stays Promoting.
- E24. The project of the draft is gone from the catalog of its environment. The draft heading shows the project picker or the add-project control. The top bar shows only the draft title.
- E25. The search field matches no project. The picker shows an empty note and hides the add-project entry.
- E26. The person selects the entry of the current project. The picker closes and changes nothing.
- E27. No switched-on environment has a project. The draft heading shows the add-project control instead of the picker.

## Acceptance criteria

- A1. (B1, B2, B3, B4, B5, E6) Open a new draft, start the app again and open an unknown draft id. Check project, draft title, draft heading, saved fields, restored draft and home return.
- A2. (B8, B28, B29, B30, B31, B32, E7, E15) Send a first message with long text and make the next send fail. Test a title of 50 emoji and of 51 emoji of two code units each. Test a title with an emoji made of several code points at the cut and white space at the cut. Check create command fields, title cut, route move, kept composer, Promoting state, draft removal and Saved state.
- A3. (B6, B7, B8, B9, B11, E10, E11) Open the chooser with models, no default flag and one default entry. Choose a model and send. Check provider name and status, model names, default pick, stored choice, sent model, fixed model and live list update.
- A4. (B10, E4) Turn the local agent off. Check that send is disabled. Check that the provider settings control shows. Select it. Check that the providers page opens with the form of the local agent.
- A5. (B12, B13, B14, B15, E14) Open the permission mode control in a draft with the local agent. Check that it offers Ask first, Accept edits and Unrestricted in this order. Check that the draft starts in the Unrestricted mode. Check the approval effects of each of the three. Change the mode in a draft, in a thread and during a run. Check the stored choice, the next send and the active run. Give a thread the mode Routine actions with the command of `04-orchestration-core.md` B125. Check that the control shows Ask first.
- A6. (B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, E1, E2, E3, E5, E8, E9) Type plain text and use the send shortcut. Try blank text, over-limit text, missing project, no connection and failed sends with empty and filled composer. Test a text over the limit only because of outer white space. Send while idle and while a run is active. Check plain text, automatic and steer choice, cleared composer, queue rows, copy notice, restored text and blocks.
- A7. (B26, B27, E12, E13) Use Stop with empty and with filled composer during a run. Check the composer Stop, Stop command, pending state, repeat guard, ten second notice and Stop with no run.
- A8. (B31, B32, E7) Wait for the thread to show the message or a run. Check draft removal. Force a first send failure and check Saved.
- A9. (B33, B34, B35, B36, B37, B38, B39) Open a draft picker with three switched-on environments, two entries and the local one. Add an away entry and a switched-off entry. Check entries, icon, name, mark, hint and no merging.
- A10. (B40, B41, B42, B43, B44, B45, B46, E25, E26) Test order with person messages, agent-only messages, no-message threads, no threads and equal times. Check search, letters, accents, keys, selection, the current entry, empty note and hidden add entry.
- A11. (B47, B48, E20, E27) Test the add-project entry, no switched-on environment, a no-text draft move and no picker. Check the add flow and kept draft.
- A12. (B49, B50, B51, B52, B53, B54, E23) Move drafts with and without text and with an existing draft. Try a missing provider, a provider that lacks only the chosen model and a choice of the default model entry. Try first send in progress too. Check the shown choice, the first send choice and the kept drafts.
- A13. (B55, B56, B57, B58, E18) Check permission mode default, provider records by environment, loading state, no provider and settings page.
- A14. (B59, B60, B61, B62, B63, E16, E17, E19) Check send destination, connection states, scope, lost reply repeat, failure and stop, queue and steer. Check the away notice, disabled send and thread error.
- A15. (B64, B67, B68, B69, E21, E22, E24) Check heading, top bar, unavailable project, environment removal and switch off. Check the home return, banner and blocked send.
- A16. (B65, B66) Open a draft and a started thread on another machine and the local environment. Check the composer mark for the draft and no mark for the started thread. Switch off the environment of the draft. Check that the mark goes.
- A17. (B70, B71, B72, B73, B74, B75) Open a draft in a window with a height of 545 logical pixels. Check that the upper edge of the composer sits 80 logical pixels above the middle of the area below the top bar. Check that the draft heading sits directly above the composer. Check that the empty text field has room for two lines. Make the window 544 logical pixels high. Check that the upper edge of the composer sits 192 logical pixels above the lower edge of the area. Type lines until the composer has no more room below. Check that its lower edge stays in the area. Type 20 more lines. Check that the text field is 208 logical pixels high. Check that its text scrolls inside it. Let the server hold its reply and send a first message. Check that the composer is at the bottom. Check that the draft heading is gone. Let the server refuse the message. Check that the composer and the draft heading are back in their place. Send again and let the server accept the message. Check that the composer is at the bottom after the route change. Open a thread with no rows. Check that its composer is at the bottom.
- A18. (B76) Open a draft. Check that typed text goes into the composer. Open a thread. Check that typed text goes into the composer. Double click the row of another thread in the sidebar. Check that the rename field has the focus.
- A19. (B77) Open a thread, end the connection and wait three seconds. Check that the banner shows directly above the composer. Open a draft, end the connection and wait three seconds. Check that the banner shows directly below the composer. Check that the composer keeps its place.
- A20. (B9, B78, B79, B80) Open a draft. Check the text field at the top and the row below it with Send at the right and the chooser beside it. Check that the control below the composer names the mode Unrestricted. Choose Ask first in this control. Open the chooser. Check that it shows Ask first too. Send a first message. Check that the control shows beside the chooser of the thread. Choose Unrestricted. Check that the control shows in the chooser only. Open the chooser. Check that it shows the model of the thread. Check that each other model is disabled and gives a reason.
- A21. (B81, B82, B83) Give the local agent a path with no program and open a draft. Check that the notice under the top bar names the agent and gives its message. Press the check control. Check that it is disabled while the check runs. Press the settings control. Check that the providers page shows the form of the agent. Close the settings screen and close the notice. Open a thread. Check that no such notice shows. Clear the path of the agent. Check that the notice shows again with the new message. Turn the agent off. Check that the notice goes away.
- A22. (B10, B20, B81, B84, B85) Start with an app in which nobody chose a model. Set a path that leads to no program and open a draft. Check that the provider settings control shows. Check that Send is disabled. Clear the path. Check that Send is active with a text. Check the notice on the agent. Send. Check that the run fails and that its error shows. Set a good path and choose a model in a draft. Set the wrong path again. Check that Send is still active. Set the good path, and let the agent leave the chosen model out of its list. Check that the chooser shows the model as unavailable. Send. Check that the turn fails with an error that names the model.
- A23. (B25, B62, B86, B87, E19) Send the first message of a draft, and keep the reply of the server back for 70 seconds. Check that the early row shows during this time. Check that no notice shows. Let the reply go out. Check that the draft becomes the thread. Check that the list has one new thread. Send the first message of another draft. End the connection after the server has the command and before its reply. Let the connection come back. Check that this draft becomes a thread. Check that the list has one more thread. Send a text in this thread. Keep the command from the server for 60 seconds. Check that the early row goes away. Check that the empty composer holds the text again. Check the notice. Press Send again. Check that the server gets another message id. Send one more text. Let the server take it, and keep its reply back for 60 seconds. Check that the timeline shows the message. Check that the composer holds the text again.
- A24. (B7, B88) Choose a model in a draft that is not the default one, and send. Select the new thread action. Check that the draft shows this model. Choose another model in the draft and open the thread again. Select the new thread action. Check that the draft shows the model of the thread. Choose a third model in the draft. Quit the app and start it again. Check that the draft shows the third model.
- A25. (B47, B61, B88) Use a session with no `state-operate` scope with a second environment. Open a draft there. Check that the person can type a text and choose a model and a permission mode. Check that send is disabled. Choose the add-project entry of the picker. Check that the question for the environment shows. Choose a model in a draft of the local environment. Open a draft in the second environment with no thread open before. Check that it shows this model, or that B51 gives the choice when the model is not there.
- A26. (B89, B90, B91) Open a thread and press a free place of the timeline. Type a word. Check that the whole word stands in the composer and that the composer has the focus. Press the timeline again and paste a text. Check that it stands at the end of the text in the composer. Move the focus to a button with Tab and type a letter. Check that the composer stays as it is. Open the settings screen and type a letter. Check the same. Close the settings screen. Make another window the active one and come back. Check that the composer has the focus. Select a text of the timeline, go to the other window and come back. Check that the text is still selected. Open a draft. Choose another permission mode with the keys in the control below the composer. Check that the composer has the focus then. Open the chooser with the keys and close it with Escape. Check the same.

## Open questions

- Q1. Does Slice 1 include the default permission mode setting? Owner lane: spec, areas 10 and 15. Blocking requirement: B13. Current default: Unrestricted, the baseline default. Status: answered. Answer: no. The default permission mode setting waits, as the waiting list of this spec says.
- Q2. Which area owns the command that sets a thread permission mode? Owner lane: spec, area 04. Blocking requirement: B15. Current default: the new mode applies on the next send. Status: answered. Answer: `04-orchestration-core.md` B125 has the command.
- Q3. Should Slice 1 keep the baseline steer intent during a run? Owner lane: spec, areas 10 and 04. Blocking requirement: B22. Current default: steer. Status: answered. Answer: yes, as B22 says.
