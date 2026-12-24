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
- The result of changed settings for a live provider worker.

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
- A short first tool list with a search for the other tools: a later part of this area and of `22-tool-gateway-and-secrets.md`. In this slice the agent gets the whole tool list.
- The list of commands that an agent offers: a later part of this area and `10-thread-creation-and-composer.md`.
- A notice that an agent sends: a later part of this area and of `11-conversation-timeline.md`.
- File calls and terminal calls of the agent to the client: a later part of this area and `17-terminals-and-previews.md`.
- Extra form requests of some agents: a later part of this area and `12-requests-and-approvals.md`.
- Saved agent mode values, and the standing instructions that the baseline puts before a prompt: a later part of this area.
- The result of a tool endpoint call that the agent left out or made shorter: a later part of this area. The baseline fills it in from its own record.
- A call of a tool from a shell of the agent: a later part of this area and of `22-tool-gateway-and-secrets.md`.
- Subagent state and waiting for background work in session tool credentials: a later part of this area.
- Checkpoints and conversation rollback: `19-git-and-checkpoints.md` and `21-conversation-context.md`.
- The history of the thread as a text for the new conversation of B208: `21-conversation-context.md`.
- Fork, provider switch and compaction: `21-conversation-context.md`.
- The fixed advice for a request that is too large for the provider: `21-conversation-context.md`.
- The setting that holds the text of an answer until its end: `15-settings-and-preferences.md`.
- A plan mode in an agent option outside the category `mode`: a later part of this area.
- Short text tasks and closing workers after idle time: a later part of this area.
- Provider usage limits: `24-usage-accounting.md`.
- User input questions, sign-in requests and standing approvals: `12-requests-and-approvals.md`.
- Secret asks: `22-tool-gateway-and-secrets.md`.
- The protocol version 2 rules of B27, B28, B129, E8 and the Stop message: a later part of this area.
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
- B12. An agent exit during a turn fails the turn with a transport error item. Pending requests and their request items become cancelled. An end that the server causes is no such exit. `13-thread-operations-and-status.md` B24, `09-sidebar-and-threads.md` B26 and `04-orchestration-core.md` B121 give the results of Emergency stop, of a deleted thread and of an orderly stop of the server. B207 gives the result of a change of the settings.

### Provider conversation

- B13. The engine binds one conversation to the app thread. A new conversation calls ACP session/new and stores the returned id as its native conversation id.
- B14. The engine reuses the conversation for later turns while its worker stays live.
- B15. A new worker reactivates an existing conversation with ACP session/load or session/resume, following agent capabilities. This holds after a restart of the server too, so the server keeps the native conversation id in its store. This is baseline behaviour.
- B16. Reactivation fails when the agent advertises neither session/load nor session/resume. B208 says what follows.
- B17. A queued run holds a Reserved conversation with no worker and no native id. A conversation is Idle on create or resume and Active during a turn. It returns to Idle when the run ends, or Error when agent history is unusable.

### Turn and streamed activity

- B18. A turn starts by sending the user message to the conversation with ACP session/prompt.
- B19. Before the prompt, the engine applies the turn model to the ACP session. A model outside the advertised list fails the turn. B121 to B128, B166 and E20 state how the engine applies the model of a turn.
- B20. For Plan only work style, the engine selects a plan mode when the agent advertises one. B121 to B128 state how the engine applies the mode of a turn.
- B21. The engine turns ACP session/update notifications into activity items and streamed text updates.
- B22. Messages, reasoning, tool items, plan items and approval requests appear as activity items.
- B23. Assistant and reasoning text grows in place in the steps of B133 to B141. The streaming flag clears when the item completes.
- B24. Tool calls become tool items with status and their own fields, and command and generic tool items carry input and output.
- B25. A plan update with a step list becomes a plan item with ordered steps and each step state. Cancelled steps drop. A markdown or file plan update becomes a proposed plan. When the agent takes a plan away, the plan counts as superseded. Its plan item gets the status completed and keeps its last steps.
- B26. The turn ends Completed on ACP stop reason end_turn.
- B27. The turn ends Failed with an error item on stop reason error, refusal, max_tokens or max_turn_requests. A prompt error also fails the turn. The stop reason error exists in protocol version 2 only, and this part of the rule waits for a later part of this area.
- B28. A stop asks the agent to cancel the turn. An agent that negotiated protocol version 2 gets ACP session/close. Other agents get ACP session/cancel. The turn ends Interrupted after a successful stop. The protocol version 2 part of this rule waits for a later part of this area.
- B29. Open running tool items end Completed on success, Failed on failure and Interrupted on stop. `04-orchestration-core.md` B127 says how they end after a restart of the server.

### Request answers

- B30. On ACP session/request_permission, the engine records a pending approval request with its kind and prompt. The prompt is the text that the card shows under `12-requests-and-approvals.md` B3.
- B31. Execute is command, read, search and fetch are file read, and edit, delete and move are file change. Any other kind is command. This is the kind of the request on its card. B188 says which calls need no approval.
- B32. A read-only tool call needs no approval request. B188 names the tool kinds that count as read-only.
- B33. Under Ask first, every other tool call creates a pending approval request.
- B34. Under Accept edits, a file change in the workspace needs no request. B189 to B192 say which file change this is. Other operations need a request.
- B35. Under Unrestricted, operations need no request unless a sandbox policy denies them. B205 names one more exception. B195 and B196 say how a thread with Routine actions runs in this slice.
- B36. An operation denied by policy receives a decline outcome without a request.
- B37. An approval request waits until a person answers or the turn stops.
- B38. Approve returns the ACP allow-once option to the waiting agent callback. Decline returns reject-once. The turn continues from the agent.
- B39. When the agent offers no matching option, the engine returns a cancelled outcome to the agent.
- B40. A stop cancels pending requests and returns cancelled to the agent. A message that replaces the active attempt under `04-orchestration-core.md` B20 does the same for the requests of the old attempt. The agent can also end its turn while one of its requests still waits. The server then cancels this request first, and the turn ends as its stop reason says. This is baseline behaviour.
- B41. An orderly close of the provider worker cancels pending approval requests and closes the connection. An orderly stop of the server does the same. A failed worker connection expires pending approval requests. After a stop that was not orderly, the next start of the server expires them. An exit of the agent process is no failed worker connection, and B12 gives its result. This is baseline behaviour.

### Slice 2: Tool endpoint injection

- B42. The engine gives the tool endpoint entry to a provider conversation for a thread. It injects the entry on a new conversation and on a reactivated conversation.
- B43. The engine injects the tool endpoint entry into each new agent process under a live worker for the thread.
- B44. The engine injects no tool endpoint entry for a worker with no thread.
- B45. The engine reads `agentCapabilities.mcpCapabilities` from the initialize reply.
- B46. The way over the agent protocol connection itself waits for a later part of this area. An agent that advertises `agentCapabilities.mcpCapabilities.acp` gets the entry of B47 or B48, like any other agent. The order of the baseline stays the same without its first step.
- B47. The engine sends the HTTP entry only to GitHub Copilot CLI and to Command Code, and only when the agent advertises `agentCapabilities.mcpCapabilities.http`. These two agents cannot always use the standard input and output entry.
- B48. Every other agent gets the standard input and output entry, also when it advertises HTTP. Some agents drop an HTTP entry without an error, so the engine does not rely on the advertised value alone.
- B49. The engine knows GitHub Copilot CLI by the file name of the executable: `copilot`, `copilot.exe` or `copilot.cmd`. Upper and lower case do not count.
- B50. The engine knows Command Code by the file name `cmdc`, `command-code` or `commandcode`, with or without `.exe`. It also knows Command Code by an argument: a path that holds `node_modules/command-code/`, or a path that ends with `command-code/dist/index.mjs` or `command-code/dist/cli.mjs`. Both path separators count. Upper and lower case do not count.
- B51. The HTTP entry has name `raktar-code` and type `http`. It holds the tool endpoint address and an `Authorization` header with the Bearer session tool credential.
- B52. The standard input and output entry has name `raktar-code`. It names the program of the tool helper process and carries the endpoint address and the credential as environment variables of that program.
- B53. The engine builds the tool endpoint address from the bound listen address of the server and its port, with plain HTTP. It uses the tool endpoint path of `22-tool-gateway-and-secrets.md`.
- B54. An unspecified bound address of `0.0.0.0` or `::` maps to `127.0.0.1` in the address. An IPv6 address is in brackets.
- B55. Both bind hosts that the desktop shell sends under `01-environment-runtime.md` B36 give the loopback IPv4 address. So the entry address is the same in Loopback mode and in Network mode.

### Slice 2: Session tool credential

- B56. The engine issues one session tool credential for a thread and configured provider before it opens a worker session for them.
- B57. The engine reuses a live credential that matches the thread and configured provider. Otherwise it revokes the credentials of the thread and issues a new one.
- B58. The server stores only a digest of the credential secret. It keeps the plain secret in memory for injection only. The server itself never writes the secret into an activity item, an error or a client-visible record. B118 covers the error output of an agent and the log.
- B59. When the engine closes or releases a worker, it revokes the credential of the thread and clears the entry. It keeps the credential when another live worker of the same thread uses it. It also keeps it when a worker that is about to start has claimed it.
- B60. When an agent exits and a new agent process starts under the same worker, the engine keeps the credential. It injects the same entry again. B115 replaces this rule when the session tool credential has expired.
- B61. A credential stays valid while a request or provider turn uses it at least once in each 24 hours. A tool endpoint request that passes the credential check refreshes it, whatever the result of the tool is. A provider turn for its thread refreshes a live credential at the start of the turn. It does so again once in each hour while the turn runs. B114 says what happens to an expired one. So a turn of more than 24 hours keeps its credential. This is baseline behaviour.
- B62. A server restart discards every session tool credential. A later worker for the thread issues a new credential.
- B63. The tool endpoint of this environment accepts the credential for its thread and configured provider. It accepts the credential as a Bearer credential in the `Authorization` header.

### Slice 2: Tool helper process

- B64. The agent starts the tool helper process from the standard input and output entry.
- B65. When the address or credential is absent, the tool helper writes an error to standard error and exits with code 2.
- B66. The tool helper reads JSON-RPC messages from standard input, one message per line. It sends each message to the tool endpoint as an HTTP POST with the credential.
- B67. The tool helper remembers the MCP session id from the endpoint response and the negotiated protocol version. It sends them in headers on later requests, as the Model Context Protocol requires.
- B68. The tool helper writes each JSON-RPC message from the endpoint to standard output on one line. It forwards streamed event messages as they arrive. It forwards responses from the agent back to the endpoint.
- B69. For a failed request, the tool helper writes a JSON-RPC error to standard output with code -32603. Its message states the HTTP status or the connection failure. It writes no error for a notification.
- B70. For a line that is not valid JSON, the tool helper writes a JSON-RPC parse error with code -32700 and a null id.
- B71. When standard input ends, the tool helper finishes its in-flight calls and exits. The agent sees the standard output of the helper close.

### Slice 2: Tool endpoint calls

- B72. A permission request for a tool endpoint call records a request kind under B31. A tool kind of other or no kind records request kind command.
- B73. Under Ask first and Accept edits, a tool endpoint call that is not a read or workspace file change creates a pending approval request. The rules of B33 and B34 apply.
- B74. Under Unrestricted, a tool endpoint call needs no approval request when no sandbox policy denies it. The engine answers it by B110.
- B75. When a sandbox policy denies a tool endpoint call, the engine sends no approval request. It answers by B111.
- B76. A report from the agent of a tool endpoint call becomes one generic tool item in the thread activity. Its tool name is `raktar-code.<tool>`. It holds the call input, the call output and a status under B24 and B29.
- B77. The label and icon of the tool item come from the tool list of area 22 when that list holds the tool. Otherwise the label is the `<tool>` part of the tool name, with one space for each group of underscores and hyphens.
- B78. The tool endpoint adds no separate activity item.
- B79. A tool endpoint call with no tool call update from the agent adds no activity item.

