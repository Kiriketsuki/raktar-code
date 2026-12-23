# 11 Conversation timeline

## Purpose

This area shows the open thread. It owns the thread header, timeline rows, streaming text, follow and older history paging.

## Scope and out of scope

In scope for Slice 1:

- Thread header with title.
- Inline title rename.
- Timeline rows for user messages, assistant messages and tool activity.
- Basic Markdown in message rows.
- Streaming assistant and reasoning text.
- Follow of the live end and one history page load.
- The empty timeline note.

In scope for Slice 2:

- The row of a message from an agent thread: its sender, folded line and way to the sending thread.

Waiting after Slice 1:

- Thread details: a later part of this area, `07-projects-workspaces.md`, `19-git-and-checkpoints.md`, `24-usage-accounting.md`, `25-observability-and-policy.md`.
- Rich Markdown extras, citations, overview strip, find, command output panels and rewind: later parts of this area, `08-desktop-shell-and-frame.md`, `10-thread-creation-and-composer.md`, `19-git-and-checkpoints.md`, `21-conversation-context.md`.
- Plan cards and context cards: `05-provider-engine.md`, `10-thread-creation-and-composer.md`, `21-conversation-context.md` and a later part of this area.
- Child approvals: `12-requests-and-approvals.md`, `13-thread-operations-and-status.md` and a later part of this area.
- Other activity items: request rows `12-requests-and-approvals.md`, subagent rows `13-thread-operations-and-status.md` and `04-orchestration-core.md`, notices `13-thread-operations-and-status.md`, MCP app cards `22-tool-gateway-and-secrets.md`.
- File read excerpts, diff views and tool panel actions: `16-work-panel-and-files.md`.
- History gaps, saved scroll position and new turn anchoring: a later part of this area, `02-wire-protocol.md` and `14-interface-state-and-sync.md`.

Outside this area:

- Thread status values: `13-thread-operations-and-status.md`. Thread row status labels and work time: `09-sidebar-and-threads.md`.
- Approval card, pending request card, request row, answers and stale notices: `12-requests-and-approvals.md`.
- Activity from the agent: `05-provider-engine.md`.
- Thread update channel, snapshots, updates, text chunks and history page: `02-wire-protocol.md`. Cursor handling, reconnect and thread view cache: `14-interface-state-and-sync.md`.
- Top bar frame, route and window title: `08-desktop-shell-and-frame.md`. Project icon and title: `07-projects-workspaces.md`.
- Composer and send: `10-thread-creation-and-composer.md`. Durable item records: `03-durable-state.md`. Thread list rows: `09-sidebar-and-threads.md`.
- Place, time and close of a notice: `08-desktop-shell-and-frame.md` B49 and B50.
- No outside protocol runs here. Areas 05 and 06 drive the Agent Client Protocol. Docs: https://agentclientprotocol.com/

## Actors

- Person. User who reads, scrolls, loads history and renames the title.
- Desktop app. Client that draws the header, rows, folds and controls.
- Server. Process that serves thread state and older history pages for the client.
- Orchestration core and provider engine. Server parts for item order and activity under areas 04 and 05.

## Terms

This spec uses the terms of `00-overview.md`, `02-wire-protocol.md`, `05-provider-engine.md` and `13-thread-operations-and-status.md`. It adds these local terms.

- Thread header. Top bar part with the thread title.
- Timeline row. One entry in the timeline.
- Tool row. A timeline row for a tool action, reasoning or error.
- Live end. Bottom edge of the timeline at the newest row.
- Follow state. Local app state with modes Following and Released.
- Streaming text. Partial assistant or reasoning text growing in place.
- History page. One older page from area 02. Older page token: its next page token.
- Folded row. A row hiding other rows of one run that expands on activation.

## Behaviour

### Thread header

- B1. The header shows the thread title. A server title change updates it at once, with no action of the person.
- B2. Double-click opens a rename field with the title selected.
- B3. Enter commits the field. Escape closes it and keeps the old title. Focus loss commits, except when focus moves to a button. That closes the field and keeps the old title.
- B4. Blank or whitespace title shows a warning notice and keeps the old title. An unchanged title sends nothing.
- B5. Rename needs the `state-operate` scope. Without it the title does not open. The app sends the Rename thread command of `09-sidebar-and-threads.md`.
- B6. A failed rename shows an error notice and keeps the old title.

### Timeline rows

- B7. Rows follow committed item order from the server. Each row is one message, tool row or folded row.
- B8. Sending adds a user row at the live end. The commit replaces it in place.
- B9. A user row shows You, its text with line breaks and its time on hover or focus. B37 replaces the name in Slice 2 for a message from an agent thread.
- B10. A user row shows its status mark on failure, cancellation or interruption.
- B11. An assistant row shows the assistant name and Markdown text. Basic Markdown covers paragraphs, headings, lists and code blocks.
- B12. A completed assistant message with no text shows an empty response note.
- B13. The final assistant message shows its time on completion. Another end status shows its status mark.
- B14. A reasoning item shows as a tool row with its thought text.

