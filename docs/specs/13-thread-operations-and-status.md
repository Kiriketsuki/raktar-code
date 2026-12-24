# 13 Thread operations and status

## Purpose

This area owns the thread operations that a person uses while work runs. It covers Stop, Emergency stop, basic queue edit and removal, thread status and in-app unread state.

## Scope and out of scope

In scope for Slice 1:

- Stop and Emergency stop as a person uses them.
- Basic edit and removal of queued messages.
- The thread status value from the presented run, and idle when no presented run exists.
- The separate pending request mark from a pending approval request.
- In-app unread state, last visit time and Mark thread unread.
- The place of the stop states, the notice of a failed run and the edit of a queued message in the composer.

In scope for Slice 2:

- A stop by an agent and a queued message of an agent.

Waiting after Slice 1, in this area:

- Run status waiting: `19-git-and-checkpoints.md`.
- Run status rolled back: `19-git-and-checkpoints.md` and `21-conversation-context.md`.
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
- The return of an unfinished edit of a queued message after a restart: a later part of this area and `14-interface-state-and-sync.md`.

Outside this area:

- Run, attempt and turn states and the Stop thread command: `04-orchestration-core.md`.
- Provider turn stop, stop timeout and ACP stop calls: `05-provider-engine.md`.
- Thread list rows: `09-sidebar-and-threads.md`.
- Composer controls and the queue as typed: `10-thread-creation-and-composer.md`.
- Request cards, answers, pending request summary and stale notices: `12-requests-and-approvals.md`.
- Wire encoding, scopes and error tags: `02-wire-protocol.md`.
- Saved local sidebar state: `14-interface-state-and-sync.md`.
- Retire command and retirement rules: `04-orchestration-core.md` and `09-sidebar-and-threads.md`.
- Place, time and close of a notice: `08-desktop-shell-and-frame.md` B49 and B50.

## Actors

- Person. Desktop app user who stops work, edits queue entries and reads thread state.
- Desktop app. Client that shows Stop, Emergency stop, queue controls and unread state.
- Client. Program that speaks the wire protocol. The desktop app is first.
- Server. One process for one environment. It derives status and records visits.
- Orchestration core. Server part that owns runs, attempts and turns under `04-orchestration-core.md`.
- Provider engine. Server part that stops or fails turns under `05-provider-engine.md`.
- No outside tool takes part in this area.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It uses the shared term Last visit time, shared with `14-interface-state-and-sync.md`. It uses the term In-flight run from `04-orchestration-core.md`. It adds these local terms.

- Presented run. The run whose status sets the thread status.
- Held queued run. A queued run that the server holds and that does not start on its own. Stop and restart recovery can hold a queued run.
- Hidden run. A run left out of thread status and unread state.
- Pending request mark. The separate thread mark while an approval request waits for an answer.
- Emergency stop. The person action that ends an unanswered Stop by stopping the thread agent process.
- Thread unread state. The derived mark on a completed thread until a later visit.

## Behaviour

### Thread status

- B1. Each thread shows one status. The status is the status of its presented run, or idle when no presented run exists.
- B2. The presented run is the run with the highest ordinal. It leaves out three runs. One is a held queued run. Another is a run cancelled before it starts that an earlier run outlives. The last is a hidden run.
- B3. An earlier run outlives a cancelled run when three rules hold. The cancelled run never started. The earlier run does not have status queued and does not count as hidden. The earlier run has no finish time or ends at or after the cancelled run.
- B4. Slice 1 has no hidden run. Hidden runs, quiet timed prompt runs and background wake runs wait for `21-conversation-context.md`, `23-scheduling-and-workflows.md` and `04-orchestration-core.md`.
- B5. Slice 1 can reach these run status values: queued, preparing, starting, running, completed, interrupted, failed and cancelled. A thread shows the status value of its presented run.
- B6. A presented run that waits in the queue behind an in-flight run has status queued.
- B7. A presented run that prepares its workspace has status preparing.
- B8. A presented run whose workspace is ready and whose provider turn has not started has status starting.
- B9. A presented run whose provider turn runs has status running.
- B10. A presented run whose provider turn ends well has status completed.
- B11. A presented run that Stop or another interruption cuts short has status interrupted.
- B12. A presented run whose start or provider turn fails has status failed.
- B13. A presented run that the server cancels has status cancelled. Removal of a message in the queue cancels its run. Restart recovery cancels an in-flight run under `04-orchestration-core.md` B34.
- B14. A held queued run does not change the thread status.
- B15. A cancelled run that an earlier run outlives does not change the thread status.
- B16. After a provider turn starts, Stop holds queued runs. The presented run is then the run with status running, so the thread status reads running until the provider turn ends interrupted. The thread status then becomes interrupted. Stop before the provider turn starts ends the run and attempt interrupted at once, so the thread status becomes interrupted at once.
- B17. A pending approval request adds a separate pending request mark to the thread. The mark does not change the thread status.
- B18. The thread shows the pending request mark while an approval request stays pending. The mark comes from the pending request summary of `12-requests-and-approvals.md`. The mark clears when no approval request stays pending.

