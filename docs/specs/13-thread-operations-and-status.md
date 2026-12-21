# 13 Thread operations and status

## Purpose

This area owns the thread operations that a person uses while work runs. It covers Stop, Emergency stop, basic queue edit and removal, thread status and in-app unread state.

## Scope and out of scope

In scope for Slice 1:

- Stop and Emergency stop as a person uses them.
- Basic edit and removal of queued messages.
- Thread status values and the rule that derives them from runs.
- In-app unread state, last visit time and Mark thread unread.

Waiting after Slice 1, in this area:

- Fork action entry: `09-sidebar-and-threads.md`. Fork behavior: `21-conversation-context.md`.
- Companion threads: this area and `04-orchestration-core.md`.
- Subagents: this area, `04-orchestration-core.md`, `05-provider-engine.md` and `12-requests-and-approvals.md`.
- Switch briefing action entry: `09-sidebar-and-threads.md`. Behavior: `21-conversation-context.md`.
- Environment move action entry: `09-sidebar-and-threads.md`. Behavior: `18-environments-and-access.md`.
- Pull request and issue links: `09-sidebar-and-threads.md` and `20-pull-requests-and-issues.md`.
- Queue reorder, send now, promote and steer controls: `04-orchestration-core.md` and `10-thread-creation-and-composer.md`.
- Model change mid thread: this area, `04-orchestration-core.md` and `05-provider-engine.md`.
- Title refresh: this area and `05-provider-engine.md`.
- Other thread action entries: `09-sidebar-and-threads.md`.
- OS notices, sounds and badge counts: this area, `08-desktop-shell-and-frame.md` and `15-settings-and-preferences.md`.

Outside this area:

- Run, attempt and turn states and the Stop thread command: `04-orchestration-core.md`.
- Provider turn stop, stop timeout and ACP stop calls: `05-provider-engine.md`.
- Thread list rows: `09-sidebar-and-threads.md`.
- Composer controls and the queue as typed: `10-thread-creation-and-composer.md`.
- Request cards, answers and stale notices: `12-requests-and-approvals.md`.
- Wire encoding, scopes and error tags: `02-wire-protocol.md`.
- Saved local sidebar state: `14-interface-state-and-sync.md`.
- Retire command and retirement rules: `04-orchestration-core.md` and `09-sidebar-and-threads.md`.

## Actors

- Person. Desktop app user who stops work, edits queue entries and reads thread state.
- Desktop app. Client that shows Stop, Emergency stop, queue controls and unread state.
- Client. Program that speaks the wire protocol. The desktop app is first.
- Server. One process for one environment. It derives status and records visits.
- Orchestration core. Server part that owns runs, attempts and turns under `04-orchestration-core.md`.
- Provider engine. Server part that stops or fails turns under `05-provider-engine.md`.
- No outside tool takes part in this area.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It uses the shared term Last visit time, shared with `14-interface-state-and-sync.md`. It adds these local terms.

- Presented run. The run whose status sets the thread status.
- Held queued run. A queued run that Stop holds.
- Hidden run. A run left out of thread status and unread state.
- Emergency stop. The person action that ends an unanswered Stop by stopping the thread agent process.
- Thread unread state. The derived mark on a finished thread until a later visit.

## Behaviour

### Thread status

Slice 1 uses a six-value thread status set. The status set, the grouping of run states and the rule that a pending approval request shows Waiting are a Slice 1 choice. The baseline shows the presented run status and keeps a pending request separate. Running groups queued, preparing, starting and running. Waiting groups no run state and applies to a preparing, starting or running presented run with a pending approval request. Completed groups completed. Failed groups failed. Stopped groups interrupted and cancelled. Idle has no presented run.

- B1. Each thread shows one status. The values are idle, running, waiting, completed, failed and stopped.
- B2. The server picks the presented run as the run with the highest ordinal. It leaves out a held queued run, an outlived cancelled run and a hidden run.
- B3. An earlier run outlives a cancelled run when three rules hold. The cancelled run never started. The earlier run does not have status queued and does not count as hidden. The earlier run stays active or ends at or after the cancelled run.
- B4. Slice 1 has no hidden run. Hidden runs, quiet timed prompt runs and background wake runs wait for `21-conversation-context.md`, `23-scheduling-and-workflows.md` and `04-orchestration-core.md`.
- B5. A thread with no presented run has status idle.
- B6. A thread whose presented run has status queued, preparing, starting or running has status running.
- B7. A thread whose presented run has status preparing, starting or running has status waiting when it has a pending approval request. This rule replaces B6 while the request is pending. Request rules belong to `12-requests-and-approvals.md`.
- B8. A thread whose presented run has status completed has status completed.
- B9. A thread whose presented run has status failed has status failed.
- B10. A thread whose presented run has status interrupted or cancelled has status stopped.
- B11. A held queued run does not change the thread status.
- B12. A cancelled run that an earlier run outlives does not change the thread status.
- B13. Stop during a running provider turn keeps the thread status running until the provider turn ends interrupted. The thread status then becomes stopped. Stop before the provider turn starts ends the run and attempt interrupted at once, so the thread status becomes stopped at once.

