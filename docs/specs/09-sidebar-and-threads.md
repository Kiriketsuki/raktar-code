# 09 Sidebar and threads

## Purpose

The sidebar lists the active threads of the projects in the connected environments. In Slice 1 each row shows title, status and latest activity. In Slice 2 each row also shows its project name and an environment mark. The sidebar also offers a new thread action and basic rename and delete. Area 13 owns status rules and unread state. Area 08 owns the sidebar frame and its show and hide.

## Scope and out of scope

In scope for Slice 1:

- The active thread list of one environment and one project.
- Row content with title, status label or pending request mark, and latest activity time.
- Live row updates and row order from the catalog stream.
- The new thread action in the sidebar header.
- Inline rename and delete with confirmation.
- The rows of unsent drafts, the mark of a thread with unsent text, and the control that discards both.
- The settings control in the sidebar footer.

In scope for Slice 2:

- The active threads of every project of every switched-on environment, in one list.
- The order of rows over several environments.
- The project name on a row and the environment mark on a row.
- Row actions, fallback after delete, unread state and visits over several environments.
- The new thread action over several environments.

Waiting after Slice 1. A later part of this area owns these sidebar parts.

- The list of projects that the new thread action of the baseline opens first when more than one project exists. It belongs to the command palette of `08-desktop-shell-and-frame.md`.
- Project list, scope control, rows and actions: `07-projects-workspaces.md` and `18-environments-and-access.md`.
- Grouping and thread groups: `07-projects-workspaces.md` and `13-thread-operations-and-status.md`.
- Project groups that span several environments: `07-projects-workspaces.md` and `18-environments-and-access.md`.
- The editor for the row layout and the icon-only form of the environment mark: `15-settings-and-preferences.md` and this area.
- The project icon on a row: `07-projects-workspaces.md`.
- The icon by the type of the machine: `18-environments-and-access.md`.
- The card with the details of a row on hover: a later part of this area.
- Working section and its order by latest user-authored message or run request time: these sidebar parts.
- Search, search history and highlights: `02-wire-protocol.md`, `03-durable-state.md` and `14-interface-state-and-sync.md`.
- Retired thread section: `04-orchestration-core.md`. Retired threads leave the active list.
- The menu of a draft row and the mark of the agent on a thread row: a later part of this area.
- Row actions pin, snooze, archive, copy, mark unread, title refresh, a window of its own and a move to another project: `13-thread-operations-and-status.md` and `19-git-and-checkpoints.md`.
- Fork, switch briefing, environment move and link entries: `18-environments-and-access.md`, `20-pull-requests-and-issues.md` and `21-conversation-context.md`.
- Undo of a row action other than the discard of B71: `13-thread-operations-and-status.md`.
- Tool buttons other than the settings control: `20-pull-requests-and-issues.md`, `23-scheduling-and-workflows.md` and `24-usage-accounting.md`.
- Notices, update pills and warning badges: `08-desktop-shell-and-frame.md`, `13-thread-operations-and-status.md` and `15-settings-and-preferences.md`.
- Sidebar show, hide, overlay and saved visibility: `08-desktop-shell-and-frame.md` and `14-interface-state-and-sync.md`.
- Saved sidebar state: `14-interface-state-and-sync.md`.
- The choice of several thread rows at one time and the actions on them: a later part of this area.

Outside this area:

- Request cards, answers and stale notices: `12-requests-and-approvals.md`.
- Runs, attempts, turns and thread retirement: `04-orchestration-core.md`.
- Status rules, presented run, unread state and visits: `13-thread-operations-and-status.md`.
- Wire, scopes and errors: `02-wire-protocol.md`. Durable state: `03-durable-state.md`.
- Catalog view, connection and saved local state: `14-interface-state-and-sync.md`.
- Project folder and workspace root: `07-projects-workspaces.md`. Drafts: `10-thread-creation-and-composer.md`.
- Thread route, top bar and sidebar frame: `08-desktop-shell-and-frame.md`.
- Agent Client Protocol: `05-provider-engine.md` and `06-provider-onboarding.md`. Docs: https://agentclientprotocol.com/
- Place, time and close of a notice: `08-desktop-shell-and-frame.md` B49 and B50.

## Actors

