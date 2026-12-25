# 04 Orchestration core

## Purpose

The orchestration core decides thread, run, attempt and turn state for one environment. It accepts create thread, send message, stop and retire commands. In Slice 2 it also takes create thread, send message and stop from a tool caller. It records committed changes through durable state and asks the provider engine to run turns.

## Scope and out of scope

In scope for Slice 1:

- Create thread and send message for one project and one configured provider.
- The run and attempt lifecycle for one message.
- Basic queue and steer for a message sent while a run is active.
- The place of each message and activity item in the timeline of its thread.
- Stop of active work.
- Retire a thread after its turn ends.
- Run, attempt and turn state, and recovery after a server restart.

In scope for Slice 2:

- Create thread, send message and stop thread from a tool caller.
- The permission limit of a tool caller.
- The repeat id of a tool caller.
- The mark of the maker of a thread, message and run.

Waiting after Slice 1, in this area:

- Fork and lineage parent links: `21-conversation-context.md`.
- Subagents and companion threads: `13-thread-operations-and-status.md` and a later part of this area.
- Automatic retirement rules: later part of this area, `09-sidebar-and-threads.md` and `20-pull-requests-and-issues.md`.
- Queue reorder: a later part of this area. Queue edit and remove: `13-thread-operations-and-status.md`.
- The two commands for messages on hold, one for the whole queue and one for one queued message: a later part of this area.
- Complex follow-up actions: later part of this area. Checkpoints: `19-git-and-checkpoints.md`. Pull request refresh: `20-pull-requests-and-issues.md`. Title refresh: `13-thread-operations-and-status.md`. Short text task: later `05-provider-engine.md`.
- Retry, provider recovery and provider switch: a later part of this area and `21-conversation-context.md`.
- Automatic continuation after restart: a later part of this area.
- Archived threads: `13-thread-operations-and-status.md`.
- Model options, model aliases, favorite models and hidden models: `06-provider-onboarding.md`.
- Live questions from a tool caller: `12-requests-and-approvals.md`.
- The delivery rules for a provider with active steering or without restart steering. Wait with more providers, `05-provider-engine.md` and a later part of this area.
- The wait limit of a queued run and the restart choice. Wait with more providers, `05-provider-engine.md` and a later part of this area.
- Interrupt of one run from a tool caller: later part of this area.
- Retire thread and the answer to a request by a tool caller: later part of this area.
- One call from a tool caller that creates several threads: a later part of this area and of `22-tool-gateway-and-secrets.md`.
- A new worktree for a thread created by a tool caller: `07-projects-workspaces.md` and `22-tool-gateway-and-secrets.md`.

Outside this area:

- Provider worker, conversation, ACP and turns: `05-provider-engine.md`.
- Queued follow-up action rules: `03-durable-state.md`.
- Request cards, answers and stale notices: `12-requests-and-approvals.md`.
- Wire encoding, scopes and errors: `02-wire-protocol.md`.
- Composer and drafts: `10-thread-creation-and-composer.md`.
- Projects, workspaces and worktrees: `07-projects-workspaces.md`.
- Thread list: `09-sidebar-and-threads.md`. Status labels and notices: `13-thread-operations-and-status.md`. Timeline: `11-conversation-timeline.md`.
- Provider onboarding and models: `06-provider-onboarding.md`.
- Retirement and restart settings: `15-settings-and-preferences.md`.
- The tool endpoint, tool names, tool input and output, and the session tool credential as a record: `22-tool-gateway-and-secrets.md`.
- The issue and life of the session tool credential: `05-provider-engine.md`.

## Actors

- Person. Desktop app user who sends commands and reads thread state.
- Client. Program that speaks the wire protocol. The desktop app is first.
- Server. One process for one environment. Its orchestration core decides state and commits commands.
- Orchestration core. Server part that owns thread, run, attempt and turn state.
- Provider engine. Server part that drives turns under `05-provider-engine.md`.
- Durable state. Server part that stores commands, events and projections under `03-durable-state.md`.
- Tool caller. Agent thread of this environment that calls a tool of the tool endpoint.
- Outside tool clients do not take part in this area.

## Terms

This spec uses the terms of `00-overview.md`. It adds these local terms.

- In-flight run. A run in preparing, starting or running state.
- Steer restart. A new attempt that replaces the active attempt in the same run.

## Behaviour

### Create thread

- B1. A client creates a thread with the Create thread command and the `state-operate` scope.
- B2. The Create thread command carries an optional thread id, a project id and a nonblank title. It also carries configured provider, model, permission mode, work style and an optional first message. First message fields: text and optional message id.
- B3. The server allocates a thread id when absent. The reply carries the thread id, thread projection, commit cursor and a repeat flag.
- B4. With a first message, the server commits the thread and first run together. The run starts in preparing and moves to starting when its workspace is ready. Without one, the thread has status idle and no run. The text of the first message has the limit of B8. The server refuses a longer text together with the whole command, so it creates no thread and no run. This is baseline behaviour.
- B5. A new thread starts in the project workspace folder from `07-projects-workspaces.md`.
- B6. The reply reports commit, not provider completion.

### Send message