### Stop and Emergency stop

- B19. The desktop app offers a stop control while the presented run is in an active status. The person can also use the stop shortcut from `08-desktop-shell-and-frame.md`.
- B20. On Stop activation, the desktop app sends the Stop thread command of `04-orchestration-core.md`. The app shows a pending stop state until the run ends or ten seconds pass. It ignores repeat activations in that state. B46 gives the place of this state. After the ten seconds a new activation counts. The app sends the command again, and the pending stop state starts again with a new time. The notice of B22 and Emergency stop come back after ten more seconds. This is baseline behaviour.
- B21. Stop holds every run in the queue under `04-orchestration-core.md` B18. The edit and remove rules below apply to held queued runs.
- B22. When the provider does not confirm Stop within ten seconds, the server marks the stop request unanswered under `05-provider-engine.md` E5. The desktop app shows a notice that the agent did not answer Stop and offers Emergency stop. B46 gives the place of this notice.
- B23. Emergency stop sends the thread id and the run id from the unanswered stop notice. The server stops the agent process that belongs to the thread.
- B24. Emergency stop ends the presented in-flight run, its active attempt and its provider turn interrupted. It cancels each pending approval request of the run. The timeline gets no error row, because `05-provider-engine.md` B12 does not hold for this end of the agent process. Held queued runs stay held. This is baseline behaviour.
- B25. Emergency stop reports an outcome and a list of other threads that share the agent process. Slice 1 has one worker per thread, so the list is empty and the shared outcome does not occur. In Slice 1 the outcome has the value released or releasing. The value killed belongs to the systemd scope of `05-provider-engine.md` B104, and it waits with this scope.
- B26. A releasing outcome tells the person that the turn stopped and that the agent process is still shutting down.
- B27. If the run in the notice is not the current target, Emergency stop fails with reason superseded and changes nothing.

### Queue edit and remove

- B28. A client edits a queued message with the Edit queued message command. Content is a thread id, a queued run id and text.
- B29. An accepted edit replaces the text of the queued user message. An item that the message has under `04-orchestration-core.md` B118 gets the new text too. The run keeps its queue position, hold state and model.
- B30. The server refuses edit text that is blank or only whitespace. The message stays unchanged.
- B31. A client removes a queued message with the Remove queued message command. Content is a thread id and a queued run id.
- B32. An accepted removal cancels the queued run and its pending attempt with a finish time. The message leaves the queue. It shows nowhere in the timeline, as `04-orchestration-core.md` B117 and B118 say.
- B33. Other queued runs keep their order and hold state after an edit or removal.
- B34. Edit and remove apply only to a run with status queued. They fail for any other run status.

### Unread state

- B35. A client records a visit with the Visit thread command. Content is a thread id and a visit time. On Visit thread, the server moves last visit time forward only and never back.
- B36. When a thread with no last visit time receives its first message, the server sets last visit time. It sets that time to one millisecond before it records the message.
- B37. A thread has completion unread when the presented run has status completed. Its finish time must be later than a present last visit time. A missing last visit time gives no completion unread. Interrupted, cancelled and hidden runs give none.
- B38. A thread has failure unread when the presented run has status failed. Last visit time must be missing or earlier than the failure finish time.
- B39. A visit at or after a run finish time clears unread. B53 says when the desktop app records a visit.
- B40. A person can mark a thread unread when the presented run ended completed or failed. Mark thread unread sets last visit time to one millisecond before the presented run finish time. Neither this command nor a visit changes the updated time of the thread. In Slice 1 no control of the app sends this command. `09-sidebar-and-threads.md` B74 and the keyboard actions of `15-settings-and-preferences.md` leave it out.

