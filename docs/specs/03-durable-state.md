# Durable state

## Purpose

Durable state keeps the authoritative state of one environment across restarts. It records each committed change in an event log. It keeps projections that answer client reads. It makes command retries safe. It queues follow-up actions that run after a commit.

## Scope and out of scope

In scope for Slice 1:

- The event log and projections for projects, threads, runs, activity items and requests.
- Repeat-safe command records for project and thread commands.
- Queued follow-up actions for thread work.
- The database file that holds these records and the commit rules.

Waiting after Slice 1, in this area:

- Full text search, the search index, cleanup tasks, event log pruning and deleted thread purges belong to a later part of `03-durable-state.md`.
- The space report, database compaction and migrations beyond the Slice 1 schema belong to a later part of `03-durable-state.md`.

The startup migration gate and state home lock belong to `01-environment-runtime.md`.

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
- Client. Program that speaks the wire protocol. It sends commands with command ids and reads state.
- Server. One process for one environment. It opens the database, commits changes and reads state.
- Orchestration core and provider engine. Server parts that produce events, requests and follow-up actions.
- Follow-up worker. Server part that claims and runs queued follow-up actions.
- No outside tool takes part.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It adds four shared terms there: Event log, Repeat-safe command record, Queued follow-up action and Replay boundary.

- Event log. Ordered record of committed events for one environment.
- Event sequence. Integer that orders events in the event log.
- Event stream. One project or thread that owns an ordered event run.
- Stream position. Integer that orders one event within its event stream.
- Projection. Read model built from events for client reads.
- Projection position. Event sequence that a projection has applied last.
- Repeat-safe command record. Stored outcome of one command id for safe retry.
- Queued follow-up action. Work stored for a worker to run after commit.
- Replay boundary. Oldest event sequence kept for replay.
- Action owner. Worker that holds the right to record an outcome.
- Repeatable action. Follow-up action safe to run again after process loss.
- Process-bound action. Follow-up action tied to the old server process.

## Behaviour

Storage and commit:

- B1. The server keeps all durable state for one environment in one database file in the state home.
- B2. The database uses a write-ahead journal, enforces foreign keys and lets one writer commit at a time.
- B3. Readers see the latest committed state during a write.
- B4. Each committed command writes its events, projections, command record and actions in one transaction.
- B5. A failed commit leaves no event, projection, command record or action behind.
- B6. A committed command survives a server restart.

Event log:

- B7. The event log accepts only appends. It gives each stored event the next event sequence.
- B8. Each event records its id, stream position, type, time, payload and optional run and node references.
- B9. An event records its event stream and the command id when one applies.
- B10. The event log returns events in ascending sequence order. A read filters by start, end, thread, type, command id and limit.
- B11. The event log reports the latest sequence for the environment, for one thread and the replay boundary.
- B12. After commit, the server publishes committed events to live subscribers in sequence order. No subscriber sees an event before commit.

Projections:

- B13. The server answers client reads from projections, not from the event log.
- B14. A projection update and a thread or catalog snapshot carry the event sequence they reflect.
- B15. Projections hold the records for projects, threads, runs, activity items and requests.

Repeat-safe commands:

- B16. A command id can commit once. The repeat-safe command record stores that outcome.
- B17. A repeat of an accepted command id returns the recorded result sequence and events. It writes no event, action or update.
- B18. A repeat of a rejected command id returns the same rejection and error text. It writes no state change.
- B19. A command id that belongs to another thread or project fails with a conflict error and changes nothing.

Queued follow-up actions:

- B20. A queued follow-up action keeps its status, attempt count and last error across restarts.
- B21. The action queue ignores a second action with the same id.
- B22. The server runs at most one action per thread at a time. A later action waits for earlier actions.
- B23. A stop action may run ahead of a pending steer action for the same thread.
- B24. A worker claims one eligible action. The claim sets the owner and raises the attempt count by one.
- B25. Only the current action owner records an outcome. The queue refuses an outcome from a worker that lost ownership.
- B26. A failed action returns to pending with a retry delay. The delay starts at 100 ms and doubles up to 30 seconds.
- B27. After five failed attempts, the action becomes failed with its last error. Later actions then proceed.
- B28. A cancellation marks a pending or running action cancelled with a reason. The server never runs it later.
- B29. After the server process ends, startup recovery returns repeatable running actions to pending.
- B30. Startup recovery cancels running actions of the old process.
- B31. An action kind that the build cannot read becomes failed with an error. It blocks no later action.

## States and transitions