### Tool rows and folds

- B15. A tool row shows an icon and a label naming the command, changed file, read file, search, web query or tool.
- B16. A running tool row shows an active mark, a failed row a failure mark, and a stopped or declined row its end state.
- B17. Activating a tool row toggles its detail: input, output, changed paths or command text.
- B18. Consecutive tool rows of one run and attempt fold under one folded row. The row summarizes actions with counts. Activation toggles the rows. A lone tool row shows alone.
- B19. A run ending with a final assistant message folds its tool rows and earlier messages under one folded row. The row shows the duration, or the stop and duration. Final assistant messages and failed tool rows stay visible.
- B20. Activating the folded row toggles hidden rows. A new run collapses the previous folded row. An interruption during a streaming turn opens the folded row.
- B21. A run still working or streaming does not fold. While a run works, a status row shows elapsed work time. Without a tool row or streaming reply, a thinking row shows a label. The label gives the provider start or wait state. It also gives the latest reasoning or assistant text line, or a fallback note that the agent works.
- B22. An error item from area 05 shows a tool row with its label and safe message.

### Streaming text

- B23. Assistant and reasoning text grows in place in its row with each step of `05-provider-engine.md` B133 to B141.
- B24. Streaming assistant text shows partial Markdown and no time. Completion clears the streaming flag, keeps the text and shows the time.

### Follow

- B25. An opened thread starts at the live end with follow on.
- B26. While follow is on, new rows and growing text keep the live end in view.
- B27. A scroll up or navigation away stops follow. New content then does not move the view.
- B28. Released keeps an at end flag. Reaching the live end from Released away moves to Following. Released at the end stays Released until the view leaves the end band and returns.
- B29. Follow off away from the live end shows a scroll to end control. Activating it scrolls to the end and starts follow.

### History page

- B30. With older items in the snapshot, the top shows a control to load older history.
- B31. The control requests one older page with its token through area 02. Scrolling near the top also requests the next page.
- B32. While a page loads, the control shows loading and the timeline ignores repeat requests.
- B33. On success page items merge before current rows in item order. Visible rows keep their place.
- B34. On success the app takes the new token and older items flag. No older items removes the control.
- B35. A failed load shows a notice that older history did not load. Rows stay and the control retries. Auto load waits.
- B36. A thread with no rows and no active run shows an empty note asking the person to send a message.

### Slice 2: Message from an agent thread

- B37. A user row for a message from an agent thread shows the title of the sending thread in place of the person label.
- B38. The row shows a generic name for an agent in three cases. The app does not know the sending thread, a person deleted it, or its title has only white space.
- B39. The row starts collapsed to one line. That line shows an icon, the sender name, a summary and a toggle. The summary takes the first nonblank line of the message text.
- B40. Activating the toggle opens the row and shows the message body. Activating it again closes the row.
- B41. The app keeps the open state in the row only and saves it nowhere. A row starts collapsed each time the app creates it.
- B42. An open row shows a control that opens the sending thread. Activating it opens that thread.
- B43. The row shows no control of B42 when the message names no sending thread. A closed row hides the control.
- B44. The first message that a tool caller sends with Create thread shows the same row.
- B45. The status mark of B10 stays the same on a row from an agent thread.

## States and transitions

Follow state holds Following or Released. Released keeps an at end flag. An open at the live end starts Following. Navigation away moves Following to Released at the end. Leaving the end band moves Released at the end to Released away from it. Reaching the live end from Released away moves to Following. Released at the end stays Released until it leaves the end band and returns. The scroll to end control moves Released to Following. Content growth keeps Following.

History load has four states. Hidden has no older items and no error. Ready shows the control. Loading runs one request and ignores repeats. Failed shows the notice and waits. Older items move Hidden to Ready. Activation or a top scroll moves Ready to Loading. Success moves Loading to Ready or Hidden. Failure moves Loading to Failed. Retry moves Failed to Loading.

Tool row states follow area 05 status. Pending or waiting shows the label. Running shows an active mark. Completed clears it. Failed shows a failure mark. Interrupted, cancelled or declined shows the end state.

## Data

All fields are visible.

### Thread header

- Title. Text, required. From the thread record. Shown in the header.

### Message row

- Message id, role, text. Text, required. Role is user or assistant. Text shows.
- Streaming. Boolean, required. True while assistant text arrives.
- Created at and updated at. Timestamps, required. Row time and update time.
- Run id. Text, optional. Owning run.
- Maker and sending thread id. From `04-orchestration-core.md` B101 to B103. They select the row of an agent thread.

### Activity item

Record fields belong to `03-durable-state.md`. Slice 1 kinds: messages, reasoning, file change, command, search, web search, other tool call and error.

- Status. Text, required. Pending, running, waiting, completed, failed, interrupted or cancelled.
- Label. Text, required. From title, command, path, search or tool name. Shown on the tool row.
- Detail. Text or object, optional. Shown when expanded.

### Follow state

- Mode. Text, required. Following or Released. Local app state.
- At end. Boolean, required while Released. True when the view shows the live end.

