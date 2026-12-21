# 05 Provider engine

## Purpose

The provider engine drives one local agent through the Agent Client Protocol. It reads one configured provider and reports capabilities. It keeps one worker and conversation per thread. It runs one turn at a time, streams activity and answers requests.

## Scope and out of scope

In scope for Slice 1:

- One configured provider record as the engine reads it.
- One provider protocol driver for the Agent Client Protocol. Docs: https://agentclientprotocol.com/
- Its capability report.
- One provider worker, conversation and turn per thread.
- Streamed activity and approval request answers.

Waiting after Slice 1:

- More providers: `06-provider-onboarding.md` and a later part of this area.
- Subagents: `13-thread-operations-and-status.md` and a later part of this area.
- Tool injection: `22-tool-gateway-and-secrets.md` and a later part of this area.
- Checkpoints and conversation rollback: `19-git-and-checkpoints.md` and `21-conversation-context.md`.
- Fork, provider switch and compaction: `21-conversation-context.md`.
- Short text tasks and closing workers after idle time: a later part of this area.
- Provider usage limits: `24-usage-accounting.md`.
- User input questions, sign-in requests and standing approvals: `12-requests-and-approvals.md`.
- Secret asks: `22-tool-gateway-and-secrets.md`.

Outside this area:

- Provider detection, model list and ready check: `06-provider-onboarding.md`.
- Thread, run and turn state and start and stop commands: `04-orchestration-core.md`.
- Request cards, answer rules and stale notices: `12-requests-and-approvals.md`.
- Wire rules: `02-wire-protocol.md`.
- Durable state: `03-durable-state.md`.
- Timeline display: `11-conversation-timeline.md`.
- Settings storage and provider screens: `15-settings-and-preferences.md`.

## Actors

- Person. User who answers requests.
- Client. Program that reads activity and requests. The desktop app is first.
- Orchestration core. Starts and stops turns and routes answers.
- Provider engine. Owns the running provider.
- ACP driver. The provider protocol driver for the Agent Client Protocol.
- Agent. Local program that runs a turn and sends updates and requests.
- Configured provider. One configured local ACP agent entry.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It adds these local terms.

- Configured provider record. One configured provider as the engine reads it.
- Capability report. Driver features and limits. Shared term in `00-overview.md`.
- Native conversation id. Agent-assigned id.
- Approval request. Agent request for permission to run a tool call.
- Approval decision. Approve or decline answer to an approval request.

## Behaviour

### Configured provider

- B1. The engine reads a configured provider record by the model choice provider id.
- B2. Configured provider variables override host environment variables for the agent process.

### Capability report

- B3. The engine reports the driver capabilities in worker records and thread projections.
- B4. A capability marked false stays off in orchestration instead of failing at run time.
- B5. The ACP driver base report states the Data values. The worker report changes values that depend on agent support.

### Provider worker

- B6. The engine reuses a live worker for the conversation or opens one.
- B7. The engine starts the configured agent program and speaks the Agent Client Protocol on standard input and output.
- B8. The engine sends ACP initialize with client capabilities. It waits up to 90 seconds for the reply.
- B9. A live worker reports Ready. An orderly close reports Stopped. A failed worker connection reports Error with a safe error.
- B10. One live worker serves one provider conversation. It refuses a second thread.
- B11. An orderly close ends a worker. After an agent exit, the next turn starts a new agent process under the same worker.
- B12. An agent exit during a turn fails the turn with a transport error item. Pending requests and their request items become cancelled.

### Provider conversation

- B13. The engine binds one conversation to the app thread. A new conversation calls ACP session/new and stores the returned id as its native conversation id.
- B14. The engine reuses the conversation for later turns while its worker stays live.
- B15. A new worker reactivates an existing conversation with ACP session/load or session/resume, following agent capabilities.
- B16. Reactivation fails with an error when the agent advertises neither session/load nor session/resume.
- B17. A queued run holds a Reserved conversation with no worker and no native id. A conversation is Idle on create or resume and Active during a turn. It returns to Idle when the run ends, or Error when agent history is unusable.

### Turn and streamed activity

- B18. A turn starts by sending the user message to the conversation with ACP session/prompt.
- B19. Before the prompt, the engine applies the turn model to the ACP session. A model outside the advertised list fails the turn.
- B20. For Plan only work style, the engine selects a plan mode when the agent advertises one.
- B21. The engine turns ACP session/update notifications into activity items and streamed text updates.
- B22. Messages, reasoning, tool items, plan items and approval requests appear as activity items.
- B23. Assistant and reasoning text grows in place as chunks arrive. The streaming flag clears when the item completes.
- B24. Tool calls become tool items with status and their own fields, and command and generic tool items carry input and output.
- B25. A plan update with a step list becomes a plan item with ordered steps and each step state. Cancelled steps drop. A markdown or file plan update becomes a proposed plan. A plan removal marks the existing plan superseded.
- B26. The turn ends Completed on ACP stop reason end_turn.
- B27. The turn ends Failed with an error item on stop reason error, refusal, max_tokens or max_turn_requests. A prompt error also fails the turn.
- B28. A stop asks the agent to cancel the turn. An agent that negotiated protocol version 2 gets ACP session/close. Other agents get ACP session/cancel. The turn ends Interrupted after a successful stop.
- B29. Open running tool items end Completed on success, Failed on failure and Interrupted on stop.

