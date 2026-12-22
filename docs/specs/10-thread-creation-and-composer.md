# 10 Thread creation and composer

## Purpose

This area owns the local draft, the provider and model chooser and the basic permission mode control. It also owns plain text entry, send, stop, queue while a run is active and first send.

## Scope and out of scope

In scope for Slice 1:

- Draft route, local draft lifecycle, draft title and draft project heading.
- Provider and model chooser for one configured provider.
- Permission mode control and its Slice 1 default.
- Plain text entry, send, stop, queue while a run is active and first send.

Waiting after Slice 1:

- Attachments, files and images: later parts of this area and `16-work-panel-and-files.md`.
- Context chips, mention menu, slash menu, rich text, parked prompt and multi model send: later parts of this area. Rich text setting: `15-settings-and-preferences.md`. Parked prompt storage: `14-interface-state-and-sync.md`.
- Work style control and plan mode UI: a later part of this area, `05-provider-engine.md` and `11-conversation-timeline.md`.
- Steer actions and alternate send modifiers: a later part of this area and `04-orchestration-core.md`.
- Composer banners: later parts of this area and areas 05, 06, 12, 13, 21 and 24. The connection banner belongs to `14-interface-state-and-sync.md`.
- Model change in an existing thread: `13-thread-operations-and-status.md` and `05-provider-engine.md`.
- Default permission mode setting and project overrides: a later part of `15-settings-and-preferences.md`.
- Draft project picker, draft move to another project and draft discard action: later parts of this area, `07-projects-workspaces.md` and `09-sidebar-and-threads.md`.
- Draft workspace and branch pickers: `07-projects-workspaces.md` and `19-git-and-checkpoints.md`.
- Permission mode limits per provider or folder, and the policy cap: `05-provider-engine.md` and `25-observability-and-policy.md`.
- Provider and model chooser extras such as search and favorites: later parts of this area, `06-provider-onboarding.md` and `15-settings-and-preferences.md`.

Outside this area:

- Server commands and run rules for create, send, queue, steer and stop: `04-orchestration-core.md`.
- Model list, default model entry, provider record and onboarding: `06-provider-onboarding.md`.
- Draft storage, saved draft record and promotion target: `14-interface-state-and-sync.md`.
- Send shortcut setting and providers settings page: `15-settings-and-preferences.md`.
- Stop control, pending stop state, unanswered stop, Emergency stop, queue edit and remove: `13-thread-operations-and-status.md`.
- Approval cards, request rows and answers: `12-requests-and-approvals.md`.
- Sidebar rows, thread header and timeline: `09-sidebar-and-threads.md` and `11-conversation-timeline.md`.
- Wire encoding, scopes and error tags: `02-wire-protocol.md`.
- Window title, route history and shortcuts: `08-desktop-shell-and-frame.md`.
- Projects, workspace roots and worktrees: `07-projects-workspaces.md`.

## Actors

- Person. Desktop app user who writes drafts, chooses a model and sends or stops messages.
- Desktop app. Client that draws the draft route, composer, chooser and controls.
- Server. Local process that owns threads, runs and replies through area 04.
- Configured provider. One configured local ACP agent whose provider record the chooser reads.
- The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md) and of `04-orchestration-core.md`, `08-desktop-shell-and-frame.md` and `14-interface-state-and-sync.md`.
It adds these local terms.

- Provider and model chooser. Composer control that shows the configured provider and selects a model from its provider record.
- Permission mode control. Composer control that selects the permission mode for a draft or thread.

## Behaviour

### Draft

- B1. A new thread starts as a local draft. The draft names one project and has no server thread until first send.
- B2. The draft route names one draft id and shows the sidebar and the draft content.
- B3. The top bar shows a new thread label as the draft title. The draft heading names the draft project.
- B4. A draft keeps its draft id, environment, project, created time, text, configured provider, model, permission mode and promotion target. Area 14 stores these fields.
- B5. A saved draft returns after a reload or restart on the same device.

### Provider and model chooser

- B6. The provider and model chooser shows the configured provider name, its status and the model names from the provider record.
- B7. Each model entry shows its name. The app picks the model with the default flag first and the first model otherwise.
- B8. Choosing a model stores the draft model choice. The first send uses that model.
- B9. A started thread keeps its provider and model. Slice 1 changes no model in an existing thread.
- B10. When no enabled provider is available, the composer shows a provider settings control and disables send. A setup-capable provider lets the control open the providers page of area 15. Otherwise the control stays disabled.
- B11. A provider record update changes the model list in the chooser.