- Person. User who reads rows, starts threads, renames threads and deletes threads.
- Desktop app. Client that draws the sidebar, rows, rename field and confirm dialog.
- Client. Program that speaks the wire protocol. The desktop app is first.
- Server. One process for one environment. It stores titles and accepts rename and delete commands.
- No outside tool takes part in this area.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md) and [13-thread-operations-and-status.md](13-thread-operations-and-status.md). It uses the shared terms Environment mark and Switched-on environment. It also uses the run state names of [04-orchestration-core.md](04-orchestration-core.md). It adds these local terms.

- Pending request mark. The row mark for a pending approval request. It is not a thread status.
- Rename field. The inline text field in a row that edits the thread title.
- Row. One active thread entry in the sidebar list.

## Behaviour

- B1. The sidebar list shows the active threads of the one project in the connected environment. In Slice 2 the list shows the active threads of every project of every switched-on environment.
- B2. The sidebar reads rows from the catalog view of area 14. Snapshots replace rows. Updates add, change or remove rows at once, with no action of the person.
- B3. Rows sort newest first by the later of thread creation time and revival time. B36 says which row comes first for equal times, and it holds in Slice 1 too.
- B4. A row shows the thread title. The cut of a long title is a build choice.
- B5. A row shows the thread status from area 13. It is the presented run status or idle. Values are idle and the area 04 run state names.
- B6. While the thread status takes queued, preparing, starting or running, the row shows an active run label. It shows Setting up while the presented run prepares. Otherwise it shows Working.
- B7. The active run label shows elapsed work time when a work start time exists. It shows seconds under one minute, minutes under one hour, then hours and minutes.
- B8. While a pending approval request exists, the row shows the pending request mark. The mark is separate from thread status. It takes the place of the status label and time while it shows.
- B9. While the thread has failure unread, the row shows the label Failed. While it has completion unread, the row shows the label Done.
- B10. In every other case, the row shows no status label and shows the latest activity time in that place.
- B11. The latest activity time is the newest of latest user message, latest run request, run start and run finish times. When none exists, it is the thread update time.
- B12. The row shows the latest activity time as compact relative time: now, minutes, hours or days. It updates at minute boundaries.
- B13. Selecting a row opens its thread through area 08. Enter or Space on a focused row also opens it.
- B14. A title change updates the title and thread update time. It does not change row order. The latest activity time changes only when it uses the thread update time.
- B15. Every active thread row shows the area 14 connection state instead of work status while the connection is not ready. An idle row shows none.
- B16. The sidebar header has a new thread action. Its label names its purpose and its tooltip gives the area 08 new thread shortcut.
- B17. Selecting it opens the project draft through area 10. It reuses an empty project draft. Such a draft keeps its permission mode. `10-thread-creation-and-composer.md` B88 says which model it shows then. Otherwise it creates one. It opens the draft route. In Slice 2 the draft gets its project from B52 to B54. A draft with text stays, and B66 gives its row.
- B18. The new thread action is disabled when no project exists. In Slice 2 a project of any switched-on environment counts, including a held project of an away environment. It stays enabled in a session without the scope `state-operate`. The draft then opens, and `10-thread-creation-and-composer.md` B61 disables its send. This is baseline behaviour.
- B19. A row menu offers Rename. Double click and F2 on a focused row also start rename. Rename needs the `state-operate` scope. Without it the menu entry disables and other triggers do nothing. B73 says how the person opens the menu.
- B20. Rename puts the title into a rename field with the title selected. Enter or focus loss commits. Escape cancels and keeps the old title.
- B21. On commit, the app trims outer white space. A blank title shows a warning notice and keeps the old title. An unchanged title closes the field and sends no command. Otherwise the app sends the Rename thread command with thread id and trimmed title.
- B22. On an accepted rename, the server sets the title and sends a catalog update. The reply carries the commit cursor. Rename works during an active run.
- B23. On a failed rename, the app shows an error notice and keeps the old title.
- B24. A row menu offers Delete as a destructive action. Delete needs the `state-operate` scope. Without it the menu entry disables.
- B25. The delete confirm setting has default on. When on, Delete opens a confirm dialog. It names the thread title and warns that delete clears conversation history. Cancel closes the dialog and sends no command. When off, the app sends the command at once. The form of the dialog is a build choice.
- B26. On confirm, the app sends the Delete thread command with thread id. In one commit the server marks the thread deleted and cancels each run that has not ended, also each queued one. It cancels their attempts and turns, the pending approval requests and each waiting action that would start a turn. The thread leaves the catalog and list. The reply carries the commit cursor. After the commit, the server closes the provider worker of the thread, and the agent process ends. This is baseline behaviour.
- B27. When the deleted thread is open, the app opens another active thread of the project, or home. It takes the thread in which the person wrote last. A thread in which the person wrote nothing counts with its creation time. For equal times it takes the greater thread id as text. A retired thread does not count. This is baseline behaviour. The baseline also leaves out a snoozed thread and a thread under a parent, such as a subagent. Both wait. This route replaces history under `08-desktop-shell-and-frame.md` B37. A navigation failure shows an error notice. In Slice 2 only a remaining thread of the environment and project of the deleted thread counts.
- B28. On a failed delete, the app shows an error notice and keeps the row.
- B29. When another client deletes a thread, its row leaves on the catalog update. If open, area 08 returns the app home.
- B30. Delete is permanent. The deleted thread cannot open and its history is unreadable.

