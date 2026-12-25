# 11 Conversation timeline

## Purpose

This area shows the open thread. It owns the thread header, timeline rows, streaming text, follow and older history paging.

## Scope and out of scope

In scope for Slice 1:

- Thread header with title.
- Inline title rename.
- Timeline rows for user messages, assistant messages and tool activity.
- Marks in the text of a message, web links, path references and copy controls.
- Streaming assistant and reasoning text.
- Follow of the live end and one history page load.
- The text column, the plan row, the row of an interrupted run and the control that opens a file diff.
- The empty timeline note.

In scope for Slice 2:

- The row of a message from an agent thread: its sender, folded line and way to the sending thread.
- Links to a thread, the row of a read thread and the failure mark of a tool result.

Waiting after Slice 1:

- Thread details: a later part of this area, `07-projects-workspaces.md`, `19-git-and-checkpoints.md`, `24-usage-accounting.md`, `25-observability-and-policy.md`.
- Rich Markdown extras wait for a later part of this area. They are pictures, formulas, diagrams, footnotes, note boxes and boxes for a marked insight. They are also raw HTML and links to a place in the same message.
- Citations, overview strip, find, command output panels and rewind: later parts of this area, `08-desktop-shell-and-frame.md`, `10-thread-creation-and-composer.md`, `19-git-and-checkpoints.md`, `21-conversation-context.md`.
- The card of a proposed plan and context cards: `05-provider-engine.md`, `10-thread-creation-and-composer.md`, `21-conversation-context.md` and a later part of this area.
- Child approvals: `12-requests-and-approvals.md`, `13-thread-operations-and-status.md` and a later part of this area.
- Other activity items: request rows `12-requests-and-approvals.md`, subagent rows `13-thread-operations-and-status.md` and `04-orchestration-core.md`, the stop notice `13-thread-operations-and-status.md`, a notice that an agent sends `05-provider-engine.md`. MCP app cards: `22-tool-gateway-and-secrets.md`.
- File read excerpts, diff views and tool panel actions: `16-work-panel-and-files.md`.
- History gaps and new turn anchoring: a later part of this area, `02-wire-protocol.md` and `14-interface-state-and-sync.md`.
- More controls in the timeline wait for a later part of this area. They are the mark on a message that steered a run and the retry control of an interrupted run. They are also the menu of a link or path reference, the copy forms of a table and the run control of a code block.
- The short label of a command without the shell that wraps it: a later part of this area.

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
- Activity note. The row at the end of a run in work that says that the agent starts or works.

## Behaviour

### Thread header

- B1. The header shows the thread title. A server title change updates it at once, with no action of the person.
- B2. Double-click opens a rename field with the title selected.
- B3. Enter commits the field. Escape closes it and keeps the old title. Focus loss commits, except when focus moves to a button. That closes the field and keeps the old title.
- B4. Blank or whitespace title shows a warning notice and keeps the old title. An unchanged title sends nothing.
- B5. Rename needs the `state-operate` scope. Without it the title does not open. The app sends the Rename thread command of `09-sidebar-and-threads.md`.
- B6. A failed rename shows an error notice and keeps the old title.

### Timeline rows

- B7. Rows follow committed item order from the server. `04-orchestration-core.md` B116 to B119 give this order. Each row is one message, tool row or folded row.
- B8. Sending adds a user row at the live end. The commit replaces it in place. When the server puts the message into the queue, the row goes away and the list of `10-thread-creation-and-composer.md` B23 shows the message.
- B9. A user row shows its text with line breaks, and its time on hover or focus. The heading of the row is You. Only a screen reader gets this heading, and the screen shows no name. B37 replaces the name in Slice 2 for a message from an agent thread.
- B10. A user row shows its status mark on failure, cancellation or interruption.
- B11. An assistant row shows Markdown text. The heading of the row is the name of the app. Only a screen reader gets this heading, and the screen shows no name. Basic Markdown covers paragraphs, headings, lists and code blocks. B48 and B49 give the other marks.
- B12. A completed assistant message with no text, or with white space only, shows an empty response note. It shows no row when its run has another assistant message that has a text or still grows. This is baseline behaviour.
- B13. The final assistant message shows its time on completion. Another end status shows its status mark.
- B14. A reasoning item shows as a tool row with its thought text.