### Permission mode

- B12. The permission mode control offers four values in order of increasing freedom: Ask first, Accept edits, Routine actions and Unrestricted.
- B13. In Slice 1, the app starts each draft in the Unrestricted permission mode.
- B14. Ask first asks before commands and file changes. Accept edits allows workspace file changes and asks before other actions. Under Routine actions, supported providers approve routine actions and other providers still ask. Unrestricted allows commands and edits without prompts unless an ask rule or provider check asks.
- B15. A change in a draft stores the draft permission mode. A change in a thread applies to the next send through area 04.

### Plain text entry and send

- B16. The composer accepts plain text in Slice 1. It adds no formatting, attachments, images or context references.
- B17. Text is nonblank when it holds a non-whitespace character. A send with no nonblank text does nothing.
- B18. The send shortcut in the composer starts a send when text is nonblank. Area 08 owns shortcut and line break keys. Area 15 owns the send shortcut setting.
- B19. With no in-flight run, send sends one message with automatic choice through area 04.
- B20. Send needs an enabled provider and a ready local connection. A draft send also needs an available project.
- B21. The app clears the composer text after a send starts.
- B22. While a thread has an in-flight run, send uses the steer choice through area 04. Area 04 B16 and B22 own the steer and queue fallback rules.
- B23. Queued messages show above the composer with the queued count. Area 13 owns edit and remove of a queued message.
- B24. Text over 120,000 characters shows a notice with the excess count and sends nothing. The app trims outer white space first and then counts UTF-16 code units. The excess count uses the same unit. The baseline counts the larger of two lengths. They are the trimmed text, and the trimmed text with each citation written out in full. Citations wait for `11-conversation-timeline.md`.
- B25. When a send fails before server acceptance, an empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action.

### Stop

- B26. While a thread has an in-flight run and the composer has no nonblank text, the composer shows Stop.
- B27. Stop sends the Stop thread command of area 04 and shows the pending stop state of area 13. Area 13 owns the pending state, repeat activation guard, ten second limit and Emergency stop.

### First send promotion

- B28. The first send uses the Create thread command of area 04 with a first message. The command carries the draft project, configured provider, model, permission mode, Normal work style and first message.
- B29. The thread title comes from the first message text. The app collapses white space and cuts longer text to up to 50 characters and three dots. The app trims outer white space first. It writes the title in the composed Unicode form NFC. This limit counts Unicode code points, not UTF-16 code units. E15 uses the same count. The cut never splits an extended grapheme cluster of Unicode Standard Annex 29. White space at the end of the cut text goes away before the dots. Docs: https://www.unicode.org/reports/tr29/.
- B30. The app moves to the new thread route without remounting the composer.
- B31. First send moves the draft to Promoting. The app removes the saved record when the thread shows the message or a run.
- B32. On a first send failure before server ownership, the draft returns to Saved with its choices. An empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action.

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
- Send and Steer to Disabled when no enabled provider or ready local connection is present. Stop stays while a run is in flight.

## Data

This area adds no stored record. It changes these fields of the Saved draft record of `14-interface-state-and-sync.md`:

- Project id. Text, required. Visible as the draft project.
- Text. Plain text, required. Visible in the composer.
- Configured provider. Text, optional. Visible in the provider and model chooser.
- Model. Text, optional. Visible in the provider and model chooser.
- Permission mode. Value, optional. Visible in the permission mode control.
- Promotion target. Environment and thread id, optional. Not shown. Set after first send.

The chooser reads model entry Id, Name and Default flag from area 06. The send commands use the fields of area 04 B2 and B7.

## Messages and protocols

This area adds no server message and no wire field. The desktop app uses these commands of other areas. Raktar Code names their fields.

