# Durable state

## Purpose

Durable state keeps state for one environment across restarts. It records each committed change in an event log. It keeps projections that answer client reads. It makes command retries safe. It queues follow-up actions that run after commit.

## Scope and out of scope

In scope for Slice 1:

- The event log and projections for projects, threads, runs, activity items and requests.
- Repeat-safe command records for project, thread and environment commands.
- Queued follow-up actions for thread work.
- The database file and the commit rules.
- The one-time startup migration and readability of old events.

In scope for Slice 2:

- The stop maker and stop reason of a run record.

Waiting after Slice 1, in this area:

- Full text search, cleanup tasks, event log pruning and deleted thread purges wait for a later part of this area.
- The space report, database compaction and later migrations wait for a later part of this area.

The migration gate and state home lock belong to `01-environment-runtime.md`.

Outside this area:

- Wire snapshots, update streams, cursors and cursor fallback belong to `02-wire-protocol.md`.
- Thread, run and attempt state rules belong to `04-orchestration-core.md`.
- Provider conversations and turns belong to `05-provider-engine.md`.
- Project and workspace fields belong to `07-projects-workspaces.md`.
- Request cards, answers and stale notices belong to `12-requests-and-approvals.md`.
- Thread status labels and unread state belong to `13-thread-operations-and-status.md`.
- Checkpoints, Git state and worktrees belong to `19-git-and-checkpoints.md`.

## Actors

- Person. User at the desktop app or another client. The person sees state after a restart.
- Client. Program that speaks the wire protocol. It sends commands and reads state.
- Server. One process for one environment. It opens the database, commits changes and reads state.
- Orchestration core and provider engine. Server parts that produce events, requests and actions.
- Follow-up worker. Server part that claims and runs queued actions.
- No outside tool takes part.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It adds four shared terms there: Event log, Repeat-safe command record, Queued follow-up action and Replay boundary.

- Event sequence. Integer that orders events in the log.
- Event stream. One project or thread with an ordered event run.
- Stream position. Integer that orders one event in its stream.
- Projection position. Last thread event sequence that a projection applied.
- Action owner. Worker allowed to record an outcome.
- Repeatable action. Action safe to run again after process loss.
- Process-bound action. Action tied to the old server process.
- Turn step. One entry in a turn, such as a message, plan, tool call or request, whose id identifies it in events and requests.

## Behaviour

Storage and commit:

- B1. One database file in the state home holds all durable state for one environment.
- B2. The database uses a write-ahead journal, enforces foreign keys and lets one writer commit at a time.
- B3. Readers see the latest committed state during a write.
- B4. Each committed command writes its events, projections, command record and actions in one transaction.
- B5. A failed commit leaves no event, projection, command record or action behind.
- B6. A committed command survives a server restart.

Migrations:

- B34. Migrations run once at startup before the server accepts commands. Stored events from an older version stay readable.

Event log:

- B7. The event log accepts only appends. It gives each stored event the next event sequence. B45 gives the one exception.
- B8. Each event records its id, stream position, type, time, payload and optional run and turn step references.
- B9. An event records its event stream and the command id when one applies.
- B10. The event log returns events in ascending sequence order. A read filters by start, end, thread, type, command id and limit.
- B11. The event log reports the latest sequence for the environment and for one thread.
- B12. After commit, the server publishes events to live subscribers in sequence order. No subscriber sees an event before commit.

Projections:

- B13. The server answers client reads from projections, not from the event log.
- B14. A projection update and a thread or catalog snapshot carry the event sequence they reflect.
- B15. Projections hold records for projects, threads, runs, activity items and requests.
- B35. Only thread commits advance the stored projection position. Project commits update project records without moving it.

Repeat-safe commands:

- B16. A command id is the global key and can commit once. Its record stays for the database lifetime.
- B17. A repeat of an accepted ordinary thread command returns its recorded outcome sequence and events. It writes nothing.
- B18. A repeat of a stored rejection returns the same rejection and error text. It writes no state change.
- B19. A command id that belongs to another target fails with a conflict error and changes nothing. A target is a thread, a project or the environment.
- B32. Two commands for messages on hold wait for a later part of `04-orchestration-core.md`. One starts the queue again, and one starts one queued message. The rule for their repeat comes with them.
- B33. A repeat of a project command returns its command record and outcome sequence with no stored events.
- B37. Mode limits, policy limits and steers blocked by a pending question record no rejection.