### Tool rows and folds

- B15. A tool row shows an icon and a label naming the command, changed file, read file, search, web query or tool. The place of the time of a tool row is a build choice.
- B16. A running tool row shows an active mark, a failed row a failure mark, and a stopped or declined row its end state. A row with the status interrupted or cancelled counts as stopped, unless it is a declined row. This is baseline behaviour.
- B17. Activating a tool row toggles its detail: input, output, changed paths or command text.
- B18. Consecutive tool rows of one run and attempt fold under one folded row. The row summarizes actions with counts. Activation toggles the rows. A lone tool row shows alone. The row of an approval request that ended joins such a group like a tool row. The counts leave out the rows of thoughts, except in a group of thoughts only. They leave out the rows of requests too, except in a group with no tool call. Four rows join no group, and each of them ends the group before it. They are the row of an error item of a failed turn, a waiting card, a plan row and a notice row. The name of the folded row tells a screen reader when the last row of its group is a failed or a declined call. The screen shows no mark for it. This is baseline behaviour. The height of an open group is a build choice.
- B19. An ended run folds its rows under one folded row. This row stands at the start of the run, directly below the message that started it. It shows the duration. For a run with the status interrupted, it also names the stop. The final message of the run stays visible. It is the last assistant message of the run that has a row, also when other rows stand below it. A run with no such message folds too. The row of an error item of a failed turn, the row of B64 and a notice row stay visible, each at its place. Three more rows stay visible when they stand below the final message. They are a failed row, the row of a declined call and the row of a plan item with the status running. A failed row and the row of a declined call join no group of B18 there, also when the folded row is open. All other rows of the run fold. So a failed call above the final message folds. A call below it folds when it ended well or when a stop ended it. In a run with no final message, a failed row, the row of a declined call and a running plan row fold too. This also holds for the last rows of the run. A run with no row to fold shows no folded row. This is baseline behaviour. In the baseline, some more messages stay visible too. One example is a long answer before a short last message. Another one is a message that some agents send beside their answer, and it never counts as the final message. This part waits for a later part of this area.
- B20. Activating the folded row toggles the hidden rows. When a newer run becomes the presented run of `13-thread-operations-and-status.md` B2, the folded row of the run before it closes. A run with the status interrupted folds later than the others. While it is the presented run, it has no folded row of B19. B18 holds for its rows then, with the exception of B19 for a failed row and a declined call below the final message. When a newer run becomes the presented run, the interrupted run folds, and its folded row is closed. This also holds after a new start of the app. A run that the server cancelled at a restart folds at once, like a completed run. This is baseline behaviour.
- B21. A run still working or streaming does not fold. While a run works, a status row shows the elapsed work time. It stands at the start of the run, directly below the message that started it. A message that the person sends into the running run does not move it. It goes away when the run ends. B76 and B77 say what the end of the run shows. This is baseline behaviour.
- B22. An error item from area 05 shows a tool row with its label and safe message.

### Streaming text

- B23. Assistant and reasoning text grows in place in its row with each step of `05-provider-engine.md` B133 to B141.
- B24. Streaming assistant text shows partial Markdown and no time. Completion clears the streaming flag, keeps the text and shows the time.

### Follow

- B25. An opened thread starts at the live end with follow on. When the person comes back to a thread that they left at another place, the thread shows this place again, with follow off. The folded rows and the tool rows that the person opened are open again too, also when the place was the live end. B41 stays as it is for a row from an agent thread. The app keeps this for the 100 threads that the person left last, and only until it quits. This is baseline behaviour.
- B26. While follow is on, new rows and growing text keep the live end in view.
- B27. A scroll up or navigation away stops follow. New content then does not move the view.
- B28. Released keeps an at end flag. Reaching the live end from Released away moves to Following. Released at the end stays Released until the view leaves the end band and returns.
- B29. Follow off away from the live end shows a scroll to end control. Activating it scrolls to the end and starts follow. The words on the control are a build choice.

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

### Slice 1 clarification: Text column and message of the person

