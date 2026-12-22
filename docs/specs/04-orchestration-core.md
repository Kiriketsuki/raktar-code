# 04 Orchestration core

## Purpose

The orchestration core decides thread, run, attempt and turn state for one environment. It accepts create thread, send message, stop and retire commands. In Slice 2 it also takes create thread, send message and stop from a tool caller. It records committed changes through durable state and asks the provider engine to run turns.

## Scope and out of scope

In scope for Slice 1:

- Create thread and send message for one project and one configured provider.
- The run and attempt lifecycle for one message.
- Basic queue and steer for a message sent while a run is active.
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
- Complex follow-up actions: later part of this area. Checkpoints: `19-git-and-checkpoints.md`. Pull request refresh: `20-pull-requests-and-issues.md`. Title refresh: `13-thread-operations-and-status.md`. Short text task: later `05-provider-engine.md`.
- Retry, provider recovery and provider switch: a later part of this area and `21-conversation-context.md`.
- Automatic continuation after restart: a later part of this area.
- Interrupt of one run from a tool caller: later part of this area.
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
- B4. With a first message, the server commits the thread and first run together. The run starts in preparing and moves to starting when its workspace is ready. Without one, the thread has status idle and no run.
- B5. A new thread starts in the project workspace folder from `07-projects-workspaces.md`.
- B6. The reply reports commit, not provider completion.

### Send message

- B7. A client sends a message with the Send message command and the `state-operate` scope. Content is a thread id, message id, text and a delivery choice of automatic, queue or steer.
- B8. The server refuses text over 120,000 characters before commit. A refusal changes nothing.
- B9. The server refuses a send to an unknown or deleted thread. A refusal changes nothing.
- B10. A thread has one in-flight run at a time. A message on a thread with no in-flight run starts a run in starting. The run uses the thread provider, model, permission mode and work style.
- B11. A new run has one active attempt in pending state. When the provider turn starts, attempt and run become running under `05-provider-engine.md`.
- B12. The reply reports commit, not provider completion.
- B13. Each thread shows one status. `13-thread-operations-and-status.md` owns the status values and how the server derives them from runs.
- B14. When a provider turn ends, the run and active attempt take the status completed, failed, interrupted or cancelled.
- B15. When the provider engine fails to start a turn, the run and attempt end failed with its error item.

### Queue

- B16. While an in-flight run exists, a message with queue choice or automatic intent that cannot steer becomes a queued run. It has a pending attempt and status queued.
- B17. The server starts queued runs in send order when no in-flight run remains and the queue is not held. The run moves from queued to starting.
- B18. Stop holds queued runs. A held queued run does not start on its own. A later user message releases the hold.

### Steer

- B19. A steer on a thread with a running provider turn joins that run. With active steering, it joins the active turn and attempt.
- B20. With interrupt and restart support, a steer replaces the active attempt. The old attempt becomes superseded and a new attempt starts in the same run.
- B21. A steer before the provider turn runs waits as a queued run. The server tries to join it when the turn starts.
- B22. A steer to a run that Stop reached fails and changes nothing. During a running provider turn, a steer to a provider that cannot steer becomes a queued message when the provider accepts queued messages. It fails otherwise. Before the provider turn starts, a steer to that provider fails. With no active run, a steer starts a new run.

### Stop

- B23. A client stops a thread with the Stop thread command and the `state-operate` scope. Content is a thread id. The reply reports commit.
- B24. Stop targets the latest in-flight run. When its provider turn runs, the server asks the provider engine to stop it under `05-provider-engine.md` B28. Run and attempt end interrupted with it.
- B25. Stop cancels pending approval requests under `05-provider-engine.md` B40. Area 12 shows the stale card notice.
- B26. Before the provider turn starts, Stop ends run and attempt interrupted at once and cancels the turn start action.
- B27. Stop keeps queued messages and holds them under B18. Stop with no in-flight run succeeds and changes no run status.

### Retire thread