### Stop and Emergency stop

- B14. The desktop app offers a stop control while the presented run is active. The person can also use the stop shortcut from `08-desktop-shell-and-frame.md`.
- B15. On Stop activation, the desktop app sends the Stop thread command of `04-orchestration-core.md`. The app shows a pending stop state until the run ends or ten seconds pass. It ignores repeat activations in that state.
- B16. Stop holds every queued run under `04-orchestration-core.md` B18. The edit and remove rules below apply to held queued runs.
- B17. When the provider does not confirm Stop within ten seconds, the server marks the stop request unanswered under `05-provider-engine.md` E5. The desktop app shows a notice that the agent did not answer Stop and offers Emergency stop.
- B18. Emergency stop sends the thread id and the run id from the unanswered stop notice. The server stops the agent process that belongs to the thread.
- B19. Emergency stop ends the presented in-flight run and its active attempt interrupted. Stop already cancelled pending approval requests under `04-orchestration-core.md` B25. Held queued runs stay held.
- B20. Emergency stop reports an outcome and a list of other threads that share the agent process. Slice 1 has one worker per thread, so the list is empty and the shared outcome does not occur. The outcome takes one of killed, released or releasing.
- B21. A releasing outcome tells the person that the turn stopped and that the agent process is still shutting down.
- B22. If the run in the notice is not the current target, Emergency stop fails with reason superseded and changes nothing.

### Queue edit and remove

- B23. A client edits a queued message with the Edit queued message command. Content is a thread id, a queued run id and text.
- B24. An accepted edit replaces the text of the queued user message and its timeline entry. The run keeps its queue position, hold state and model.
- B25. The server refuses edit text that is blank or only whitespace. The message stays unchanged.
- B26. A client removes a queued message with the Remove queued message command. Content is a thread id and a queued run id.
- B27. An accepted removal cancels the queued run and its pending attempt with a finish time. The message leaves the queue.
- B28. Other queued runs keep their order and hold state after an edit or removal.
- B29. Edit and remove apply only to a run in queued state. They fail for any other run status.

### Unread state

- B30. A client records a visit with the Visit thread command. Content is a thread id and a visit time. On Visit thread, the server moves last visit time forward only and never back.
- B31. When a thread with no last visit time receives its first message, the server sets last visit time. It sets that time to one millisecond before it records the message.
- B32. A thread has completion unread when the presented run completed. Its finish time must be later than a present last visit time. A missing last visit time gives no completion unread. Interrupted, cancelled and hidden runs give none.
- B33. A thread has failure unread when the presented run failed and last visit time is missing or earlier than the failure finish time.
- B34. A visit at or after a run finish time clears unread. The desktop app records a visit while the thread is open in a focused window.
- B35. A person can mark a thread unread when the presented run finished completed or failed. Mark thread unread sets last visit time to one millisecond before the presented run finish time.

## States and transitions

Thread status states:

- Idle. No presented run.
- Running. The presented run has status queued, preparing, starting or running.
- Waiting. An active presented run and a pending approval request.
- Completed. The presented run has status completed.
- Failed. The presented run has status failed.
- Stopped. The presented run has status interrupted or cancelled.

Thread status transitions:

- Idle to Running when a presented run starts or queues.
- Running to Waiting when a pending approval request appears.
- Waiting to Running when the request resolves or cancels.
- Running or Waiting to Completed when the presented run completes.
- Running or Waiting to Failed when the presented run fails.
- Running or Waiting to Stopped when the presented run ends interrupted or cancelled.
- Completed, Failed or Stopped to Running when a later active run becomes presented.
- The thread status stays Idle while no presented run remains.
- Idle to Stopped when Remove cancels the only queued run.

Unread states:

- None. No unseen finished run.
- Completion unread. The presented run completed after last visit time.
- Failure unread. The presented run failed after last visit time or with no last visit time.

Unread transitions:

- None to Completion unread on a completed presented run after last visit time.
- None to Failure unread on a failed presented run after last visit time or with no last visit time.
- Completion unread or Failure unread to None on a visit at or after the finish time.
- Completion unread or Failure unread to None on a later active run.
- None to Completion unread or Failure unread on Mark thread unread.

Held queue states:

- Unheld. A queued run that may start.
- Held. A queued run that Stop holds.
- Cancelled. A queued run that Remove queued message cancelled.

Held queue transitions:

- Unheld to Held on Stop.
- Held to Unheld on a later user message under `04-orchestration-core.md` B18.
- Unheld or Held to Cancelled on Remove queued message.

## Data

### Thread

- Status. Text, required, visible. One of idle, running, waiting, completed, failed, stopped.
- Last visit time. Timestamp, optional, visible. Absent or null until set. Visit thread moves it forward only. Mark thread unread moves it back to one millisecond before the presented run finish time.

### Queued run