- B7. A client sends a message with the Send message command and the `state-operate` scope. Content is a thread id, message id, text and a delivery choice of automatic, queue or steer.
- B8. The server refuses text over 120,000 characters before commit. A refusal changes nothing. The limit counts UTF-16 code units of the message text. The server trims nothing in a message of a person and nothing in the first message of a new thread. B68 trims the text that a tool caller sends to a thread, before the count. The baseline counts a citation with its full quoted text. Citations wait for `11-conversation-timeline.md`.
- B9. The server refuses a send to an unknown or deleted thread. A refusal changes nothing. B126 names one more refusal.
- B10. A thread has one in-flight run at a time. A message on a thread with no in-flight run starts a run in starting. The run uses the thread provider, model, permission mode and work style.
- B11. A new run has one active attempt in pending state. When the provider turn starts, attempt and run become running under `05-provider-engine.md`.
- B12. The reply reports commit, not provider completion.
- B13. Each thread shows one status. `13-thread-operations-and-status.md` owns the status values and how the server derives them from runs.
- B14. When a provider turn ends, the run and active attempt take the status completed, failed, interrupted or cancelled.
- B15. When the provider engine fails to start a turn, the run and attempt end failed with its error item.

### Queue

- B16. While an in-flight run exists, a message with queue choice or automatic intent that cannot steer becomes a queued run. It has a pending attempt and status queued.
- B17. The server starts queued runs in send order when no in-flight run remains and the queue is not held. The run moves from queued to starting.
- B18. Stop holds queued runs. A held queued run does not start on its own. A later user message releases the hold. When no run is in flight, the run of this message starts at once. The released runs start after it under B17. This is baseline behaviour.

### Steer

- B19. A steer on a thread with a running provider turn joins that run. With active steering, it joins the active turn and attempt.
- B20. With interrupt and restart support, a steer replaces the active attempt. The old attempt becomes superseded and a new attempt starts in the same run.
- B21. A steer before the provider turn runs waits as a queued run. The server tries to join it when the turn starts. When the message joins the run, its own queued run ends as cancelled.
- B22. A steer to a run that Stop reached fails and changes nothing. During a running provider turn, a steer to a provider that cannot steer becomes a queued message when the provider accepts queued messages. It fails otherwise. Before the provider turn starts, a steer to that provider fails. With no active run, a steer starts a new run.

### Stop

- B23. A client stops a thread with the Stop thread command and the `state-operate` scope. Content is a thread id. The reply reports commit.
- B24. Stop targets the latest in-flight run. When its provider turn runs, the server asks the provider engine to stop it under `05-provider-engine.md` B28. Run and attempt end interrupted with it.
- B25. Stop cancels pending approval requests under `05-provider-engine.md` B40. `12-requests-and-approvals.md` B18 says what the timeline shows then.
- B26. Before the provider turn starts, Stop ends run and attempt interrupted at once and cancels the turn start action.
- B27. Stop keeps queued messages and holds them under B18. Stop with no in-flight run succeeds and changes no run status.

### Retire thread

- B28. A client retires a thread with the Retire thread command and the `state-operate` scope. Content is a thread id. The reply reports commit.
- B29. The server requires no in-flight run, no queued user message and no pending approval request. It also requires no awaited command or monitor, subagent or background task. When one of these blocks the command, the reply is HTTP 409 `conflict` with `details.reason` of `retire-blocked`. The form of this reply is a build choice.
- B30. Retirement sets the retired flag true and records the retired time. The thread leaves the active list and stays readable by thread id. `02-wire-protocol.md` B209 says which retired threads a catalog snapshot holds.
- B31. Retirement requests release of the thread provider worker under `03-durable-state.md` Q1 and `05-provider-engine.md` B11.
- B32. Retiring an already retired thread succeeds and keeps its retired time.
- B33. A valid Send message returns a retired thread to the active list before the run starts.

### Recovery

- B34. On server start, recovery cancels an in-flight run with its active attempt and turn. A user starting run that never reached a provider turn is the exception. Only cancelled runs add a restart notice.
- B35. Recovery returns that exception run to the queue in a held state. Queued user messages stay queued and held.
- B36. On server start, pending approval requests expire under `05-provider-engine.md` B41 and area 12.
- B37. Recovery and run work follow the queued follow-up action rules of `03-durable-state.md` B22 to B26 and Q1.

### Slice 2: Commands from a tool caller

- B38. A tool caller sends Create thread, Send message and Stop thread through the tools of `22-tool-gateway-and-secrets.md`.
- B39. A tool caller cannot send Emergency stop, as in the baseline. Retire thread and the answer to a request by a tool caller wait for a later part of this area.
- B40. The server takes a command from a tool caller only when the thread of the tool caller has an in-flight run.
- B41. The in-flight run of B40 must use the same configured provider as the session tool credential of the tool caller.
- B42. The state rules of B40 and B41 also hold when the target thread is the thread of the tool caller.
- B43. The server refuses a command that fails B40 to B42 and changes nothing. The refusal says that the tool caller has no active run on its configured provider.

### Slice 2: Permission limit of a tool caller