### Slice 2: Plan only work style

- B80. The engine injects the same tool endpoint entry and credential under Plan only as under Normal work.

### Slice 2: Expired credential and error output

- B114. An expired session tool credential stays expired. When the next turn of its thread starts, the engine revokes it and issues a new credential, except in the case of B116. This is a rule of Raktar Code, not baseline behaviour. In the baseline, the turn makes the old credential valid again.
- B115. The running agent process holds only the old credential. So the engine ends this process and starts a new agent process under the same worker, as after an agent exit in B11. The worker stays Ready. The old process waits for a restart, so it gets no `session/close`, as in B106. It ends by B107 and B108, and on Windows by B96. When no agent process runs, the engine only starts the new one. The new process gets the entry with the new credential. It reactivates the conversation by B83, and then the turn starts. This is a rule of Raktar Code, not baseline behaviour.
- B116. An agent that advertises neither `session/load` nor `session/resume` cannot reactivate the conversation. For this agent the engine keeps the running process and issues no new credential. The turn runs, and each tool endpoint call of the agent gets HTTP 401 until a new worker opens. This is a rule of Raktar Code, not baseline behaviour.
- B117. The new agent process can fail to start or answer no startup call in time. Then the turn fails with an error item under E2 or E3. When the agent refuses the injected entry, the turn fails under E12. When the agent answers the load or resume call with an error for another reason, B208 holds. This is a rule of Raktar Code, not baseline behaviour.
- B118. The engine removes the exact value of the session tool credential from the error output of an agent. It does this before it stores, logs or shows any part of that output. It also finds a value that arrives in two parts, and it removes the value before it cuts the output to a shorter excerpt. This is a rule of Raktar Code, not baseline behaviour. The baseline removes only values with a known form, such as a value after the word Bearer.
- B119. The engine keeps at most the last 4,096 characters of the error output of an agent. The server can write this excerpt to its log only when the agent process fails early. Early means that the process got no prompt yet and no session to load or to resume. Later the excerpt can hold a text of the person, so the server never writes it. This limit is a rule of Raktar Code, not baseline behaviour. The removal of B118, of B120 and of the secret values of B131 always comes before the write. The excerpt in the log holds no sensitive value either, under `15-settings-and-preferences.md` B190. A variable with no sensitive flag and an argument count as sensitive here when their name holds a word that B131 lists. The argument after such a name counts too, as in `--token x`. No error item, no activity item and no client-visible record holds the excerpt.
- B120. The engine also removes values with a known secret form from this excerpt. It knows at least the forms of the baseline. These are an invitation link, the value after the word Bearer, the value after `Authorization: Basic` and the value after `x-api-key:`. They are also the tokens with the public prefixes `sk-`, `ghp_` and `xox`. A mark takes the place of each removed value. The engine writes the path of the user home folder as `~`. The exact pattern of each form, more forms and the words of the mark are build choices.

### Slice 1 clarification: Startup calls

- B81. Each startup call has its own 90 second limit from the time the engine sends it. The startup calls are `initialize`, `session/new`, `session/load` and `session/resume`. The start has no shared limit over all calls.
- B82. The ACP `authenticate` call has no startup time limit.

### Slice 1 clarification: Conversation reactivation

- B83. When an agent advertises both `session/load` and `session/resume`, the engine uses `session/load`. It uses `session/resume` only when the agent does not advertise `session/load`. A new agent process under a live worker also reactivates the conversation with the same choice of the call.
- B84. During `session/load`, the agent sends its history again. The engine drops the replayed messages, thoughts, tool calls and plans, because the thread already holds them.
- B85. After `session/load`, the engine keeps the initialize reply. It also keeps the session id, the models, the config options and the mode of the load reply.
- B86. When a new worker loads the conversation, the agent can send a mode update and a config option update during the load. The engine keeps the last one of each kind. It applies them after the load reply, so they replace the values of the reply.
- B87. A new agent process under a live worker can also load the conversation. Then the engine uses the last config option update of the load only when the reply holds no config options. It drops a mode update of that load. B186 says which calls follow this rule.

### Slice 1 clarification: Initialize reply forms

- B88. The engine never refuses an agent because of the protocol version number. It selects the reply form by the fields of the initialize reply. This rule is in force for Slice 1.
- B89. The version 2 form of the initialize reply holds the member `info`, an object with the string members `name` and `version`.
- B90. The engine reads every other reply in the version 1 form, whatever number `protocolVersion` carries.
- B91. A reply that fits neither form fails the start with an error item.
- B92. An agent that answers in version 2 form to a version 1 offer fails the start and the turn with an error item. This is a rule of Raktar Code, not baseline behaviour. The Slice 1 build offers version 1 only.

### Slice 1 clarification: Agent process tree

- B93. On Linux and macOS the agent leads a process group of its own.
- B94. The normal end signal and the forced end signal go to the whole process group, so the children of the agent end too.
- B95. A process that left the process group can stay.
- B96. On Windows the engine ends the whole process tree at once by force. No normal end signal comes first.
- B97. On Windows the job object of the agent also ends a process whose parent has exited. B147 states the moment, and B148 the case with no job object.
- B98. On Linux and macOS the agent process can exit by itself with an error code. The engine then sends the normal end signal to the rest of its process group. B142 to B146 and B151 state the rest of an exit.
- B99. The engine closes the input of the agent at the same moment as it sends the end signal.
- B100. On an orderly close, the engine ends the agent process and its process group by the rules of B93 to B98 for its operating system.
- B101. When a stop is not confirmed, the engine ends no agent process. The turn stays open. Descendant processes can stay.
- B102. On a failed worker connection, the engine ends the agent process and its process group by the same rules as an orderly close in B100.
- B103. On a server shutdown, the engine closes all workers at the same time, with the steps of an orderly close. The time limit of `01-environment-runtime.md` B34 holds for the whole stop of the server, so it can cut these steps short.
- B104. On Linux the baseline also starts the agent in a systemd scope. Stopping the scope ends every process in it, including a process that left the process group. This rule waits for a later part of this area and the Slice 1 build leaves it out.

### Slice 1 clarification: Orderly close

- B105. An orderly close sends ACP `session/close` when the agent advertises `agentCapabilities.sessionCapabilities.close`. The engine waits up to 10 seconds for the reply. It ignores a failure and a timeout.
- B106. An orderly close sends no `session/close` when the agent process has ended or waits for a restart. It also sends none when the engine has not finished sending an answer to a request of the agent.
- B107. The engine does not close the agent input before `session/close`. After the `session/close` step or its skip, it closes the runtime connection. It closes the agent input at the same moment as it sends the end signal.
- B108. On Linux and macOS the engine waits up to 5 seconds after the normal end signal. It waits for the agent process and its process group to exit. It sends the forced end signal to the group only when the process or its group is still there.
- B109. After a failed connection, the engine sends no `session/close` on the closed connection. It closes the runtime connection. On Linux and macOS it ends the agent process and its process group with the 5 seconds of B108. On Windows it ends the whole process tree by force at once.

### Slice 1 clarification: Answers without a person

- B110. When the rules of this area approve an operation without a person, the engine returns the allow-once option of the agent. When the agent offers no allow-once option, the engine returns the allow-always option. A known limit, as in the baseline: an agent can keep the right of an allow-always option after a change of the permission mode. When the agent offers neither, the engine returns a cancelled outcome. B38 and B39 stay as they are for the answer of a person.
- B111. When a policy denies an operation, the engine returns the reject-once option of the agent. When the agent offers no reject-once option, the engine returns a cancelled outcome.

### Slice 1 clarification: Length of one line

- B112. One line of agent output has at most 16 MiB, which is 16,777,216 bytes without the line end. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound for a general agent.
- B113. When a line goes over this bound, the engine ends the connection to the agent with a transport error. It does not wait for the end of the line. It ends the agent process and its process group as in B109.

### Slice 1 clarification: Model and mode of a turn

- B121. Before the prompt, the engine runs the setup of the turn. The setup applies the model of B19 and the mode of B20. The engine runs it on the first turn after the conversation opened, loaded or resumed. It runs the setup again when the model, the permission mode or the work style of a turn differs from the last turn.
- B122. In a setup, the engine sends a call only when the current value of the agent differs from the value of the turn. GitHub Copilot CLI is the exception for the model, because it can report a model that it does not use. The engine sends it the model of the turn in each setup when the agent lists that model. When the model, the permission mode and the work style stay the same, the engine runs no setup. A mode that the agent changed on its own then stays. The reason is public: https://github.com/github/copilot-cli/issues/5363.
- B123. A plan mode is a mode of the agent with the id `plan` or `architect`. When the id holds a `#`, the part after the last `#` counts. Letter case counts. When the agent offers no such mode, a Plan only turn runs in the current mode of the agent.
- B124. The engine sets a mode with `session/set_config_option` on the option of the category `mode`, when the agent offers one. Otherwise it uses `session/set_mode`.
- B125. Before the engine selects a plan mode, it keeps the mode that the agent has. The next turn with Normal work selects the kept mode again when the agent still offers it. The engine then forgets it. With no kept mode, a turn with Normal work selects no mode. The engine keeps this mode in memory only, so a new worker starts with no kept mode.
- B126. A setup call has no time limit. While the agent does not answer, the engine sends no prompt and the provider turn does not start. No other part of the server limits these calls.
- B127. A Stop ends the run at once under `04-orchestration-core.md` B26, also during a setup call. The next turn makes the setup calls again.
- B128. An agent exit or an error answer during a setup call fails the turn with an error item. On a live worker, the turn fails at once. While a new worker opens, the server tries the whole start again, up to five times in all. Then the turn fails. A missing folder fails the turn with an error item at once and starts no retry.

### Slice 1 clarification: Text of a prompt error

- B129. The error item of a prompt error holds the message of the JSON-RPC error of the agent, and its code as text. A turn that ends on the stop reason error gets its message and code in the same way. This stop reason exists in protocol version 2 only, and this part of the rule waits for a later part of this area. The item never holds the data member of the error.
- B130. The engine cleans the message before it stores or shows it. It replaces each control character with a space, except tab and line ends. It cuts the user name, the password, the query and the fragment out of each web address. A web address that the engine cannot read becomes a mark. It puts a mark in the place of each secret value.
- B131. The engine knows at least the secret values of the baseline. These are the value after the word Bearer or Basic, and a token with the public prefix `sk-`. The value of a field is also secret when its name holds access token, API key, authorization, credential, password, secret or token. The exact patterns, more forms and the words of the mark are build choices. The list of B120 serves the error output of an agent and differs from this one. One common list for both is a build choice.
- B132. After the cleaning, the message holds at most 4,096 characters and the code at most 128. A longer message ends with an ellipsis, and the cut never splits a grapheme cluster. An empty message becomes a fixed message that says that the turn failed.

### Slice 1 clarification: Streamed text in complete blocks

- B133. Assistant text and reasoning text grow in steps. A step shows the text up to the end of the last complete block. The rest stays held text. Plan text and tool output follow no steps.
- B134. A block ends after a blank line and after the closing line of a fenced code block. It also ends before a list item and before a heading that starts in the first column. A list item counts from its first visible character. Inside an open fenced code block, no block ends. The first line of a message ends no block.
- B135. A heading waits for the text after it. The same holds for a line that holds only bold text, with or without a colon at its end. A blank line, a list item or another heading directly after such a line ends no block.
- B136. One message gets at most one step in 400 ms. A step happens only when new text arrives. The engine holds text that arrives sooner.
- B137. When no new text of the message arrives for 800 ms, the engine shows all held text, also in the middle of a block.
- B138. At the end of the message, the engine shows the full text at once.
- B139. While the agent only adds text, shown text never gets shorter. After a release of B137, added text waits for a block that ends after the shown text. The agent can also replace its text. Then the next step shows the new text up to its last complete block. When that part is only the start of the shown text, it waits for B137 or B138.
- B140. Held text is not in the event log and not in the stored thread. A server that stops at this moment loses it. Each step commits the item with its full text so far.
- B141. The engine gives the server the full text of each step, and the server makes the text chunks. A step reaches a client as an update of the activity item on the thread update channel. A client that set `stream_text` gets a text chunk under `02-wire-protocol.md` B32. Another client gets the item with its full text.