- B28. A client retires a thread with the Retire thread command and the `state-operate` scope. Content is a thread id. The reply reports commit.
- B29. The server requires no in-flight run, no queued user message and no pending approval request. It also requires no awaited command or monitor, subagent or background task.
- B30. Retirement sets the retired flag true and records the retired time. The thread leaves the active list and stays readable by thread id.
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
- B39. Retire thread, the answer to a request and Emergency stop stay closed to a tool caller in Slice 2.
- B40. The server takes a command from a tool caller only when the thread of the tool caller has an in-flight run. That thread has no retired flag.
- B41. The in-flight run of B40 must use the same configured provider as the session tool credential of the tool caller.
- B42. The state rules of B40 and B41 also hold when the target thread is the thread of the tool caller.
- B43. The server refuses a command that fails B40 to B42 and changes nothing. The refusal names the thread of the tool caller and its lack of an active run on this configured provider.

### Slice 2: Permission limit of a tool caller

- B44. The permission modes from narrow to wide are Ask first, Accept edits, Routine actions and Unrestricted.
- B45. The work styles from narrow to wide are Plan only and Normal work.
- B46. The permission limit of a tool caller is the permission mode and work style of the thread of the tool caller at the check.
- B47. Create thread from a tool caller gives the new thread a permission mode and work style equal to or narrower than the permission limit.
- B48. Send message and Stop thread from a tool caller act only on a permitted target thread. The target permission mode and work style must be equal to or narrower than the permission limit.
- B49. The server refuses a target thread with a wider permission mode or work style and changes nothing. The refusal names the target thread, its modes and the permission limit of the tool caller.
- B50. A refusal under B49 creates no approval request.
- B51. The server checks the permission limit of Send message and Stop thread before the command and again under the thread lock at commit.
- B52. When a person raises the mode of the target thread between the checks of B51, the server refuses the command at commit and changes nothing. The refusal names the new modes and the permission limit of the tool caller.
- B53. A refusal under B52 records no rejected command id under `03-durable-state.md` B37, so a later try checks again.
- B54. Create thread from a tool caller with no permission mode or work style inherits both from the thread of the tool caller.
- B55. When the chosen configured provider lacks an inherited permission mode, the new thread gets the widest offered mode. That mode is no wider than the inherited mode.
- B56. When the chosen configured provider offers no permission mode no wider than the inherited mode, the new thread gets Ask first. A provider with no listed permission mode accepts the inherited mode.
- B57. Create thread from a tool caller can name a permission mode the chosen configured provider lacks. The server then refuses the command and creates nothing. The refusal lists the offered permission modes.
- B58. Create thread from a tool caller can name a permission mode or work style wider than the permission limit. The server then refuses the command and creates nothing.

### Slice 2: Create thread by a tool caller

- B59. Create thread from a tool caller with no project id uses the project of the thread of the tool caller. The tool caller may name another project.
- B60. The new thread of B59 uses the workspace folder of its project. A new worktree waits for a later part of this area.
- B61. Create thread from a tool caller names an unknown or deleted project. It fails and creates nothing.
- B62. The title of a new thread from a tool caller is the first nonblank line of the title the call gives.
- B63. When the call gives no title, the title is the first nonblank line of the first message. When it gives neither, the title is a placeholder. The placeholder combines the title of the thread of the tool caller and the new thread number.
- B64. With a first message, Create thread from a tool caller commits the thread, message and first run together under B4. Without a first message, the thread has status idle and no run.
- B65. Create thread from a tool caller with no configured provider and model uses the thread of the tool caller. It copies its configured provider, model and model options.
- B66. The tool caller may choose another configured provider and model. When it names the same configured provider as its thread and no model, it gets the model and model options of its thread.
- B67. When the call names another configured provider and no model, the server uses the first visible model marked as a favorite. It then uses the first visible model, else the first listed model. When the provider lists no model, it fails and creates nothing.
- B68. A named model must be in the model list of the chosen configured provider as an id or alias, with case ignored. A provider with an empty model list accepts any model id. Otherwise Create thread from a tool caller fails and creates nothing.
- B69. Create thread from a tool caller fails and creates nothing for a bad configured provider. Bad means unknown, disabled, not installed, unavailable, failed or not signed in. The refusal names the failed condition.
- B70. A new thread from a tool caller is a top-level thread with no parent thread link and no fork link. It stands on its own.

### Slice 2: Send message by a tool caller