- B44. The permission modes from narrow to wide are Ask first, Accept edits, Routine actions and Unrestricted. `05-provider-engine.md` B195 says how a thread runs when its provider does not support its mode.
- B45. The work styles from narrow to wide are Plan only and Normal work.
- B46. The permission limit of a tool caller is the permission mode and work style of the thread of the tool caller at the check. The provider of this thread can lack support for its permission mode. The thread then runs as Ask first under `05-provider-engine.md` B195, and the limit is Ask first too. This last rule is a rule of Raktar Code, not baseline behaviour. The baseline takes the stored mode.
- B47. Create thread from a tool caller gives the new thread a permission mode and work style equal to or narrower than the permission limit. A named permission mode that the provider of the new thread does not support fails the command, and the server creates nothing. This last rule is baseline behaviour.
- B48. Send message and Stop thread from a tool caller act only on a permitted target thread. The target permission mode and work style must be equal to or narrower than the permission limit. The check takes the stored permission mode and work style of the target thread, also when its provider does not support this mode. The thread of the tool caller itself is always a permitted target. This is baseline behaviour.
- B49. The server refuses a target thread with a wider permission mode or work style and changes nothing. The refusal names the target thread, its modes and the permission limit of the tool caller.
- B50. A refusal under B49 creates no approval request.
- B51. The server checks the permission limit of Send message and Stop thread before the command and again under the thread lock at commit. B107 states the checks of Create thread.
- B52. When a person raises the mode of the target thread between the checks of B51, the server refuses the command at commit and changes nothing. The refusal names the target thread and its new modes. It says that they are above the permission limit of the tool caller.
- B53. A refusal under B52 records no rejected command id under `03-durable-state.md` B37, so a later try checks again.
- B54. Create thread from a tool caller with no permission mode or work style inherits both from the thread of the tool caller. The new thread gets the permission mode of the limit in B46. So a thread whose provider does not support its mode passes on Ask first. This last rule is a rule of Raktar Code, not baseline behaviour.
- B55. Create thread from a tool caller can name a permission mode or work style wider than the permission limit. The server then refuses the command and creates nothing.
- B107. The server checks the permission limit of Create thread from a tool caller before the command and again at commit. The second check uses the modes that the thread of the tool caller has at commit. This is a rule of Raktar Code, not baseline behaviour. For a new thread, the baseline checks this limit one time, before the command.
- B108. The second check of B107 also holds for a mode or a work style that the new thread inherits under B54. It also holds for the commit of a repeat that adds a first message under B93. The baseline already makes a second check for such a repeat.
- B109. A person can make the modes of the thread of the tool caller narrower between the two checks. When the new thread is then above the permission limit, the server refuses the command at commit and creates nothing. The refusal names the modes of the new thread and the permission limit.
- B110. A refusal under B109 records no rejected command id under `03-durable-state.md` B37, so a later try checks again.
- B111. The second check of B51 uses the modes that both threads have at commit. The baseline uses the new modes of the target thread, but it keeps the permission limit of the first check. The new permission limit at commit is a rule of Raktar Code, not baseline behaviour.

### Slice 2: Create thread by a tool caller

- B56. Create thread from a tool caller with no project id uses the project of the thread of the tool caller. The tool caller may name another project.
- B57. The new thread of B56 uses the workspace folder of its project. A new worktree waits for a later part of this area.
- B58. Create thread from a tool caller names an unknown or deleted project. It fails and creates nothing.
- B59. Create thread from a tool caller needs a title. The new thread takes its first nonblank line. A blank title fails under E4.
- B60. With a first message, Create thread from a tool caller commits the thread, message and first run together under B4. Without a first message, the thread has status idle and no run. A first message with no nonblank text counts as no first message.
- B61. Create thread from a tool caller with no configured provider and no model takes both from the thread of the tool caller.
- B62. The tool caller can name a configured provider and a model together. The provider can be the provider of its own thread or another one.
- B63. A call that names only a configured provider or only a model fails validation and creates nothing.
- B64. A named model must be in the model list of the chosen configured provider, with exactly the same id. Otherwise the call fails and creates nothing.
- B65. Create thread from a tool caller fails under E3 when the configured provider is unknown or disabled. When the provider is not ready for another reason, the run fails under B15.
- B66. A new thread from a tool caller is a top-level thread with no parent thread link and no fork link. It stands on its own.

### Slice 2: Send message by a tool caller

- B67. Send message from a tool caller carries a target thread id, nonblank text, a delivery choice and an optional repeat id. The delivery choice is automatic, queue or steer.
- B68. The server trims white space at both ends of the text. Blank text fails validation and changes nothing. Text over 120,000 characters fails as B8.
- B69. Send message from a tool caller with no delivery choice uses automatic.
- B70. The reply to Send message from a tool caller names the outcome: started, queued or steered. It also names the message and the run.
- B71. On a thread with no in-flight run, an automatic message and a queue message start a new run under B10.
- B72. On a thread with an in-flight run, an automatic message and a queue message become a queued run under B16.
- B73. A steer message needs a running provider turn. It replaces the active attempt under B20. When the thread has no in-flight run, or its provider turn does not run yet, the call fails and changes nothing. The steer of a person waits or starts a run in these cases (B21, B22).
- B74. When Stop has reached the run, an automatic message becomes a queued run, and a steer message fails.
- B75. When Stop holds the queue, the server holds a new queued run from a tool caller under B18.
- B76. A message from a tool caller does not release a held queue under B18. A new run it starts leaves held queued runs held.
- B77. When a run completes with no stop request, the server releases the held queued runs from tool callers. It does so only when that run is the latest run of the thread. This check ignores queued runs and runs that a cancellation ended before their start. Held queued messages from a user stay held.
- B78. A pending approval request on the target thread does not block Send message from a tool caller by itself. The delivery rules of this section apply.
- B79. A valid Send message from a tool caller to a retired thread returns it to the active list. This happens before the run starts, as in B33.
- B80. A tool caller may send to its own thread.

### Slice 2: Stop thread by a tool caller

