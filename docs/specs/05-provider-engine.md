# 05 Provider engine

## Purpose

The provider engine drives one local agent through the Agent Client Protocol. It reads one configured provider and reports capabilities. It keeps one worker and conversation per thread. It runs one turn at a time, streams activity and answers requests. In Slice 2 it injects the tool endpoint into agent sessions and manages the session tool credential and the local tool helper process.

## Scope and out of scope

In scope for Slice 1:

- One configured provider record as the engine reads it.
- One provider protocol driver for the Agent Client Protocol. Docs: https://agentclientprotocol.com/
- Its capability report.
- One provider worker, conversation and turn per thread.
- Streamed activity and approval request answers.

In scope for Slice 2:

- Tool endpoint injection into a provider worker session over HTTP.
- The local tool helper process for an agent that takes a tool server over standard input and output only.
- The life of a session tool credential.
- The activity item and permission outcome of a call to the tool endpoint.

Waiting for later specs and areas:

- More providers: `06-provider-onboarding.md` and a later part of this area.
- Subagents: `13-thread-operations-and-status.md` and a later part of this area.
- User tool servers and the gateway to other tool servers: `22-tool-gateway-and-secrets.md` and a later part of this area.
- The tool endpoint over the agent protocol connection itself, for an agent that advertises that transport: a later part of this area.
- Deferred tool listing for a single agent: a later part of this area.
- Extra form requests of a single agent: a later part of this area and `12-requests-and-approvals.md`.
- Saved agent mode values and prompt instructions for Plan only: a later part of this area.
- Subagent state and waiting for background work in session tool credentials: a later part of this area.
- Checkpoints and conversation rollback: `19-git-and-checkpoints.md` and `21-conversation-context.md`.
- Fork, provider switch and compaction: `21-conversation-context.md`.
- Short text tasks and closing workers after idle time: a later part of this area.
- Provider usage limits: `24-usage-accounting.md`.
- User input questions, sign-in requests and standing approvals: `12-requests-and-approvals.md`.
- Secret asks: `22-tool-gateway-and-secrets.md`.
- The protocol version 2 rules of B28, E8 and the Stop message: a later part of this area.
- The Linux systemd scope for agent process containment: a later part of this area.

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
- Tool endpoint. Outside tool protocol surface that the agent calls.
- Tool helper process. Local process that the agent starts for the standard input and output entry.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It adds these local terms.

- Configured provider record. One configured provider as the engine reads it.
- Capability report. Driver features and limits. Shared term in `00-overview.md`.
- Native conversation id. Agent-assigned id.
- Approval request. Agent request for permission to run a tool call.
- Approval decision. Approve or decline answer to an approval request.
- Tool endpoint entry. Entry in one conversation setup that points the agent at the tool endpoint.
- Session tool credential. Credential that lets one provider worker call the tool endpoint for its thread.
- Startup call. One ACP initialize, session/new, session/load or session/resume call.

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
- B28. A stop asks the agent to cancel the turn. An agent that negotiated protocol version 2 gets ACP session/close. Other agents get ACP session/cancel. The turn ends Interrupted after a successful stop. The protocol version 2 part of this rule waits for a later part of this area.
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

### Slice 2: Tool endpoint injection

- B42. The engine gives the tool endpoint entry to a provider conversation for a thread. It injects the entry on a new conversation and on a reactivated conversation.
- B43. The engine injects the tool endpoint entry into each new agent process under a live worker for the thread.
- B44. The engine injects no tool endpoint entry for a worker with no thread.
- B45. The engine reads `agentCapabilities.mcpCapabilities` from the initialize reply.
- B46. An agent with `agentCapabilities.mcpCapabilities.acp` true waits for a later part of this area.
- B47. The engine sends the HTTP entry when the agent integration takes HTTP tool servers and `agentCapabilities.mcpCapabilities.http` is true. A person or client cannot change this choice. The provider record has no field for it.
- B48. Otherwise the engine sends the standard input and output entry.
- B49. The HTTP entry has name `raktar-code` and type `http`. It holds the tool endpoint address and an `Authorization` header with the Bearer session tool credential.
- B50. The standard input and output entry has name `raktar-code` and names the program of the tool helper process. The agent starts the helper process. The helper process gets the tool endpoint address and the Bearer session tool credential in its environment.
- B51. The engine builds the tool endpoint address from the bound listen address of the server and its port, with plain HTTP. It uses the tool endpoint path of `22-tool-gateway-and-secrets.md`.
- B52. An unspecified bound address of `0.0.0.0` or `::` maps to `127.0.0.1` in the address. An IPv6 address is in brackets.
- B53. Both bind hosts of `01-environment-runtime.md` B36 and B37 map to the loopback IPv4 address. The entry address is the same in Loopback mode and Network mode. The entry address does not change with the exposure mode.