- B71. Send message from a tool caller carries a target thread id, nonblank text, a delivery choice and an optional repeat id. The delivery choice is automatic, queue, steer or restart.
- B72. The server trims white space at both ends of the text. Blank text fails validation and changes nothing. Text over 120,000 characters fails as B8.
- B73. Send message from a tool caller with no delivery choice uses automatic.
- B74. The reply to Send message from a tool caller names the outcome: started, queued, steered or restarted. It also names the message and the run.
- B75. On a thread with no in-flight run, automatic and queue start a new run in starting under B10. Steer and restart fail and change nothing.
- B76. A steer or restart choice requires a running provider turn on the target thread. It fails when the target has no in-flight run or no running provider turn.
- B77. On a running provider turn with active steering, automatic or steer joins the active turn and attempt under B19. The reply says steered. This rule does not apply when B78 or B79 holds.
- B78. When an automatic message would steer, it does not steer when an unheld queued run has waited at least 5 minutes. It becomes a queued run. A queued run waiting to join a turn does not count.
- B79. An automatic message also does not steer when an unheld queued message that the thread of the tool caller sent waits. That rule ignores a queued message that the tool caller sent with the queue choice.
- B80. On a running provider turn with no active steering and support for queued messages, an automatic message becomes a queued run.
- B81. On a running provider turn with no active steering and no queued message support, automatic follows B20 when restart steering exists. The provider must support interrupt and restart steering for this. The reply says steered. Otherwise it fails and changes nothing.
- B82. On a running provider turn with no active steering and support for interrupt and restart steering, a steer choice replaces the active attempt under B20. The reply says steered.
- B83. A steer choice fails and changes nothing on a running turn with neither active steering nor restart steering. This holds even when the provider accepts queued messages.
- B84. A restart choice on a running provider turn replaces the active attempt under B20 when the provider supports interrupt and restart steering. The reply says restarted.
- B85. A restart choice also stops the running turn and queues itself as the next run when the provider accepts interrupts and queued messages. This applies when the provider lacks interrupt and restart steering. The reply says restarted.
- B86. A restart choice on any other running provider turn fails and changes nothing.
- B87. A steer choice to a run that Stop reached fails and changes nothing. An automatic or restart choice to that run becomes a queued run.
- B88. A queue choice on a thread with an in-flight run becomes a queued run under B16. On a thread with no in-flight run it starts a new run under B10.
- B89. When Stop holds the queue, the server holds a new queued run from a tool caller under B18. The restart run of B85 is the exception.
- B90. A message from a tool caller does not release a held queue under B18. A new run it starts leaves held queued runs held.
- B91. When the latest non-queued run completes with no stop request, the server releases held queued runs from tool callers. Held queued messages from a user stay held.
- B92. A pending approval request on the target thread does not block Send message from a tool caller by itself. The delivery rules of this section apply.
- B93. A tool caller message that would join a running turn by active steering while a live question is pending fails and changes nothing. The refusal names the pending questions and asks the caller to answer them first. A queue choice still becomes a queued run.
- B94. A valid Send message from a tool caller to a retired thread returns it to the active list. This happens before the run starts, as in B33.
- B95. A tool caller may send to its own thread. A steer or restart acts on its own running turn and a queue choice waits behind its run.

### Slice 2: Stop thread by a tool caller

- B96. Stop thread from a tool caller carries a thread id and an optional reason. It serves the stop of the thread under B23 to B27, not the interrupt of one run.
- B97. Stop thread from a tool caller ignores any run id and targets the latest in-flight run under B24.
- B98. Stop thread from a tool caller follows B23 to B27. It holds queued runs, cancels pending approval requests, and ends a run before its turn at once.
- B99. Stop thread from a tool caller marks that an agent made the stop. It includes the reason when the caller gives one.
- B100. Stop thread from a tool caller with no in-flight run succeeds and changes no run status. The reply names no run and says no active run.
- B101. Stop thread from a tool caller on a running provider turn reports the interrupted run and reports a stop request. The run ends interrupted when the provider turn ends.
- B102. A tool caller may stop its own thread under the same rules. The stop acts on the in-flight run of the thread of the tool caller.

### Slice 2: Repeat id of a tool caller