- B46. The rows of the timeline and the composer share one centred column. The column is at most 736 logical pixels wide. A margin of at least 48 logical pixels stays free at both sides. In a window less than 640 logical pixels wide, the margin is 12 logical pixels. This is baseline behaviour.
- B47. A message of the person stands at the right side of the column in a filled box. The box is at most 80 percent of the column wide. A message of the agent has no box. The text of the person shows the marks of B11 and B48 too, and each of its line breaks stays. A text with a height of 352 logical pixels or more folds to 176 logical pixels. A control then opens the whole text and folds it again. This is baseline behaviour.

### Slice 1 clarification: Marks, links and path references in a text

- B48. The text of a message also shows bold, italic and struck text, inline code, quotes, tables, task lists and horizontal rules. A table that is wider than the column scrolls sideways in its own box. The thought text of B14 shows the same marks. This is baseline behaviour. The app loads no picture for a text, because pictures wait. How a mark that waits shows until then is a build choice.
- B49. A code block shows the title that the text gives it, or else the name of its language. B68 and B69 say where both stand on the fence line. It colours the code when it knows the language. A long line wraps at first. A control of the block turns the wrap off and on. This is baseline behaviour.
- B50. A web link has an address that starts with `http:` or `https:`. A bare web address in the text is a web link too. A press on a web link opens its address in the default browser of the system. This is baseline behaviour. In the baseline, a link to a pull request, an issue, a thread or a media file opens inside the app. A setting can also change the target there. Both parts wait, so each web link of this slice opens in the browser.
- B51. A hint shows the full address of a web link before the press. It shows while the pointer is on the link and while the link has the keyboard focus. This is baseline behaviour. In the baseline, a link to a pull request or an issue shows a preview card in place of the hint. That card waits. The text of an agent is not trusted, so the hint lets the person compare the address with the words of the link.
- B52. An address that starts with `mailto:`, `irc:`, `ircs:` or `xmpp:` shows as a link, and a press on it opens nothing. The same holds for an address with no scheme that is no path under B56. A text with an address of any other scheme is no link, and only its words show. A link to a thread under B70 is no such text. An address that starts with `file:` is the one exception under B53. This is baseline behaviour. In the baseline, an address that starts with `#` goes to a place in the same message. An address with the scheme of a known editor opens this editor. Both parts wait.
- B53. A path reference in a text is one of three things. It is inline code whose whole text is a path. It is a Markdown link whose address is a path or starts with `file:`. It is an absolute path in the plain text, up to the next white space. Such a path has a known top folder or a Windows drive, and a file name at its end. An absolute path that ends with a line such as `:12` counts too. A code block holds no path reference. This is baseline behaviour.
- B54. Inline code is a path when it has one of these forms. It starts with `./`, `../`, the home marker or a Windows drive such as `C:\`. It starts with `/` and has a known top folder such as `/home`, a line number or a file name at its end. It has a separator or a line number, and its last part is a file name. A file name has an ending such as `.rs`, or it is a known name such as `Makefile`. A Windows drive counts only when the server can open such a path, as on Windows. This is baseline behaviour. The lists of known names are a build choice.
- B55. Inline code is no path in these cases. It holds white space. It starts with a host name, an address scheme or an environment variable. Its last part is a version number. The name holds `#` or `?`. One part of it is only `...`, for folders that the text leaves out. It is only a root, such as `/`, `../` or `C:\`. Two more cases hold for a path that does not start with `./`, `../`, the home marker, a drive or `/`. It ends with a separator, or it holds one of the characters `&`, `'`, `,`, `!`, `%` and `=`. This is baseline behaviour. The baseline takes some absolute paths with white space, and this exception is a build choice.
- B56. The address of a Markdown link is a path in the cases of B54. A file name alone and each relative path with a separator are a path too. Such an address can hold white space. This is baseline behaviour.
- B57. A path can end with a line. The forms are `:12`, `:12:3`, `:12-20`, `#L12` and `#L12-L20`. A form with `#` can also hold columns, such as `#L12C5` or `#L12C5-L14C2`. The first line of the form is the Line target of `16-work-panel-and-files.md` B14. This is baseline behaviour.
- B58. A path reference shows the file name and the line. When references of one message name different files with the same file name, each one also shows a part of its folder. A Markdown link whose words are no path shows its words. A hint shows the full path under the conditions of B51. This is baseline behaviour. The look of a path reference is a build choice.
- B59. A press on a path reference opens the file preview under `16-work-panel-and-files.md` B15. A relative path starts at the folder of the thread. `16-work-panel-and-files.md` B26, B27 and B43 to B51 say which files the server reads. For a refused path, the preview shows the error view of `16-work-panel-and-files.md` B23 and no content. This is baseline behaviour. `16-work-panel-and-files.md` E2 says what a reference to a folder shows. In the baseline, the app also searches the other project folders and the folders of the agent for a file that is not there. A press with the primary modifier opens the file in an editor there. Both parts wait.