### Slice 1 clarification: Limits of the inputs

- B41. The table of input limits in Data gives the bounds of this area that no other rule states.
- B42. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B43. An input with no maximum length or with the entry None has no bound of its own, as in the baseline. The server takes every length that `02-wire-protocol.md` B5 allows for an HTTP body.
- B44. An accepted edit stores the text as sent. When the queued run starts, the server applies the text limit of `04-orchestration-core.md` B8. Text over this limit fails the run with an error item and sends no prompt.
- B45. On Emergency stop the server waits at most 10 seconds for the provider worker of the thread to end. Past that limit the reply has the outcome releasing. The rest ends in the background.

### Slice 1 clarification: Stop line, failed run and edit in the composer

- B46. The pending stop state and the notice of B22 show as one line at the end of the timeline. The line gives the time since the stop. After ten seconds it says that the agent did not answer Stop, and it holds the control for Emergency stop. The line goes away when the run ends. This is baseline behaviour.
- B47. A notice stands under the top bar of a thread while its presented run has the status failed. The notice gives the reason of the failure. The error row of `11-conversation-timeline.md` B22 stays in the timeline too. The person can close the notice, and it then stays away for this failure until the app quits. The notice goes away when the next run starts. This is baseline behaviour.
- B48. Each message in the queue has a control that edits it and one that removes it. The edit control puts the text of the message into the composer and gives the composer the keyboard focus. During the edit the message stays in the queue. Its row says that the person edits it, and shows a cancel control in place of the two. A message on hold shows no mark. The next message of the person releases the hold under `04-orchestration-core.md` B18. This is baseline behaviour. The baseline has two more controls that release the hold, and they wait.
- B49. During an edit, the main control of the composer and the send shortcut update the queued message with the command of B28. They send no new message, and a blank text updates nothing. After the update or the cancel, the composer shows the text that the person had there before the edit. This is baseline behaviour.
- B50. When the queued message leaves the queue during an edit, the edit ends. When an update is on its way at this moment, the app waits for its result. After a successful update B49 holds. In the other cases the app looks at the changed text. It goes into the composer when it is not blank and the person had no other text there before the edit. Otherwise the app drops it. A notice says which of the two happened. An unchanged text gives no notice. This is baseline behaviour.

### Slice 1 clarification: Target and outcome of Emergency stop

- B51. When Emergency stop names no run id, the server takes the run in flight. Without one, it takes the newest run that is not queued. A run with the status cancelled that never started counts too. This is baseline behaviour.
- B52. The outcome of B25 has the value releasing when the wait of B45 ended before the provider worker of the thread. In each other case it has the value released. This includes a forced end of the agent process and a thread with no worker. This is baseline behaviour.

### Slice 1 clarification: Visit of an open thread

- B53. The app records a visit only while the thread is open in a visible window that has the focus. The visit time is the time of the last change of the thread record, as the server gave it. The app sends a visit when the thread opens. After this it sends one for a change that it has not reported yet, and never two for the same change. The end of a run that the person has not seen goes out at once. For other changes the app sends at most one visit every 60 seconds. An opening or a change without the focus goes out when the window gets the focus. The app sends none for a change that the last visit time covers already. So a thread that the person marked unread stays unread while it is open, until its next change. After a refused visit, the app sends no visit of this thread by itself on the same connection. It sends the visit again on a new connection, 10 seconds after the last try at the earliest. When the person opens the thread again, a visit goes out at once, also on the same connection. When the thread shows later that the server took the visit after all, the app goes on as before. This is baseline behaviour.

### Slice 2: Stops and messages of an agent

- B54. A stop that an agent makes with the tool `halt_thread` shows in the app like a stop of the person. The pending stop state of B20, the notice of B22 and the line of B46 show in each open client. The control for Emergency stop is the same too. This is baseline behaviour.
- B55. A message of an agent in the queue shows its sender under `11-conversation-timeline.md` B37 and B38. It shows one line, and it opens and closes under B39 to B41 there. The control of B42 there shows on hover and on keyboard focus, also while the row is closed. The controls of B48 stay. This is baseline behaviour.