### Slice 2: List across environments

- B31. A switched-on environment that is away keeps the rows it holds in the list under area 14 B126.
- B32. An environment entry that the person switches off or removes shows no rows. A thread of a switched off entry that is open stays on screen under area 14 B126.
- B33. A switched-on environment that has not connected since the app started shows the rows it holds under area 14. When it holds no row, it shows no rows.
- B34. All active rows of all switched-on environments form one list and sort by B3.
- B35. The times for B3 come from the server of the environment of each thread. The app does not correct a difference between the clocks of two servers.
- B36. Rows with the same order time sort by ascending thread id, then by ascending environment id. The sort compares ids as text.

### Slice 2: Project name and environment mark

- B37. A row has three lines. The top line holds the project name at its start and the status label or the latest activity time at its end. The middle line holds the title. The bottom line holds the environment mark at its start.
- B38. The pending request mark sits at the end of the top line.
- B39. Every row shows its project name. This includes the local environment and a single environment.
- B40. The row screen reader text names the title, status label and project name.
- B41. Every row shows the environment mark. This includes the local environment and a single environment.
- B42. The environment mark shows an environment icon and the display name of the environment.
- B43. The environment mark adds no screen reader text. The screen reader text of the row does not name the environment.
- B44. A change of the display name updates the environment mark on every row at once.

### Slice 2: Row actions across environments

- B45. A row of an away environment opens its thread through area 08.
- B46. For a thread of another environment, the app sends Rename thread and Delete thread to the server of that environment.
- B47. The `state-operate` scope of the session of the app with the environment of the thread governs rename and delete.
- B48. When that session has no `state-operate` scope, the Rename and Delete entries show disabled in the row menu.
- B49. When that session loses `state-operate` during a rename, the field closes and keeps the old title.
- B50. Rename and delete on a row of an away environment send no command while the connection is not ready under E14.
- B51. Only a remaining thread of the environment and project of the deleted thread counts for B27. Only a thread that the list shows counts.

### Slice 2: New thread action across environments

- B52. When a thread is open, the new draft gets the project and environment of that thread.
- B53. When a draft is open and no thread, the new draft gets the project and environment of that draft.
- B54. When neither is open, the new draft gets the default project and its environment.
- B55. The default project is the first project in the saved project order of `14-interface-state-and-sync.md`. A project that the saved order does not name comes after the named projects, in the order of the project list.

### Slice 2: Empty list across environments

- B56. When the list is empty and at least one project exists, the empty note states that there are no threads yet.
- B57. When the list is empty and no project exists, the empty note states that there are no projects yet.
- B58. The empty note does not wait for an environment that is still connecting.
- B59. When the person removes the only switched-on environment with rows, the list shows the note of B56 or B57 for the remaining environments.

### Slice 2: Row identity and unread state across environments

- B60. Rows of different environments use separate keys of environment id and thread id. A shared thread id gives separate rows.
- B61. A row takes its project from the environment id and project id of its thread. A shared project name or repository gives separate rows.
- B62. The app sends the Visit thread command of area 13 to the server of the environment of the thread.
- B63. While the environment of the open thread is away, the app keeps the visit pending and sends it when the connection returns.
- B64. Unread state of each row follows area 13. The saved last visit time uses keys of environment id and thread id under area 14 B123.