### Request answers

- B30. On ACP session/request_permission, the engine records a pending approval request with its kind and prompt.
- B31. Execute is command, read, search and fetch are file read, and edit, delete and move are file change. Any other kind is command.
- B32. A read-only tool call needs no approval request.
- B33. Under Ask first, every other tool call creates a pending approval request.
- B34. Under Accept edits, a workspace file change needs no request. Other operations need one.
- B35. Under Routine actions or Unrestricted, operations need no request unless a sandbox policy denies them.
- B36. An operation denied by policy receives a decline outcome without a request.
- B37. An approval request waits until a person answers or the turn stops.
- B38. Approve returns the ACP allow-once option to the waiting agent callback. Decline returns reject-once. The turn continues from the agent.
- B39. When the agent offers no matching option, the engine returns a cancelled outcome to the agent.
- B40. A stop cancels pending requests and returns cancelled to the agent.
- B41. An orderly close cancels pending approval requests and closes the connection. A failed worker connection or a server restart expires pending approval requests.

## States and transitions

Worker states: ready, stopped and error. A new worker moves to ready on open. An orderly close moves it to stopped. A failed worker connection moves it to error. An agent exit leaves the worker ready.

Conversation states: reserved, idle, active and error. A queued run reserves a conversation. Its turn start moves it to active. A new conversation moves to idle on creation or resume. A turn start moves idle to active. A run end moves active to idle. Unusable history moves it to error.

Turn states: running, completed, failed, interrupted and cancelled. The engine accepts a prompt and moves a new turn to running. end_turn completes it. Error, refusal, limit stop reason or prompt error fails it. A successful stop interrupts it. A cancelled stop reason without a stop cancels it.

Approval request states: pending, resolved, cancelled and expired. An agent ask creates a pending request. The request flow resolves a request when it accepts an answer. Area 12 owns which answers count. A stop or an agent exit cancels a pending request. An orderly close cancels pending approval requests. A failed worker connection or a server restart expires pending approval requests.

## Data

### Configured provider record

- Id. Text, required, visible.
- Driver. Text, required, visible. The ACP driver in Slice 1.
- Enabled. Boolean, required, visible.
- Display name and accent color. Text, optional, visible.
- Environment variables. List, optional. Each entry has a name, a value, a sensitive flag and an optional redacted flag. Names visible. Sensitive values are secret and redacted. Plain values stay visible.
- Driver config. Object, optional, visible. Holds source, agent id or local command, executable override, arguments, auth method id and distribution preference.

### Capability report

The ACP driver base report starts with the values below. The worker report changes values that depend on the agent initialize reply and session setup. Clients see the worker report.

- Sessions. Many conversations per worker false. Model switch base false, worker true when session setup offers a model choice. Provider switch with handoff true. Permission mode switch false. Pending requests across restart false.
- Conversations. Empty conversation true. Snapshot read base false, worker true when the agent supports session load. Rollback through a fresh session true. Fork base false, worker true when the agent supports session fork. Fork from turn false. Native id exposed true.
- Turns. Native turn id false. Start and end events true. Interrupt true. Native resume false. Active steering false. Steer by interrupt and restart true. Queued messages true. End status quality strong.
- Streaming. Assistant text, reasoning and tool output true. Plan text false. Message completion true.
- Tools. Item ids and start, completion and output events true. MCP tools base false, worker true after session open. Dynamic callbacks false.
- Approvals. Command, file read and file change true. Patch false. Native request ids false. Live-only callbacks true. Subagent origin false.
- Planning. Plan updates, todo list and structured questions true. Proposed plan false. Plan delta item ids false.
- Subagents. All false.
- Context. System and developer context false. Synthetic user context, summaries and handoff summaries true. Delta and full thread handoff true.
- Checkpoints. App filesystem checkpoint and nested scopes true. Agent conversation rollback false. Agent rollback returns a snapshot true. Agent reads a snapshot base false, worker true when the agent supports session load.
- Identity. Conversation id strong. Turn, item and request id weak.
- Policy. Permission policy enforced at the client boundary.

### Provider worker record

- Id, configured provider and driver. Text, required, visible.
- Status. One of ready, stopped or error in Slice 1. Required, visible.
- Folder. Text, required, visible.
- Model. Text or null, required, visible.
- Capability report. Object, required, visible.
- Last error. Safe text or null, required, visible.
- Created at and updated at. Timestamps, required, visible.

### Provider conversation record

- Id, thread and configured provider. Text, required, visible.
- Worker. Text or null, visible.
- Native conversation id. Text or null, visible. Strong reference strength.
- Status. One of reserved, idle, active or error in Slice 1. Required, visible.