### Slice 2: Controls in a session with few scopes

- B56. The session of the app with the environment of a thread can lack the scope `state-operate`. The stop control of B19 does not show then, and the stop shortcut does nothing. The composer shows its disabled send control in this place. The notice of B22 has no control for Emergency stop. `09-sidebar-and-threads.md` B48 names the entries of the row menu that are disabled. This is baseline behaviour.
- B57. In such a session the two controls of B48 stay active. The edit control puts the text into the composer, but the main control of the composer is disabled and the send shortcut sends nothing. So the person can only cancel the edit. The remove control sends its command, and the server refuses it with `scope-denied`. The message then stays in the queue, and no notice shows. This is baseline behaviour.

## States and transitions

Thread status states:

- Idle. No presented run.
- Queued. The presented run waits in the queue behind an in-flight run.
- Preparing. The presented run prepares its workspace.
- Starting. The workspace is ready and the provider turn has not started.
- Running. The provider turn runs.
- Completed. The provider turn ended well.
- Interrupted. Stop or another interruption cut the run short.
- Failed. The run start or provider turn failed.
- Cancelled. The server cancelled the presented run.

The thread status follows the status of the presented run, and `04-orchestration-core.md` owns the run transitions.

Pending request mark states:

- Absent. No approval request stays pending.
- Present. At least one approval request stays pending.

Pending request mark transitions:

- Absent to Present when an approval request becomes pending.
- Present to Absent when no approval request stays pending.
- The mark does not change the thread status.

Unread states:

- None. No unseen completed run.
- Completion unread. The presented run completed after last visit time.
- Failure unread. The presented run failed after last visit time or with no last visit time.

Unread transitions:

- None to Completion unread on a completed presented run after last visit time.
- None to Failure unread on a failed presented run after last visit time or with no last visit time.
- Completion unread or Failure unread to None on a visit at or after the finish time.
- Completion unread or Failure unread to None on a later active presented run.
- None to Completion unread or Failure unread on Mark thread unread.

Held queue states:

- Unheld. A queued run that may start.
- Held. A queued run that the server holds.
- Cancelled. A queued run that Remove queued message cancelled.

Held queue transitions:

- Unheld to Held on Stop or restart recovery under `04-orchestration-core.md` B35.
- Held to Unheld on a later user message under `04-orchestration-core.md` B18.
- Unheld or Held to Cancelled on Remove queued message.

## Data

### Thread

- Status. Text, required, visible. One of idle, queued, preparing, starting, running, completed, interrupted, failed, cancelled.
- Pending request mark. Pending request summary or null, required, visible. The mark is present while an approval request waits for an answer. The summary fields belong to `12-requests-and-approvals.md`.
- Last visit time. Timestamp, optional, visible. Absent or null until set. Visit thread moves it forward only. Mark thread unread moves it back to one millisecond before the presented run finish time.

### Queued run

- On hold. Boolean, optional, visible. True while the server holds the queued run. Absent means false.

### Thread unread state

The desktop app derives unread state. The server stores none of it. It is visible in the thread list and thread header. It uses thread status, presented run finish time and last visit time. The run finish time comes from `03-durable-state.md` and `04-orchestration-core.md`.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Emergency stop: thread id and optional run id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Emergency stop: wait for the provider worker to end | Agent process | 10 seconds. | The outcome of B45. |
| Edit queued message, Remove queued message, Visit thread and Mark thread unread: each thread id and queued run id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Edit queued message: text | Client | None | Blank text fails under E1. The server stores the text as sent. A later run start applies B44. |
| Visit thread: visit time | Client | A valid timestamp. No maximum length. | Invalid syntax fails under E12. |

## Messages and protocols

Scopes and error tags belong to `02-wire-protocol.md`. Field names belong to Raktar Code. Each command below needs the `state-operate` scope.