Queued follow-up actions:

- B20. A queued follow-up action keeps its status, attempt count and last error across restarts.
- B21. The action queue ignores a second action with the same id.
- B22. The server runs at most one action per thread at a time. A running action blocks every later action of that thread.
- B23. An earlier pending action blocks later actions of that thread even while it waits in its retry delay. A stop action does not wait for a steer action of the same thread, running or pending. Nothing else skips ahead.
- B24. A worker claims one eligible action. The claim sets the owner and raises the attempt count by one.
- B25. Only the current action owner records an outcome. The queue refuses an outcome from a lost owner.
- B26. A failed action returns to pending with a retry delay. The delay starts at 100 ms and doubles up to 30 seconds.
- B27. After five failed attempts, an ordinary action becomes failed with its last error. Later actions then proceed.
- B28. A cancellation marks a pending or running action cancelled with a reason. The server never runs it later.
- B29. After the server process ends, startup recovery returns repeatable running actions to pending.
- B30. Startup recovery cancels pending and running process-bound actions of the old process.
- B31. An action kind that the build cannot read becomes failed with an error and blocks no later action.
- B36. An action that starts or restarts a run retries past five attempts until the run start finishes or fails.

### Slice 1 clarification: Limits of the inputs

- B38. The table of input limits in Data gives the bounds of this area that no other rule states.
- B39. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B40. An input with no maximum length or with the entry None has no bound of its own, as in the baseline.

### Slice 1 clarification: Read-only database file

- B41. The server checks its write access before it opens its database at the start. It checks the state home, the database file and each file beside it. The files beside it belong to the write-ahead journal of B2. A file that does not exist passes. This is a rule of Raktar Code, not baseline behaviour. The baseline finds a missing write access only at its first write.
- B42. When this check fails, the server does not open the database and does not start. It changes no stored file, and no new file stays after a refused start. To check the write access of the state home, the server can make a probe file there and remove it at once. The server makes each check of B41, also when another one failed, so that the error of B43 can name each path. This is a rule of Raktar Code, not baseline behaviour. The baseline does not start either, because it writes to the database at each start before it is ready.
- B43. The error names each file or folder with no write access and tells the person to make it writable. A start from the command line prints it to standard error and exits with exit code 1 under `01-environment-runtime.md` B4. The desktop app follows `01-environment-runtime.md` B28 to B31 and E8.
- B44. On Linux and macOS, a file beside the database can stay read-only after the person makes the database file writable again. This happens when another program opened the read-only database. The check of B41 finds this file, and the error names it too. The error never tells the person to remove it, because the journal can hold committed changes.

### Slice 1 clarification: Sensitive values in the event log

- B45. The server changes a stored event only to keep a sensitive value out of the event log, as `15-settings-and-preferences.md` B197, B199 and B201 say. It changes a stored reply of a command record for the same reason only. The event keeps its id, event sequence, stream position, type and time. A value record of `15-settings-and-preferences.md` B189 can be outside the database file of B1. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Repeat of an environment command

- B46. A repeat of an accepted command with the target kind environment returns its stored reply and changes nothing. A repeated check request starts no second check. This is a rule of Raktar Code, because the baseline keeps no record of such a command.

### Slice 1 clarification: Command id with another command name

- B47. A client can send the id of an accepted command again for the same target, but with another command name. The server then refuses the command with the tag `conflict` and changes nothing. The record of the first command stays as it is. This is an exception to `02-wire-protocol.md` B11 and E11. It is a rule of Raktar Code, not baseline behaviour. The baseline returns the stored reply of the first command.

## States and transitions

- Event log. The latest sequence starts at 0 and grows with each commit. The replay boundary stays 0 in Slice 1, so no event is missing.
- Command record. An unused command id becomes accepted on commit or rejected on refusal. Both are final. A repeat changes nothing.
- Queued follow-up action. A new action is pending. A claim moves it to running. Success moves it to succeeded. A retry moves it to pending later. An ordinary action fails after five tries. A cancellation cancels pending or running actions. Recovery requeues running repeatable actions and cancels pending or running process-bound actions.
- Action ownership. A claim sets the owner. Any outcome or cancellation clears it. Recovery clears the owner of running actions.
- Projection. A thread commit advances the position to its last applied event sequence. A snapshot reads the position at its start. It never moves back.
- Domain records. Projects and threads move from active to deleted. Runs, activity items and requests carry statuses from areas 04, 05 and 12.