- B81. Stop thread from a tool caller carries a thread id and an optional reason. It serves the stop of the thread under B23 to B27. The baseline has a second form that interrupts one run, and a call with no choice uses that form. The second form waits for a later part of this area.
- B82. Stop thread from a tool caller follows B23 to B27. It holds queued runs and cancels pending approval requests. It ends a run whose provider turn has not started at once, as in B26.
- B83. Stop thread from a tool caller marks that an agent made the stop. It includes the reason when the caller gives one.
- B84. Stop thread from a tool caller with no in-flight run succeeds and changes no run status. The reply names no run and says no active run.
- B85. Stop thread from a tool caller on a running provider turn reports the interrupted run and reports a stop request. The run ends interrupted when the provider turn ends.
- B86. A tool caller may stop its own thread.

### Slice 2: Repeat id of a tool caller

- B87. A repeat id is optional on Create thread, Send message and Stop thread from a tool caller.
- B88. The server trims white space at both ends of a repeat id. It must be nonblank and at most 256 characters. A bad repeat id fails validation and changes nothing.
- B89. The server keys a repeat id by the session tool credential of the tool caller and the call kind. Two credentials or two call kinds may use the same id without conflict.
- B90. With no repeat id, every call is a new call and no repeat result returns.
- B91. A repeat with the same repeat id, call kind and target returns the first result and does no second work. B93 holds the one exception.
- B92. A repeat of Send message or Stop thread with the same repeat id and a changed target thread fails as a conflict and changes nothing.
- B93. A repeat of Create thread with the same repeat id and another project fails and creates nothing. Other changed fields return the first result after B95. One case does more. When the first call carried no first message and the repeat carries one, the server commits that message and starts a run. The reply then names the new run.
- B94. A repeat of Send message or Stop thread with the same repeat id and other changed fields returns the first result after B95. The server ignores the changed fields.
- B95. Every repeat passes the checks of B40 to B50 and B55 before the first result returns.
- B96. A repeat that arrives while the first call runs returns the first result and does no second work.
- B97. A repeat after a failed call follows `03-durable-state.md` for stored rejections. When the server refused the first call and stored no rejection, it checks the repeat as a new call.
- B98. A repeat after a server restart follows `03-durable-state.md`. A new session tool credential has a new repeat id scope, so its same repeat id is a new call.
- B99. Once the server commits a command from a tool caller, its events, state changes and queued follow-up actions stay.
- B100. The committed work of B99 stays when the run of the tool caller ends. It also stays when a person stops, retires or deletes the thread of the tool caller. It also stays when the session tool credential ends during the call.

### Slice 2: Mark of a tool caller

- B101. A thread made by a tool caller keeps a mark that an agent made it through the tool endpoint.
- B102. A message from a tool caller keeps a mark that an agent sent it through the tool endpoint. It also keeps the id of the thread that sent it.
- B103. A run points to its user message, which carries the mark. The provider turn receives the message mark, including the id of the thread that sent it.
- B104. Every client that can read the thread sees the mark of B101 to B103.
- B105. The agent of the target thread gets a mark line before the message text. The mark line names the sending thread and says an agent sent it, not the user. It gives the id of this thread in quotation marks and never its title. A blank line separates the mark line and the text.
- B106. A command must stay at the start of the text. So the agent gets the text alone, with no mark line, in two cases. In the first case the text starts with a slash. In the second case it starts with a currency sign, such as `$`, and a name follows at once. The name holds letters, digits, colons, hyphens or underscores, and at least one letter. White space before the slash or the sign does not count.

### Slice 1 clarification: Limits of the inputs

- B112. The table of input limits in Data gives the bounds of this area that no other rule states. A length counts UTF-16 code units.
- B113. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B114. An input with no maximum length or with the entry None has no bound of its own, as in the baseline.
- B115. A thread title has at most 1,000 characters, at create and at rename. A model has at most 128 characters. Both count after the trim. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound for a title or a model that a client sends. A title from a tool caller has the bound of `22-tool-gateway-and-secrets.md`. No model of the model list is longer, because `06-provider-onboarding.md` B25 has the same bound.

### Slice 1 clarification: Place of a message in the timeline

- B116. Each timeline item has one place in the order of its thread. Runs stand in the order in which they started. Inside a run, a new item comes after each item that the run already has. `05-provider-engine.md` B210 names the one item with another place. It keeps this place when its text or its status changes. A late item of an older run stays with its run, so it comes before the message of the next run. This is baseline behaviour.
- B117. A queued message has no timeline item while it waits. A client reads its text from the queued message of the run record in `03-durable-state.md`. `10-thread-creation-and-composer.md` B23 says where the app shows it. When its run starts, the server writes the item of the message as the first item of the run. So the message comes after all items of each run that started before. This holds also for a newer run that started while the message was on hold. Such a queued run gets a new ordinal at its start, the next one of the thread. So the ordinals keep the order of the starts. This is baseline behaviour.
- B118. A run that goes back to the queue under B35 keeps the item of its message, and its run record has the queued message again. The timeline leaves the item out while the run waits. An edit of the message changes the item too. When the run starts again, the item stands at this new start, after all items of each run that started before. After a removal under `13-thread-operations-and-status.md` B32 it stays out of the timeline. This is baseline behaviour.
- B119. A steer under B20 gets its item in the same commit as the new attempt. The item belongs to the run that goes on. It comes after each item that the run has then, so an answer that the agent had begun stays above it. The items of the new attempt come after it. A message that waits under B21 gets its item when it joins the run. This is baseline behaviour.