- Stop thread command. Client to server. Content and rules follow `04-orchestration-core.md` B23.
- Emergency stop command. Client to server. Content: thread id and optional run id. Reply: commit cursor, outcome and shared thread ids. A superseded request fails with reason superseded.
- Edit queued message command. Client to server. Content: thread id, queued run id and text. Reply: commit cursor.
- Remove queued message command. Client to server. Content: thread id and queued run id. Reply: commit cursor.
- Visit thread command. Client to server. Content: thread id and visit time. Reply: commit cursor.
- Mark thread unread command. Client to server. Content: thread id. Reply: commit cursor.
- Thread status and read state updates. Server to client through the Catalog stream and the Thread update channel of `02-wire-protocol.md`. Content: thread status, last visit time, changes to On hold and the pending request mark. Clients do not request derived status separately.
- Unanswered stop notice. Server to client through the Thread update channel. Content: the stop request and its unanswered marker after ten seconds.
- This area drives no outside protocol. The Agent Client Protocol stop path belongs to `05-provider-engine.md`. Docs: https://agentclientprotocol.com/

## Errors and edge cases

- E1. Edit text is blank or whitespace. The command fails and the queued message stays unchanged.
- E2. Edit names an unknown thread, unknown run or a run not with status queued. It fails and changes nothing.
- E3. Remove names an unknown thread, unknown run or a run not with status queued. It fails and changes nothing.
- E4. Remove cancels a queued run that an earlier run outlives. The thread status stays that of the earlier run.
- E5. Remove cancels the only queued run and no earlier run exists. The cancelled run becomes presented, so the thread status becomes cancelled.
- E6. Stop arrives with no in-flight run. It succeeds, holds any runs in the queue and changes no run status.
- E7. Stop gets no confirmation within ten seconds. The thread shows the unanswered stop notice and Emergency stop. The run stays open.
- E8. Emergency stop names a run id that is not the current target. It fails with reason superseded and changes nothing.
- E9. Emergency stop arrives after the run ended. No run status changes.
- E10. Emergency stop fails on the server. The person sees a failure notice and no run status changes.
- E11. Visit names a deleted or unknown thread. The command fails and records no visit.
- E12. A visit time has invalid syntax. The command fails and keeps last visit time.
- E13. Visit time is not later than last visit time. The command succeeds and changes nothing.
- E14. Mark thread unread arrives and the presented run has no finish time. It fails and last visit time stays.
- E15. A client repeats a command id. The stored reply returns and no second edit, removal or visit applies.
- E16. A person edits or removes a held queued run. It succeeds and other held queued runs stay held.
- E17. The client is offline. The app sends no command and shows connection state from `14-interface-state-and-sync.md`.
- E18. A pending approval request ends without changing the thread status. The pending request mark clears only when no other approval request stays pending.
- E19. The server refuses the update of a queued message. The app shows a notice under the top bar of the thread that the update failed. The edit stays open with its text. The person can close the notice, and it then stays away until another update fails. When the message left the queue, B50 holds. This is baseline behaviour.

## Acceptance criteria