## Data

The database file stores events, projections, command records and actions. Each field lists type, requirement and visibility.

**Event**

- event sequence: integer, required, visible, log order.
- event id: text, required, visible, stable id.
- command id: text, optional, visible, causing command.
- stream: text, required, visible, event stream kind and id.
- stream position: integer, required, internal, position in its stream.
- type: text, required, visible, domain event kind.
- occurred at: timestamp, required, visible, change time.
- run id: text, optional, visible, run of the event.
- turn step id: text, optional, visible, turn step.
- payload: object, required, visible, event body.

**Repeat-safe command record**

- command id: text, required, visible, global key from the client.
- target kind: text, required, visible, project, thread or environment. The kind environment is for a command that belongs to no project and no thread. Examples are a change of the server settings and a check request. It is a rule of Raktar Code, because the baseline keeps no record of such a command.
- target: text, required, visible, project id, thread id or environment identity.
- command name: text, required, visible, name of the command.
- accepted at: timestamp, required, internal, record time.
- status: text, required, visible, accepted or rejected.
- outcome sequence: integer, required, visible, last event sequence.
- error: text, optional, visible, rejection reason.
- stored reply: object, optional, visible, the reply of an accepted command. A command with the target kind environment always has it.

A command that writes no event records the current event sequence of its thread.
No timer removes a command record.

**Queued follow-up action**

- action id: text, required, internal, unique id.
- command id: text, required, internal, queuing commit.
- thread id: text, required, internal, target thread.
- kind: text, required, internal, domain action kind.
- request body: object, required, internal, worker input fields.
- status: text, required, internal, pending, running, succeeded, failed or cancelled.
- attempt count: integer, required, internal, claims so far.
- available at: timestamp, required, internal, earliest claim time.
- owner: text, optional, internal, current owner worker.
- times: timestamps, internal, required for created and updated, optional for completed.
- last error: text, optional, internal, latest failure error.

**Project record**

- project id: text, required, visible, unique id.
- title: text, required, visible, display title.
- workspace root: text, required, visible, folder where threads run.
- created, updated and deleted at: timestamps, visible, required except deleted at.

**Thread record**

- thread id: text, required, visible, unique id.
- project id: text, required, visible, parent project.
- title: text, required, visible, display title.
- status: text, required, visible, thread status from area 04.
- provider: text, required, visible, id of the configured provider.
- model: text, required, visible, chosen model.
- permission mode: text, required, visible, one of the modes of `04-orchestration-core.md` B44.
- work style: text, required, visible, one of the work styles of `04-orchestration-core.md` B45.
- created, updated and deleted at: timestamps, visible, required except deleted at.

Area 09 derives latest activity time from run and activity item records.

**Run record**

- run id: text, required, visible, unique id.
- thread id: text, required, visible, owning thread.
- ordinal: integer, required, visible, position in the thread.
- user message id: text, required, visible, starting user message.
- queued message: object, optional, visible, message id, maker, text and created time of the message while the run waits. With an agent as the maker it also holds the id of the sending thread.
- status: text, required, visible, run status from area 04.
- current attempt: text, optional, visible, attempt from area 04.
- stopped by: text, optional, visible, `person` or `agent`, set when a stop ended the run as interrupted. Emergency stop gives `person`. When several stops came for one run, the newest one counts. A restart of the server and a removal from the queue set nothing here.
- stop reason: text, optional, visible, at most 2,000 characters, the reason that an agent gave with its stop. With `person` it is absent.
- configured provider: text, required, visible, configured provider.
- model: text, required, visible, chosen model.
- requested, started and completed at: timestamps, visible, required except started and completed.

Area 04 owns the attempt record and its fields. Only a run with the status queued has a queued message. The field goes away when the run starts or ends. The way in which the server keeps it is a build choice. The baseline keeps a record for each message instead. `04-orchestration-core.md` B117 says when the ordinal of a run changes.

**Activity item record**

- item id: text, required, visible, unique id.
- thread id: text, required, visible, owning thread.
- run id: text, optional, visible, owning run.
- attempt id: text, optional, visible, attempt of the run that made the item. A record with no attempt has no such field.
- ordinal: integer, required, visible, position in the thread.
- type: text, required, visible, activity item kind from area 11.
- status: text, required, visible, item status from areas 05 and 11.
- body: object, required, visible, text, input, output, detail or changed files.
- updated at: timestamp, required, visible, time of the last change.