- Event log. The latest event sequence starts at 0 and grows with each commit. The replay boundary stays 0 in Slice 1.
- Command record. An unused command id becomes accepted on commit or rejected on refusal. Both states are final. A repeat changes nothing.
- Queued follow-up action. A new action waits as pending. A claim moves it to running. Success moves running to succeeded. A retry moves running to pending with a later time. The fifth failure moves running to failed. A cancellation moves pending or running to cancelled.
- Action ownership. A claim sets the owner. Success, failure, retry and cancellation clear the owner. Recovery clears the owner and moves running to pending or cancelled.
- Projection. A commit advances the position to the last event sequence it applied. A snapshot reads the position at its start. The position never moves back.
- Domain records. Projects and threads move from active to deleted. Runs, activity items and requests carry statuses from areas 04, 05 and 12.

## Data

The database file stores events, projections, repeat-safe command records and queued follow-up actions. Each field lists its type, requirement and client visibility.

### Event

- event sequence: integer, required, visible, order in the log.
- event id: text, required, visible, stable id.
- command id: text, optional, visible, causing command.
- stream: text, required, visible, event stream kind and id.
- stream position: integer, required, internal, position in its stream.
- type: text, required, visible, domain event kind.
- occurred at: timestamp, required, visible, time of the change.
- run id: text, optional, visible, run of the event.
- node id: text, optional, visible, turn step.
- payload: object, required, visible, event body.

### Repeat-safe command record

- command id: text, required, visible, client command id.
- target: text, required, visible, project or thread id.
- command name: text, required, visible, name of the command.
- accepted at: timestamp, required, internal, record time.
- status: text, required, visible, accepted or rejected.
- result sequence: integer, required, visible, sequence of the last event.
- error: text, optional, visible, rejection reason.

A command that writes no event records the current event sequence of its thread.

### Queued follow-up action

- action id: text, required, internal, unique id.
- command id: text, required, internal, queuing commit.
- thread id: text, required, internal, target thread.
- kind: text, required, internal, domain action kind.
- request body: object, required, internal, worker input fields.
- status: text, required, internal, pending, running, succeeded, failed or cancelled.
- attempt count: integer, required, internal, claims so far.
- available at: timestamp, required, internal, earliest claim time.
- owner: text, optional, internal, current owner worker.
- times: timestamps, required, internal, created, updated and completed times.
- last error: text, optional, internal, latest failure error.

### Project record

- project id: text, required, visible, unique id.
- title: text, required, visible, display title.
- workspace root: text, required, visible, folder where threads run.
- created at, updated at and deleted at: timestamps, visible, required except deleted at.

### Thread record

- thread id: text, required, visible, unique id.
- project id: text, required, visible, parent project.
- title: text, required, visible, display title.
- status: text, required, visible, thread status from area 04.
- latest activity at: timestamp, optional, visible, time of the latest activity item.
- created at, updated at and deleted at: timestamps, visible, required except deleted at.

### Run record

- run id: text, required, visible, unique id.
- thread id: text, required, visible, owning thread.
- ordinal: integer, required, visible, position in the thread.
- user message id: text, required, visible, starting user message.
- status: text, required, visible, run status from area 04.
- attempt: integer and text, required, visible, attempt number and status from area 04.
- configured provider: text, required, visible, configured provider.
- model: text, required, visible, chosen model.
- requested at, started at and completed at: timestamps, visible, required except started at and completed at.

### Activity item record

- item id: text, required, visible, unique id.
- thread id: text, required, visible, owning thread.
- run id: text, optional, visible, owning run.
- ordinal: integer, required, visible, position in the thread.
- type: text, required, visible, message, tool, change, command or request.
- status: text, required, visible, item status from areas 05 and 11.
- body: object, required, visible, text, input, output or detail.
- updated at: timestamp, required, visible, time of the last change.

### Request record

- request id: text, required, visible, unique id.
- thread id: text, required, visible, owning thread.
- activity item id: text, required, visible, timeline item for the request.
- kind: text, required, visible, ask kind from area 12.
- status: text, required, visible, pending, resolved, expired or cancelled.
- decision: text, optional, visible, approve or decline.
- created at and resolved at: timestamps, visible, required except resolved at.

### Projection position and replay boundary

- projection: text, required, internal, projection name.
- schema version: integer, required, visible, shape version.
- last applied sequence: integer, required, visible, last applied event sequence.
- replay boundary: integer, required, visible, oldest event sequence kept for replay.
- updated at: timestamp, required, internal, last write time.

Storage rules:

- The server keeps events, command records and actions internal. Clients read them only through the wire protocol.
- Projections are the source of truth after commit. The event log serves replay up to the replay boundary.
- Only the server writes the database file. Read paths use read-only access.

## Messages and protocols

These internal messages use durable state field names. Domain areas choose event types, action kinds and payload shapes. The wire protocol names client fields.