### Slice 1 clarification: Exit of the agent process

- B142. The agent process can exit by itself with any exit code, or an outside signal can end it. Each such exit ends the connection to the agent, and B12 and E4 give the result.
- B143. On Linux and macOS the engine applies B109 to the rest of the process group at the moment of the exit. The group gets the normal end signal. When a member is still there after the 5 seconds of B108, the group gets the forced end signal.
- B144. The 5 seconds of B143 start at its normal end signal. The engine stops the wait when the group has no member left.
- B145. When no child process holds the output of the agent open, the baseline gives the result of B143 on both systems. When one holds it open, the baseline differs. On Linux it ends the systemd scope of B104, and this can take up to 10 seconds. On macOS it waits until the output ends, and this can keep a turn open with no end. For this case B143 is a rule of Raktar Code, not baseline behaviour.
- B146. The engine handles each complete line that the agent wrote before its exit. When one of these lines answers the prompt, the turn ends with this answer. Otherwise the turn fails under E4.
- B147. On Windows the engine ends the job object of B97 at the moment of the exit, whatever the exit code is. So every descendant in the job object ends at once, also one whose parent has exited.
- B148. Windows can refuse to put the agent process into a job object. The agent still starts and works.
- B149. In the case of B148, the descendants of the agent can stay after the agent process exits by itself. While the agent process runs, B96 still ends the whole process tree.
- B150. The engine writes no log line and shows no notice in the case of B148, as in the baseline.
- B151. After an exit, the engine reads until the output ends, but no longer than 5 seconds. So a process that holds the output open cannot keep the turn open. This limit is a rule of Raktar Code, not baseline behaviour. The baseline has no such limit.

### Slice 1 clarification: Limits of the inputs

- B152. The table of input limits in Data gives the bounds of this area that no other rule states. A length counts UTF-16 code units.
- B153. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B154. An input with no maximum length or with the entry None has no bound of its own, as in the baseline. For a message of the agent, B112 still bounds the line. B161 bounds a line that the tool helper reads.
- B155. Where the table says cut, the server keeps the part within the bound and drops the rest. How a cut treats a character of two code units at its edge is a build choice.
- B156. A tool call whose changed paths count as unknown is never approved by a folder check under Accept edits.
- B157. The server waits for the prompt reply with no time limit, as the baseline does for a general agent. A reply, a stop, an agent exit or a failed connection ends the wait.
- B158. The tool helper waits for the answer of the tool endpoint with no time limit, as in the baseline. An answer or a failed request ends the wait.
- B159. A stored configured provider value outside its bound has its result at the next start. For the id, driver, display name or accent color, the server rejects the whole settings file, uses default settings and keeps the file. A bad driver configuration makes the provider unavailable with an error that names the invalid configuration. `15-settings-and-preferences.md` B160 names these settings.
- B160. A content block of an agent message or of a tool call that is not plain text shows as text. A resource that holds text shows its text. A resource link shows its title or name, its description and its address. Any other block shows its kind and the details that it has, such as its media type.
- B161. One input line of the tool helper has at most 16 MiB, which is 16,777,216 bytes without the line end. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound for this line.
- B162. The tool helper reads a longer line to its end and keeps none of it. It answers with the parse error of B70 and goes on with the next line. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Model option, config options and modes

- B163. The model option is the first config option of the category `model` that is a choice list and has an id that is not blank. Its choices are the model list of the agent.
- B164. An agent can put the choices of a config option into groups. The engine reads the choices of all groups as one flat list, in the order of the agent.
- B165. The engine reads the model option as the agent sent it. The limits of the table for config options do not hold for it. The ready check applies its own limits, as `06-provider-onboarding.md` B25 to B27 state.
- B166. Before a turn, the engine compares the model of the turn with the choices of the model option exactly as the agent sent them. It makes no trim and applies no limit. It uses the last options that the agent sent. They come in a session reply, in a config option update or in the answer to a changed option. B181 to B187 say which options hold when an update comes before a reply or an answer.
- B167. The list of config options that a client gets leaves out every option of the category `model`. It also leaves out every option of the category `collaboration_mode`, which some agents send for their own plan mode. None of them counts for the 16 options of the table. A client gets the models as the model list of `06-provider-onboarding.md` B23 to B29. No message of this slice carries the list of config options yet. B167 to B170 state what the server keeps for it.
- B168. The limits of 16 options and 64 choices count only what the server keeps. A bad or duplicate entry does not count. The server also drops an option whose choice list keeps no choice. The id of this option then stays free for a later option.
- B169. When a kept choice holds the current value, it is the current value of the option. Past 64 choices, the server looks for the current value in the rest of the list. A good choice there that holds it becomes the one extra row, with its own label. In every other case the server adds no row, and the option has no current value. This includes a current value outside the bound of a choice value.
- B170. The engine keeps every mode of the mode list for B123 to B125, also past 64. In the list of a client, the mode list is one more config option at the end. The limits for choices hold for it, and it counts for the 16 options. The list leaves it out when an option of the category `mode` is there or when fewer than two modes stay. The list also leaves it out when a choice list of the category `thought_level` has the same choices. The same holds for the category `thinking`, which one agent uses in its place. This compare uses the ids of the first 64 choices and ignores the extra row.

### Slice 1 clarification: Output of a tool call

- B171. A tool call can carry a raw output and content entries. The output of its item comes from the last raw output and the last content entries that the agent sent. An update that leaves out one of the two keeps the last one.
- B172. The output of a command item is the text of the raw output. When the raw output is absent or has no text, the output is the text of the content entries. This is the text of each entry, each one on a new line. An empty text adds no line.
- B173. The output of a generic tool item is the raw output when the agent sent one. Otherwise it is the content entries.
- B174. For a command item, the text of a raw output is the raw output itself when it is a text. In a list, it is the text of each entry, each one on a new line. In a record, it is the first of these fields that has text: `stdout`, `stderr`, `output`, `content`, `text` and `message`. The text of `stderr` follows the text of `stdout` on a new line. When none of them has text, it is the text of a record in the field `result`. More field names and forms of single agents are a build choice.
- B175. In a generic tool item, a raw output that is a text shows as this text, with no quotes. A list of texts or of text blocks shows these texts, each one on a new line. Any other raw output shows as JSON text, except the result record of B179. The layout of the JSON text is a build choice. A blank text, an empty record and an empty list show no output.
- B176. B160 holds for a content entry with a content block. A diff entry and a terminal entry hold no content block, so they add no text to the output of a command item. A command item with only such entries has no output when the raw output has no text. A generic tool item with no raw output shows such an entry with its kind and its details. The form is a build choice.
- B177. The server puts a marker in front of each tail that it cut. The marker says that earlier output is missing. It stands in front of the content text and in front of each cut field of a raw output. It does not count for the 8,000 code units. Its text is a build choice.
- B178. A person sees at most 262,144 bytes (256 KiB) of the UTF-8 text of one output. The start stays, and a marker at the end says that the rest is missing. This marker counts for the limit. The baseline makes this cut when the app loads the detail of a tool row. In Raktar Code the item carries its output, so the place of the cut is a build choice.
- B179. The result record of an MCP tool has the field `content`. It can also have structured content, an error flag and metadata. A raw output with `content` and a field beside these four is no result record, and it shows as JSON text under B175. In a generic tool item, the output shows the text of `content`. When `content` has no text, the output shows the structured content as JSON text. For a call of an MCP tool, the agent can also put this record into a field `result`. Then the output shows the structured content, and the text of `content` only when there is none. An empty structured content counts as absent. How a block that is no text shows is a build choice.

### Slice 1 clarification: Input of a tool call

- B180. B178 holds for the input of a tool call too. The input is the command of a command item and the input of a generic tool item. A person sees at most 262,144 bytes (256 KiB) of its UTF-8 text. The start stays, and the marker at the end counts for the limit. An input that is no text counts as its JSON text. The baseline makes this cut when the app loads the detail of a tool row. It loads no detail for a command with no output, so it shows this command whole. The cut in this case is a rule of Raktar Code, not baseline behaviour. The place of the cut is a build choice, as in B178. The command text of an approval request has no cut.

### Slice 1 clarification: Updates before a reply

- B181. An agent can send a config option update or a mode update before the reply to `session/new`. The engine keeps the last one of each kind. It applies them directly after the reply, in the order in which the agent sent them. So they replace the values of the reply, as in B86. B182 says which updates count. A config option update replaces all config options of the reply, also when it holds none. The same holds for a `session/resume` that opens the conversation of a new worker. This is baseline behaviour.
- B182. A config option update or a mode update counts only when it carries the session id of the conversation. For `session/new`, this is the id in the reply. So the engine compares each earlier update with this id after the reply. An update with another session id changes nothing in the conversation. A mode update also counts only when the agent offers its mode. The engine checks this when it applies the update. These rules hold for B86, B87 and B187 too. This is baseline behaviour.
- B183. A new worker opens its conversation with `session/new`, `session/load` or `session/resume`. Until the reply to this call, the engine holds the last update of each kind for each session id. It holds at most 32 updates in all. When one more arrives, it drops the one that arrived first. This is baseline behaviour.
- B184. An agent process can already have a conversation when it gets a second `session/new`. Then no update that comes before the reply counts for the new conversation, whatever session id it carries. The reply holds, also when it holds no config options. This is baseline behaviour. This slice has no such case, because one worker serves one conversation under B10.
- B185. The engine can also send `session/resume` to a new agent process under a live worker. Then the reply always holds. The engine drops each config option update and each mode update that comes before the reply. It does so also when the reply holds no config options or no mode. So B87 holds for `session/load` only. This is baseline behaviour.
- B186. B86 and B181 hold only for the call that opens the conversation of a new worker. Each later `session/load` under the same worker follows B87, and each later `session/resume` follows B185. This includes the next try after B209 or B211, also in the same agent process. The messages of the agent do not show this difference. So the engine tells the ACP driver with each load and each resume whether the call opens the conversation of a new worker. The choice of the rule is baseline behaviour. How the engine tells the driver is a build choice.
- B187. A config option update can arrive after the engine sent a changed option and before the engine used the answer. Then the config options of the update hold, and the engine ignores the config options of the answer. With no such update, the config options of the answer replace all config options, also when the answer holds none. A mode update never makes the engine ignore an answer. After `session/set_mode`, the current mode is the mode that the engine asked for, also when a mode update came in between. This is baseline behaviour.

### Slice 1 clarification: Tool calls that need no approval