- Create thread command. Client to server on first send. Content: fields of area 04 B2, with the draft project, title, configured provider, model, permission mode, Normal work style and first message. Reply: thread id, thread projection, repeat flag and commit cursor.
- Send message command. Client to server on send in a thread. Content: fields of area 04 B7. The app sends automatic choice with no in-flight run and steer choice with an in-flight run. Reply: commit cursor.
- Stop thread command. Client to server on Stop. Content: thread id. Reply: commit cursor.
- Saved draft read and write. App to client storage. Content: one Saved draft record. Reply: stored value or nothing. Fields belong to area 14.
- Provider record read and update. Client to server and server to client under area 06. Content: provider records with model lists.
- No outside protocol runs in this area. The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/.

## Errors and edge cases

- E1. Text is empty or only white space with no in-flight run. Send is disabled and text stays in the composer.
- E2. The person presses the send shortcut with no nonblank text. The composer sends nothing and keeps the text.
- E3. Text is over 120,000 characters in the count of B24. The composer shows the excess count and sends nothing. The text stays in the composer.
- E4. No enabled provider is available. Send is disabled and the provider settings control shows. With a setup-capable provider, the control opens the providers page. Otherwise it stays disabled and states that no provider is available. The app creates no thread or message.
- E5. The draft project is missing or unavailable. Send shows a notice and sends nothing. The draft stays.
- E6. A draft route names an unknown draft id. The app returns to the home route and replaces history.
- E7. The first send fails before server ownership. The draft returns to Saved with its choices. An empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action.
- E8. A send in a thread fails before the server accepts it. An empty composer gets the failed text back. A filled composer keeps the new text and shows a notice with a copy action.
- E9. The local connection is not ready. The composer shows the connection banner of area 14 and blocks send. The draft text stays.
- E10. The model list has no default flag. The app uses the first model entry.
- E11. The agent lists no model. The provider record holds one default model entry. The chooser shows that entry.
- E12. Stop gets no confirmation within ten seconds. Area 13 shows the unanswered stop notice and Emergency stop. The composer makes Stop usable again.
- E13. A Stop command arrives with no in-flight run. Area 13 E6 handles it and no run status changes.
- E14. The person changes the permission mode during an in-flight run. The active run keeps its mode and the next send uses the new mode.
- E15. The first message text is longer than 50 characters. The thread title holds up to 50 characters and three dots.

## Acceptance criteria

- A1. (B1, B2, B3, B4, B5, E6) Open a new draft, reload and open an unknown draft id. Check project, draft title, draft heading, saved fields, restored draft and home return.
- A2. (B8, B28, B29, B30, B31, B32, E7, E15) Send a first message with long text and make the next send fail. Test a title of 50 emoji and of 51 emoji of two code units each. Test a title with an emoji made of several code points at the cut and white space at the cut. Check create command fields, title cut, route move, kept composer, Promoting state, draft removal and Saved state.
- A3. (B6, B7, B8, B9, B11, E10, E11) Open the chooser with models, no default flag and one default entry. Choose a model and send. Check provider name and status, model names, default pick, stored choice, sent model, fixed model and live list update.
- A4. (B10, E4) Remove every enabled provider. Check the provider settings control with and without a setup-capable provider and check disabled send.
- A5. (B12, B13, B14, B15, E14) Read the four permission modes, order, default and approval effects. Change the mode in a draft, in a thread and during a run. Check stored choice, next send and active run.
- A6. (B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, E1, E2, E3, E5, E8, E9) Type plain text and use the send shortcut. Try blank text, over-limit text, missing project, no connection and failed sends with empty and filled composer. Test a text over the limit only because of outer white space. Send while idle and while a run is active. Check plain text, automatic and steer choice, cleared composer, queue rows, copy notice, restored text and blocks.
- A7. (B26, B27, E12, E13) Use Stop with empty and with filled composer during a run. Check the composer Stop, Stop command, pending state, repeat guard, ten second notice and Stop with no run.
- A8. (B31, B32, E7) Wait for the thread to show the message or a run. Check draft removal. Force a first send failure and check Saved.

## Open questions

- Q1. Does Slice 1 include the default permission mode setting? Owner lane: spec, areas 10 and 15. Blocking requirement: B13. Current default: Unrestricted, the baseline default. Status: open.
- Q2. Which area owns the command that sets a thread permission mode? Owner lane: spec, area 04. Blocking requirement: B15. Current default: the new mode applies on the next send. Status: open.
- Q3. Should Slice 1 keep the baseline steer intent during a run? Owner lane: spec, areas 10 and 04. Blocking requirement: B22. Current default: steer. Status: open.