### Slice 1 clarification: Restart notice

- B120. The restart notice of B34 is a timeline item of the kind notice. It is the last item of the cancelled run. Its text says that the server restarted before the work was done. `11-conversation-timeline.md` B67 gives its row. A queued run gets no such item, and a run that goes back to the queue under B35 gets none. This is baseline behaviour. The words are a build choice.
- B121. After an orderly stop of the server, the person finds the same result. The server cancels each run in flight and gives it this notice. The text can say that the server stopped. This is baseline behaviour. The server can write this at the stop or at the next start, as a build choice.

### Slice 1 clarification: Commands for an unknown or deleted thread

- B122. A command that names an unknown thread fails and changes nothing. This holds for each command of this area, of `09-sidebar-and-threads.md` and of `13-thread-operations-and-status.md`. This is baseline behaviour. The error has the tag `not-found` and `details.reason` of `unknown-thread`, as a build choice.
- B123. On a deleted thread, Stop thread succeeds and changes nothing. The tool `halt_thread` looks for the thread first, so it fails there under `22-tool-gateway-and-secrets.md` E27. Delete thread succeeds too. The thread then keeps its deleted time and gets a new updated time. Emergency stop succeeds with the outcome released. Each other command fails as in B122. This is baseline behaviour.

### Slice 1 clarification: Choices of a thread

- B124. The thread record of `03-durable-state.md` holds four choices: the provider, the model, the permission mode and the work style. Create thread sets them, and each run takes them from there under B10. In Slice 1 only the permission mode can change later. The baseline can change the other three too, and this part waits.
- B125. A client changes the permission mode with the Set thread permission mode command and the `state-operate` scope. Content is a thread id and a permission mode. A provider turn keeps the mode that the thread had when this turn started. Each turn that starts after the change uses the new mode. This holds for a run that has not started its first turn yet, for a new attempt under B20 and for a queued run. This is baseline behaviour.

### Slice 1 clarification: Used message id

- B126. A message id names one message of the environment. The server refuses Send message and Create thread with a first message when another message has this id already. This holds for each thread, also when that message waits in the queue, joined a run as a steer or belongs to an ended run. The refusal has the tag `conflict`, and it changes nothing. A repeat of the same command id is no such case, and `03-durable-state.md` B17 and B18 hold for it. This is a rule of Raktar Code, not baseline behaviour. In the baseline the second message takes the place of the first one.

### Slice 1 clarification: Items not yet ended in a cut run

- B127. A run that the server cancels under B34 or B121 can have items of the agent that are not yet ended. An item not yet ended has the status pending, running or waiting. The server gives each of them the status cancelled. This holds for a tool call, for a text of the agent that still grows and for a plan. The item keeps its place, its text and its output. The text then no longer counts as growing. The steps of a plan keep the states that the agent sent last. This is baseline behaviour.

## States and transitions

Thread states:

- Active. Not retired and in the active list.
- Retired. Left the active list and keeps history.

Thread transitions:

- New to Active on create.
- Active to Retired on accepted Retire thread command.
- Retired to Active on valid Send message.
- Retired to Active on valid Send message from a tool caller.

Run states in Slice 1: queued, preparing, starting, running, completed, interrupted, failed and cancelled.

Run transitions:

- New run: queued behind an in-flight run, or starting on an idle thread.
- New run: preparing on Create thread with a first message.
- Preparing to starting when workspace is ready.
- Queued to starting when no run works and the queue is not held.
- Starting to running when the provider turn starts.
- Starting or running to completed, failed, interrupted or cancelled on turn end.
- Running to starting on steer restart.
- Preparing or starting to interrupted on Stop before provider turn start.
- Queued to cancelled when area 13 removes the message.
- In-flight run to cancelled on restart recovery under B34.
- Waiting and rolled back wait for `19-git-and-checkpoints.md` and `21-conversation-context.md`.

Attempt states: pending, running, completed, interrupted, failed, cancelled and superseded.

Attempt transitions:

- New attempt to pending when the server creates the run or on steer restart.
- Pending to running on provider turn start.
- Pending to interrupted on Stop before provider turn start.
- Pending or running to completed, failed, interrupted or cancelled on turn or run end.
- Running to superseded on steer restart.
- Each run has one active attempt. Ordinals start at one and increase on each steer restart.

Turn:

- Each attempt has one current provider turn. Turn states and transitions belong to `05-provider-engine.md`. Attempt and run take its terminal state.

## Data

Record fields in `03-durable-state.md` stay there. This area defines the Thread retirement fields and the Attempt record. All fields below are visible to clients.

### Thread

- Status. Text, required. Thread status from `13-thread-operations-and-status.md`.
- Retired. Boolean, required. True after retirement.
- Retired at. Timestamp, optional. Retirement time. Null while active.

### Attempt

- Attempt id. Text, required. Unique id.
- Run id. Text, required. Owning run.
- Ordinal. Positive integer, required. Try number in the run. Starts at one.
- Status. Text, required. One of pending, running, completed, interrupted, failed, cancelled or superseded.
- Reason. Text, required. Initial or steer restart.
- Provider conversation id. Text, required. Provider conversation from `05-provider-engine.md` bound to the attempt.
- Started at and completed at. Timestamps, optional. Start and end time.

### Slice 2: Tool caller mark

These fields are visible to clients. A tool caller sets the maker to agent.