### Slice 1 clarification: Copy, plan, interrupted run and file diff

- B60. The last message of the agent in a run has a control that copies it. The control shows after the run ended. A message with no text has no copy control. The copy holds the Markdown as the agent wrote it, and not the text as the person sees it. Each message of the person has such a control too, and its copy holds the text as the person typed it. The control shows on hover or focus of the row. After the copy it shows for a short time that the copy worked. This is baseline behaviour.
- B61. Each code block has a control that copies its code. The copy leaves out the fence lines and the last line end. The control then shows for a short time that the copy worked. This is baseline behaviour. When the system refuses this copy, the baseline shows no notice. A notice here is a build choice.
- B62. The person can select text in the timeline and copy it. In the baseline, this copy holds the selected text as Markdown and as formatted text. The form of this copy is a build choice.
- B63. A plan item of `05-provider-engine.md` B25 shows as one row, at the place of its first update. The row gives the number of done steps, the number of all steps and the text of the current step. The current step is the running step, or the first pending step when none runs. When all steps are done, the row gives the two numbers only. A plan item with no step shows its row too, also after a first update with no step. This row gives the numbers 0 and 0, and activating it does nothing. When the agent removes the plan, the row stays with its last steps. Activating the row shows all steps, each with its state. The row joins no folded row of B18, and B19 says when it folds with the ended run. This is baseline behaviour.
- B64. When a run ends with the status interrupted, the timeline shows a row at the end of this run. The row has a stop mark and names the interruption. B19 does not fold it. This is baseline behaviour. The row also says who stopped the run, a person or an agent. For an agent it shows the reason that this agent gave. The run record of `03-durable-state.md` holds both.
- B65. The open row of a file change has one control for each changed file. The files are the list of `05-provider-engine.md` B213. An item with no list has no such control. The control shows the path of its file as the card of `12-requests-and-approvals.md` B3 does. `12-requests-and-approvals.md` B31 holds for this text too. So a character that a screen does not draw cannot hide or turn a part of the name. The control opens the one-file diff tab of `16-work-panel-and-files.md` B30 for this file. The words of the control say that the diff shows the changes of this file since the last commit. They never say that it shows the changes of this step. This is a rule of Raktar Code, not baseline behaviour. In the baseline, one control of the row opens the change of this tool call. That view waits for `16-work-panel-and-files.md`. The baseline shows a path below the project folder in a shorter form, which begins with the name of this folder.
- B66. The command text of a tool row shows an ASCII control character by its control picture of Unicode, such as `U+241B` for an escape character. Tab, line feed and carriage return stay white space. Each other character stays as it is, also when a screen does not draw it. This is baseline behaviour. Only a card and the control of B65 show such a character by its name, under `12-requests-and-approvals.md` B31. Docs: https://www.unicode.org/charts/PDF/U2400.pdf.

### Slice 1 clarification: Notice row

- B67. A timeline item of the kind notice shows as a row of its own with a mark and its text. The restart notice of `04-orchestration-core.md` B120 has a warning mark. B18 and B19 do not fold the row. It has no control, and it stays in the history. This is baseline behaviour. The look of the row is a build choice. A notice that an agent sends can have another mark, and it waits. The notice of `05-provider-engine.md` B210 has a warning mark too. This mark is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Language and title of a code block

- B68. The first word of the fence line is the language of the code block. With no word there, the name of the language is text. The title comes from the rest of the line. It is the value of a field `title`, `file` or `filename`, such as `title=src/main.rs`. The letter case of the field name does not matter. The value stands in double quotes, in single quotes or without quotes up to the next white space. An empty or blank value in quotes does not count. The first field with a value that counts wins. With no such field, the title is the first word of the rest that has the form of a file name. This is baseline behaviour.
- B69. A word has the form of a file name when it ends with a dot and an extension of letters or digits. Its other characters are letters, digits, `_`, `@`, `.`, `/` and `-`. It can start with `./` or `../`. So an absolute path, a path with a backslash and a name with no extension are no title. A fence line can hold only a path. This path is the language then, so the block has no title. The head of the block shows the path as the name of the language, and the code has no colours. This is baseline behaviour.