### Slice 1 clarification: Settings control

- B65. The sidebar footer has a settings control at its left end. It opens the settings screen of `15-settings-and-preferences.md`. This is baseline behaviour. The baseline has a shortcut for it too, primary modifier plus comma. This shortcut waits with the menus of `08-desktop-shell-and-frame.md`.

### Slice 1 clarification: Rows of unsent drafts

- B66. The list has one row for each unsent draft with nonblank text. These rows stand above the thread rows, and a line separates the two parts. The draft with the newest created time comes first. A draft in the state Promoting has no row. This is baseline behaviour.
- B67. A draft row shows the project name and the first line of the text. The app trims the outer white space of the text first. A mark on the row says that it is a draft, and the screen reader text says so too. This is baseline behaviour. The look of the row is a build choice.
- B68. The row of the open draft keeps the text that the draft had when the person opened it. A draft with no text at that moment has no row while it is open. This is baseline behaviour.
- B69. Selecting a draft row opens its draft. Enter or Space on a focused row also opens it. This is baseline behaviour.
- B70. Each draft row has a control that discards the draft. The control shows while the pointer is over the row and while it has the keyboard focus. The app removes the draft at once and asks no question. When this draft is open, the app opens the home route under `08-desktop-shell-and-frame.md` B38. This is baseline behaviour.
- B71. After a discard, the sidebar footer shows an undo control for 5 seconds. It brings the text back, and for a draft also its choices. A draft comes back with its own row, and the open view stays as it is. After this time the text is gone. Another discard starts the 5 seconds again, and the undo then brings back each discarded text of this time. A second discard in the same composer takes the place of the first one there. When the composer of a discarded text holds new text by then, the app keeps the new text. An error notice gives the reason. New text in another draft does not stop the undo. This is baseline behaviour.
- B72. A thread row shows a draft mark while the composer of the thread holds unsent text under `14-interface-state-and-sync.md` B166. The row of the open thread shows no such mark. The row with the mark has a control that discards this text, and B71 holds for it. This is baseline behaviour.

### Slice 1 clarification: Menu of a thread row

- B73. A right click on a thread row opens its row menu at the pointer. On Windows and Linux, the menu key and Shift plus F10 open it for the focused row too. The row has no button for the menu. This is baseline behaviour.
- B74. The row menu of Slice 1 holds Rename and Delete only. Its other entries wait, as the waiting list of this spec says.

## States and transitions

Row states:

- Activity time. No label or mark. Latest activity time shows.
- Active label. Queued, preparing, starting or running status shows Setting up or Working and elapsed work time.
- Pending request mark. A pending approval request shows the pending request mark.
- Failed. Failure unread shows Failed.
- Done. Completion unread shows Done.

Row transitions:

- Activity time to Active label on a queued or started presented run.
- Active label to Pending request mark on a pending approval request.
- Pending request mark to Active label when the request resolves on an active run.
- Pending request mark to Activity time when it resolves with no active run.
- Active label to Done or Failed on unread completion or failure.
- Active label to Activity time on a completed read, failed read, interrupted or cancelled run.
- Done or Failed to Activity time on a visit at or after the finish time.
- Done or Failed to Active label on a later presented active run.

Rename field states are Closed and Open. Closed shows the title as text. Open shows the field with title selected.

- Closed to Open on Rename, F2 on a focused row or double click.
- Open to Closed on Escape, with no change.
- Open to Closed on Enter or focus loss. A blank or unchanged title sends no command. A new title sends the Rename thread command.
- Open to Closed on failed rename, with the old title.

Delete confirmation states are Idle and Confirming. Confirming shows the dialog for the selected thread.

- Idle to Confirming on Delete with the confirm setting on.
- Confirming to Idle on cancel, with no command.
- Confirming to Idle on confirm, with the Delete thread command sent.
- Idle to command sent on Delete with the confirm setting off.

List states are Empty and Listed. Empty shows an empty note. Listed shows one or more rows.

- Empty to Listed when a thread enters the active list.
- Listed to Empty when the last row retires or leaves.
- The list keeps rows in the area 14 Held catalog view state.

In Slice 2 the list holds the rows of every switched-on environment. Empty shows the empty note. A switched-off or removed environment leaves the list.