History page fields belong to `02-wire-protocol.md`: items, next cursor and has older items.

## Messages and protocols

Field names and encoding belong to `02-wire-protocol.md`, `05-provider-engine.md` and `13-thread-operations-and-status.md`. This area adds no wire message.

- Thread snapshot and updates. Server to client on the thread update channel of area 02. Snapshot carries rows and the older page token. Updates change rows. Area 14 applies snapshots, updates, cursors and reconnect.
- Text chunk. Server to client on the thread update channel of area 02. Content: target kind, target id, offset, chunk text and final mark. Area 14 applies chunks.
- History page call. Client to server through area 02. Sends thread id and older page token. Reply: items, next cursor and has older items. This area decides when to ask and how to merge.
- Rename thread command. Client to server. Same as `09-sidebar-and-threads.md`. Content: thread id and trimmed title. Reply: commit cursor or error. Needs `state-operate`.
- Title updates. Server to client on the catalog stream and thread update channel under areas 02 and 09.
- No outside protocol runs here. Areas 05 and 06 drive the Agent Client Protocol. Docs: https://agentclientprotocol.com/

## Errors and edge cases

- E1. Empty timeline shows the empty note.
- E2. Bad rename title. Blank or whitespace shows a warning notice. Unchanged sends nothing. Old title stays.
- E3. Rename without `state-operate`. Title does not open. A direct command fails with `scope-denied`.
- E4. Rename fails. Error notice and old title.
- E5. A server title change updates the header at once.
- E6. Completed assistant message with no text shows the empty response note.
- E7. A failure, cancellation or interruption ends a message. The row keeps its text and status mark.
- E8. Send fails before server acceptance. The optimistic row leaves. Area 10 restores the text when the composer stayed empty. With new draft content it keeps that draft and offers a copy action for the failed text.
- E9. A queued message shows when its run starts. Area 10 shows the queue meanwhile.
- E10. Unknown event or item kind. The app skips it. Areas 02 and 14 own the cursor.
- E11. Text chunk with no target or wrong offset. The app requests a fresh snapshot under area 14 B21. The syncing note shows.
- E12. Older page load fails for any cause, including unknown thread or bad token under area 02 E13 or E14. Notice shows, rows stay, control retries. Auto load waits.
- E13. Older page reply arrives after a newer snapshot replaced its token. The app drops the page.
- E14. Older page has no items and no next token. Control goes away and rows stay.
- E15. Thread deleted or missing. Area 14 drops the view and area 08 returns home. The timeline closes.
- E16. Connection not ready. Rows stay and area 14 shows its connection state and syncing note.
- E17. Follow off with new content. View stays and the scroll to end control stays.
- E18. A person deleted the sending thread. The row shows the generic name of B38, its text and the control of B42. Activating the control follows `08-desktop-shell-and-frame.md` B17 for a deleted thread.

## Acceptance criteria

- A1. (B1, E5) Header title and live title update.
- A2. (B2, B3, B4, E2) Rename Enter, Escape, focus loss, focus to a button, blank and unchanged title.
- A3. (B5, B6, E3, E4) Rename scope and failure. Check command, notice, old title and `scope-denied`.
- A4. (B7, B8, B9, B10, E7, E8, E9) Messages while idle, failed and queued. Check order, optimistic row, author, breaks, time, status mark and queue row.
- A5. (B11, B12, B13, B14, E6) Assistant text, Markdown, empty text, reasoning and status mark. Check rows, time and note.
- A6. (B15, B16, B17, B18, B19, B20, B21, B22) Tool rows and folds. Check labels, marks, expansion, folds, thinking row and error row.
- A7. (B23, B24, E11) Streaming text. Check growth, streaming clear, time and resync.
- A8. (B25, B26, B27, B28, B29, E17) Follow, scroll up, return and scroll to end control.
- A9. (B30, B31, B32, B33, B34, B35, E12, E13, E14) Older history. Check control, scroll trigger, loading, merge, position, token, end, failure, stale and empty page.
- A10. (B36, E1) Empty thread shows the note.
- A11. (E10, E15, E16) Unknown update, delete while open and dropped connection. Check skip, close and kept rows.
- A12. (B37, B38, B39, B40, B41, B42, B43, B44, B45, E18) Check the row from an agent thread. Check sender names and generic names, folded line, toggle, state reset and status mark. Check a thread that an agent made with no first message, then a person sends its first message and that row shows no agent. Check the sending thread control and the deleted thread case.

## Open questions

- Q1. How much tool row detail belongs to Slice 1? Owner lane: spec lane for areas 11 and 16. Blocking requirement: B17. Current default: text detail and expand. Status: open.
- Q2. Does Slice 1 load the next older page near the top too? Owner lane: spec lane for areas 11 and 02. Blocking requirement: B31. Current default: both triggers. Status: open.
- Q3. Does Slice 1 fold a finished run under a folded row? Owner lane: spec lane for area 11. Blocking requirement: B19. Current default: yes, as baseline. Status: open.