### Slice 2: Session tool credential

- B54. The engine issues one session tool credential for a thread and configured provider before it opens a worker session for them.
- B55. The engine reuses a live credential that matches the thread and configured provider. Otherwise it revokes the credentials of the thread and issues a new one.
- B56. The server stores only a digest of the credential secret. It keeps the plain secret in memory for injection only. The secret never appears in a log, an activity item, an error or a client-visible record.
- B57. On worker release or close, the engine revokes the credential and clears the injected entry for the thread. Another live worker or a reserved replacement keeps the credential.
- B58. When an agent exits and a new agent process starts under the same worker, the engine keeps the credential. It injects the same entry again.
- B59. A credential stays valid while a request or provider turn uses it at least once in each 24 hours. A successful tool endpoint request refreshes it. A provider turn for its thread refreshes it and restores it when it has expired.
- B60. A server restart discards every session tool credential. A later worker for the thread issues a new credential.
- B61. The tool endpoint of this environment accepts the credential for its thread and configured provider. It accepts the credential as a Bearer credential in the `Authorization` header.

### Slice 2: Tool helper process

- B62. The agent starts the tool helper process because the standard input and output entry names its program. The process receives the tool endpoint address and the credential in its environment.
- B63. When the address or credential is absent, the tool helper writes an error to standard error and exits with code 2.
- B64. The tool helper reads JSON-RPC messages from standard input, one message per line. It sends each message to the tool endpoint as an HTTP POST with the credential.
- B65. The tool helper remembers the MCP session id from the endpoint response and the negotiated protocol version. It sends them in headers on later requests, as the Model Context Protocol requires.
- B66. The tool helper writes each JSON-RPC message from the endpoint to standard output on one line. It forwards streamed event messages as they arrive. It forwards responses from the agent back to the endpoint.
- B67. For a failed request, the tool helper writes a JSON-RPC error to standard output with code -32603. Its message states the HTTP status or the connection failure. It writes no error for a notification.
- B68. For a line that is not valid JSON, the tool helper writes a JSON-RPC parse error with code -32700 and a null id.
- B69. When standard input ends, the tool helper finishes its in-flight calls and exits. The agent sees the standard output of the helper close.

### Slice 2: Tool endpoint calls

- B70. A permission request for a tool endpoint call records a request kind under B31. A tool kind of other or no kind records request kind command.
- B71. Under Ask first and Accept edits, a tool endpoint call that is not a read or workspace file change creates a pending approval request. The rules of B33 and B34 apply.
- B72. Under Routine actions and Unrestricted, a tool endpoint call needs no approval request when no sandbox policy denies it. The engine returns the allow-once option of the agent. When the agent offers no matching option, it returns a cancelled outcome under B39.
- B73. When a sandbox policy denies a tool endpoint call, the engine sends no approval request. It returns the reject-once option of the agent, or a cancelled outcome when no such option exists.
- B74. A report from the agent of a tool endpoint call becomes one generic tool item in the thread activity. Its tool name is `raktar-code.<tool>`. It holds the call input, the call output and a status under B24 and B29.
- B75. The label and icon of the tool item come from the tool list of area 22 when that list holds the tool. Otherwise the label comes from the agent title or the tool name.
- B76. The tool endpoint adds no separate activity item.
- B77. A tool endpoint call with no tool call update from the agent adds no activity item.

### Slice 1 clarification: Startup calls

- B78. Each startup call has its own 90 second limit from the time the engine sends it. The startup calls are `initialize`, `session/new`, `session/load` and `session/resume`. The start has no shared limit over all calls.
- B79. The ACP `authenticate` call has no startup time limit.

### Slice 1 clarification: Conversation reactivation

- B80. When an agent advertises both `session/load` and `session/resume`, the engine uses `session/load`. It uses `session/resume` only when the agent does not advertise `session/load`.
- B81. During `session/load`, the agent sends its history again. The engine drops the replayed messages, thoughts, tool calls and plans, because the thread already holds them.
- B82. After `session/load`, the engine keeps the initialize reply capabilities and the load reply session id, models, config options and mode state. When the load reply omits config options, the engine keeps config options from a config option update received during the load.

### Slice 1 clarification: Initialize reply forms

