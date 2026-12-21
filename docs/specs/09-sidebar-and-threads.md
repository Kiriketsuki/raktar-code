# 09 Sidebar and threads

## Purpose

The sidebar lists the active threads of the one project in the connected environment. In Slice 1 each row shows title, status and latest activity. It also offers a new thread action and basic rename and delete. Area 13 owns status rules and unread state. Area 08 owns the sidebar frame and its show and hide.

## Scope and out of scope

In scope for Slice 1:

- The active thread list of one environment and one project.
- Row content with title, status label or pending request mark, and latest activity time.
- Live row updates and row order from the catalog stream.
- The new thread action in the sidebar header.
- Inline rename and delete with confirmation.

Waiting after Slice 1. A later part of this area owns these sidebar parts.

- Multi environment list and badges: `18-environments-and-access.md`.
- Project list, scope control, rows and actions: `07-projects-workspaces.md` and `18-environments-and-access.md`.
- Grouping and thread groups: `07-projects-workspaces.md` and `13-thread-operations-and-status.md`.
- Working section and its order by latest user-authored message or run request time: these sidebar parts.
- Search, search history and highlights: `02-wire-protocol.md`, `03-durable-state.md` and `14-interface-state-and-sync.md`.
- Retired thread section: `04-orchestration-core.md`. Retired threads leave the active list.
- Sidebar draft rows: `10-thread-creation-and-composer.md`.
- Row actions pin, snooze, archive, copy, mark unread and title refresh: `13-thread-operations-and-status.md` and `19-git-and-checkpoints.md`.
- Fork, switch briefing, environment move and link entries: `18-environments-and-access.md`, `20-pull-requests-and-issues.md` and `21-conversation-context.md`.
- Undo notices: `13-thread-operations-and-status.md`.
- Tool buttons: `15-settings-and-preferences.md`, `20-pull-requests-and-issues.md`, `23-scheduling-and-workflows.md` and `24-usage-accounting.md`.
- Notices, update pills and warning badges: `08-desktop-shell-and-frame.md`, `13-thread-operations-and-status.md` and `15-settings-and-preferences.md`.
- Sidebar show, hide, overlay and saved visibility: `08-desktop-shell-and-frame.md` and `14-interface-state-and-sync.md`.
- Saved sidebar state: `14-interface-state-and-sync.md`.

Outside this area:

- Request cards, answers and stale notices: `12-requests-and-approvals.md`.
- Runs, attempts, turns and thread retirement: `04-orchestration-core.md`.
- Status rules, presented run, unread state and visits: `13-thread-operations-and-status.md`.
- Wire, scopes and errors: `02-wire-protocol.md`. Durable state: `03-durable-state.md`.
- Catalog view, connection and saved local state: `14-interface-state-and-sync.md`.
- Project folder and workspace root: `07-projects-workspaces.md`. Drafts: `10-thread-creation-and-composer.md`.
- Thread route, top bar and sidebar frame: `08-desktop-shell-and-frame.md`.
- Agent Client Protocol: `05-provider-engine.md` and `06-provider-onboarding.md`. Docs: https://agentclientprotocol.com/

## Actors

- Person. User who reads rows, starts threads, renames threads and deletes threads.
- Desktop app. Client that draws the sidebar, rows, rename field and confirm dialog.
- Client. Program that speaks the wire protocol. The desktop app is first.
- Server. One process for one environment. It stores titles and accepts rename and delete commands.
- No outside tool takes part in this area.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md) and [13-thread-operations-and-status.md](13-thread-operations-and-status.md). It also uses the run state names of [04-orchestration-core.md](04-orchestration-core.md). It adds these local terms.

- Pending request mark. The row mark for a pending approval request. It is not a thread status.
- Rename field. The inline text field in a row that edits the thread title.
- Row. One active thread entry in the sidebar list.

## Behaviour