### Slice 2: Links to a thread and rows of the tool endpoint calls

- B70. A link to a thread is a Markdown link whose address names an environment id and a thread id. The replies of `22-tool-gateway-and-secrets.md` hold such a link, and an agent can write it into its answer. The form of the address is a build choice, and it is no web address. This is baseline behaviour. In the baseline, a client outside the app gets a web address in its place. An old form of the link names the thread id only. Both parts wait.
- B71. The app shows a link to a thread as a control with the title of this thread. When it does not know the title, the control shows the words of the link. A press opens the thread in its own environment. This is baseline behaviour.
- B72. The control of B71 opens nothing in two cases. The environment has no such thread, for example because a person deleted it. The app does not know the environment of the link. The control then looks different. A hint says that the thread is no longer there when the link names the environment of the message. When the link names another environment, the hint says that the thread stands on another machine. This is baseline behaviour.
- B73. The tool row of a call of `show_thread` names the thread that the agent read by its title. The words of the row give the state of the read: running, completed, failed, declined or stopped. A press on the title opens the thread. While the read runs, the title is plain text, and a press on it opens nothing. When the app does not know the title, the row shows the label of the tool. This is baseline behaviour.
- B74. The result of a call can say that the call failed, with the error flag of a tool result or with an error object. The tool row then shows the failure mark of B16, also when the agent reports the call as completed. This is baseline behaviour.

### Slice 1 clarification: Scroll keys of the timeline

- B75. While the composer has the keyboard focus, Page Up and Page Down scroll the timeline by about one page. They do so when the text in the composer cannot scroll further in this direction. A held key scrolls on without a stop, and faster after a short time. With an empty composer, Home goes to the start of the thread, and End goes to the live end. With a text in the composer, these two keys move the text cursor. A modifier key or an open text composition turns this rule off. Home first loads the older history under B31. Page Up and Home stop follow under B27, and End starts it as in B29. This is baseline behaviour. The speed of the scroll is a build choice. `08-desktop-shell-and-frame.md` B67 holds while the focus is in the timeline.

### Slice 1 clarification: Activity at the end of a run

- B76. While a run works, the last row of the run shows its present activity. The row of a tool call does so while the call runs. It also does so after the call ended well, until the next item comes. The same holds for the row of a thought, as soon as the thought has a text. Such a row has the active mark of B16. The closed row of a thought shows its heading or its first sentence there. A thought with no end of a sentence shows its whole text. In each other case an activity note stands at the end of the run. Examples are a run with no item yet and a thought with no text yet. Others are the time after a finished text of the agent and after a failed, a declined or a stopped call. This is baseline behaviour.
- B77. No activity note shows while a reply streams, while an approval request waits for the person and after the agent ended its turn. The note names the start of the agent while the agent program starts and until the agent starts the turn. With an agent program that runs already, the note says at once that the agent works. It says the same after the start of the turn. It gives no line of a thought or of an answer. The words are a build choice. This is baseline behaviour. The baseline also has a display that hides all tool rows. There the note gives the newest line of a thought or of an answer. This display waits for a later part of this area. The note for a wait on subagents and the steps of a slow start that some agents report wait too.
- B78. The tool rows at the end of a run in work fold under B18 too. Their folded row shows the last running item, or else the last item, in place of a summary. For a running call, for a call that ended well and for a thought, this is the active row of B76. For a declined or a stopped call, the row shows the end state of the call, and the activity note stands below it. When the group holds a thought, the heading or the first sentence of the last thought stands above a call. After a failed call, the activity note is the folded row of this group. A press on the note shows all rows of the group, also the failed one. This is baseline behaviour.

### Slice 1 clarification: Fold of a run with a second message of the person