- A1. (B1, B5, B6, B7, B8) Reach queued, preparing and starting on a presented run. Check each thread status value and idle with no presented run.
- A2. (B9, B10, B11, B12, B13) Run a provider turn through running, completed, interrupted, failed and cancelled. Check each thread status value.
- A3. (B2, B3, B4, B14, B15, E4) Add a held queued run and an outlived cancelled run. Check presented run choice, unchanged status and no hidden run.
- A4. (B17, B18, E18) Add a pending approval request to a run with status running. Check the separate mark, unchanged running status and mark clear on an answer and on Stop.
- A5. (B16, B19, B20, B21, B22, E6, E7) Stop a run with status running from control and shortcut. Check pending state, held queue, unanswered notice, interrupted status and Stop with no in-flight run.
- A6. (B23, B24, B25, B26, B27, E8, E9, E10) Emergency stop a stuck run. Check process stop, interrupted run and attempt, held queue, outcome, superseded and failure.
- A7. (B28, B29, B30, B31, B32, B33, B34, E1, E2, E3, E5, E16) Edit and remove queued messages, including held queued runs and bad input. Check text, order, hold and cancelled status. Check that the timeline shows no row for a removed message.
- A8. (B35, B36, B37, B38, B39, B40, E11, E12, E13, E14) Record visits, finish runs and mark unread. Check forward visit, first message water mark, unread kinds and failures.
- A9. (E15) Repeat one command id. Check stored reply and no second change.
- A10. (E17) Run offline. Check that the app sends no command and shows connection state.
- A11. (B41, B42, B43) Edit a queued message with a long text that `02-wire-protocol.md` B5 allows. Check that the server takes it.
- A12. (B41, B42, B44) Edit a queued message to 120,000 characters and to 120,001 characters. Check that the edit accepts both. Check that the first run starts and the second fails with an error item and sends no prompt.
- A13. (B45) For each wait with a time limit, let the other side stay silent. Check the end of the wait and the result of its row.
- A14. (B20, B22, B46) Stop a run of an agent that does not answer Stop. Check the line at the end of the timeline with the time since the stop. Wait ten seconds. Check that the line says that the agent did not answer Stop and that it holds Emergency stop. Activate Emergency stop. Check that the line goes away when the run ends.
- A15. (B47) Let a run fail. Check the notice under the top bar with the reason, and the error row in the timeline. Close the notice. Open another thread and come back. Check that the notice stays away. Let the next run fail too. Check that a new notice shows. Send a message to an agent that works. Check that the notice goes away when the run starts.
- A16. (B28, B48, B49, B50, E19) Hold the start of a run and send two more messages. Check that both wait in the queue. Type a text in the composer. Edit the first message. Check its text and the focus in the composer, and the cancel control in its row. Change the text and press the send shortcut. Check that the queue holds the new text and that the composer shows the typed text again. Edit the second message and cancel. Check that it has its old text. Let the server refuse the next update. Edit the second message, change its text and update it. Check the notice that the update failed and the open edit. Remove this message in a second client. Check that the edit ends and that a notice says that the app dropped the changed text. Clear the composer. Edit the first message and change its text. Remove this message in the second client. Check that the changed text is in the composer and that a notice says so.
- A17. (B20, B22, B46) Stop an agent that does not answer and wait ten seconds. Activate Stop again. Check that the line shows the pending stop state with a new time and no Emergency stop. Wait ten seconds. Check that Emergency stop is back.
- A18. (B24, B25, B45, B51, B52) Use an agent that does not answer Stop and that advertises no session close. Let it work, and queue a message behind the run. Send Stop thread. Send Emergency stop with no run id. Check the outcome released. Check that the run in flight has the status interrupted. Check that the queued run stays held. Check that the timeline shows no error row. Repeat this with an agent that advertises a session close and never answers it. Check the outcome releasing.
- A19. (B35, B39, B40, B53) Open a thread and let its run end. Check that the row shows no unread mark. Start the next run and give another window the focus. Let the run end. Check that the row shows the unread mark. Give the window the focus again. Check that the mark goes away. Check that the visit carries the time of the last change of the thread record. Let an agent write for three minutes in the open thread. Check that the server gets at most one visit in each minute. Let a test client send Mark thread unread for the open thread. Check that the row shows the unread mark. Give another window the focus and come back. Check that the mark is still there. Rename the thread. Check that the mark goes away.
- A20. (B20, B22, B46, B48, B54, B55) Let an agent stop a run of another thread, and let the agent of that thread give no answer. Check the line with the time in two clients. Check that it offers Emergency stop after ten seconds. Let an agent send a message to a thread with a run at work. Check that the queue shows the title of its sender and one line. Open the message. Check that its whole text shows. Remove it. Check that it is gone.
- A21. (B56, B57) Use a session with no `state-operate` scope with the environment of a thread. Let another client start a run and send one more message. Check that no stop control shows and that Escape sends no command. Check a disabled send control in its place. Remove the queued message. Check that it stays in the queue. Select its edit control. Check that the main control of the composer is disabled. Press the send shortcut. Check that the server gets no command. Cancel the edit. Let another client stop the run with an agent that does not answer. Check that the notice of B22 has no control for Emergency stop.

## Open questions

- Q1. Should Slice 1 change the model in an existing thread? Owner lane: spec lane for areas 13 and 05. Blocking requirement: B19 in `05-provider-engine.md`. Current default: no model change. Status: answered. Answer: model change mid thread waits for this area and `05-provider-engine.md`.
- Q2. How long does the pending stop state last before Stop is usable again? Owner lane: build. Blocking requirement: B20. Current default: ten seconds. Status: answered. Answer: ten seconds, and B20 says what a new activation does then.
- Q3. Which notice follows a successful Emergency stop? Owner lane: build. Blocking requirement: B26. Current default: a notice only for releasing. Status: answered. Answer: only the notice of B26.