- B83. The engine never refuses an agent because of the protocol version number. It selects the reply form by the fields of the initialize reply.
- B84. The version 2 form of the initialize reply holds the member `info`, an object with the string members `name` and `version`.
- B85. The engine reads every other reply in the version 1 form, whatever number `protocolVersion` carries.
- B86. A reply that fits neither form fails the start with an error item.
- B87. An agent that answers in version 2 form to a version 1 offer fails the start and the turn with an error item. This is a rule of Raktar Code, not baseline behaviour. It holds while the build offers version 1 only.

### Slice 1 clarification: Plan only work style

- B88. The engine injects the same tool endpoint entry and credential under Plan only as under Normal work.

### Slice 1 clarification: Agent process tree

- B89. On Linux and macOS the agent leads a process group of its own.
- B90. The normal end signal and the forced end signal go to the whole process group, so the children of the agent end too.
- B91. A process that left the process group can stay.
- B92. On Windows the engine ends the whole process tree at once by force. No normal end signal comes first.
- B93. On Windows the job object of the agent also ends a process whose parent has exited.
- B94. On Linux and macOS the agent process can exit by itself with an error code. The engine then sends the normal end signal to the rest of its process group.
- B95. The engine closes the input of the agent at the same moment as it sends the end signal.
- B96. On an orderly close, the engine ends the agent process and its process group by the rules of B89 to B94 for its operating system.
- B97. When a stop is not confirmed, the engine ends no agent process. The turn stays open. Descendant processes can stay.
- B98. On a failed worker connection, the engine ends the agent process and its process group by the same rules as an orderly close in B96.
- B99. On a server shutdown, the engine ends each agent process and its process group by the same rules as an orderly close in B96.
- B100. On Linux the baseline also starts the agent in a systemd scope. Stopping the scope ends every process in it, including a process that left the process group. This rule waits for a later part of this area and the Slice 1 build leaves it out.

### Slice 1 clarification: Orderly close

- B101. An orderly close sends ACP `session/close` only when the agent advertises session close. It also requires no restart, no teardown and no native response waiting for the transport. The engine waits up to 10 seconds for the reply. It ignores a failure or a timeout.
- B102. The engine does not close the agent input before `session/close`. After the `session/close` step or its skip, it closes the runtime connection. It closes the agent input at the same moment as it sends the end signal.
- B103. On Linux and macOS, after the normal end signal, the engine waits 5 seconds for the agent process and its process group to exit. It then sends the forced end signal to the group.
- B104. After a failed connection, the engine sends no `session/close` on the closed connection. It closes the runtime connection. On Linux and macOS it gives 1 second from the normal end signal to the forced end signal. On Windows it ends the whole process tree by force at once.

## States and transitions

Worker states: ready, stopped and error. A new worker moves to ready on open. An orderly close moves it to stopped. A failed worker connection moves it to error. An agent exit leaves the worker ready.

Conversation states: reserved, idle, active and error. A queued run reserves a conversation. Its turn start moves it to active. A new conversation moves to idle on creation or resume. A turn start moves idle to active. A run end moves active to idle. Unusable history moves it to error.

Turn states: running, completed, failed, interrupted and cancelled. The engine accepts a prompt and moves a new turn to running. end_turn completes it. Error, refusal, limit stop reason or prompt error fails it. A successful stop interrupts it. A cancelled stop reason without a stop cancels it.

Approval request states: pending, resolved, cancelled and expired. An agent ask creates a pending request. The request flow resolves a request when it accepts an answer. Area 12 owns which answers count. A stop or an agent exit cancels a pending request. An orderly close cancels pending approval requests. A failed worker connection or a server restart expires pending approval requests.

Session tool credential states: live, expired and revoked. A new credential is live. No successful request or provider turn for 24 hours moves it to expired. A provider turn for its thread moves an expired credential to live. A worker close, a thread revoke or a server restart revokes it. Only a live credential authenticates a request.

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

- Sessions. Many conversations per worker false. Model switch base false, worker true when session setup offers a model choice. Provider switch with context move true. Permission mode switch false. Pending requests across restart false.
- Conversations. Empty conversation true. Snapshot read base false, worker true when the agent supports session load. Rollback through a fresh session true. Fork base false, worker true when the agent supports session fork. Fork from turn false. Native id exposed true.
- Turns. Native turn id false. Start and end events true. Interrupt true. Native resume false. Active steering false. Steer by interrupt and restart true. Queued messages true. End status quality strong.
- Streaming. Assistant text, reasoning and tool output true. Plan text false. Message completion true.
- Tools. Item ids and start, completion and output events true. MCP tools base false, worker true after session open. Dynamic callbacks false.
- Approvals. Command, file read and file change true. Patch false. Native request ids false. Live-only callbacks true. Subagent origin false.
- Planning. Plan updates, todo list and structured questions true. Proposed plan false. Plan delta item ids false.
- Subagents. All false.
- Context. System and developer context false. Synthetic user context, summaries and switch briefings true. Delta and full thread context move true.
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