- Commit command: orchestration core or another domain service to durable state. Content: command id, command name, target, occurrence time, ordered events, queued actions and optional cancel selectors. Reply: command record, result sequence, stored events, committed flag and cancelled action ids.
- Event range read: wire protocol to event log. Content: start sequence, optional end sequence, thread id, event type, command id and limit. Reply: stored events in ascending order, latest sequence and replay boundary.
- Projection read: wire protocol to projection store. Content: view kind (catalog, project or thread) and target id. Reply: projection records and projection position.
- Committed event notice: commit path to subscribers. Content: stored events in sequence order. Reply: none.
- Action ready notice: commit path to follow-up workers. Content: thread ids and action kinds with work. Reply: none.
- Action claim: follow-up worker to action queue. Content: worker id and optional action kind filter. Reply: one action record with the worker as owner and one more attempt, or none.
- Action outcome: follow-up worker to action queue. Content: action id, worker id, outcome (succeeded, retry with delay or failed) and error text. Reply: accepted or owner mismatch.
- Action cancel: domain service inside a commit to action queue. Content: thread ids, action kinds and reason. Reply: cancelled action ids.
- Action recovery: server startup to action queue. Content: none. Reply: counts of requeued and cancelled actions.

This area drives no outside tool and uses no outside protocol.

## Errors and edge cases

- E1. On an empty database, the latest event sequence and the replay boundary are 0. A read returns an empty list.
- E2. A read at or past the latest event sequence returns an empty list and the current latest sequence.
- E3. A read before the replay boundary returns the boundary. The wire protocol sends a fresh snapshot in place of a replay.
- E4. A command id from another thread or the other target kind returns a conflict error. No state changes.
- E5. A repeat of a rejected command id returns the same rejection and detail after a restart. No state change.
- E6. The database waits up to 5 seconds for another process to release a lock. Then the commit fails with a busy error and no state change.
- E7. A commit that hits a full disk, a read-only file or an I/O error returns the cause. No state change occurs.
- E8. An action that fails its fifth attempt becomes failed with its last error. The thread then runs later actions.
- E9. The server process ends while actions run. Recovery returns a repeatable action to pending and cancels a process-bound action.
- E10. A server build finds an action kind that it cannot read. The queue fails it and runs later actions on the thread.
- E11. A worker loses ownership before it records an outcome. The queue refuses the outcome and keeps the later state.
- E12. A client event read skips an unknown event type and logs a warning. Other event reads fail on that event.
- E13. Offline: no case applies. Durable state uses no network.

## Acceptance criteria

- A1. (B1, B2, B3, B4, B6) Start one server with a fresh state home. Send one command and restart the server. Confirm all four record kinds survive in one database file.
- A2. (B5, E6, E7) Force a commit failure with a read-only state home, a busy lock and a write error. Confirm each error and no partial state.
- A3. (B7, B8, B9) Commit two thread events and one project event. Confirm sequence order, stream positions and recorded fields.
- A4. (B10, B11, E1, E2, E3) Read an empty log, a filtered read and a read before the boundary. Confirm the results, latest sequences and boundary.
- A5. (B12) Commit one command with two subscribers. Confirm both receive its events in sequence order after commit.
- A6. (B13, B14, B15) Read a thread snapshot and a catalog snapshot. Confirm the position and the records for the five object kinds.
- A7. (B16, B17, B19) Send one accepted command twice with the same id. Confirm one record, one event set and one reply. Reuse the id on another thread and confirm a conflict error.
- A8. (B18, E4, E5) Send one rejected command twice and again after a restart. Confirm the same rejection. Confirm a conflict error for a command id of the other target kind.
- A9. (B20, B21) Queue one action, then queue an action with the same id again. Confirm one stored action and its fields across a restart.
- A10. (B22, B23) Queue two actions for one thread and then a stop action during a pending steer. Confirm the order and the stop exception.
- A11. (B24, B25, B26, B27, E8, E11) Make an action fail twice, then five times. Confirm the claim, owner check, growing delay, fifth failure and next action.
- A12. (B28) Cancel one pending action and one running action. Confirm both become cancelled with the reason.
- A13. (B29, B30, E9) End the server process with one repeatable action and one process-bound action running. Restart and confirm both outcomes.
- A14. (B31, E10) Store one action with an unknown kind. Confirm it becomes failed and the next action runs.
- A15. (E12) Store one event with an unknown type. Confirm a client read skips it and an internal read fails.

## Open questions

- Q1. Which follow-up action kinds Slice 1 needs. Owner lane: spec lane for areas 04 and 05. Blocking requirement: B24. Current default: start a turn, stop a turn and answer a request. Status: open.
- Q2. Does a committed command survive a host power cut? Owner lane: Owner. Blocking requirement: B6. Current default: a committed command survives a server restart only. Status: open.
- Q3. When does cleanup advance the replay boundary? Owner lane: spec lane for the later part of area 03. Blocking requirement: B11. Current default: the boundary stays 0 in Slice 1. Status: open.