- Maker. Text, required, visible. One of `user`, `agent` or `system`. The thread and the message carry this field.
- Sending thread id. Text, optional, visible. The id of the thread that sent a tool caller message. A tool caller message carries this field. A run carries this mark through its user message.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Create thread, Send message, Stop thread, Retire thread and Set thread permission mode: each thread id, project id and message id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Create thread: title | Client | 1 to 1,000 characters after the trim. The server does not cut the title. | Blank text fails under E4. A longer title fails with `invalid-request`. |
| Create thread: configured provider | Client | After the trim, 1 to 64 characters. The first character is a letter. Others are letters, digits, underscores or hyphens. | Fails validation with `invalid-request` under `02-wire-protocol.md` E6. |
| Create thread: model | Client | 1 to 128 characters after the trim. | Fails with `invalid-request`. |
| Create thread: text of the first message. Send message: text | Client | At most 120,000 characters in the count of B8. A blank text passes, as in the baseline. The app sends none under `10-thread-creation-and-composer.md` B17 and E1. | Fails with `invalid-request` under E6. |
| Number of queued messages of one thread and number of threads of one project | Client | None | No refusal. |
| Set thread permission mode: permission mode | Client | One of the modes of B44. | Fails with `invalid-request`. |

## Messages and protocols

Wire encoding, scopes and error tags belong to `02-wire-protocol.md`. Field names belong to Raktar Code. Each command needs the `state-operate` scope.

- Create thread: client to server. Content: fields from B2. Reply: thread id, projection, repeat flag and commit cursor.
- Send message: client to server. Content: fields from B7. Reply: commit cursor.
- Stop thread: client to server. Content: thread id. Reply: commit cursor.
- Retire thread: client to server. Content: thread id. Reply: commit cursor.
- Set thread permission mode: client to server. Content: thread id and permission mode. Reply: commit cursor.
- Turn start, turn stop and request answer: orchestration core to provider engine. Follow `05-provider-engine.md`.
- Queued follow-up action: orchestration core to durable state. Follow `03-durable-state.md`.

### Slice 2: Tool caller calls

- Create thread from a tool caller: tool endpoint to orchestration core. Content: the project, title, permission mode, work style, configured provider, model and optional first message. It also carries the thread and the configured provider of the tool caller and the optional repeat id. Reply: thread id, optional run id, status or a refusal.
- Send message from a tool caller: tool endpoint to orchestration core. Content: the target thread id, text, delivery choice and optional repeat id. It also carries the thread and the configured provider of the tool caller. Reply: message id, run id, delivery outcome or a refusal.
- Stop thread from a tool caller: tool endpoint to orchestration core. Content: the target thread id and optional reason. It also carries the thread and the configured provider of the tool caller and the optional repeat id. Reply: run id or none, status or a refusal.
- The way the tool endpoint passes these messages to the orchestration core is a build choice of Raktar Code.
- The tool endpoint and the input and output of each tool belong to `22-tool-gateway-and-secrets.md`.

No outside protocol runs in this area. The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/ The Model Context Protocol belongs to area 22. Docs: https://modelcontextprotocol.io/specification

## Errors and edge cases

- E1. Create thread names an unknown project. It fails and changes nothing.
- E2. Create thread names an existing thread id. It fails and leaves it unchanged.
- E3. Create thread names an unknown or disabled configured provider. It fails and changes nothing.
- E4. Create thread has a blank title. It fails validation and changes nothing.
- E5. Send message names an unknown or deleted thread. It fails and creates nothing.
- E6. The text of Send message or of a first message exceeds 120,000 characters in the count of B8. The command fails before commit and creates nothing.
- E7. A steer to a provider that cannot steer fails during a running provider turn when the provider does not accept queued messages. It also fails before the provider turn starts. It changes nothing. A steer to a run that Stop reached fails and changes nothing.
- E8. Stop arrives during a running provider turn. The reply reports commit and the run stays running until the turn ends interrupted. A stop timeout follows `05-provider-engine.md` E5.
- E9. Stop arrives before the provider turn starts. Run and attempt become interrupted at once. The reply reports commit.
- E10. Stop arrives with no in-flight run. It succeeds and no status changes.
- E11. Retire arrives with an in-flight run. It fails and the thread stays active.
- E12. Retire arrives with a queued user message. It fails and the message stays queued.
- E13. Retire arrives with a pending approval request. It fails and the request stays pending.
- E14. Retire arrives on a retired thread. It succeeds and keeps the retired time.
- E15. Send message arrives on a retired thread. The thread returns to the active list and the message runs under B33.
- E16. Server restart cuts an in-flight run and a pending approval request. Run, attempt and turn become cancelled. B127 says how the items of the run end. The request expires. Queued messages stay held.
- E17. A client repeats a command id. The stored result returns under `03-durable-state.md`. No duplicate work appears.
- E18. Offline: no case.
- E19. A tool caller command finds an invalid caller state. The state is no in-flight run or a run on another configured provider. It fails with the refusal of B43 and changes nothing.
- E20. A tool caller command finds the thread of the tool caller missing or deleted. It fails as an unknown thread and changes nothing.
- E21. Create thread from a tool caller names an unknown or deleted project. It fails and creates nothing.
- E22. Create thread from a tool caller names only a configured provider or only a model. Or it names a model that is not in the model list of the chosen configured provider. It fails and creates nothing.
- E23. Create thread from a tool caller names a permission mode or work style wider than the permission limit. It fails and creates nothing.
- E24. Send message from a tool caller has blank text or text over 120,000 characters. It fails validation and changes nothing.
- E25. Send message from a tool caller uses a steer choice on a thread with no running provider turn. It fails and changes nothing.
- E26. Send message from a tool caller uses a steer choice on a run that Stop reached. It fails and changes nothing.
- E27. Send message or Stop thread from a tool caller reaches a target thread with wider modes. The same holds when a person raises target modes before commit. It fails and changes nothing. The same holds when a person makes the modes of the thread of the tool caller narrower before commit.
- E28. A repeat id is blank or over 256 characters. It fails validation and changes nothing.
- E29. A repeat id on Send message or Stop thread names a thread other than the target of the stored command id. It fails as a conflict and changes nothing.
- E30. A repeat of Create thread with the same repeat id names another project. It fails and creates nothing.
- E31. Send message or Stop thread from a tool caller names an unknown or deleted target thread. It fails and changes nothing.
- E32. The permission limit of a tool caller gets narrower between the two checks of B107. A new thread above it fails at commit, and the server creates nothing. A later try checks again.