- B103. A repeat id is optional on Create thread, Send message and Stop thread from a tool caller.
- B104. The server trims white space at both ends of a repeat id. It must be nonblank and at most 256 characters. A bad repeat id fails validation and changes nothing.
- B105. The server keys a repeat id by the session tool credential of the tool caller and the call kind. Two credentials or two call kinds may use the same id without conflict.
- B106. With no repeat id, every call is a new call and no repeat result returns.
- B107. A repeat with the same repeat id, call kind and target returns the first result and does no second work.
- B108. A repeat of Send message or Stop thread with the same repeat id and a changed target thread fails as a conflict and changes nothing.
- B109. A repeat of Create thread with the same repeat id and another project fails and creates nothing. Other changed fields return the first result after B111.
- B110. A repeat of Send message or Stop thread with the same repeat id and other changed fields returns the first result after B111. The server ignores the changed fields.
- B111. Every repeat passes the checks of B40 to B50 before the first result returns.
- B112. A repeat that arrives while the first call runs returns the first result and does no second work.
- B113. A repeat after a failed call follows `03-durable-state.md` for stored rejections. A refusal that stores no rejection or fails before commit is checked again.
- B114. A repeat after a server restart follows `03-durable-state.md`. A new session tool credential has a new repeat id scope, so its same repeat id is a new call.
- B115. Once the server commits a command from a tool caller, its events, state changes and queued follow-up actions stay.
- B116. The committed work of B115 stays when the run of the tool caller ends. It also stays when a person stops, retires or deletes the thread of the tool caller. It also stays when the session tool credential ends during the call.

### Slice 2: Mark of a tool caller

- B117. A thread made by a tool caller keeps a mark that an agent made it through the tool endpoint.
- B118. A message from a tool caller keeps a mark that an agent sent it through the tool endpoint. It also keeps the id of the thread that sent it.
- B119. A run points to its user message, which carries the mark. The provider turn receives the message mark, including the id of the thread that sent it.
- B120. Every client that can read the thread sees the mark of B117 to B119.
- B121. The agent of the target thread gets a mark line before the message text. The mark line names the sending thread and says an agent sent it, not the user. A blank line separates the mark line and the text.
- B122. The agent gets the text alone when it starts, after optional white space, with a command form. The form is a slash or a currency symbol with a word ending in a letter. No mark line precedes the text.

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

- Maker. Text, required, visible. The actor that made the thread or message. A tool caller sets agent.
- Maker path. Text, required, visible. The way the actor made the record. A tool caller sets tool endpoint.
- Sending thread id. Text, optional, visible. The id of the thread that sent a tool caller message. A run carries this mark through its user message.

## Messages and protocols

Wire encoding, scopes and error tags belong to `02-wire-protocol.md`. Field names belong to Raktar Code. Each command needs the `state-operate` scope.

- Create thread: client to server. Content: fields from B2. Reply: thread id, projection, repeat flag and commit cursor.
- Send message: client to server. Content: fields from B7. Reply: commit cursor.
- Stop thread: client to server. Content: thread id. Reply: commit cursor.
- Retire thread: client to server. Content: thread id. Reply: commit cursor.
- Turn start, turn stop and request answer: orchestration core to provider engine. Follow `05-provider-engine.md`.
- Queued follow-up action: orchestration core to durable state. Follow `03-durable-state.md`.

### Slice 2: Tool caller calls

- Create thread from a tool caller: tool endpoint to orchestration core. Content: the fields of B59 to B69 and the session tool credential context. Reply: thread id, optional run id, status or a refusal.
- Send message from a tool caller: tool endpoint to orchestration core. Content: the fields of B71 and B73, and the session tool credential context. Reply: message id, run id, delivery outcome or a refusal.
- Stop thread from a tool caller: tool endpoint to orchestration core. Content: the fields of B96 and the session tool credential context. Reply: run id or none, status or a refusal.
- The way the tool endpoint passes these messages to the orchestration core is a build choice of Raktar Code.
- The tool endpoint and the input and output of each tool belong to `22-tool-gateway-and-secrets.md`.

No outside protocol runs in this area. The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/ The Model Context Protocol belongs to area 22. Docs: https://modelcontextprotocol.io/specification

## Errors and edge cases