### Tool endpoint entry

The entry is visible to the agent only. It is not a client field.

- Name. Text, required. `raktar-code`.
- Transport. Text, optional. The HTTP entry has type `http`. The standard input and output entry has no type field.
- Address. Text, required. The tool endpoint address. The HTTP entry holds it. The helper case passes it in the environment.
- Credential. Secret, required. The Bearer session tool credential. The HTTP entry holds it in the authorization header. The helper case passes it in the environment.

### Turn record

- Id, conversation and ordinal. Text or integer, required, visible.
- Status. One of running, completed, failed, interrupted or cancelled. Required, visible.
- Started at and completed at. Timestamps, required, visible.

## Messages and protocols

This area drives the Agent Client Protocol and the Model Context Protocol. Each protocol owns its method names, request fields, notification fields and option kinds. Docs: https://agentclientprotocol.com/ and https://modelcontextprotocol.io/specification

Raktar Code names the record and activity fields.

Internal exchanges:

- Turn start. Orchestration core to provider engine. Content: thread, run, attempt, user message, model, permission mode, work style and folder. Reply: accepted or failure item.
- Turn stop. Orchestration core to provider engine. Content: thread, conversation and turn id. Reply: no content or interrupt error.
- Request answer. Orchestration core to provider engine. Content: request id and approval decision. Reply: no content or error.

Agent Client Protocol exchanges:

- Initialize. Server to agent. Content: version, client capabilities and client info. Reply: version and capabilities in the form of B84.
- New conversation. Server to agent with session/new. Content: folder, extra folders and the tool endpoint entry. Reply: session id and setup values.
- Reactivate conversation. Server to agent with session/load or session/resume. Content: session id, folder and the tool endpoint entry. Reply: setup values.
- Prompt. Server to agent with session/prompt. Content: session id and user content. Reply: stop reason.
- Activity stream. Agent to server with session/update. Content: message chunks, thought chunks, tool changes, plan changes and state updates.
- Permission ask. Agent to server with session/request_permission. Content: session id, tool details and options. Reply: selected option or cancelled.
- Stop. Server to agent with session/close or session/cancel. Content: session id. An agent that negotiated protocol version 2 gets session/close. Other agents get session/cancel. The protocol version 2 part of this message waits for a later part of this area.

Model Context Protocol exchange:

- Tool endpoint call. Agent, directly or through the tool helper process, to the tool endpoint. The endpoint speaks the Model Context Protocol. The injected entry and the credential reach the agent in ACP session setup. In the helper case they reach the helper in its process environment.

## Errors and edge cases