## Data

### Row

All fields below are visible to the client.

- Thread id. Text, required. Identifies the thread for open, rename and delete. Not shown as text.
- Project id. Text, required. Selects the project list. Not shown as text.
- Title. Text, required. Shown in the row and rename field.
- Thread status. Text, required. Idle or the presented run status from area 13.
- Latest activity time. Timestamp, optional. Derived by B11 and shown by B12.
- Pending request summary. The area 12 summary, optional. Shows the pending request mark.
- Unread state. Value, required. None, completion unread or failure unread from area 13.
- Last visit time. Timestamp, optional. From area 13. Visible through unread state.

The row order key uses the later of thread creation time and revival time. The title follows the limit of `04-orchestration-core.md` B115. A longer title fails with `invalid-request` and changes nothing.

Revival time is the time a retired thread last came back to the active list.

### Slice 2: Row fields for several environments

All fields below are visible to the client.

- Environment id. Text, required. Not shown as text. It keys the row with the thread id. It selects the server for commands and visits.
- Environment display name. Text, required. Visible as the environment mark. It comes from the environment entry of `14-interface-state-and-sync.md`, or from the environment profile for the local environment.
- Project name. Text, required. Visible on the top line of the row.

## Messages and protocols

- Catalog stream. Server to client through `02-wire-protocol.md` and the area 14 catalog view. It carries the snapshot and ordered updates. Fields belong to area 02. This area adds no reply.
- Rename thread command. Client to server. Content is thread id and title. It needs the `state-operate` scope. Reply is the commit cursor or an error envelope. A blank title fails validation. Repeat safety follows area 02.
- Delete thread command. Client to server. Content is thread id. It needs the `state-operate` scope. Reply is the commit cursor or an error envelope. Repeat safety follows area 02.
- Local actions. The new thread action opens a draft through area 10 with no command from this area. The rename field and confirm dialog are local app actions.
- Scopes, error tags and field names follow `02-wire-protocol.md`. Encoding and repeat safety follow `03-durable-state.md`.
- This area drives no outside protocol. Agent Client Protocol docs: https://agentclientprotocol.com/

### Slice 2: Messages for a thread of another environment

- Rename thread command. Client to the server of the environment of the thread. Content, reply and validation follow the rule above. It needs the `state-operate` scope of the session of the app with that environment.
- Delete thread command. Client to the server of the environment of the thread. Content, reply and repeat safety follow the rule above. It needs the `state-operate` scope of the session of the app with that environment.
- Visit thread command. Client to the server of the environment of the thread. Content and reply follow the Visit thread command message of `13-thread-operations-and-status.md`. The app keeps a visit pending while the environment connection is not ready.
- Catalog stream. Server of each environment to client. Fields and rules follow area 02 and the area 14 catalog view. This area adds no field.
- Environment profile stream. Server of each environment to client. The display name in the environment mark comes from this stream under area 14 B108.

## Errors and edge cases

- E1. Blank rename title. The app shows a warning notice, keeps the old title and sends no command.
- E2. Unchanged rename title. The field closes and the app sends no command.
- E3. Rename thread command with a blank title. The server rejects it and changes nothing.
- E4. Rename thread command without scope. It fails with `scope-denied` and changes nothing.
- E5. Rename failure for an unknown or deleted thread or a server error. The app shows an error notice and keeps the old title.
- E6. Delete confirm cancel. The app sends no command and the row stays.
- E7. Delete thread command without scope. It fails with `scope-denied` and changes nothing.
- E8. Delete failure for an unknown thread or a server error. The app shows an error notice and keeps the row.
- E9. Catalog removal from another client. The row leaves. If open, area 08 returns home.
- E10. Open thread deleted with another left. The app opens the thread that B27 takes.
- E11. Open thread deleted with none left. The app opens home and shows the empty note.
- E12. Navigation fails after delete. The app shows an error notice. The thread stays deleted.
- E13. New thread action with no project. It is disabled and changes nothing.
- E14. Rename or delete with no ready connection. Area 14 shows connection state and the app sends no command.
- E15. Project with no active thread. The sidebar shows an empty note and no rows. In Slice 2 the note covers every switched-on environment and B56 to B59 state it.
- E16. The session of the environment of the thread has no `state-operate` scope. The Rename and Delete entries show disabled. F2 and double click do nothing. The app sends no command.
- E17. A Rename thread or Delete thread command for a thread of another environment lacks the `state-operate` scope of the session with that environment. The server replies `scope-denied` and changes nothing.
- E18. The new thread action runs while the environment of the project is away. The draft gets that project and environment. Send stays blocked under area 14 B132.
- E19. The person deletes the open thread in an environment. Another environment has a thread in a project with the same name. That thread does not count for B27. With no remaining thread in the project and environment of the deleted thread, the app opens home.
- E20. The person removes the only switched-on environment with rows. Its rows, projects and drafts leave. The list shows the note of B56 or B57 for the remaining environments.
- E21. The session of the environment of the thread loses `state-operate` scope during a rename. The field closes and keeps the old title. The app sends no command.
- E22. The open thread of an away environment receives a visit. The visit stays pending. The app sends it when the connection to that environment returns.