- B79. The person can send a message into a running run under `04-orchestration-core.md` B19 and B20. The row of this message stays visible when the run folds. It splits the fold when the run has a row of the agent above it. The folded row of B19 then holds only the rows above this message, and it still shows the duration of the whole run. It shows also when only the rows below the message fold. The rows below the message fold under a second folded row, directly below the message. This row shows the time from the message to the end of the work below it. For the last part, the stop of the run counts as this end too. In the baseline, a call that ended well counts with its start only. Which of the two the app takes is a build choice. With no row to fold below the message, there is no second folded row. Each further message splits the fold again. Messages next to each other split it once, below the last one. Each folded row opens on its own, and B25 holds for each one. A newer run closes only the first folded row of the run under B20. This is baseline behaviour.
- B80. Under `04-orchestration-core.md` B20, such a message replaces the attempt in work. The rows of the old attempt then fold at once under one folded row of their own, also while the run works. This row stands at the place of the first of these rows, and it says that a message cut this work. Activating it toggles the rows. A notice row stays outside of it. When the run folds under B19, its folded row hides this row too. The row shows again when the person opens the folded row of the run. A run that failed shows no such row. This is baseline behaviour. The words of the row are a build choice. The app finds the rows of the old attempt by the attempt id in the activity item record of `03-durable-state.md`, which is a build choice too. In the baseline, an old attempt that ended with a complete answer has no such row either, and its answer stays visible. This part waits for a later part of this area.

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

Record fields belong to `03-durable-state.md`. Slice 1 kinds: messages, reasoning, file change, command, search, web search, other tool call, plan, notice and error.

- Status. Text, required. Pending, running, waiting, completed, failed, interrupted or cancelled.
- Label. Text, required. From title, command, path, search or tool name. Shown on the tool row.
- Detail. Text or object, optional. Shown when expanded.
- Changed files. List of text, optional, for a file change only. Each entry is a path under `05-provider-engine.md` B213. The open row shows one control for each entry under B65.
- Steps. List, required for a plan item. Each step has a text and a state, which is pending, running or completed. Shown in the open plan row.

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
- E6. A completed assistant message with no text shows the empty response note, except in the case that B12 names.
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
- E19. The system refuses the copy of a message. The app shows an error notice with the reason. This is baseline behaviour. The place of this notice is a build choice.

## Acceptance criteria