- B1. The sidebar list shows the active threads of the one project in the connected environment.
- B2. The sidebar reads rows from the catalog view of area 14. Snapshots replace rows. Updates add, change or remove rows without a reload.
- B3. Rows sort newest first by the later of thread creation time and revival time.
- B4. A row shows the thread title.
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
- B17. Selecting it opens the project draft through area 10. It reuses an empty project draft. Otherwise it creates one. It opens the draft route.
- B18. The new thread action is disabled when no project exists.
- B19. A row menu offers Rename. Double click and F2 on a focused row also start rename. Rename needs the `state-operate` scope. Without it the menu entry disables and other triggers do nothing.
- B20. Rename puts the title into a rename field with the title selected. Enter or focus loss commits. Escape cancels and keeps the old title.
- B21. On commit, the app trims outer white space. A blank title shows a warning notice and keeps the old title. An unchanged title closes the field and sends no command. Otherwise the app sends the Rename thread command with thread id and trimmed title.
- B22. On an accepted rename, the server sets the title and sends a catalog update. The reply carries the commit cursor. Rename works during an active run.
- B23. On a failed rename, the app shows an error notice and keeps the old title.
- B24. A row menu offers Delete as a destructive action. Delete needs the `state-operate` scope. Without it the menu entry disables.
- B25. The delete confirm setting has default on. When on, Delete opens a confirm dialog. It names the thread title and warns that delete clears conversation history. Cancel closes the dialog and sends no command. When off, the app sends the command at once.
- B26. On confirm, the app sends the Delete thread command with thread id. The server marks the thread deleted and cancels its active run, attempt, turn and pending approval requests. The thread leaves the catalog and list. The reply carries the commit cursor.
- B27. When the deleted thread is open, the app opens the newest remaining thread of the project, or home. A navigation failure shows an error notice.
- B28. On a failed delete, the app shows an error notice and keeps the row.
- B29. When another client deletes a thread, its row leaves on the catalog update. If open, area 08 returns the app home.
- B30. Delete is permanent. The deleted thread cannot open and its history is unreadable.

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

The row order key uses the later of thread creation time and revival time. The title has no fixed length limit.

Revival time is the time a retired thread last came back to the active list.

## Messages and protocols

- Catalog stream. Server to client through `02-wire-protocol.md` and the area 14 catalog view. It carries the snapshot and ordered updates. Fields belong to area 02. This area adds no reply.
- Rename thread command. Client to server. Content is thread id and title. It needs the `state-operate` scope. Reply is the commit cursor or an error envelope. A blank title fails validation. Repeat safety follows area 02.
- Delete thread command. Client to server. Content is thread id. It needs the `state-operate` scope. Reply is the commit cursor or an error envelope. Repeat safety follows area 02.
- Local actions. The new thread action opens a draft through area 10 with no command from this area. The rename field and confirm dialog are local app actions.
- Scopes, error tags and field names follow `02-wire-protocol.md`. Encoding and repeat safety follow `03-durable-state.md`.
- This area drives no outside protocol. Agent Client Protocol docs: https://agentclientprotocol.com/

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
- E10. Open thread deleted with another left. The app opens the newest remaining project thread.
- E11. Open thread deleted with none left. The app opens home and shows the empty note.
- E12. Navigation fails after delete. The app shows an error notice. The thread stays deleted.
- E13. New thread action with no project. It is disabled and changes nothing.
- E14. Rename or delete with no ready connection. Area 14 shows connection state and the app sends no command.
- E15. Project with no active thread. The sidebar shows an empty note and no rows.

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
- A15. (B21, E3, E4) Title with outer white space, blank title and command without scope. Check trim, rejection and no change.
- A16. (B22, B23, E5) Rename during a run, then force failure. Check title, catalog update, cursor, error notice and old title.
- A17. (B24, E7) Delete by menu with and without scope and a direct call. Check destructive entry, disabled state and `scope-denied`.
- A18. (B25, E6) Delete with confirm on and off and cancel. Check dialog fields, no command on cancel and immediate command.
- A19. (B26, B30) Delete a running thread with a pending request. Check cursor, cancelled work, row removal and no open.
- A20. (B27, E10, E11, E12) Delete open thread with another remaining and with none. Check fallback, home and navigation error.
- A21. (B28, E8) Delete unknown thread and server failure. Check error notice and kept row.
- A22. (B29, E9) Remote delete while listed and while open. Check row removal and return home.

## Open questions

- Q1. Does Slice 1 show a project row or project identity control in the sidebar? Owner lane: spec lane for areas 09, 07 and 08. Blocking requirement: B1. Current default: no project row. Status: open.
- Q2. Does Slice 1 include the confirm-before-delete client setting? Owner lane: spec lane for areas 09 and 15. Blocking requirement: B25. Current default: confirmation on. Status: open.
- Q3. Does Slice 1 group active threads under a Working heading with a count? Owner lane: spec lane for areas 09 and 07. Blocking requirement: B3. Current default: one flat list. Status: open.