- B188. Three tool kinds count as read-only under B32: read, search and think. A fetch is not read-only. It needs a request under Ask first and under Accept edits. Each tool kind that this area does not name needs one too. This is baseline behaviour. A tool kind that is no text counts as such a kind, in the request and in each earlier update of the tool call. This rule is a rule of Raktar Code, not baseline behaviour. The agent names the kind and the paths of its own tool call, so an approval depends on an agent that tells the truth. This is a known limit, and the baseline has it too.
- B189. Under Accept edits, a file change passes only when each of its changed paths lies below the folder in which the agent works. In Slice 1 this folder is the workspace root of the project. One path outside makes the whole tool call ask. A tool call with no changed path and one whose changed paths count as unknown ask too. This is baseline behaviour. In the baseline the other tracked folders of the project count as well, and they wait. A change of the folder itself asks. This last rule is a rule of Raktar Code, not baseline behaviour. B199 names one more change that asks.
- B190. The changed paths of a tool call are the paths of its locations, the paths of its diffs and three path fields of its input. The server reads the fields `path`, `filePath` and `file_path` at the top level of the input. A field with the value null counts as absent. The paths of each earlier update of the same tool call count too. This is baseline behaviour. A diff has one path in version 1 of the protocol. In version 2 a diff can hold a list of changes, such as a move with an old and a new path. The baseline reads this form too, and it waits. Until this form comes, a diff with such a list makes the changed paths unknown, and the server still reads the rest of the message. The same holds when a diff with a path and a new text has another value in this field, except null. These last two rules are rules of Raktar Code, not baseline behaviour. A diff with a list there needs no path and no new text, also when the list is empty. A diff with any other value there still needs both, as B200 says. This is baseline behaviour.
- B191. The changed paths count as unknown in each of these cases. A location or a diff has no path. One of the three path fields of the input holds something other than a text, such as a list. A part of the tool call has a form that the server cannot read. One such part is enough, also beside good ones, such as one diff with no path beside a good diff. An entry of the content has a type that the server does not know. The type of a block inside an entry does not count here. The server could not read an update of this tool call or the request itself, as B200 and B201 say. The tool call names more than 256 paths. A path is blank or holds a NUL character. A relative path starts with `~`, an address scheme or a drive letter. An address scheme is a letter, then letters, digits, `+`, `-` or `.`, and then a colon. On Linux and macOS, a relative path holds a backslash. This is baseline behaviour. An entry of the content for a terminal or for another session counts as a type that the server does not know. For the terminal entry this is a rule of Raktar Code, because the client offers no terminals under B198. The baseline ignores this entry. On Windows, two more forms count as unknown. One is a path with a colon at another place than after its drive letter, such as `file.txt:hidden`. Such a path writes into a hidden stream of a file, or it names a folder in a second way. The other is a path with a part that ends with a dot or a space, except the parts `.` and `..`. Windows drops these characters, so `link.\file.txt` can lead through a link with the name `link`. These two rules are rules of Raktar Code, not baseline behaviour.
- B192. The server compares resolved paths. A relative path starts at the folder in which the agent works. On Windows, a path that starts with one slash or one backslash names no drive. It starts at the root of the drive of this folder. This choice of the drive is a rule of Raktar Code, because the agent works there. The baseline takes the drive of the server process. The server resolves each link in the changed path and in the folder, also a directory junction of Windows. A part of the path can be missing, as for a new file. The server then resolves the nearest folder above it that exists, and adds the missing part as the agent wrote it. A path that the server cannot resolve does not count as inside. Examples are a link that leads nowhere, a ring of links, a folder with no read right and a path that goes through a file. On Windows the compare ignores the letter case and takes a slash and a backslash as equal. On each system the resolved part has the letter case of the disk. This is baseline behaviour. A path with a `..` part never counts as inside. This last rule is a rule of Raktar Code, not baseline behaviour.
- B193. An approval request of the agent can leave out the title, the kind, the input, the content or the locations of its tool call. The server then takes them from the earlier updates of the same tool call. Only updates of the running turn count here. A call of an earlier turn gives no title, no kind, no input and no path, also when the agent uses its id again. Only the mark of B201 stays. An input with no field counts as left out. Without a kind there too, B188 holds for a kind that this area does not name. An earlier approval request is no update, so nothing of it counts for a later request. In an update, the value null takes the earlier title or the earlier kind away. A kind loses the white space at both ends, and a blank kind counts as left out. In an update, a title with white space only counts as left out too. In a request it counts as no title, and no earlier title takes its place. The paths of the tool call stay. This is baseline behaviour.
- B194. The server also checks five more fields at the top level of the input: `relativePath`, `filename`, `fileName`, `newPath` and `oldPath`. It checks the eight fields of B190 and of this rule deeper in the input too. None of these checked fields gives a changed path, so none of them lets a call pass. Under Accept edits, the tool call asks when one of them names a path that does not lie below the folder of B189. It also asks when one of them holds something other than a text, or a path that makes the paths unknown under B191. The value null counts as absent. A tool call with paths in the checked fields only has no changed path, so it asks too. The fields of each earlier update of the same tool call count too. This is a rule of Raktar Code, not baseline behaviour.
- B199. Under Accept edits, a change of the Git data of a project asks. The tool call asks when a part of a changed path below the folder of B189 has the name `.git`. This holds for the path as the agent sent it and for the resolved path of B192. It holds for the folder `.git`, for a file with this name in a linked worktree and for a `.git` in a subfolder. A path of B194 with such a part makes the call ask too. The compare ignores the letter case, and dots and spaces at the end of a part. This holds on each system, because a project can stand on a drive or in a folder that does the same. The name `git~1` counts as `.git` too, because Windows gives this folder such a short name. Names such as `.gitignore` and `.github` are other names, and a change there passes as before. This is a rule of Raktar Code, not baseline behaviour. A program that the Git settings name can run at the next Git read, as `19-git-and-checkpoints.md` B39 says.

### Slice 1 clarification: Messages of a tool call that the server cannot read

- B200. The server cannot read a message of a tool call when a part of it has a wrong form. These are the cases. The title, the tool name, the status or the kind is no text. The locations or the content are no list, or an entry of one of them is no record. A location has no path, or its line is no whole number from 0. A diff has no path or no new text, or its old text is no text. An entry of the content or the block inside it names no type, or it lacks a part that its type needs. A part of such a block has a wrong form. The metadata of the call, of a location, of an entry or of a block is no record. The message has no readable type, no readable session id or no id of its tool call. The value null counts as absent in each field that a message can leave out, such as the old text of a new file. These forms are no such case: a missing title, a blank path and a status with a text that the protocol does not name. An entry with a type that the server does not know is none either, and a diff with a list of changes follows B190. No form of the input or of the output of the tool makes a message unreadable. An update or a first message that the server cannot read gives nothing but a mark. The changed paths of its tool call then count as unknown. Its title, its kind, its input and its paths do not count. This is baseline behaviour for an update. For the first message it is a rule of Raktar Code, because the baseline reads most of these first messages. A kind that is no text also counts under B188, and this is a rule of Raktar Code too. In a request with such a form, the changed paths count as unknown, and the rest of the request counts. This is a rule of Raktar Code. The baseline answers the agent with an error, and no card shows. Three requests get an error from Raktar Code too, and no card shows. They are a request with no readable session id, one with no readable id of its tool call and one with no list of options. This is baseline behaviour. A request needs no type.
- B201. A message that the server cannot read counts in two cases only. It says that it is a message of a tool call, or its own type is no text. The types of a tool call are `tool_call`, `tool_call_update` and `tool_call_content_chunk`. The server reads no message of the last type in this slice, so each one gives the mark. The message counts for the tool call that it names. When it names none, it counts for each tool call of the turn that the server knows at this moment. A message of another type, such as a message chunk, does not count, also when it names a tool call. A message with no readable session id counts as one of this conversation. One with the session id of another conversation counts for nothing here. The mark stays until the worker closes, so it holds in later turns. A message between two turns counts for the tool call that it names. With more than 4,096 marked tool calls, each tool call of this worker counts as marked. This is baseline behaviour. In the baseline the server also reads a good message of the last type, and this part waits.

### Slice 1 clarification: The command text of a tool call

- B202. The command text of a tool call is the first of these three that exists. The first one is the field `command` of the input. It is a text or a list of texts. A field with another form counts as absent. A list gives its texts with one space between them. An entry of the list that is blank or no text drops out. The second one is the field `executable` of the input, when it is a text. It loses the white space at both ends, and the text of the field `args` follows it with one space between them. This field is a text or a list in the same form. The text of `args` keeps its white space. With no `executable`, the field `args` counts for nothing. The third one holds for the kind execute only. It is the first part of the title that stands between two backticks. In each step a blank text counts as absent, and so does a list with no text left. The input and the title come from the request, or from the earlier updates under B193. A command card shows this text with no other change of the server, and `12-requests-and-approvals.md` B29 to B31 say how it looks. The command of a command item is the same text, but each of its parts loses the white space at both ends. An update that gives no command text keeps the earlier command of the item. This is baseline behaviour. An agent can name the command in another place with protocol version 2, and this part waits.

### Slice 2: Calls of the tool endpoint and failed starts

- B203. The engine knows a tool endpoint call of B76 by the tool name in the report of the agent. It looks at three texts in this order: the name of the tool call, the tool name in its metadata and its title. A text names a call when it is the name of a tool of `22-tool-gateway-and-secrets.md` B31. It also names one when it gives the entry name of B52 as the whole name of the server. Such a tool name then follows, with a separator between them. One example is `mcp__raktar-code__show_thread`. A text with the name of another server is no match, also when this name only ends with the entry name. A report whose metadata names another server is no match either. With no match, the item stays as the agent reported it. This is baseline behaviour, with one exception. The baseline gives a call of another tool server a label from the name of the tool. This part waits with the gateway to other tool servers. The separators and the forms of single agents are a build choice.
- B204. The error item of a failed start names the step that failed. The steps are the open of a conversation, the resume of a conversation and the start of a turn. An agent program that does not start counts as a failed open. The item also names one next step, such as a check of the installation and the sign-in, or a new try. When the agent program ended on its own, the item gives the exit code or the signal. The item never holds output of the agent. E20 gives the item for a refused model. This is baseline behaviour. The words are a build choice.

### Slice 2: Leave of the plan mode

- B205. Under Plan only, a tool call of the kind `switch_mode` asks the person in each permission mode. A decline leaves the agent in its plan mode. This is a rule of Raktar Code, not baseline behaviour. The baseline lets this call pass under Unrestricted.

### Slice 1 clarification: Permission modes of a provider

- B195. A configured provider can list the permission modes that it supports. The provider record of `06-provider-onboarding.md` holds this list. With no list, or with an empty one, the provider supports each mode. The server reads the list at the start of each turn. A thread can have a mode that is not in the list of its provider. Each turn of this thread then runs as Ask first, and the thread keeps its mode. This is baseline behaviour.
- B196. The local agent supports Ask first, Accept edits and Unrestricted. It does not support Routine actions. This list is a rule of Raktar Code, not baseline behaviour. The baseline gives this kind of agent no list.

### Slice 1 clarification: Requests outside a turn and calls to the client

- B197. An approval request counts only when a turn runs, the worker does not close, and the request carries the session id of this conversation. Each other approval request gets a cancelled outcome, and no card shows. B200 names the requests that get an error in place of it. A subagent with a conversation of its own is such a case, because subagents wait. This is a rule of Raktar Code, not baseline behaviour.
- B198. The client capabilities of B8 offer the agent no file calls and no terminal calls. So the agent reads files, writes files and runs commands on its own. This is baseline behaviour. The baseline offers a call that reads a file to one kind of agent, and terminal calls to another kind. Both parts wait.

### Slice 1 clarification: Changed settings of a provider

- B206. A save can change a setting of a configured provider that has live workers. The server then closes each of these workers at once, as in B11. Each setting counts, also the switch that turns the provider off. The display name and the accent color do not count. A save that changes no value closes no worker. This is baseline behaviour.
- B207. A run in flight on such a worker ends as failed with an error item. Its open tool calls end as interrupted, and not as B29 says. Its pending requests end as cancelled. A start of a turn that is not done yet begins again with the new settings under B128. The next run of the thread opens a new worker with the new settings, and this worker reactivates the conversation under B83. This is baseline behaviour. The words of the error are a build choice.

### Slice 1 clarification: New conversation after a failed reactivation