- E1. An unknown configured provider id fails the turn with an error item and opens no worker.
- E2. A missing or failed agent program fails the worker and the turn with an error item.
- E3. The engine fails the start and the turn with an error item when the agent answers no startup call in 90 seconds. The 90 seconds limit applies to each startup call on its own. The startup calls are `initialize`, `session/new`, `session/load` and `session/resume`. A sign-in call has no such limit.
- E4. An agent exit during a turn fails the turn with a transport error item. Pending requests and their request items become cancelled. The worker stays Ready. The next turn starts a new agent process.
- E5. An unconfirmed stop after 10 seconds returns a timeout error. The turn stays open.
- E6. An ACP prompt error fails the turn with an error item that holds a safe agent message.
- E7. A refusal, max_tokens or max_turn_requests stop fails the turn with a named error item. A refusal says the next turn excludes the message and reply.
- E8. A protocol version 1 agent with an ACP cancelled stop reason without a stop waits 3 seconds. The turn then cancels, or fails if the agent exits. A protocol version 2 agent cancels the turn at once. The protocol version 2 part of this rule waits for a later part of this area.
- E9. A turn start during another active turn on the same conversation fails with an error item.
- E10. An answer for a missing, resolved or other worker request fails and changes nothing.
- E11. The engine ignores an undecodable ACP session update and the turn continues.
- E12. An agent refuses `session/new`, `session/load` or `session/resume` because of the injected tool endpoint entry. The conversation does not open or resume. The start and turn fail with an error item. The engine sends no retry without the entry. It revokes a session tool credential issued for that attempt.
- E13. A call to the tool endpoint has a missing, malformed, unknown, expired or revoked credential. The tool endpoint returns HTTP 401 under `22-tool-gateway-and-secrets.md` and includes no credential value.
- E14. A credential has no successful request or provider turn for 24 hours. Its next tool endpoint request fails with HTTP 401 and the credential stays expired. A provider turn for its thread restores it.
- E15. The tool helper cannot reach the tool endpoint or gets a non-success HTTP status for a request. For a request it writes JSON-RPC error code -32603 to the agent with a short reason. A notification gets no answer. The helper stays running.
- E16. The tool helper starts without the address or credential in its environment. It writes a message to standard error and exits with code 2.
- E17. The tool helper reads a line that is not valid JSON. It writes JSON-RPC error code -32700 with a null id.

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
- A12. (B42, B43, B44) Open a new conversation, a reactivated conversation and a new agent process under one worker. Check the entry appears in each. Open a worker with no thread and check no entry.
- A13. (B45, B46, B47, B48) Set the initialize reply `mcpCapabilities` values. Check the `acp` wait, the HTTP entry with HTTP allowed and `http` true, and the other entry otherwise. Check the provider record has no setting for this choice.
- A14. (B49, B50, B51, B52, B53) Check the HTTP entry name, type, address and auth header. Check the standard input and output entry name, helper program, address and credential environment. Open each bind host and check the address, brackets and no exposure change.
- A15. (B54, B55, B56, B57, B58) Issue and reuse a credential and close a worker. Check issue before open, reuse on a match, digest storage, revoke and clear on close. Restart the agent under one worker and check the credential stays.
- A16. (B59, B60, B61, E13, E14) Hold a credential idle for 24 hours, run a request and a turn, then restart the server. Send a bad credential with no request or turn. Check refresh, restore, discard, new issue and HTTP 401.
- A17. (B62, B63, B64, B65, B66) Start the helper with and without its environment. Send calls, session headers, server messages, agent responses and streamed events. Check exit code 2, headers and stdout lines.
- A18. (B67, B68, B69, E15, E16, E17) Send a failed request, a notification, a bad line and end input. Check -32603, no notification answer, -32700, in-flight finish and stdout close. Check the helper stays running.
- A19. (B70, B71, B72, B73) Ask permission for a tool endpoint call under each permission mode and a denying sandbox. Check the request kind, pending approval, allow-once, cancelled on no option, reject-once and cancelled.
- A20. (B74, B75, B76, B77) Report a tool endpoint call with a listed and an unlisted tool. Check one generic item, tool name, input, output, status, label and no duplicate. Report no tool call update and check no item.
- A21. (B78, B79, E3) Hold each startup call for 90 seconds and hold `authenticate` longer. Check each call limit, no shared limit and no sign-in limit.
- A22. (B80, B81, B82) Reactivate with both calls advertised. Check the session/load choice and kept setup data. Replay messages, thoughts, tools and plans during the load. Check all replay drops and the thread history.
- A23. (B83, B84, B85, B86, B87) Answer initialize with both forms and different protocol version numbers. Send a reply that fits neither form and a version 2 answer to a version 1 offer. Check form reading, refused reply and refused start or turn.
- A24. (B88) Run Plan only and Normal work. Check the same injected entry and credential in both.
- A25. (B89, B90, B91, B92, B93, B94) Run an agent and child processes on each operating system. Check the process group, group signals, a process that left the group and the Windows force end. Check a job object process whose parent exited and the group signal after an error exit.
- A26. (B95, B96, B97, B98, B99, B100) Close an agent on each operating system by orderly close, unconfirmed stop, failed connection and server shutdown. Check the input close moment, ended group, staying process, Windows force and the later Linux scope.
- A27. (B101, B102, B103, B104) Close a worker with a slow session close, a silent agent and a failed connection. Check the close conditions, 10 seconds, close order, 5 seconds on Linux and macOS and 1 second there.
- A28. (E12) Refuse session setup because of the injected entry. Check the failed start, error item, no retry without the entry and credential revocation.

## Open questions

- Q1. What startup timeout should the ACP worker use? Owner lane: build. Blocking requirement: B8 and E3. Current default: 90 seconds. Status: open.
- Q2. What stop confirmation timeout should a turn use? Owner lane: build. Blocking requirement: B28 and E5. Current default: 10 seconds. Status: open.
- Q3. Should Slice 1 support a model change during an existing thread? Owner lane: spec lane for area 13. Blocking requirement: B19. Current default: no model change mid thread in Slice 1. Status: open.