## Acceptance criteria

- A1. (B1, B2, E15) One project with active, retired and deleted threads. Check active rows only. Apply catalog updates. Check empty note.
- A2. (B3) Threads with different creation and revival times. Check newest first.
- A3. (B4, B14) Rename and a remote title update. Check the title and order. Check the activity time changes only from the update time fallback.
- A4. (B5, B6) Presented run in queued, preparing, starting and running. Check status values and Setting up or Working.
- A5. (B7) Runs of several durations. Check seconds, minutes, hours and minutes.
- A6. (B8) Pending approval on a running thread. Check pending request mark, separation from status and return.
- A7. (B9) Unread completion and unread failure. Check Done and Failed. Visit and check return to time.
- A8. (B10, B11, B12) Idle, completed read, failed read, interrupted and cancelled. Check time label, time sources, fallback and minute tick.
- A9. (B13) Click, Enter and Space on a row. Check the thread route opens.
- A10. (B15, E14) Active thread rows while connection is not ready. Try rename and delete. Check connection state on each active row, none on an idle row and no command.
- A11. (B16, B17) New thread action with empty project draft and with no draft. Check label, tooltip, route, reuse and new draft.
- A12. (B18, E13) New thread action with no project. Check disabled and no change.
- A13. (B19) Rename by menu, double click and F2 with and without scope. Check start and disabled without scope.
- A14. (B20, E1, E2) Rename start, selection, Escape, Enter, focus loss, blank and unchanged titles. Check results.
- A15. (B21, E3, E4) Title with outer white space, blank title and command without scope. Check trim, rejection and no change. Rename a thread to a title of 1,000 characters and to one of 1,001 characters. Check that the first one passes and that the second one gets `invalid-request` and changes nothing.
- A16. (B22, B23, E5) Rename during a run, then force failure. Check title, catalog update, cursor, error notice and old title.
- A17. (B24, E7) Delete by menu with and without scope and a direct call. Check destructive entry, disabled state and `scope-denied`.
- A18. (B25, E6) Delete with confirm on and off and cancel. Check dialog fields, no command on cancel and immediate command.
- A19. (B26, B30) Delete a running thread with a pending request. Check cursor, cancelled work, row removal and no open.
- A20. (B27, E10, E11, E12) Use three threads. Write last in the one with the oldest creation time. Open the one with the newest creation time and delete it. Check that the app opens the thread in which you wrote last. Force a navigation failure and delete this thread. Check the error notice. Open the last thread and delete it. Check that the app opens home.
- A21. (B28, E8) Delete unknown thread and server failure. Check error notice and kept row.
- A22. (B29, E9) Remote delete while listed and while open. Check row removal and return home.
- A23. (B1, B31, B32, B33) Use the local environment, an away environment with rows, a switched-off environment whose thread is open and a removed environment. Add a never connected environment with held rows and one with none. Check the rows shown. Check that the open thread stays on screen.
- A24. (B34, B35, B36) Threads across environments with different creation and revival times. Add rows with equal times. Check order, server times and tie order.
- A25. (B39, B40, B41, B42, B43, B44) Rows of local and remote environments with and without a second environment. Check project name, row screen reader text, mark place, form, icon and name change. Check that the row screen reader text does not name the environment.
- A26. (B37, B38) Rows in several environments with a pending request. Check three lines, top line project name and status or time, middle title, bottom environment mark and pending mark at the top line end.
- A27. (B45, B46, B50) Open, rename and delete threads of another environment and of an away environment. Check the opened thread, the target server and that no command goes to an away environment.
- A28. (B51, E19) Delete an open thread beside a thread of the same project name in another environment. Check fallback stays in the same environment and project or opens home.
- A29. (B17, B18, B52, B53, B54, B55, E18) New thread with thread open, draft open, neither, no project, away and switched-off environments. Check project, environment, default, disabled state and blocked send. Use several projects and a saved project order that omits one. Check that the first named project is the default. Check that the omitted project comes after the named ones, in the order of the project list.
- A30. (E15, B56, B57, B58, B59, E20) Empty list with projects, no projects, a connecting environment and removal of the only environment with rows. Check the empty note. On removal, check that the rows, projects and drafts of the environment leave. Check the note for a remaining environment with a project and for one without a project.
- A31. (B60, B61) Two environments with the same thread id, project name and repository. Check separate rows and keys.
- A32. (B62, B63, B64, E22) Open and leave threads of another environment and of an away environment. Check visit target, pending visit, resend and unread state.
- A33. (B47, B48, B49, E16, E17, E21) Use a session without `state-operate` for the other environment. Check the disabled menu entries. Press F2 and double click a title. Check that no field opens. Take the scope away during a rename. Check that the field closes and the old title stays. Send a delete with the scope lost. Check `scope-denied`.
- A34. (B65) Open a thread, a draft and the empty home view, one after the other. Select the settings control at the left end of the sidebar footer in each one. Check each time that the settings screen opens.
- A35. (B66, B67, B68, B69) Type two lines into a draft, select the new thread action and type a text into the new draft too. Open a thread. Check two draft rows above the thread rows, with the newest draft first. Check the project name and the first line of each text. Select the older row. Check that its draft opens. Change its text. Check that its row keeps the old text until the person leaves the draft. Send a first message from a draft. Check that its row goes away. Open an empty draft and type a text. Check that no row shows for it until the person leaves the draft.
- A36. (B70, B71, B72) Discard a draft that is not open. Check that its row goes away with no question. Use the undo control within 5 seconds. Check that the row and the text are back. Discard two drafts one after the other and undo. Check that both are back. Discard a draft and wait 5 seconds. Check that the undo control is gone. Discard the open draft. Check that the home route opens. Type a text into the composer of a thread and open another thread. Check the draft mark on the first row. Discard this text from the row. Check that the mark goes away. Open the thread, type a new text and undo. Check that the new text stays and that an error notice shows.
- A37. (B73, B74) Click with the right button on a thread row. Check that the menu opens at the pointer with Rename and Delete. Press Escape. On Windows or Linux, focus the row and press the menu key. Check that the menu opens. Check that the row shows no button for the menu.
- A38. (B26) Let an agent work and queue a message behind the run. Delete the thread. Check that the agent process ends. Check that no agent process starts for the queued message, also after a restart of the server.
- A39. (B3, B17, B36, B71) Choose another permission mode in an empty draft and open a thread. Select the new thread action. Check that the same draft opens with the chosen mode. Type a text into it and open the thread again. Open the draft from its row and discard it there. Check that the home route opens an empty draft. Type a text into this empty draft. Use the undo control. Check that the discarded draft has its row again. Check that the other draft is still open with its text. Create two threads with the same creation time. Check that the thread with the lower id comes first.
- A40. (B18) Use a session with no `state-operate` scope with the environment of a project. Select the new thread action. Check that a draft opens. Type a text. Check that the send control is disabled.

## Open questions

- Q1. Does Slice 1 show a project row or project identity control in the sidebar? Owner lane: spec lane for areas 09, 07 and 08. Blocking requirement: B1. Current default: no project row. Status: answered. Answer: no. The project list waits.
- Q2. Does Slice 1 include the confirm-before-delete client setting? Owner lane: spec lane for areas 09 and 15. Blocking requirement: B25. Current default: confirmation on. Status: answered. Answer: the confirmation always shows, because the control of this setting waits with `15-settings-and-preferences.md`.
- Q3. Does Slice 1 group active threads under a Working heading with a count? Owner lane: spec lane for areas 09 and 07. Blocking requirement: B3. Current default: one flat list. Status: answered. Answer: no. The working section waits.