- B208. A reactivation of B15 fails when the agent answers `session/load` or `session/resume` with an error. It fails under B16 too. The engine then opens a new conversation with `session/new` in the same turn. The prompt of the turn goes to it, and the worker stays Ready. This holds in a new worker and in a new agent process under a live worker. This is baseline behaviour. The baseline also gives the new conversation the history of the thread as a text. This slice leaves that part out, and it waits for `21-conversation-context.md`. A refusal of the injected tool endpoint entry follows E12.
- B209. The id of the new conversation takes the place of the old native conversation id when `session/new` succeeds. When `session/new` fails too, the turn fails with an error item and the old id stays. One example is an agent that needs a sign-in. The next turn then tries the reactivation again. In a new worker this is baseline behaviour. In a new agent process under a live worker it is a rule of Raktar Code, not baseline behaviour. There the baseline gives the old conversation up before the new one opens, because it can hand the history over.
- B210. The timeline gets one notice for each new conversation of B208. The notice says that the agent could not open its earlier conversation. It also says that the agent does not know the earlier messages of this thread. It stands at the start of the run, before the message of the person, and it stays in the thread. A later turn in the new conversation adds no notice. The notice is a rule of Raktar Code, not baseline behaviour. At the same place, the baseline has a row with the history that it gave to the agent. The words are a build choice.
- B211. The agent process can end during a reactivation, or the connection can fail. The call can also reach the limit of B81 with no answer. Then B208 does not hold. The turn fails with an error item, and the next turn tries the reactivation again. For an agent exit in a new worker this is baseline behaviour. In each other case it is a rule of Raktar Code, not baseline behaviour. The baseline then opens a new conversation and gives it the history. Without the history, a short fault would cost the agent its memory of the thread. So this rule holds until `21-conversation-context.md` brings the history.
- B212. The error of a failed reactivation can hold a text of the agent. The server writes this text to its log only after the cleaning of B130 and B131. The notice of B210 does not hold it. This is a rule of Raktar Code, not baseline behaviour. The baseline logs the kind of the error only.

## States and transitions

Worker states: ready, stopped and error. A new worker moves to ready on open. An orderly close moves it to stopped. A failed worker connection moves it to error. An agent exit leaves the worker ready.

Conversation states: reserved, idle, active and error. A queued run reserves a conversation. Its turn start moves it to active. A new conversation moves to idle on creation or resume. A turn start moves idle to active. A run end moves active to idle. A failed reactivation under E12, B209 or B211 moves the conversation to error. The next turn tries the reactivation again, and a success moves the conversation to active. A new conversation of B208 takes the place of the old one, and it is active during its turn.

Turn states: running, completed, failed, interrupted and cancelled. The engine accepts a prompt and moves a new turn to running. end_turn completes it. A refusal, a limit stop reason or a prompt error fails it. The stop reason error fails it with protocol version 2 only, as B27 says. A successful stop interrupts it. A cancelled stop reason without a stop cancels it.

Approval request states: pending, resolved, cancelled and expired. An agent ask creates a pending request. The request flow resolves a request when it accepts an answer. Area 12 owns which answers count. A stop or an agent exit cancels a pending request. An orderly close cancels pending approval requests. A failed worker connection or a server restart expires pending approval requests.

Session tool credential states: live, expired and revoked. A new credential is live. No request that passes the credential check and no provider turn for 24 hours moves it to expired. An expired credential moves to revoked when the engine issues a new one under B114. Under B116 it stays expired until the worker closes. A worker close, a thread revoke or a server restart revokes it. Only a live credential authenticates a request.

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

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Configured provider record: id | Stored settings | Bound in `04-orchestration-core.md` input limits, row Create thread: configured provider. | Fails validation with `invalid-request` under `02-wire-protocol.md` E6. At the next start it rejects the whole settings file, and the server uses default settings. The server keeps the file. |
| Configured provider record: driver | Stored settings | After the trim, 1 to 64 characters. The first character is a letter. Others are letters, digits, underscores or hyphens. | Fails validation with `invalid-request` under `02-wire-protocol.md` E6. At the next start it rejects the whole settings file, and the server uses default settings. The server keeps the file. |
| Configured provider record: display name and accent color | Stored settings | No maximum length. Nonblank after the trim. | Blank text fails validation with `invalid-request` under `02-wire-protocol.md` E6. At the next start it rejects the whole settings file. |
| Configured provider record: executable, executable override, arguments and environment variables | Stored settings | Bound in `06-provider-onboarding.md` input limits, rows Local agent settings: executable, arguments, environment variable names, environment variable values and number of environment variables. | The result is in `06-provider-onboarding.md` input limits. |
| Configured provider record: driver configuration: source, distribution preference, agent id or local command, and auth method id | Stored settings | The source is the registry or a local command. The distribution preference is automatic, binary, npx or uvx. The server trims agent id, local command and auth method id at both ends. They have no maximum length. | A bad source or distribution preference makes the provider unavailable with an error that names the invalid configuration. |
| Initialize reply: agent name and version | Agent | None | No refusal. |
| New conversation and Reactivate conversation: session id and model list | Agent | None. B163 to B166 say how the engine reads the model list. | No refusal. |
| Modes: current mode id, mode ids and mode names | Agent | Trimmed at both ends. Nonblank. No maximum length and no maximum number. B170 gives the list of a client. | Blank current mode id drops the mode data. A mode with a blank id or name drops that mode. When no mode remains, the server drops the mode data. |
| Config options: number of options | Agent | At most 16. B167, B168 and B170 say which options count. | The server ignores later options. |
| Config options: option id | Agent | At least one and at most 256 code units, with no white space at either end. | The server drops a bad or duplicate option. |
| Config options: label of an option or a choice | Agent | Trimmed at both ends, then cut to 256 code units. | The server cuts it. A blank label of an option becomes the option id. A blank label of a choice becomes the choice value. When this value is empty too, the label is one fixed text for the empty value. This text is a build choice. |
| Config options: description of an option or a choice | Agent | Trimmed at both ends, then cut to 1,024 code units. | The server cuts it. |
| Config options: number of choices | Agent | At most 64, and one extra row under B169. B168 says which choices count. | The server drops the other choices. |
| Config options: choice value | Agent | Empty, or the same bound as an option id. | The server drops a bad or duplicate choice. |
| Agent message chunk text | Agent | 65,536 code units from the start. The server does not trim it. | The server cuts it to 65,536 code units. The server drops an empty chunk. |
| Content block that is not plain text | Agent | Text of a resource: 65,536 code units from the start. The server trims each other field at both ends and then cuts it. A title or name has 512 code units, a description 2,048 and an address 4,096. A media type has 256 and an unknown kind 128. An address that starts with `data:` becomes empty. | The server cuts each field. |
| Thought chunk text | Agent | At least one code unit. No maximum length. | The server drops an empty chunk. |
| Tool call output: text blocks of the content entries | Agent | The server counts the texts with no outer white space, without blank ones and joined with a line end. Up to 8,000 code units, each text stays as the agent sent it. Above, the server keeps a tail of 8,000 code units of this joined text. One text above 8,000 code units always loses its outer white space. | The server cuts the earlier text under B177. |
| Tool call output: the fields `content`, `stdout`, `stderr` and `output` of a raw output | Agent | Each field that is a text keeps its own tail of 8,000 code units, with no trim. This holds for a command item and for a generic tool item, before the server makes the JSON text of B175. It holds only for the fields of the raw output itself. A record inside the raw output, such as the one in the field `result`, has no such cut. The list `content` of an MCP result record has none either. | The server cuts the earlier text under B177. The JSON text of B175 shows the field with this marker. |
| Tool call output: a raw output that is no record, and every other field of a raw output | Agent | None. B178 limits what a person sees. | No refusal. |
| Tool call id and plan id | Agent | Nonblank after the trim. No maximum length. | The server drops an update with a blank id. |
| Tool call command and input | Agent | None. B180 limits what a person sees. | No refusal. |
| Plan update: markdown text, file address and number of steps | Agent | None | No refusal. |
| Plan update: step text | Agent | Trimmed at both ends. No maximum length. | A blank step gets a numbered text. |
| Tool call changed paths | Agent | At most 256 paths. More paths, or any part the server cannot read, count as unknown. | The server counts the changed paths as unknown. |
| Tool helper: standard input line | Agent | 16 MiB (16,777,216 bytes) without the line end. | The parse error of B70, as B162 states. |
| Wait: prompt reply from the agent | Agent | None | The wait has no time limit of its own. |
| Wait: answer of the tool endpoint to the tool helper | Tool endpoint | None | The wait has no time limit of its own. |

## Messages and protocols

This area drives the Agent Client Protocol and the Model Context Protocol. Each protocol owns its method names, request fields, notification fields and option kinds. Docs: https://agentclientprotocol.com/ and https://modelcontextprotocol.io/specification

Raktar Code names the record and activity fields.

Internal exchanges:

- Turn start. Orchestration core to provider engine. Content: thread, run, attempt, user message, model, permission mode, work style and folder. Reply: accepted or failure item.
- Turn stop. Orchestration core to provider engine. Content: thread, conversation and turn id. Reply: no content or interrupt error.
- Request answer. Orchestration core to provider engine. Content: request id and approval decision. Reply: no content or error.

Agent Client Protocol exchanges:

- Initialize. Server to agent. Content: version, client capabilities and client info. Reply: version and capabilities. B88 to B92 say how the engine reads the reply.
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
- E4. An agent exit during a turn fails the turn with a transport error item. Pending requests and their request items become cancelled. The worker stays Ready. The next turn starts a new agent process. B12 says which exits count.
- E5. An unconfirmed stop after 10 seconds returns a timeout error. The turn stays open.
- E6. An ACP prompt error fails the turn with an error item. B129 to B132 say what the item holds.
- E7. A refusal, max_tokens or max_turn_requests stop fails the turn with a named error item. A refusal says the next turn excludes the message and reply.
- E8. A protocol version 1 agent with an ACP cancelled stop reason without a stop waits 3 seconds. The turn then cancels, or fails if the agent exits. A protocol version 2 agent cancels the turn at once. The protocol version 2 part of this rule waits for a later part of this area.
- E9. A turn start during another active turn on the same conversation fails with an error item.
- E10. An answer for a missing, resolved or other worker request fails and changes nothing.
- E11. The engine ignores an undecodable ACP session update and the turn continues.
- E12. An agent refuses `session/new`, `session/load` or `session/resume` because of the injected tool endpoint entry. The conversation does not open or resume. The start and turn fail with an error item. The engine sends no retry without the entry. It revokes a session tool credential issued for that attempt.
- E13. A call to the tool endpoint has a missing, malformed, unknown, expired or revoked credential. The tool endpoint returns HTTP 401 under `22-tool-gateway-and-secrets.md` and includes no credential value.
- E14. A credential has no request that passes the credential check and no provider turn for 24 hours. Its next tool endpoint request fails with HTTP 401 and the credential stays expired. The next turn of its thread gets a new credential by B114, except in the case of B116.
- E15. The tool helper cannot reach the tool endpoint or gets a non-success HTTP status for a request. For a request it writes JSON-RPC error code -32603 to the agent with a short reason. A notification gets no answer. The helper stays running.
- E16. The tool helper starts without the address or credential in its environment. It writes a message to standard error and exits with code 2.
- E17. The tool helper reads a line that is not valid JSON. It writes JSON-RPC error code -32700 with a null id.
- E18. The agent sends a line over the bound of B112. A running turn fails with a transport error item. Pending requests and their request items become cancelled. The worker stays Ready. The next turn starts a new agent process. During a startup call, the start fails with an error item.
- E19. An agent answers `session/load` or `session/resume` with an error for a reason other than the injected tool endpoint entry. The conversation does not resume. The turn goes on in a new conversation under B208 to B210.
- E20. The agent does not offer the model of a turn, or it refuses the model. The turn fails with an error item that names the model and asks for another one. In this slice, a started thread keeps its model. So the item also names two ways to go on. One is a new thread with another model, and the other one is the agent that offers this model. These two ways are a rule of Raktar Code, not baseline behaviour. In the baseline the person chooses another model in the thread. The engine sends no prompt. The engine makes this check on each turn. The model ids `default` and `auto` are no error. When the agent does not list such an id, the engine sends no model call, and the agent uses its current model.