## Acceptance criteria

- A1. (B1, B2, B3, B5, E1, E2, E3, E4) Create with valid fields and no first message. Try bad project, duplicate id, disabled provider and blank title. Check scope, reply and errors.
- A2. (B4, B6) Create with a first message. Check one commit, preparing to starting and a commit-only reply.
- A3. (B4, B7, B8, B9, B12, E6) Send valid text, overlong text and a message to a bad thread. Send a text of 120,000 and of 120,001 code units. Send a text with characters of two code units. Check scope, reply and errors. Create a thread with a first message of 120,001 code units. Check that the command fails and that the catalog shows no new thread.
- A4. (B10, B11, B13, B14, B15) Send to an idle thread. Check starting, pending to running, one status per thread, run fields and each turn ending.
- A5. (B16, B17) Send into an active run with queue choice and automatic intent. Check queued runs, order and start after completion.
- A6. (B19, B20, B21, B22, E7) Steer with active steering and interrupt restart. Check same run, new attempt, superseded attempt, queued steer and failures.
- A7. (B18, B23, B24, B25, B26, B27, E8, E9, E10) Stop a running run, a starting run and an idle thread with queued messages. Check reply, interrupted states, request cancel and queue hold. Confirm a send releases it. Check that the run of this send starts first and that the older queued run starts after it.
- A8. (B28, B29, B30, B31, B32, B33, E11, E12, E13, E14, E15) Retire with each blocker and with none. Check the refusal and its reason under B29, retired fields, active list removal, history, worker release, repeat retire and reactivation.
- A9. (B34, B35, B36, B37, E16) Restart during work with a pending request and a queued message. Check cancelled work, notice, expired request, hold and action rules.
- A10. (E17) Repeat one command id. Check stored result and no duplicate work.
- A11. (B38, B39, B40, B41, B42, B43, E19, E20) Send each open command and each closed command from a tool caller. Check caller state on own and other thread, failure reply and no change.
- A12. (B44, B45, B46, B47, B48, B49, B50, E27) Check mode and work style order. Check the limit on create, send and stop. Check wider target refusal and no approval request.
- A13. (B51, B52, B53, E27) Check the limit before command and again at commit. Raise target mode between checks. Check refusal, no change and no stored rejection. Confirm a retry checks again.
- A14. (B54, B55, E23) Check inherited modes and wider named create modes.
- A15. (B56, B57, B58, E21) Check default project, chosen project, workspace folder and unknown project.
- A16. (B59, B60) Check required title, first line, blank title and with or without first message. Check a first message of white space only.
- A17. (B61, B62, B63, B64, B65, E3, E22) Check the default provider and model. Check a provider and model named together for the same and another provider. Check only a provider, only a model, a bad model id and a model in other case. Check bad provider and not-ready run failure.
- A18. (B66, B101, B102, B103, B104, B105, B106) Check top level thread, marks on thread, message and run, visibility and agent mark line. Check a slash command, a currency sign with a name, an amount such as `$20` and a space before the slash.
- A19. (B67, B68, B69, B70, B74, B80, E24, E26) Check send fields, trim, blank, overlong, default choice, outcomes, Stop reached and own thread.
- A20. (B71, B72, B73, E25) Check automatic and queue messages on idle and active threads. Check steer replaces the active attempt and fails with no running turn.
- A21. (B75, B76, B77, B78, B79) Check held queue, no release, pending approval and retired target. Check release after a clean latest run, and a later cancelled run before its start does not stop the release.
- A22. (B81, B82, B83, B84, B85, B86, E31) Check stop form, queue hold, request cancel, agent mark, no run, running run, own thread and unknown target.
- A23. (B87, B88, B89, B90, B91, B92, E28, E29) Check optional repeat id, trim, length, key scope, no id, same repeat and conflicting target thread.
- A24. (B93, B94, B95, B96, B97, B98, E30) Check project conflict, changed fields, checks on repeat, concurrent repeat, failed repeat and restart scope. Check that a repeat that adds a first message starts one run and names it in the reply.
- A25. (B99, B100) Check committed command stays after caller run ends, caller thread stop, retire or delete, and credential end during call.
- A26. (B107, B108, B109, B110, B111, E32) Make the modes of the thread of the tool caller narrower between the two checks. Do this for a named mode, for an inherited mode and for a repeat that adds a first message. Check that the server creates nothing and starts no run. Check that the refusal names the modes of the new thread and the permission limit. Check that a later try works with the new limit. Do the same for Send message and Stop thread.
- A27. (B112, B113) For each row with a size, a length, a count or a character set, send two values. Send one at the bound and one a step outside it. Check that the first one passes. Check that the second one has the result of its row and that nothing else changes.
- A28. (B114) Add many queued messages to one thread and many threads to one project. Check that the server takes them.
- A29. (B115) Create a thread with a title of 1,000 characters and of 1,001 characters. Do the same with a model of 128 characters and of 129 characters. Check that the bound itself passes this check. Check that each longer value gets `invalid-request` and creates no thread.
- A30. (B21, B116, B117, B119) Let an agent write two items in a run and send a message with the queue choice. Read the thread snapshot. Check that no item holds the text of this message. Check that the run record holds the text in its queued message. Let the agent write one more item and end the run. Check that the item of the message comes after this last one. Check that the run record has no queued message now. Let the agent begin an answer in the second run and steer it. Check that the item of the steer comes after this answer. Let the agent write more text into an older item. Check that this item keeps its place. Let the new attempt write. Check that its items come after the steer.
- A31. (B18, B21, B116, B117, B119) Queue a message and stop the run. Wait until the run has ended. Send another message. Check that its run starts at once. Let an item of the stopped run arrive now. Check that it stands before the new message. Let the new run end. Check that the queued run starts then. Check that its ordinal is now higher than the one of the newer run. Check that its message comes after all items of the newer run. Send a message, and steer before its provider turn starts. Let the turn start. Check that the item of the steer stands in this run. Check that the queued run of the steer has the status cancelled.
- A32. (B35, B118) Send a message and end the server by force before the provider turn starts. Start the server again. Check that the timeline shows no row for the message and that the list of the queue shows it. Edit the message in the queue. Send a second message and let both runs end. Check that the first message comes after all items of the second run. Check that it has the edited text. Do the first three steps again and remove the message from the queue. Check that the timeline shows no row for it.
- A33. (B34, B120, B121) End the server by force while an agent works, and start it again. Check that the run has the status cancelled. Check that its last row says that the server restarted. Restart the server once more. Check that this row is still there. Stop the server in order while an agent works. Start it again. Check that this run has the status cancelled and such a row.
- A34. (B122, B123) Send each command of a thread with an unknown thread id. Check that each one gets `not-found` and that nothing changes. Delete a thread that has a queued message. Send Stop thread for it. Check that it succeeds. Send Delete thread for it again. Check that it succeeds and that the deleted time stays. Send Emergency stop for it. Check the outcome released. Rename it, visit it, mark it unread, retire it, set its permission mode and send a message to it. Check that each one gets `not-found`. Edit its queued message and remove it. Check that each one gets `not-found`.
- A35. (B124, B125) Create a thread with the mode Ask first and let its run end. Set the mode Unrestricted and read the thread snapshot. Check that the thread record holds the new mode. Send a message. Check that its run asks for no approval. Set the mode Ask first while the agent works. Check that the turn in flight asks for no approval. Steer the run. Check that the new attempt asks for an approval. Queue a message, and set the mode Unrestricted before its run starts. Check that this run asks for no approval.
- A36. (B9, B126) Send a message and let its run end. Send another text with the same message id and a new command id. Check that the command gets `conflict`. Check that the timeline still shows the first text. Repeat the first command with its command id. Check that the reply is the stored one. Create a thread with a first message that has the used message id. Check that the command gets `conflict`. Check that the catalog shows no new thread. Steer a run that works. Send another text with the message id of the steer. Check that the command gets `conflict`.
- A37. (B8, B46, B48, B54, B68, B105) Give the thread of a tool caller the mode Routine actions with the local agent. Let it create a thread with the mode Accept edits. Check the refusal. Let it create one with the mode Ask first. Check that the thread exists. Let it create one with no named mode. Check that the new thread has the mode Ask first. Let it send a message to its own thread. Check that the message arrives. Let it send one to another thread with the mode Routine actions. Check the refusal. Send a message of a person with white space at both ends. Check that the thread holds it as sent. Send the same text from a tool caller. Check that the thread holds it with no white space at its ends. Check that the line before the text that the agent gets holds the id of the sending thread and not its title.
- A38. (B127) Let an agent start a command, send a plan with a running step and then write a part of an answer. End the server by force and start it again. Check that the items of the command, of the answer and of the plan have the status cancelled. Check that the answer keeps the text of its last step and no longer counts as growing. Check that the plan has the same steps as before. Do the same with an orderly stop of the server. Check the same results.

## Open questions

- Q1. Should Slice 1 continue a run cut by a server restart? Owner lane: spec lane for areas 04 and 15. Blocking requirement: B34. Current default: no continuation in Slice 1. Status: answered. Answer: no. B34 to B37 say what happens to the runs.
- Q2. Should a retired thread appear in the catalog snapshot before area 09 adds the retired section? Owner lane: spec lane for area 09. Blocking requirement: B30. Current default: retired threads leave the active list. Status: answered. Answer: yes, in a list of its own under `02-wire-protocol.md` B209 and B210. The sidebar shows no row for it.
- Q3. Does Slice 1 need a steer that replaces the attempt, or only queueing? Owner lane: spec lane for areas 04 and 10. Blocking requirement: B20. Current default: replacement attempt on interrupt and restart. Status: answered. Answer: a steer can replace the attempt, as B20 says. B19, B21 and B22 give the other cases.