**Request record**

- request id: text, required, visible, unique id.
- thread id: text, required, visible, owning thread.
- turn step id: text, required, visible, raising turn step.
- provider turn id: text, optional, visible, provider turn of the request.
- kind: text, required, visible, ask kind from area 12.
- status: text, required, visible, pending, resolved, expired or cancelled.
- created and resolved at: timestamps, visible, required except resolved at.

Area 12 owns request decisions and answers.

Storage rules:

- The server keeps events, command records and actions internal. Clients read them only through the wire protocol.
- Projections are the source of truth after commit. The event log replays events above the replay boundary.
- The projection position and the replay boundary are separate.
- Only the server writes the database file. Read paths use read-only access.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Thread commit and Project commit: command id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Stored records of this area | Stored state | None | No refusal. An unreadable action becomes failed under E10. An unknown event type follows E12. |

## Messages and protocols

These messages use durable state field names. Domain areas choose event types, action kinds and payload shapes. The names of the event types and the fields of their payloads are a build choice. The wire protocol names client fields.

- Thread commit: from domain services to durable state. Content: command id, target thread, ordered events, queued actions and cancel selection. Reply: command record, outcome sequence, stored events, cancelled count and repeat flag.
- Project commit: from domain services to durable state. Content: command id, target project and one event. Reply: command record and outcome sequence. No stored events return.
- Event range read: from wire protocol to event log. Content: start sequence, optional end, thread, type, command id and limit. Reply: stored events in ascending order. Latest sequence and replay boundary come from separate queries.
- Projection read: from wire protocol to projection store. Content: view kind and target id. Reply: projection records and snapshot sequence.
- Committed event notice: from commit path to subscribers. Content: stored events in sequence order. Reply: none.
- Action work: workers and the action queue exchange claims, outcomes, cancellations and recovery requests. The durable state layer names their fields.

This area uses no outside tool or outside protocol.

## Errors and edge cases

- E1. On an empty database, the latest sequence and replay boundary are 0. A read returns no events.
- E2. A read at or past the latest event sequence returns an empty list and the current latest sequence.
- E3. A resume cursor below the replay boundary gets a fresh snapshot.
- E4. A command id from another thread or another target kind returns a conflict error. No state changes.
- E5. A repeat of a stored rejection returns the same rejection and detail after a restart. No state change occurs. A refusal from a permission mode limit, a policy limit or a pending question records no rejection, so a retry evaluates again.
- E6. The database waits 5 seconds for a lock held elsewhere. Then the commit fails with a busy error and no state change.
- E7. A commit that hits a full disk, a read-only file or an I/O error returns the cause and changes nothing.
- E8. An ordinary action that fails its fifth attempt becomes failed with its last error. The thread then runs later actions.
- E9. The server process ends while actions run. Recovery requeues a running repeatable action and cancels pending or running process-bound actions.
- E10. A build finds an action kind it cannot read. The queue fails it and runs later actions.
- E11. A worker loses ownership before it records an outcome. The queue refuses the outcome and keeps its state.
- E12. A client event read skips an unknown event type and logs a warning. Other event reads fail on that event. At the server start, an unknown event of a setting follows `15-settings-and-preferences.md` B171.
- E13. Offline: no case applies.
- E14. The state home, the database file or a file beside it has no write access at the start. The check of B41 fails. The server exits before readiness with exit code 1 under `01-environment-runtime.md` B4. No stored file changes, and no new file stays. The error of B43 names each file or folder and the fix.

## Acceptance criteria