## Acceptance criteria

- A1. (B1, B2, E1) Run a turn with a known id and an unknown id. Check provider lookup, variable override and the error item.
- A2. (B3, B4, B5) Read the worker capability report. Check the base values and the values set by agent support.
- A3. (B6, B7, B8, B9, E2, E3) Open a worker with a good agent, a missing program and a slow handshake. Check reuse, status, timeout and error item.
- A4. (B10, B11, B12, E4) Attach a second thread, close a worker and kill the agent mid-turn. Check refusal, Ready status, cancelled request, same worker and new process.
- A5. (B13, B14, B15, B16, B17) Run two turns and restart the worker. Check session/new, reuse, load or resume, queued state and status. Restart the server and run a turn in the same thread. Check that the agent gets the native conversation id of the first turn.
- A6. (B18, B19, B20) Send a good model, an unlisted model and Plan only. Check prompt, model failure and plan mode.
- A7. (B21, B22, B23, B24, B25) Stream text, reasoning, tools, a plan and a request. Check items, text growth, status and streaming flags.
- A8. (B26, B27, B28, B29, E6, E7, E8) Test each turn outcome, prompt error, stop and agent cancel. Check statuses, error items, tool states and messages.
- A9. (B30, B31, B32, B33, B34, B35, B36) Send each request kind under each mode and a denying sandbox. Check kinds and automatic outcomes.
- A10. (B37, B38, B39, B40, B41, E10) Test approve, decline, no option, stop, close, failure and repeat. Check options, cancellation, expiry and error. Let an agent ask permission and end its turn before the answer. Check that the request has the state cancelled. Check that the run ends as completed.
- A11. (E5, E9, E11) Fail a stop confirmation, start a second turn and send a bad notification. Check timeout, open turn, error item and continued turn.
- A12. (B42, B43, B44) Open a new conversation, a reactivated conversation and a new agent process under one worker. Check the entry appears in each. Open a worker with no thread and check no entry.
- A13. (B45, B46, B47, B48, B49, B50) Set the initialize reply `mcpCapabilities` values. Check GitHub Copilot CLI and Command Code get the HTTP entry when they advertise HTTP. Check another agent that advertises HTTP gets the standard input and output entry. Check an agent that advertises `acp` gets the entry of B47 or B48. Check each matching executable name, the Command Code path forms, `copilot.bat` and a path that does not fit.
- A14. (B51, B52, B53, B54, B55) Check the HTTP entry name, type, address and auth header. Check the standard input and output entry name, helper program and environment address and credential. Open each bind host and check the address, brackets and no exposure change.
- A15. (B56, B57, B58, B59, B60) Issue and reuse a credential and close a worker. Check issue before open, reuse on a match and digest storage. Check the server itself writes no secret into an activity item, an error or a client-visible record. Check revoke and clear on close, kept by a live worker or claimed worker, and kept across agent restart under one worker.
- A16. (B61, B62, B63, E13, E14) Run a request that passes the credential check and a tool call that fails. Run a turn while a credential is live. Then restart the server. Hold another credential idle for 24 hours and send a request. Send a bad credential with no request or turn. Check live refresh, failed tool refresh, expired 401, discard, new issue and HTTP 401.
- A17. (B64, B65, B66, B67, B68) Start the helper with and without its environment. Send calls, session headers, server messages, agent responses and streamed events. Check exit code 2, headers and stdout lines.
- A18. (B69, B70, B71, E15, E16, E17) Send a failed request, a notification, a bad line and end input. Check -32603, no notification answer, -32700, in-flight finish and stdout close. Check the helper stays running.
- A19. (B72, B73, B74, B75, B110, B111) Ask permission for a tool endpoint call under each permission mode and a denying sandbox. Check the request kind, pending approval and allow and deny answers without a person. Use an agent that offers only allow-always and one that offers no fitting option.
- A20. (B76, B77, B78, B79) Report a tool endpoint call with a listed and an unlisted tool. Check one generic item, tool name, input, output, status, label and no duplicate. Check the fallback label is the `<tool>` part with one space for each group of underscores and hyphens. Report no tool call update and check no item.
- A21. (B80) Run Plan only and Normal work. Check the same injected entry and credential in both.
- A22. (B81, B82, E3) Hold each startup call for 90 seconds and hold `authenticate` longer. Check each call limit, no shared limit and no sign-in limit.
- A23. (B83, B84, B85, B86) Reactivate with a new worker and replay messages, thoughts, tools and plans during the load. Check the `session/load` choice, dropped replay and kept thread history. Check the kept initialize reply and load reply values. Send a mode update and a config option update during the worker load. Check the last of each replaces the reply values.
- A24. (B83, B87) Restart the agent process under a live worker and load the conversation. Check the same call choice as a new worker. Send a mode update and a config option update during that load. Check a reply with no config options keeps the last config option update. Check a reply with config options drops it and the mode update.
- A25. (B88, B89, B90, B91, B92) Answer initialize with both forms and different protocol version numbers. Send a reply that fits neither form and a version 2 answer to a version 1 offer. Check form reading, refused reply and refused start or turn.
- A26. (B93, B94, B95, B96, B97, B98) Run an agent and child processes on each operating system. Check the process group, group signals, a process that left the group and the Windows force end. Check a job object process whose parent exited and the group signal after an error exit.
- A27. (B99, B100, B101, B102, B103, B104) Close an agent on each operating system by orderly close, unconfirmed stop, failed connection and server shutdown. Check the input close moment, ended group, staying process and Windows force. Check all workers close at the same time on server shutdown and the server time limit can cut the steps short. Check the later Linux scope.
- A28. (B105, B106, B107, B108, B109) Close a worker with a slow session close, a silent agent and a failed connection. Check session close when advertised, no close on ended or pending answer and close order. Check up to 5 seconds on Linux and macOS and 5 seconds for a failed connection. Check Windows force.
- A29. (E12) Refuse session setup because of the injected entry. Check the failed start, error item, no retry without the entry and credential revocation.
- A30. (B112, B113, E18) Send an agent output line exactly at 16 MiB bytes and one byte longer. Check the first passes and the second fails with a transport error. Check the failed turn, cancelled pending requests, ready worker, new process on the next turn and failed startup call.
- A31. (B114, B115, E14) Hold a credential idle for 24 hours and start the next turn with an agent that can load its conversation. Check revoke and new issue, a Ready worker, no `session/close` to the old process, the new process with the new entry and reactivation by B83. Check the old credential fails with HTTP 401.
- A32. (B114, B116, E13, E14) Hold a credential idle for 24 hours and start the next turn with an agent that offers neither load nor resume. Check the running process stays, the engine issues no new credential and the turn runs. Check each tool endpoint call gets HTTP 401 until a new worker opens.
- A33. (B114, B115, B117, B208, E2, E3, E12) Start the new process after an expired credential and fail its start. Refuse the injected entry. Check the turn error item under E2 or E3 and under E12. Then answer the load with an error for another reason. Check a new conversation under B208.
- A34. (B118, B119, B120) Have an agent print the exact credential value in one part, in two parts and across the cut of the excerpt. Check that the value is gone before any storage, log entry or display. Have the agent print one example of each known form and a home path. Check that the excerpt holds a mark in the place of each example and `~` for the home folder. Check that the log holds at most the last 4,096 characters. Let the agent process fail in its start. Check that the log holds the excerpt. Let it fail after its first prompt, and once after it got a session to load. Check that the log holds no excerpt of these two failures. Let an agent print its variables and its arguments and then fail in its start. Use the variable `MY_API_KEY` with no sensitive flag, the argument `--token=` with a value, and `--password` with its value as the next argument. Check that the log holds none of the three values. Check that no error item, no activity item and no client-visible record holds the excerpt.
- A35. (B208, B210, E19) Let an agent answer `session/load` with an error. Do this in a new worker and in a new agent process under a live worker. Check one `session/new` in the same turn, the answer of the agent and the ready worker. Check one notice before the message of the person. Send one more message. Check that it goes to the new conversation and that no second notice comes. Restart the server and send a message. Check that the agent gets the id of the new conversation.
- A36. (B121, B122, E20) Run the first turn after a new conversation opens, after a load and after a resume. Use a model and a mode that differ from the current values of the agent. Repeat a turn with the same model, permission mode and work style. Change each of the three in a later turn. Change the agent mode on its own between turns. Check setup calls on the first turn and each change. Check no setup call when the three stay the same and the agent mode stays. Use GitHub Copilot CLI with a turn model that it reports as current and check that the engine sends the model in each setup. With the same settings, take the model out of the agent list between two turns and check the E20 error item. Check that the item names a new thread as a way to go on. Run a turn with the model id `default` that the agent does not list. Check that no model call goes out and that the turn runs.
- A37. (B123, B124, B125) Test mode ids `plan` and `architect`, a mode id with `#` before the name, and a different letter case. Test a Plan only turn with no plan mode offered. Test an agent with a mode config option and one with only `session/set_mode`. Check the selected mode. Switch back to Normal work, check the kept mode, then check a later Plan and Normal turn. Open a new worker and check it starts with no kept mode.
- A38. (B126, B127, B128, E20) Hold a setup call with no reply and check no prompt and no provider turn start. Send Stop during a setup call and check the run ends at once and the next turn makes the setup calls again. Fail a setup call by agent exit and by an error answer, once on a live worker and once while a new worker opens. Check the live worker fails at once and the new worker tries five times in all. Check a missing folder fails at once with no retry. Refuse the model or remove it from the list and check the named model error item, the request for another model and no prompt.
- A39. (B129, E6) Send a prompt error with a message, a code and a data value. With protocol version 2, end a turn on stop reason error with the same fields. Check the item holds the message and the code as text and holds no data. Check E6 names this rule.
- A40. (B130, B131) Put control characters, a tab, a line end and a URL with a user name, password, query and fragment in a message. Put a Bearer value, a Basic value, an `sk-` token and a value for each named field in it. Check control characters become spaces and tab and line ends stay. Check the URL keeps only its scheme, host, port and path and each secret has a mark.
- A41. (B132) Send a message above 4,096 characters with a grapheme cluster at the cut and a code above 128 characters. Send an empty message. Check the message and code limits, the ending ellipsis and the whole grapheme cluster. Check the empty message becomes the fixed failed-turn message.
- A42. (B133, B134) In this check `/` is a line end. Message 1. At 0 ms "See this://```/line 1/" shows "See this://". At 500 ms "See this://```/line 1//line 2/" shows nothing new. At 900 ms "See this://```/line 1//line 2/```/Done" shows all up to the line end after the closing fence. Message 2. At 0 ms "Tasks for today:/- wash the car/- buy mi" shows "Tasks for today:/- wash the car/". At 500 ms "Tasks for today:/- wash the car/- buy milk/- cook" shows "Tasks for today:/- wash the car/- buy milk/". Message 3. At 0 ms "Intro text./## Plan/Step" shows "Intro text./". Message 4. At 0 ms "Intro./  ## Plan/Text" shows nothing. Check plan text and tool output follow no steps.
- A43. (B135, B136, B137, B138, B139) In this check `/` is a line end. Message 1. At 0 ms "Red fox.//Blue" shows "Red fox.//". At 799 ms with no new text it shows nothing. At 800 ms it shows "Red fox.//Blue". Message 2. At 0 ms "Intro text.//## Plan//" shows "Intro text.//". At 500 ms "Intro text.//## Plan//Step one is easy" shows nothing new. At 1,000 ms "Intro text.//## Plan//Step one is easy.//Next" shows all up to "Next". Message 3. Repeat the Message 2 inputs with `**Plan**` and with `**Plan**:` in place of the heading and check the same results. Message 4. At 0 ms "One.//T" shows "One.//". At 200 ms "One.//Two.//T" and at 399 ms "One.//Two.//Three.//F" show nothing new. At 400 ms "One.//Two.//Three.//Fo" shows "One.//Two.//Three.//". Message 5. At 0 ms "One.//Two" shows "One.//". At 800 ms with no new text it shows "One.//Two". At 1,300 ms "One.//Two is long" shows nothing new. At 1,800 ms "One.//Two is long.//Three" shows "One.//Two is long.//". Message 6. At 0 ms "One.//Two" shows "One.//". At 100 ms the message ends with "One.//Two is done" and shows all. Message 7. At 0 ms "First answer.//More" shows "First answer.//". At 500 ms "Second answer.//More" shows "Second answer.//". Message 8. At 0 ms "One.//Two" shows "One.//". At 800 ms with no new text it shows "One.//Two". At 1,300 ms "One.//" shows nothing new. At 2,100 ms with no new text it shows "One.//". Message 9. At 0 ms "One.//Two" shows "One.//". At 800 ms with no new text it shows "One.//Two". At 1,300 ms "One.//Three" shows nothing new. At 2,100 ms with no new text it shows "One.//Three".
- A44. (B140) Hold text in the middle of a block and stop the server. Start it again and check that the stored item holds only the text of the last step. Check that held text is in no event log entry and no stored thread row.
- A45. (B141) In this check `/` is a line end. Set `stream_text` on one client and leave it unset on another client. Message 1. Send "Red fox.//Blue" with a step at 0 ms and at 800 ms. Check the first client gets the item with "Red fox.//". Check it then gets a text chunk with "Blue" and offset 10 in UTF-16 code units. Message 2. At 0 ms send "First answer.//More" and at 500 ms send "Second answer.//More". Check the first client gets the new item as an update. Check the other client gets each item with its full text.
- A46. (B142, B143, B144, B145, B146, B151) Run an agent with a child process in its process group that holds the output open. Let the agent exit with code 0, with code 1 and through an outside signal. On Linux and macOS, check that the child gets the normal end signal right after each exit. Use a child that ignores this signal. Check the forced end signal after 5 seconds. Use a child that ends at once. Check that the engine stops the wait. Check that a line that the agent wrote just before its exit is in the thread. Let this line answer the prompt, and check that the turn completes. Without an answer, check that the turn fails under E4. Check that this takes at most 5 seconds, also when a process outside the group holds the output open.
- A47. (B147, B148, B149, B150) On Windows, run an agent with a child process and with a second process whose parent has exited. Let the agent exit with code 0 and with code 1. Check that both processes end at once. Make the job object fail. Check that the agent starts and works, and that both processes stay after its exit. Check that an orderly close still ends the process tree. Check that no log line and no notice appears.
- A48. (B152, B153, B155, B156, B159, B160) For each row with a size, a length, a count or a character set, send two values. Send one at the bound and one a step outside it. Check that the first one passes and that the second has the result of its row. Check that nothing else changes, including after a restart for stored settings. Send an image block and a resource link with a long title. Check the short text and the cut.
- A49. (B153, B157, B158) Let the agent stay silent on a prompt and let the tool endpoint stay silent on a helper request. Check that each wait has no time limit of its own. Check the events that end each wait.
- A50. (B154) Send a tool call input and a plan update text from the agent as long as B112 allows. Check that the server takes them.
- A51. (B154, B161, B162) Send the tool helper a valid request line of exactly 16,777,216 bytes. Check that the helper sends it to the tool endpoint. Send a line with one byte more. Check the parse error with a null id. Check that the next request works and that the helper kept none of the long line.
- A52. (B163, B164, B165, B166, B167) Let the agent send three options of the category `model`. The first one has a blank id. The second one has 300 choices in three groups, and the third one has other choices. Run a turn with the 300th model of the second option. Check that the engine sends this model and that the turn starts. Run a turn with a model that only the third option holds. Check the result of E20. Send the second option again in a config option update, with one more model. Check that a turn with this model starts. Change another option, and let the answer to this change carry one more model. Check that a turn with this model starts. Send an option of the category `collaboration_mode` too. Check that the list of a client holds no option of the category `model` and none of the category `collaboration_mode`.
- A53. (B167, B168, B169) Use a new conversation for each case. Send an option of the category `model`, one of the category `collaboration_mode`, three options with a bad id and two duplicate options. Send also one option with no good choice, and 17 good options. Check that the list of a client holds the first 16 good options. Send an option with no good choice, and then a good option with the same id. Check that the list holds the second one. Send an option with three bad choices, two duplicate choices and 70 good choices. Check that it keeps the first 64 good choices. Make the 5th good choice the current value. Check that the option has this current value and no extra row. Make the 70th good choice the current value. Check that it is the one extra row, with its own label. Use a current value that no choice holds. Check that the option has 64 choices and no current value. Use a current value of 257 code units that a choice also holds. Check the same result. Send two options that have a choice with a blank label and an empty value. Check that both choices have the same fixed label.
- A54. (B170) Use a new conversation for each case. Send a mode list of 80 modes with the mode `plan` as the last one, and no option of the category `mode`. Make the 70th mode the current mode. Check that the list of a client ends with one option for the modes, with 64 choices and one extra row. Run a Plan only turn. Check that the engine selects the mode `plan`. Send an option of the category `thought_level` with the same 80 choices and another current value too. Check that the list holds only this option. Send the category `thinking` in its place. Check the same result. Send an option of the category `mode` with other choices, and a mode list. Check that the list has no option for the mode list. Send three modes, one of them with an id of 257 code units. Check that the option for the modes holds the two other modes. Send only one mode. Check that the list has no option for the modes. Send two modes and 16 good options. Check that the list holds only the 16 options. Send two modes and 15 good options. Check that the option for the modes is the 16th one.
- A55. (B171, B172, B174, B176) Use a new command for each case. Report a raw output and a text entry. Check that the output is the text of the raw output. Then send an update with only a new text entry. Check that the output stays. Send an update with only a new raw output. Check that the output is the text of the new raw output. Report only two text entries with outer white space. Check that the output has both texts as the agent sent them, each one on a new line. Report a raw output that has only an exit code, and a text entry. Check that the output is the text entry. Report a diff entry, a terminal entry and a raw output. Check that the output is only the text of the raw output. Report only a diff entry and a terminal entry. Check that the command has no output. Report a text, a list of two texts, and a record with `stdout` and `stderr` as the raw output. Report also a record with `output` and `content`, and one with a record in the field `result`. Check that each output follows B174.
- A56. (B173, B175, B176, B179) Use a new generic tool call for each case. Report a text as the raw output, and a text entry. Check that the output is the raw output with no quotes. Report a list of two text blocks as the raw output. Check that the output has the two texts on two lines. Report a raw output with two other fields. Check that the output is JSON text. Report a blank text, an empty record and an empty list as the raw output. Check each time that the item has no output. Report only a text entry. Check that the output is this text. Report only a diff entry, and then only a terminal entry. Check each time that the output shows the kind and the details of the entry. Report the result record of an MCP tool with a text and structured content. Check that the output is the text. Report it with no text. Check that the output is the structured content as JSON text. Put the first record into the field `result`. Check that the output is the structured content as JSON text.
- A57. (B177, B178) Use a command and then a generic tool call for each of the first four cases. Report two text entries of 5,000 code units each. Check that the output has the marker and then the last 8,000 code units of the joined text. Report a text entry of 7,990 code units with 20 more of outer white space. Check that the output has the 7,990 code units and no marker. Report a text of 9,000 code units as the raw output. Check that the output is the whole text with no marker. Report a text of 300,000 bytes as the raw output. Check that a person sees at most 262,144 bytes from the start, with the marker at the end. Report a command with a `stdout` of 8,001 code units and outer white space. Check the marker, the tail of 8,000 code units and the kept white space.
- A58. (B180) Use a command and then a generic tool call for each of the first two cases. Report an input of 262,144 bytes. Check that a person sees the whole input with no marker. Report an input with one byte more. Check that a person sees at most 262,144 bytes from the start, with the marker at the end. Report an input of 300,000 bytes for a command with no output. Check the same cut. Report a generic tool call with a record as its input. Its JSON text has 300,000 bytes. Check that a person sees the start of this JSON text, with the marker at the end. Let the agent ask for the approval of a command of 300,000 bytes. Check that the approval card shows the whole command.
- A59. (B175, B177, B179) Use a new generic tool call for each case, except where a case names a command. Report a raw output with a `stdout` of 9,000 code units and a field `foo`. Check that the output is JSON text, and that its `stdout` has the marker and then the last 8,000 code units. Report a raw output that has only the field `content`, with a text of 9,000 code units. Check that the output is the marker and then the last 8,000 code units. Report the result record of an MCP tool, with one text of 9,000 code units in the list `content`. Check that the output is the whole text with no marker. Report a raw output with a record in the field `result`. This record has a `stdout` of 9,000 code units. Check that the output is JSON text with the whole `stdout`. Report the same raw output for a command. Check that the output is the whole text with no marker. Report a raw output with a short text in `content` and a field `foo`. Check that the output is JSON text with both fields.