- Held by Stop. Boolean, optional, visible. True while Stop holds the queued run. Absent means false.

### Thread unread state

The desktop app derives unread state. The server stores none of it. It is visible in the thread list and thread header. It uses thread status, presented run finish time and last visit time. The run finish time comes from `03-durable-state.md` and `04-orchestration-core.md`.

## Messages and protocols

Scopes and error tags belong to `02-wire-protocol.md`. Field names belong to Raktar Code. Each command below needs the `state-operate` scope.

- Stop thread command. Client to server. Content and rules follow `04-orchestration-core.md` B23.
- Emergency stop command. Client to server. Content: thread id and optional run id. Reply: commit cursor, outcome and shared thread ids. A superseded request fails with reason superseded.
- Edit queued message command. Client to server. Content: thread id, queued run id and text. Reply: commit cursor.
- Remove queued message command. Client to server. Content: thread id and queued run id. Reply: commit cursor.
- Visit thread command. Client to server. Content: thread id and visit time. Reply: commit cursor.
- Mark thread unread command. Client to server. Content: thread id. Reply: commit cursor.
- Thread status and read state updates. Server to client through the Catalog stream and the Thread update channel of `02-wire-protocol.md`. Content: thread status, last visit time and changes to Held by Stop. Clients do not request derived status separately.
- Unanswered stop notice. Server to client through the Thread update channel. Content: the stop request and its unanswered marker after ten seconds.
- This area drives no outside protocol. The Agent Client Protocol stop path belongs to `05-provider-engine.md`. Docs: https://agentclientprotocol.com/

## Errors and edge cases

- E1. Edit text is blank or whitespace. The command fails and the queued message stays unchanged.
- E2. Edit names an unknown thread, unknown run or non-queued run. It fails and changes nothing.
- E3. Remove names an unknown thread, unknown run or non-queued run. It fails and changes nothing.
- E4. Remove cancels a queued run that an earlier run outlives. The thread status stays that of the earlier run.
- E5. Remove cancels the only queued run and no earlier run exists. The cancelled run becomes presented, so the thread status becomes stopped.
- E6. Stop arrives with no in-flight run. It succeeds, holds any queued runs and changes no run status.
- E7. Stop gets no confirmation within ten seconds. The thread shows the unanswered stop notice and Emergency stop. The run stays open.
- E8. Emergency stop names a run id that is not the current target. It fails with reason superseded and changes nothing.
- E9. Emergency stop arrives after the run ended. No run status changes.
- E10. Emergency stop fails on the server. The person sees a failure notice and no run status changes.
- E11. Visit names a deleted or unknown thread. The command fails and records no visit.
- E12. A visit time has invalid syntax. The command fails and keeps last visit time.
- E13. Visit time is not later than last visit time. The command succeeds and changes nothing.
- E14. Mark thread unread arrives with no finished presented run. It fails and last visit time stays.
- E15. A client repeats a command id. The stored reply returns and no second edit, removal or visit applies.
- E16. A person edits or removes a held queued run. It succeeds and other queued runs stay held.
- E17. The client is offline. The app sends no command and shows connection state from `14-interface-state-and-sync.md`.

## Acceptance criteria

- A1. (B1, B5, B6, B8, B9, B10) Put one presented run in each run state. Check the six status values and the grouped run states.
- A2. (B2, B3, B4, B11, B12, E4) Add a held queued run and an outlived cancelled run. Check presented run choice, status and no hidden run.
- A3. (B7) Add a pending approval request to an active run. Check waiting and return to running.
- A4. (B13, B14, B15, B16, B17, E6, E7) Stop a running run from control and shortcut. Check pending state, queue hold, unanswered notice and Stop with no in-flight run.
- A5. (B18, B19, B20, B21, B22, E8, E9, E10) Emergency stop a stuck run. Check process stop, interrupted run and attempt, held queue, outcome, superseded and failure.
- A6. (B23, B24, B25, B26, B27, B28, B29, E1, E2, E3, E5, E16) Edit and remove queued messages, including held runs and bad input. Check text, order, hold and cancellation.
- A7. (B30, B31, B32, B33, B34, B35, E11, E12, E13, E14) Record visits, finish runs and mark unread. Check forward visit, first message water mark, unread kinds and failures.
- A8. (E15) Repeat one command id. Check stored reply and no second change.
- A9. (E17) Run offline. Check that the app sends no command and shows connection state.

## Open questions

- Q1. Should Slice 1 change the model in an existing thread? Owner lane: spec lane for areas 13 and 05. Blocking requirement: B19 in `05-provider-engine.md`. Current default: no model change. Status: answered. Answer: model change mid thread waits for this area and `05-provider-engine.md`.
- Q2. How long does the pending stop state last before Stop is usable again? Owner lane: build. Blocking requirement: B15. Current default: ten seconds. Status: open.
- Q3. Which notice follows a successful Emergency stop? Owner lane: build. Blocking requirement: B21. Current default: a notice only for releasing. Status: open.