- A1. (B1, B2, B3, B4, B6) Start a server with a fresh state home. Send a command and restart. Confirm the four record kinds survive in one file.
- A2. (B5, E6, E7) Force a commit failure with a read-only state home, a busy lock and a write error. Confirm each error and no partial state.
- A3. (B7, B8, B9) Commit two thread events and one project event. Confirm sequence order, stream positions and fields.
- A4. (B10, B11, E1, E2, E3) Read an empty log, a filtered read and a cursor below the boundary. Confirm results, latest sequences and fresh snapshot.
- A5. (B12) Commit one command with two subscribers. Confirm both receive its events in sequence order after commit.
- A6. (B13, B14, B15) Read a thread snapshot and a catalog snapshot. Confirm the position and the five object kinds.
- A7. (B16, B17, B19) Send an accepted ordinary command twice with the same id. Confirm one record and one reply survive a restart. Reuse the id on another thread and confirm a conflict.
- A8. (B18, B37, E4, E5) Send a stored rejection twice and again after a restart. Confirm the same rejection. Trigger a state-dependent refusal and confirm a retry evaluates again. Confirm a conflict error for another target kind.
- A9. (B20, B21) Queue an action, then queue an action with the same id again. Confirm one stored action and its fields across a restart.
- A10. (B22, B23) Queue two actions for one thread and then a stop action during a pending steer. Confirm the order and stop exception. Queue a stop action in retry delay and then a ready steer action for the same thread. Confirm the steer waits for the stop action to end.
- A11. (B24, B25, B26, B27, B36, E8, E11) Make an ordinary action fail twice, then five times. Confirm the claim, owner check, growing delay, fifth failure and next action. Confirm a starting-run action retries past five attempts.
- A12. (B28) Cancel a pending action and a running action. Confirm both become cancelled with the reason.
- A13. (B29, B30, E9) Queue one pending process-bound action. End the server process with a repeatable action and a process-bound action running. Restart and confirm all three.
- A14. (B31, E10) Store an unknown action kind. Confirm it becomes failed and the next action runs.
- A15. (E12) Store an event with an unknown type. Confirm a client read skips it and an internal read fails.
- A16. (B32, B33) Repeat a project command. Check that it stores no events. Check that the server knows no command that starts the queue again and none that starts one queued message.
- A17. (B34) Start the server on an older schema. Confirm migrations run once before the server accepts commands. Confirm old stored events remain readable.
- A18. (B35) Commit one project change and one thread change. Confirm only the thread change advances the stored projection position.
- A19. (B38, B39, B40) Store a long text field in a record of this area. Check that the server reads it as stored.
- A20. (B41, B42, B43, B44, E14) Take the write access from the state home. Then take it only from the database file and then only from each file beside it. For this last step, leave the files beside the database from a start that did not close cleanly. Start the server from the command line each time. Check exit code 1, no readiness and the name of the file or folder in the error. Check that the error tells the person to make it writable and never to remove a file. Check that no stored file changed and that no new file stays. Take the write access from the state home and from the database file together. Check that the error names both. Start the desktop app in one of these cases and check the startup failure of `01-environment-runtime.md` E8. Give the write access back and start again. Check that the server reports ready and keeps the stored state. Do all this on Windows, Linux and macOS.
- A21. (B7, B45) Let the server take a sensitive value out of an old event of a setting. Check that this event has the same id, event sequence, stream position, type and time as before. Check that the number of events is the same. Check that the payload of every other event is the same as before. Check that the stored reply of that save keeps its command id and its outcome sequence.
- A22. (B19, B46) Save a server setting and repeat the command with its command id. Check that the reply is the same. Check that the event log has no new event. Send a check request and repeat it with its command id. Check that the server starts one check only. Send a Create project command with the command id of the setting. Check the conflict error.
- A23. (B17, B47) Rename a thread. Send its command id again with the name of the command that retires this thread. Check the tag `conflict`. Check that the thread is still active. Send the first command again with its id. Check that the reply is the same as the first one.
- A24. (B15) Let an agent stop a run with a reason. Read the run record in a client. Check that it names an agent and holds the reason. Restart the server and read it again. Check the same values. Let a person stop a run. Check that its record names a person and holds no reason. Let an agent stop a run with a reason while the agent of this run gives no answer. Let a person use Emergency stop. Check that the record names a person and holds no reason.

## Open questions

- Q1. Which follow-up action kinds Slice 1 needs. Owner lane: spec lane for areas 04 and 05. Blocking: B24. Current default: start a turn, steer a turn, stop a turn and answer a request. It also includes release of the provider worker of a thread when the thread retires or its provider choice changes. Status: answered.
- Q2. Does a committed command survive a host power cut? Owner lane: Owner. Blocking: B6. Current default: a committed command survives a server restart only. Status: answered. The Owner accepted the default.
- Q3. When does cleanup advance the replay boundary? Owner lane: spec lane for the later part of area 03. Blocking: B11. Current default: the boundary stays 0 in Slice 1. Status: answered. Answer: never in Slice 1, because no cleanup of the event log exists yet.