- A60. (B181) Use a new conversation for each case. The agent sends each update with the session id of the reply, before the reply to `session/new`. Send a config option update whose models differ from the models of the reply. Check that a turn with a model that only the update holds starts. Check that a turn with a model that only the reply holds has the result of E20. Send two config option updates with different models. Check that a turn with a model that only the second one holds starts. Send a config option update with no config options. Check that the engine sends no model call for a model of the reply. Use a reply with the modes `ask`, `code` and `plan` and the current mode `ask`. Send a mode update with the mode `code`. Run a Plan only turn and then a turn with Normal work. Check that the engine selects the mode `code` for the second turn. Send this mode update, and then a config option update. It holds the model of the turn and an option of the category `mode` with the current value `ask`. Run the same two turns. Check that the engine selects `ask` for the second turn. Let a new worker open the conversation with `session/resume`, and send a config option update before the reply. Check that a turn with a model that only the update holds starts.
- A61. (B182) Use a new conversation for each case. Before the reply to `session/new`, send a config option update with another session id and other models than the reply. Check that a turn with a model that only the reply holds starts. Use the reply with the three modes of A60. Send a mode update with another session id and the mode `code`. Run a Plan only turn and then a turn with Normal work. Check that the engine selects the mode `ask` for the second turn. Use the same reply. Send a mode update with the session id of the reply and a mode that the agent does not offer. Run the same two turns. Check that the engine selects the mode `ask` for the second turn. Send a config option update with another session id during the `session/load` of a new worker. Check that a turn with a model that only the reply holds starts. Send one while the engine waits for the answer to a changed model. The answer holds the model of this turn and one more. Check that the next turn starts with a model that only the answer holds.
- A62. (B183) Before the reply to `session/new`, let the agent send a config option update with the session id of the conversation. Then let it send one with each of 31 other session ids. Check that a turn with a model that only the first update holds starts. Repeat this in a new conversation with 32 other session ids. Check that a turn with this model has the result of E20. Repeat both cases before the reply to the `session/load` of a new worker. Check the same two results.
- A63. (B10, B184) Run turns in two threads at the same time. End both agent processes and let one `session/load` fail. Run a turn in each thread again. Check that no agent process got a second `session/new`.
- A64. (B185) Use an agent that offers `session/resume` and not `session/load`. Run a turn and end the agent process. Before the reply to `session/resume`, let the agent send a config option update and a mode update with the session id of the conversation. The reply holds other models and another current mode. Check that the next turn starts with a model that only the reply holds. Run a Plan only turn and then a turn with Normal work. Check that the engine selects the mode of the reply for the last turn. End the agent process again and let the next reply hold no config options. Check that the engine sends no model call for a model of the update.
- A65. (B186, B211) Let the agent send a config option update with the session id of the conversation before each reply to `session/load`. The reply holds other models than the update. Let a new worker open the conversation. Check that a turn with a model that only the update holds starts. End the agent process. Check that the next turn starts with a model that only the reply holds. Let another new worker open the conversation, and let the agent process end during its first `session/load`. Check that the next turn starts with a model that only the reply holds.
- A66. (B187) Use a new conversation for each case. Run a turn with another model, so that the engine sends a changed option. Let the agent send a config option update with the session id of the conversation before the answer. The update and the answer both hold the model of this turn. Each one also holds a model that the other one does not hold. Check that the next turn starts with a model that only the update holds. Send the update directly after the answer. Check the same result. Send a mode update in its place. Check that the next turn starts with a model that only the answer holds. Send no update, and let the answer hold no config options. Check that the engine sends no model call in the next turn. Use an agent with a mode list and no option of the category `mode`. Run a Plan only turn, and let the agent send a mode update with another mode before the reply to `session/set_mode`. Run a second Plan only turn with another model. Check that the engine sends no second `session/set_mode`.
- A67. (B31, B32, B33, B34, B188) Ask permission for each tool kind under Ask first and under Accept edits. Check that read, search and think get no request in both modes. Check that a fetch gets a request in both modes. Check that a call with an unknown kind gets a request in both modes. Check that a call with a kind that is no text gets a request in both modes.
- A68. (B34, B156, B189, B190, B191) Use Accept edits. Change a file of the project. Check that no request shows. Name one path inside and one outside. Check the request. Name an inside path in the locations and an outside path in the diff. Check the request. Name an outside path in an earlier update of the call and an inside path in the request. Check the request. Send a change with no path, one with a blank path and one with 257 paths. Check a request for each. Name the workspace root itself. Check the request. Name one location with no path beside a good one. Check the request. Name one diff with no path beside a good diff. Check the request. On Windows, change `file.txt:hidden` in a folder of the project. Check the request. On Windows, put a link `link` to a folder outside into the project and change `link.\file.txt`. Check the request. On Windows, change `file.txt.` in the project. Check the request. Name a diff with a good path and a list of changes of protocol version 2. Check the request. Name a good path and an entry of the content for a terminal. Check the request. Do the same with an entry for another session. Change the relative path `a.txt:b`. Check the request. Start a tool call of the kind edit. Send an update with the kind read and a diff that holds a list of changes and no path. Ask permission with the id only. Check that no request shows.
- A69. (B189, B192) Use Accept edits. Put a link to a folder outside into the project. Change a file behind it. Check the request. Create a new file behind this link. Check the request. On Windows, do both with a directory junction. Check a request for each. Put a link to another folder of the project there. Change a file behind it. Check that no request shows. Create a new file in a new folder of the project. Check that no request shows. Put a link that leads nowhere into the project. Change a file behind it. Check the request. On Windows, change a file of the project and name its path in capital letters. Check that no request shows. On Windows, change a file of the project and name its path with no drive letter, so from the first backslash on. Check that no request shows. Do the same with a file outside. Check the request. On Linux and macOS, take each right away from a folder of the project. Change a file in it. Check the request.
- A70. (B193) Use Accept edits. Send a tool call of the kind edit with a location in the project. Then ask permission with the id of this call only. Check that no request shows. Send a tool call with a title and no kind, and ask permission with its id only. Check the request. Check that its card shows the title. Send a tool call of the kind execute. Ask permission with its id and the kind read. Then ask permission with its id only. Check the request. Send a tool call of the kind read and an update with the value null as its kind. Ask permission with its id only. Check the request. Do both cases under Ask first too.
- A71. (B190, B191, B194) Use Accept edits. Send a change with an inside path in `path` and an outside path in `newPath`. Check the request. Send a change with an inside path in `fileName` and no other path. Check the request. Send a change with an inside path in `path` and the value null in `newPath`. Check that no request shows. Send a change with a list of inside paths in `path`. Check the request. Send a change with an inside path in `path` and an outside path in a field `path` deeper in the input. Check the request. Send a change whose only inside path stands deeper in the input. Check the request. Send a change with an inside path in `path` and a list in `newPath`. Check the request.
- A72. (B35, B195, B196) Use the local agent. Give a thread the mode Routine actions with the Set thread permission mode command of `04-orchestration-core.md` B125. Ask permission for a command. Check the request. Ask permission for a change of a project file. Check the request. Read a file. Check that no request shows. Read the thread snapshot. Check that the thread still has the mode Routine actions. Set the mode Unrestricted and ask permission for a command in the next turn. Check that no request shows.
- A73. (B8, B197, B198) Let an agent ask permission after the end of its turn. Check that the agent gets the outcome cancelled. Check that no card shows. Let an agent ask permission in a turn with the session id of another conversation. Check that the agent gets the outcome cancelled. Check that no card shows. Read the initialize call of the server. Check that it offers no file calls and no terminal calls. Stop the server in order during a turn, and let the agent ask permission while its worker closes. Check that the agent gets the outcome cancelled.
- A74. (B189, B194, B199) Use Accept edits. Change the file `.git/hooks/pre-commit` of a project. Check the request. Use a linked worktree as the project and change its file `.git`. Check the request. Change `sub/.git/config`. Check the request. Put a link to the folder `.git` into the project and change a file behind it. Check the request. Name `.git/config` in `newPath` and an inside path in `path`. Check the request. Change `.gitignore`. Check that no request shows. Change `.github/build.yml`. Check that no request shows. Change `.GIT/config`. Check the request. Change `.git./config`. Check the request. Change `git~1/config`. Check the request. On Windows, change `.git::$INDEX_ALLOCATION/config`. Check the request.
- A75. (B188, B191, B200, B201) Use Accept edits, and use a new tool call of the kind edit with an inside path for each case. Send an update with a number as the title and one with a number as the status. Send one with a text as the line of a location and one with a number as the old text of a diff. Ask permission with the id only after each one. Check a request for each. Send an update with the kind read and a location with no path. Ask permission with the id only. Check the request, also under Ask first. Send an update with the kind read and a list in the field `path` of its input. Ask permission with the id only. Check that no request shows, also under Ask first. Send an update with the value null as its title, its status and the line of its location. Ask permission with the id only. Check that no request shows. Send a request with an inside path and a number as its title. Check the request. Send an update with no id of its tool call. Ask permission with the id only. Check the request. Send a content chunk that names the tool call. Ask permission with the id only. Check the request. Send a message chunk that the server cannot read. Ask permission with the id only. Check that no request shows. Ask permission with a number as the session id. Check that the agent gets an error. Check that no card shows. Do the same with no id of the tool call and with no list of options.
- A76. (B193, B202) Use Ask first. Ask permission for a call of the kind execute with the title `Run the tests` and another command in its input. Check that the card shows the command of the input. Check that the title shows nowhere on the card. Send the command as a list of three words. Check that the card shows them with one space between them. Send a program and two arguments. Check the same form. Send no input and a title with a part between backticks. Check that the card shows this part only. Send no input and a title with no backticks. Check that the card shows the title. Send a call of the kind other with a command in its input. Check that the card shows the command. Send the input in an update and ask with the id only. Check that the card shows the command. Send a blank command and a title. Check that the card shows the title. Send the field `args` and no program. Check that the card shows the title. Send a program and a text with a space at both ends as its arguments. Check that the card shows both spaces. Let the agent report a command with a space at both ends. Check that its command item shows the command with no space there. Send an update of this call with an input that holds no command. Check that the item keeps the command. Send a title with white space only and no command. Check that the card says that the agent gave no text. Start a call of the kind execute with the title `Run the tests`. Send an update with a title of white space only. Ask permission with the id only. Check that the card shows `Run the tests`. Ask permission again with a title of white space only. Check that the card says that the agent gave no text.
- A77. (B190, B191, B193, B200, B201) Start a tool call of the kind read. Send an update with the kind edit and the diff of a new file, with the value null as its old text. Ask permission with the id only under Ask first. Check the request. Send the first message of a tool call with the kind edit, an inside path and a number as its status. Ask permission with the id only under Accept edits. Check the request. Send a first message with the kind edit, an inside path and no title. Ask permission with the id only under Accept edits. Check that no request shows. Let a turn end. Send an update that names a tool call and has a number as its title. In the next turn, ask permission for this tool call with the kind edit and an inside path. Check the request. Send a call of the kind read and let the turn end. In the next turn, ask permission with the same id and nothing else. Check the request, also under Ask first. Start a tool call of the kind edit. Send an update with the kind read and a content block that names no type. Ask permission with the id only under Ask first. Check the request. Start one more tool call of the kind edit. Send an update with the kind read that has a space at both ends. Ask permission with the id only. Check that no request shows.
- A78. (B52, B76, B77, B203) Let an agent report a call of `show_thread` by its bare tool name. Let it report one by the entry name and the tool name, and one by its title only. Check that each one is a generic tool item with the label of area 22. Let it report a call with the entry name of another server and the same tool name. Check that this item does not get the label of area 22. Do the same with a server whose name is `my-raktar-code`. Do the same with a bare tool name and metadata that name another server.
- A79. (B61, B204, B211, E2, E12) Hold a turn for more than 24 hours with no request to the tool endpoint. Check that a request at its end works. Name a program that does not exist. Check that the error item names the open of a conversation and one next step. Let the agent end with the exit code 3 at its start. Check that the item gives this code and no output of the agent. Let the agent refuse the injected entry in a new conversation. Check that the item names the open of a conversation. Let the agent process end during `session/load`. Check that the item names the resume of a conversation.
- A80. (B20, B35, B188, B205) Give a thread the work style Plan only and the mode Unrestricted. Let the agent ask to leave its plan mode. Check the request. Decline it. Check that the agent is still in its plan mode. Make another thread with the work style Normal work and the mode Unrestricted. Let the agent ask for the kind `switch_mode`. Check that no request shows.
- A81. (B12, B206, B207) Give two threads a live agent process each. Save another display name. Check that both processes stay. Save the same argument again. Check the same. Start a turn in the first thread and save another argument. Check that both processes end at once. Check that the run of the first thread ended as failed, with an error item. Check that the idle thread shows no error. Send a message in each thread. Check that each new process has the new argument and knows its conversation. Save another argument while a request waits. Check that the request ended as cancelled. Queue a message during a turn and save another argument. Check that the queued message runs with the new settings. Turn the provider off. Check that no agent process stays.
- A82. (B16, B208, B209, B211, B212) Use an agent that advertises neither `session/load` nor `session/resume`. Run a turn, restart the server and run another one. Check a new conversation, the answer and the notice. Let an agent answer `session/load` with an error and refuse `session/new` too. Check the failed turn, the error item and that no notice comes. Let the agent accept `session/load` in the next turn. Check that this turn uses the old conversation. Let the agent process end during `session/load`. Check the failed turn and that the agent gets no `session/new`. Check that the next turn loads the old conversation. Let the error of `session/load` hold a web address with a password. Check that neither the log nor the timeline holds the password.

## Open questions

- Q1. What startup timeout should the ACP worker use? Owner lane: build. Blocking requirement: B8 and E3. Current default: 90 seconds for each startup call, as in B81. Status: answered.
- Q2. What stop confirmation timeout should a turn use? Owner lane: build. Blocking requirement: B28 and E5. Current default: 10 seconds. Status: answered.
- Q3. Should Slice 1 support a model change during an existing thread? Owner lane: spec lane for area 13. Blocking requirement: B19. Current default: no model change mid thread in Slice 1. Status: answered. Answer: a model change mid thread waits, as Q1 of `13-thread-operations-and-status.md` says.