### Turn record

- Id, conversation and ordinal. Text or integer, required, visible.
- Status. One of running, completed, failed, interrupted or cancelled. Required, visible.
- Started at and completed at. Timestamps, required, visible.

## Messages and protocols

This area drives the Agent Client Protocol. The protocol owns its method names, request fields, notification fields and option kinds. Docs: https://agentclientprotocol.com/

Raktar Code names the record and activity fields.

Internal exchanges:

- Turn start. Orchestration core to provider engine. Content: thread, run, attempt, user message, model, permission mode, work style and folder. Reply: accepted or failure item.
- Turn stop. Orchestration core to provider engine. Content: thread, conversation and turn id. Reply: no content or interrupt error.
- Request answer. Orchestration core to provider engine. Content: request id and approval decision. Reply: no content or error.

Agent Client Protocol exchanges:

- Initialize. Server to agent. Content: version, client capabilities and client info. Reply: version, agent capabilities and agent info.
- New conversation. Server to agent with session/new. Content: folder, extra folders and MCP entries. Reply: session id and setup values.
- Reactivate conversation. Server to agent with session/load or session/resume. Content: session id and folder. Reply: setup values.
- Prompt. Server to agent with session/prompt. Content: session id and user content. Reply: stop reason.
- Activity stream. Agent to server with session/update. Content: message chunks, thought chunks, tool changes, plan changes and state updates.
- Permission ask. Agent to server with session/request_permission. Content: session id, tool details and options. Reply: selected option or cancelled.
- Stop. Server to agent with session/close or session/cancel. Content: session id. An agent that negotiated protocol version 2 gets session/close. Other agents get session/cancel.

## Errors and edge cases

- E1. An unknown configured provider id fails the turn with an error item and opens no worker.
- E2. A missing or failed agent program fails the worker and the turn with an error item.
- E3. The engine fails the start and the turn with an error item when the agent answers no startup call in 90 seconds.
- E4. An agent exit during a turn fails the turn with a transport error item. Pending requests and their request items become cancelled. The worker stays Ready. The next turn starts a new agent process.
- E5. An unconfirmed stop after 10 seconds returns a timeout error. The turn stays open.
- E6. An ACP prompt error fails the turn with an error item that holds a safe agent message.
- E7. A refusal, max_tokens or max_turn_requests stop fails the turn with a named error item. A refusal says the next turn excludes the message and reply.
- E8. A protocol version 1 agent with an ACP cancelled stop reason without a stop waits 3 seconds. The turn then cancels, or fails if the agent exits. A protocol version 2 agent cancels the turn at once.
- E9. A turn start during another active turn on the same conversation fails with an error item.
- E10. An answer for a missing, resolved or other worker request fails and changes nothing.
- E11. The engine ignores an undecodable ACP session update and the turn continues.

## Acceptance criteria

- A1. (B1, B2, E1) Run a turn with a known id and an unknown id. Check provider lookup, variable override and the error item.
- A2. (B3, B4, B5) Read the worker capability report. Check the base values and the values set by agent support.
- A3. (B6, B7, B8, B9, E2, E3) Open a worker with a good agent, a missing program and a slow handshake. Check reuse, status, timeout and error item.
- A4. (B10, B11, B12, E4) Attach a second thread, close a worker and kill the agent mid-turn. Check refusal, Ready status, cancelled request, same worker and new process.
- A5. (B13, B14, B15, B16, B17) Run two turns and restart the worker. Check session/new, reuse, load or resume, queued state, status and reload error.
- A6. (B18, B19, B20) Send a good model, an unlisted model and Plan only. Check prompt, model failure and plan mode.
- A7. (B21, B22, B23, B24, B25) Stream text, reasoning, tools, a plan and a request. Check items, text growth, status and streaming flags.
- A8. (B26, B27, B28, B29, E6, E7, E8) Test each turn outcome, prompt error, stop and agent cancel. Check statuses, error items, tool states and messages.
- A9. (B30, B31, B32, B33, B34, B35, B36) Send each request kind under each mode and a denying sandbox. Check kinds and automatic outcomes.
- A10. (B37, B38, B39, B40, B41, E10) Test approve, decline, no option, stop, close, failure and repeat. Check options, cancellation, expiry and error.
- A11. (E5, E9, E11) Fail a stop confirmation, start a second turn and send a bad notification. Check timeout, open turn, error item and continued turn.

## Open questions

- Q1. What startup timeout should the ACP worker use? Owner lane: build. Blocking requirement: B8 and E3. Current default: 90 seconds. Status: open.
- Q2. What stop confirmation timeout should a turn use? Owner lane: build. Blocking requirement: B28 and E5. Current default: 10 seconds. Status: open.
- Q3. Should Slice 1 support a model change during an existing thread? Owner lane: spec lane for area 13. Blocking requirement: B19. Current default: no model change mid thread in Slice 1. Status: open.