- E1. Create thread names an unknown project. It fails and changes nothing.
- E2. Create thread names an existing thread id. It fails and leaves it unchanged.
- E3. Create thread names an unknown or disabled configured provider. It fails and changes nothing.
- E4. Create thread has a blank title. It fails validation and changes nothing.
- E5. Send message names an unknown or deleted thread. It fails and creates nothing.
- E6. Send message text exceeds 120,000 characters. It fails before commit and creates nothing.
- E7. A steer to a provider that cannot steer fails during a running provider turn when the provider does not accept queued messages. It also fails before the provider turn starts. It changes nothing. A steer to a run that Stop reached fails and changes nothing.
- E8. Stop arrives during a running provider turn. The reply reports commit and the run stays running until the turn ends interrupted. A stop timeout follows `05-provider-engine.md` E5.
- E9. Stop arrives before the provider turn starts. Run and attempt become interrupted at once. The reply reports commit.
- E10. Stop arrives with no in-flight run. It succeeds and no status changes.
- E11. Retire arrives with an in-flight run. It fails and the thread stays active.
- E12. Retire arrives with a queued user message. It fails and the message stays queued.
- E13. Retire arrives with a pending approval request. It fails and the request stays pending.
- E14. Retire arrives on a retired thread. It succeeds and keeps the retired time.
- E15. Send message arrives on a retired thread. The thread returns to the active list and the message runs under B33.
- E16. Server restart cuts an in-flight run and a pending approval request. Run, attempt and turn become cancelled. The request expires. Queued messages stay held.
- E17. A client repeats a command id. The stored result returns under `03-durable-state.md`. No duplicate work appears.
- E18. Offline: no case.
- E19. A tool caller command finds an invalid caller state. The state is no in-flight run, a retired thread, or a run on another configured provider. It fails with the refusal of B43 and changes nothing.
- E20. A tool caller command finds the thread of the tool caller missing or deleted. It fails as an unknown thread and changes nothing.
- E21. Create thread from a tool caller names an unknown or deleted project. It fails and creates nothing.
- E22. Create thread from a tool caller names a configured provider that is unknown, disabled, not installed, unavailable, failed or not signed in. It fails and creates nothing.
- E23. Create thread from a tool caller names a model not in the model list of the chosen configured provider. It fails and creates nothing.
- E24. Create thread from a tool caller names a permission mode or work style wider than the permission limit. It fails and creates nothing.
- E25. Create thread from a tool caller names a permission mode the chosen configured provider does not offer. It fails and creates nothing. The refusal lists the offered modes.
- E26. Send message from a tool caller has blank text or text over 120,000 characters. It fails validation and changes nothing.
- E27. Send message from a tool caller uses a steer or restart choice on a thread with no running provider turn. It fails and changes nothing.
- E28. Send message from a tool caller uses a steer choice on a running provider turn that cannot steer actively or by restart. It fails and changes nothing.
- E29. Send message from a tool caller uses a steer choice on a run that Stop reached. It fails and changes nothing.
- E30. Send message from a tool caller would join a running provider turn by active steering while a live question is pending. It fails, names the pending questions and changes nothing.
- E31. Send message or Stop thread from a tool caller reaches a target thread with wider modes. The same holds when a person raises target modes before commit. It fails and changes nothing.
- E32. A restart choice from a tool caller runs on a provider that can neither restart for steering nor interrupt and queue a next run. It fails and changes nothing.
- E33. A repeat id is blank or over 256 characters. It fails validation and changes nothing.
- E34. A repeat id on Send message or Stop thread names a thread other than the target of the stored command id. It fails as a conflict and changes nothing.
- E35. A repeat of Create thread with the same repeat id names another project. It fails and creates nothing.
- E36. Send message or Stop thread from a tool caller names an unknown or deleted target thread. It fails and changes nothing.

## Acceptance criteria