- A1. (B1, E5) Header title and live title update.
- A2. (B2, B3, B4, E2) Rename Enter, Escape, focus loss, focus to a button, blank and unchanged title.
- A3. (B5, B6, E3, E4) Rename scope and failure. Check command, notice, old title and `scope-denied`.
- A4. (B7, B8, B9, B10, E7, E8, E9) Messages while idle, failed and queued. Check order, optimistic row, heading, breaks, time, status mark and queue row.
- A5. (B11, B12, B13, B14, E6) Assistant text, Markdown, empty text, reasoning and status mark. Check rows, time and note.
- A6. (B15, B16, B17, B18, B19, B20, B21, B22) Tool rows and folds. Check labels, marks, expansion, folds, activity note and error row.
- A7. (B23, B24, E11) Streaming text. Check growth, streaming clear, time and resync.
- A8. (B25, B26, B27, B28, B29, E17) Follow, scroll up, return and scroll to end control. Scroll up in a long thread, open a tool row and open another thread. Come back. Check the same place, the open row and follow off.
- A9. (B30, B31, B32, B33, B34, B35, E12, E13, E14) Older history. Check control, scroll trigger, loading, merge, position, token, end, failure, stale and empty page.
- A10. (B36, E1) Empty thread shows the note.
- A11. (E10, E15, E16) Unknown update, delete while open and dropped connection. Check skip, close and kept rows.
- A12. (B37, B38, B39, B40, B41, B42, B43, B44, B45, E18) Check the row from an agent thread. Check sender names and generic names, folded line, toggle, state reset and status mark. Check a thread that an agent made with no first message, then a person sends its first message and that row shows no agent. Check the sending thread control and the deleted thread case.
- A13. (B9, B11, B46, B47) Send a short message and wait for an answer. Check that the screen shows no name at the two rows and that a screen reader gets both headings. Check that the message stands at the right in a box and that the answer has no box. Make the window 1,600 logical pixels wide. Check that the column and the composer are 736 logical pixels wide. Make the window 639 logical pixels wide. Check a margin of 12 logical pixels at both sides. Send a message of 60 lines. Check that it shows 176 logical pixels of its text. Open it and check the whole text.
- A14. (B48, B49, B61, B62) Let the agent send a text with each mark of B48 and a code block with a language. Check each mark. Check that a wide table scrolls in its own box. Check that the code has colours and that a long line wraps. Turn the wrap off. Check that the long line stays one line. Copy the code. Check that the clipboard holds no fence line and no last line end. Select a part of the text and copy it. Check that the clipboard holds this part. Let the agent send a picture with a web address. Check that the app sends no request to this address.
- A15. (B50, B51, B52) Let the agent send a link whose words name another address than its real one. Move the pointer to the link. Check that the hint shows the real address. Move the keyboard focus to the link and check the same hint. Press the link. Check that the browser of the system opens the real address. Let the agent send a link with `mailto:` and one with `javascript:`. Press the first one. Check that nothing opens. Check that the second one is no link.
- A16. (B53, B54, B55, B56, B57, B58, B59) Use a project with a file `src/main.rs` of 20 lines. Let the agent send inline code with `src/main.rs:12`, `./notes`, `Makefile:3`, `example.com:8080`, `1.2.3` and `$HOME/a.txt`. Check that the first three are path references and that the others are not. Press the first one. Check that the preview opens at line 12. Let the agent send a Markdown link to `docs/guide.md` with other words. Check that the reference shows these words and that its hint shows the full path. Let the agent send two references with the same file name in two folders. Check that each one shows a part of its folder. Press a reference to a missing file. Check that the preview shows the error view. Let the agent write `/tmp/report.md` in a plain sentence. Check that it is a path reference. Let the agent send a path in a code block. Check that it is no reference.
- A17. (B60, E19) Start a run with two messages of the agent. Check that no message of the agent has a copy control while the run works. Let the run end. Check that only the last message has the control. Copy it. Check that the clipboard holds the Markdown source. Copy a message of the person. Check that the clipboard holds the typed text. Let the system refuse a copy. Check the error notice.
- A18. (B63, B64, B65, B66) Let the agent send a plan with four steps and then an update with one done and one running step. Check one row with the numbers 1 and 4 and the text of the running step. Open it and check the state of each step. Let all steps be done. Check that the row shows the two numbers only. Let the agent send an update with no step. Check that the row stays at its place and shows the numbers 0 and 0. Press it. Check that nothing opens. Let an agent send a plan with no step as its first update. Check that a row with the numbers 0 and 0 shows. Stop a run. Check the row with the stop mark at the end of this run. Start another run. Check that this row stays. Let the agent change two files in one tool call. Open its row. Check two controls. Check that their words name the last commit. Press the second one. Check that the diff tab shows the second file. Let the agent change a file whose name holds the character `U+202E`. Open its row. Check that the control shows `U+202E` in the place of this character. Let the agent run a command whose text holds an escape character. Check that the row shows the control picture of this character.
- A19. (B18, B19, B67) End the server by force while an agent works with tools, and start it again. Check that the notice row stands alone at the end of the run. Send a new message. Check that the notice row still shows.
- A20. (B49, B68, B69) Let the agent send a code block with the fence words `rust title=src/main.rs`. Check that the head shows `src/main.rs`. Check that the code has colours. Send one with `rust lib.rs file=src/main.rs`. Check that the head shows `src/main.rs`. Send one with `rust ./src/lib.rs`. Check that the head shows `./src/lib.rs`. Send one with `rust /src/lib.rs`. Check that the head shows the language. Send one with `src/main.rs` only. Check that the head shows this path. Check that the code has no colours. Send one with no word. Check that the head shows the name text.
- A21. (B52, B70, B71, B72) Let an agent write a link to a thread of its environment into its answer. Check that the control shows the title. Press it. Check that the thread opens. Delete the thread. Check that the control opens nothing. Check that its hint says that the thread is no longer there. Let the agent write a link with an environment id that the app does not know. Check that the control opens nothing. Check that its hint names another machine.
- A22. (B16, B64, B73, B74) Let an agent read another thread with `show_thread`. Check that the row names this thread by its title. Press the title. Check that the thread opens. Let a call end with the error flag while the agent reports it as completed. Check the failure mark. Let an agent stop a run with a reason. Check that the row at the end of the run names an agent and shows the reason. Let a person stop a run. Check that the row at its end names a person.
- A23. (B75) Open a thread that is longer than three windows and has older history. Keep the focus in the empty composer. Press Page Up two times. Check that the timeline moves by about one page each time and that follow is off. Press Page Down one time. Press Home. Check that the older history loads and that the first message shows. Press End. Check that the live end shows. Send a message that gives a long answer. Check that the new text of the agent stays in view. Type a word and press Home. Check that only the text cursor moves. Press Page Up with this word in the composer. Check that the timeline moves. Hold Shift and press Page Up. Check that the timeline stays.
- A24. (B16, B18, B21, B76, B77, B78) Let an agent start slowly and then think. Check that the activity note shows first and that it names the start of the agent. Check that it then says that the agent works. Check that the row of the thought takes its place when the thought has a text. Check that this row shows the first sentence. Let the agent run a command that ends well, and let it wait after this. Check that one row shows the command with the active mark and the first sentence of the thought above it. Press this row. Check that it opens and shows one row for the thought and one row for the command. Press it again. Check that these two rows go away. Let the agent run a command that fails. Check that the activity note takes the place of the row. Press the note. Check that it shows the failed command. Let the agent write a text, end it and go on. Check that no activity note shows while the text grows and that it shows after its end. Let the agent ask for an approval. Check that no activity note shows while the card waits. Check that the note never shows a line of the thought or of the text. Send a message into the running run. Check that the row with the work time stays below the first message the whole time. Check that this row goes away when the run ends. Send one more message. Check that the note says at once that the agent works.
- A25. (B12, B18, B19, B20, B22, B63) Let an agent run a command that fails and write a text. Let it run a command that ends well and write a second text. Then let it run a command that ends well, one that fails and one that the person declines, and end its turn. Check that one folded row stands below the message of the person and gives the duration. Check that only the second text, the failed command and the declined command show below it, as three rows. Open the folded row. Check that every row shows at its place, also the first failed command. Let an agent run two commands and end its turn with no text. Check that only the folded row shows below the message of the person. Let an agent ask to run a command, decline it, and let the agent end its turn with no text. Check that only the folded row shows here too. Open it, and open the group that shows then. Check that the row of the request and the row of the command show. Let an agent end its turn with a text only. Check that no folded row shows. Let an agent write a text, run a command and send an empty message. Check that the text stays the final message and that no empty response note shows. Let an agent write a text, send its first plan with an open step and end its turn. Check that the plan row stays visible below the text. Do the same with a plan that has no step. Check that its row stays visible too. Let an agent run a command, and let its turn end with an error item. Check that the row of the error stays visible beside the closed folded row, with its label and its safe message. Let an agent run two commands, and stop the run. Check that the two commands show under B18 and that no folded row gives the duration. End the app and start it again. Check that the thread shows the same. Send a new message. Check that the stopped run folds when the new run starts, and that its folded row names the stop and the duration. Let an agent ask for two approvals, and approve them. Check that the rows of the requests and of the calls stand in one group and that its counts leave out the requests.
- A26. (B79, B80) Let an agent run a command, and send a message into the run while a second command runs. Check that the two commands fold at once under one row and that this row says that a message cut the work. Let the agent run a third command, write a text and end its turn. Check that a folded row with the duration of the whole run stands below the first message. Check that the second message shows below it. Check that a second folded row with a shorter time comes next, and then the text. Open the second folded row. Check that the third command shows and that the first folded row stays closed. Open the first folded row. Check that it shows the row of the cut work. Open this row. Check that it shows the first two commands. Repeat the run and send two messages, one directly after the other. Check that only one folded row stands below the second message. Repeat it with an agent whose run fails after the message. Check that no row says that a message cut the work.

## Open questions

- Q1. How much tool row detail belongs to Slice 1? Owner lane: spec lane for areas 11 and 16. Blocking requirement: B17. Current default: text detail and expand. Status: answered. Answer: the detail that B17 names.
- Q2. Does Slice 1 load the next older page near the top too? Owner lane: spec lane for areas 11 and 02. Blocking requirement: B31. Current default: both triggers. Status: answered. Answer: yes. B31 names both triggers.
- Q3. Does Slice 1 fold a finished run under a folded row? Owner lane: spec lane for area 11. Blocking requirement: B19. Current default: yes, as baseline. Status: answered.