- A1. (B1, B2, B3, B5, E1, E2, E3, E4) Create with valid fields and no first message. Try bad project, duplicate id, disabled provider and blank title. Check scope, reply and errors.
- A2. (B4, B6) Create with a first message. Check one commit, preparing to starting and a commit-only reply.
- A3. (B7, B8, B9, B12) Send valid text, overlong text and a message to a bad thread. Check scope, reply and errors.
- A4. (B10, B11, B13, B14, B15) Send to an idle thread. Check starting, pending to running, one status per thread, run fields and each turn ending.
- A5. (B16, B17) Send into an active run with queue choice and automatic intent. Check queued runs, order and start after completion.
- A6. (B19, B20, B21, B22, E7) Steer with active steering and interrupt restart. Check same run, new attempt, superseded attempt, queued steer and failures.
- A7. (B18, B23, B24, B25, B26, B27, E8, E9, E10) Stop a running run, a starting run and an idle thread with queued messages. Check reply, interrupted states, request cancel and queue hold. Confirm a send releases it.
- A8. (B28, B29, B30, B31, B32, B33, E11, E12, E13, E14, E15) Retire with each blocker and with none. Check refusal, retired fields, active list removal, history, worker release, repeat retire and reactivation.
- A9. (B34, B35, B36, B37, E16) Restart during work with a pending request and a queued message. Check cancelled work, notice, expired request, hold and action rules.
- A10. (E17) Repeat one command id. Check stored result and no duplicate work.
- A11. (B38, B39, B40, B41, B42, B43, E19, E20) Send each open command and each closed command from a tool caller. Check caller state on own and other thread, failure reply and no change.
- A12. (B44, B45, B46, B47, B48, B49, B50, E31) Check mode and work style order. Check the limit on create, send and stop. Check wider target refusal and no approval request.
- A13. (B51, B52, B53, E31) Check the limit before command and again at commit. Raise target mode between checks. Check refusal, no change and no stored rejection. Confirm a retry checks again.
- A14. (B54, B55, B56, B57, B58, E24, E25) Check inherited modes, provider step down, Ask first fallback and no listed mode accepted. Check unsupported named mode and wider named mode.
- A15. (B59, B60, B61, E21) Check default project, chosen project, workspace folder and unknown project.
- A16. (B62, B63, B64) Check title first line, title from first message, placeholder, with and without first message.
- A17. (B65, B66, B67, B68, B69, E22, E23) Check default provider and model, chosen same provider and chosen other provider defaults. Check alias, empty model list, bad provider states and bad model.
- A18. (B70, B117, B118, B119, B120, B121, B122) Check top level thread, marks on thread, message and run, visibility, agent mark line and command prefix skip.
- A19. (B71, B72, B73, B74, B75, B76, B77, B87, B88, E26) Check send fields, trim, blank, overlong, default choice, reply outcomes and idle start. Check no running turn, active steering, Stop reached and queue choice.
- A20. (B78, B79, B80, B81, B82, B83, E27, E28) Check automatic barriers and providers without steering or queue support. Check steer with restart steering and steer failure.
- A21. (B84, B85, B86, E32) Check restart on interrupt and restart steering, restart on interrupt and queue support, and restart refusal.
- A22. (B89, B90, B91, B92, B93, B94, B95, E29, E30) Check held queue, no release, release after a clean run, pending approval and live question. Check retired target, own thread and Stop reached.
- A23. (B96, B97, B98, B99, B100, B101, B102, E36) Check stop form, ignored run id, queue hold, request cancel and agent mark. Check no run, running run, own thread and unknown target.
- A24. (B103, B104, B105, B106, B107, B108, E33, E34) Check optional repeat id, trim, length, key scope, no id, same repeat and conflicting target.
- A25. (B109, B110, B111, B112, B113, B114, E35) Check project conflict, changed fields, checks on repeat and concurrent repeat. Check failed repeat and restart scope.
- A26. (B115, B116) Check committed command stays after caller run ends, caller thread stop, retire or delete, and credential end during call.

## Open questions

- Q1. Should Slice 1 continue a run cut by a server restart? Owner lane: spec lane for areas 04 and 15. Blocking requirement: B34. Current default: no continuation in Slice 1. Status: open.
- Q2. Should a retired thread appear in the catalog snapshot before area 09 adds the retired section? Owner lane: spec lane for area 09. Blocking requirement: B30. Current default: retired threads leave the active list. Status: open.
- Q3. Does Slice 1 need a steer that replaces the attempt, or only queueing? Owner lane: spec lane for areas 04 and 10. Blocking requirement: B20. Current default: replacement attempt on interrupt and restart. Status: open.
