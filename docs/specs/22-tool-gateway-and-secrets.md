# 22 Tool gateway and secrets

## Purpose

The tool endpoint lets an agent thread call tools of its environment. This slice covers the endpoint, the session tool credential and nine tools. It covers the tool access level, the permission limit on calls and the failures that a caller sees. This slice has no secret store and no secret ask, although the area name says secrets.

## Scope and out of scope

In scope for Slice 2:

- The tool endpoint path, transport, methods, versions and protocol session life.
- The session tool credential as a record and its access rules.
- The tool list, the tool access levels and the nine tools of this slice.
- The permission limit reply on calls from a tool caller.
- The result form, the failure form, the limits and the logs of a call.
- The stop maker and stop reason in a run entry.

Waiting after Slice 2, with the owner of each part:

- Outside tool clients and their sign-in: a later part of this area and `02-wire-protocol.md`.
- Partner tools and partner environment links: a later part of this area and `18-environments-and-access.md`.
- Worktree tools: a later part of this area and `07-projects-workspaces.md`.
- Pull request tools and issue tools: `20-pull-requests-and-issues.md`.
- Timed prompt tools: `23-scheduling-and-workflows.md`.
- Delegated child tasks: `13-thread-operations-and-status.md` and `04-orchestration-core.md`.
- Emergency stop by a tool: `13-thread-operations-and-status.md` and `04-orchestration-core.md`.
- A new worktree for a created thread: `07-projects-workspaces.md` and `04-orchestration-core.md`.
- The gateway to other tool servers: a later part of this area and `05-provider-engine.md`.
- The secret store, secret asks and owner-only files: a later part of this area.
- A short first tool list with a search: a later part of this area and `05-provider-engine.md`.
- Structured results and an output schema: `04-orchestration-core.md` and a later part of this area.
- Attachments: `16-work-panel-and-files.md` and a later part of this area.
- Thread groups, pin, snooze, pull request fields, background tasks, child task filters and fields and title regeneration in thread results: `04-orchestration-core.md`, `09-sidebar-and-threads.md`, `13-thread-operations-and-status.md` and `20-pull-requests-and-issues.md`.
- A thread lookup by a launch repeat id: a later part of `04-orchestration-core.md` and this area.
- Retire thread by a tool: a later part of `04-orchestration-core.md` and this area.
- The answer to a request by a tool: a later part of `04-orchestration-core.md` and `12-requests-and-approvals.md`.
- Proposed plans in thread reads: `05-provider-engine.md` and `11-conversation-timeline.md`.
- Model options, provider refresh, favorite and hidden models, legacy models and full model catalog listing: a later part of this area and `06-provider-onboarding.md`.
- The list of the supported permission modes in a provider entry: a later part of this area. The change of an inherited mode without support to a narrower one waits too.
- A new ready check of a provider with an error before the reply of `show_models`: `06-provider-onboarding.md` and a later part of this area.
- More fields in the replies: a later part of this area. They are the parent of a thread, the model that a run really used and the description of a command. The list of the features of the endpoint waits too.
- The group of a model, which the search of `show_models` also compares in the baseline: a later part of `06-provider-onboarding.md` and this area.

Other areas own these parts:

- Access sessions, scopes and their calls: `02-wire-protocol.md`.
- The commands of a tool caller, the permission limit order and the repeat id: `04-orchestration-core.md`.
- Tool injection, the tool helper process, and the issue and revoke of the session tool credential: `05-provider-engine.md`.
- Request cards and approval answers: `12-requests-and-approvals.md`.
- Thread status values: `13-thread-operations-and-status.md`.
- Exposure modes and access settings: `01-environment-runtime.md` and `18-environments-and-access.md`.

## Actors

- Tool caller. Agent thread of this environment that calls a tool of the tool endpoint.
- Agent. Provider worker process for the thread of the tool caller.
- Server. One process for one environment. It owns the tool endpoint and the session tool credential records.
- Orchestration core. Server part that runs the thread commands behind the tools for threads.
- Provider engine. Server part that injects the session tool credential into an agent. It belongs to `05-provider-engine.md`.
- Tool helper process. Local process that an agent may start for a standard input and output entry. It belongs to `05-provider-engine.md`.
- Person. User of the environment who reads thread state and answers approval requests.

Outside tool clients do not take part in this slice.

## Terms

This spec uses the terms of `00-overview.md`. It uses the shared terms Tool access level and Session tool credential defined there.

It adds these local terms:

- Protocol session. State that the server keeps for one caller under Model Context Protocol version `2025-06-18`.
- Tool failure. A tool result with `isError` true and a failure label from this spec.
- Protocol failure. A JSON-RPC error or an HTTP rejection of the protocol layer, not a tool result.
- Tool display entry. The label and icon that a client shows for a tool item of a call.

## Behaviour

### Tool endpoint and transport

- B1. The tool endpoint is at path `/mcp` on the HTTP listener of the server. It uses the Streamable HTTP transport of the Model Context Protocol. Docs: https://modelcontextprotocol.io/specification
- B2. The endpoint takes HTTP POST for JSON-RPC messages and HTTP DELETE to end a protocol session. A DELETE request needs a protocol session id. GET and every other method get HTTP 405 with the header `Allow: POST, DELETE`.
- B3. The endpoint speaks Model Context Protocol versions `2025-06-18` and `2026-07-28`. For each case that this spec does not name, the public text of the protocol version leads.
- B4. Version `2025-06-18` is stateful. A call to `initialize` without an `Mcp-Session-Id` header returns HTTP 200 with an `Mcp-Session-Id` header and an `MCP-Protocol-Version` header. The reply body holds the negotiated version. Later calls carry the `Mcp-Session-Id` header and the `MCP-Protocol-Version` header.
- B5. Version `2025-06-18` falls back to that version when `initialize` offers an unknown version. The reply names `2025-06-18`.
- B6. Version `2026-07-28` is stateless. It uses no `Mcp-Session-Id` header. A request carries the `MCP-Protocol-Version` and `Mcp-Method` headers. A request with a name or URI target also carries the `Mcp-Name` header. The `params._meta` object carries `io.modelcontextprotocol/protocolVersion`, `io.modelcontextprotocol/clientCapabilities` and `io.modelcontextprotocol/clientInfo`. A `server/discover` call lists both supported versions.
- B7. A protocol session has no idle time limit. It ends on DELETE and on a server restart. When the server holds 10,000 sessions and a new one starts, it drops the session with the oldest last use. It never drops a session with a request in work, so the count can pass 10,000 for a time.
- B8. Ending a protocol session does not revoke the session tool credential. The credential follows its own life in this spec.
- B9. The server serves the endpoint on the bind host of the listener in Loopback mode and in Network mode. Area 01 owns the bind host. In Network mode a caller on another machine can reach the path, and B134 refuses its request.
- B10. A request with an `Origin` header gets HTTP 403 with an empty body. The server checks this before the credential.
- B11. A JSON-RPC notification gets HTTP 202 with an empty body. It needs no tool result.

### Access to the tool endpoint

- B12. In this slice only a session tool credential of this environment opens the endpoint. It travels as a Bearer credential in the `Authorization` header. The scheme name ignores letter case. The secret value counts letter case.
- B13. A call with no `Authorization` header, with a scheme other than Bearer, or with an empty Bearer value gets HTTP 401. The body is JSON with `error` and `message`. The `error` value is `invalid-tool-credential`. The `message` is safe text that asks for a valid session tool credential. The headers include `Content-Type: application/json`, `Cache-Control: no-store` and `WWW-Authenticate: Bearer`. The checks of B134 and B136 come before this one.
- B14. A call with an unknown, wrong, expired or revoked secret gets the same HTTP 401, body and headers. The `WWW-Authenticate` header is `Bearer error="invalid_token"` in that case.
- B15. A 401 reply, its headers and its body never carry the presented secret or a stored secret. The server writes no distinction between unknown, wrong, expired and revoked in the reply.
- B16. The token of an access session of `02-wire-protocol.md` does not open the endpoint. A local desktop session token and a remote session token get the 401 reply under B13 or B14.
- B17. A session tool credential does not open any call of `02-wire-protocol.md`. The wire protocol refuses it as a bad access session token under `02-wire-protocol.md`.
- B18. The endpoint accepts no other credential type in this slice. Other credential types wait for a later part of this area.
- B132. The endpoint accepts a session tool credential only on a connection from a loopback address. This is a rule of Raktar Code, not baseline behaviour. The baseline accepts the credential from every address that reaches the listener.
- B133. `05-provider-engine.md` B53 to B55 give each agent a loopback address in the entry, also in Network mode. So no agent of this slice loses its tools.
- B134. The server checks the address after the check of B10 and before the credential. A request from another address gets the HTTP 401 reply of B14, with or without a credential. A network address of the server machine itself is no loopback address.
- B135. The server reads the source address on the connection itself. A header such as `Forwarded` or `X-Forwarded-For` never makes a request count as a local one.
- B136. A request with a `Forwarded` or an `X-Forwarded-For` header came through a proxy. It gets the HTTP 401 reply of B14, also on a connection from a loopback address. This is a rule of Raktar Code, not baseline behaviour.
- B137. A plain port forward on the server machine sends no such header. The server cannot see it, so it treats such a request as a local one.
- B138. A request that fails under B134 or B136 runs no tool and renews no credential. The server writes the warning of B128 for it.

### Session tool credential

- B19. A session tool credential binds one environment, one thread and one configured provider. It has a unique credential id and a secret value of 32 random bytes in URL-safe base64 form.
- B20. The server stores only a SHA-256 digest of the secret value. It keeps the plain secret in memory for injection only. It writes no durable record of the credential.
- B21. The secret value never appears in a tool reply and never in a 401 reply or header. It never appears in a log line of the tool endpoint. It never appears in an activity item, an error item, a client-visible record or a repeat result. The agent gets it only in the injection entry of `05-provider-engine.md`. Area 05 removes the exact value from the error output of an agent before storage, log or display. That removal is a rule of Raktar Code, not baseline behaviour.
- B22. A request authenticates only when its secret digest matches a live record. The request acts as the thread and configured provider of that record. A credential of another environment does not authenticate.
- B23. The idle window of a credential is 24 hours. A tool endpoint request that passes the credential check renews the live time, whatever the result of the tool. A provider turn of its thread renews it while it is live. A failed credential check does not renew it.
- B24. The server measures idle time by the larger of elapsed wall time and elapsed monotonic time. A step back of the wall clock does not extend a live credential. Time that passes while the host sleeps counts.
- B25. A live credential with no renewing use for 24 hours becomes expired. Its next tool endpoint request gets the HTTP 401 reply under B14.
- B26. An expired credential stays expired. No tool endpoint request and no provider turn makes it live again. This is a rule of Raktar Code, not baseline behaviour. In the baseline a provider turn makes the expired credential live again. The next turn of its thread revokes the expired credential and issues a new one under `05-provider-engine.md`. The one exception is the case of `05-provider-engine.md` for an agent that cannot reactivate its conversation.
- B27. A credential ends as revoked when the provider engine closes or releases its worker. It also ends when the engine revokes the credentials of its thread. It also ends when `05-provider-engine.md` replaces it at the next turn. Area 05 states the cases that keep a credential for another live worker or a worker about to start.
- B28. A server restart discards every session tool credential. A later worker for the thread gets a new credential under `05-provider-engine.md`.
- B29. A thread has at most one live session tool credential. A new credential for the thread revokes the old credential of that thread.
- B30. After the provider engine revokes a credential or the server discards it, no request authenticates with it. The next request gets the HTTP 401 reply under B14.

### Tool list and access levels

- B31. The tool list of this slice names exactly nine tools. The names are `show_projects`, `show_project`, `show_models`, `show_threads`, `show_thread`, `begin_thread`, `write_to_thread`, `wait_on_thread` and `halt_thread`.
- B32. The tool list returns the input schema, hints and description of each tool of the list. It returns no tool outside this list. The hint of `show_thread` says that it is no read-only tool, as in the baseline. A read there can mark the result of a child task as delivered. Child tasks wait, and the hint stays as it is. The description of a tool says when to use the tool and what the tool caller does next. It says that a repeat with the same repeat id is safe. It says how to read the next page or the rest of a text, and what to do after the time limit of a wait. The words are a build choice.
- B33. A tool has one Tool access level of `read` or `change`. Tools with the level `read` are `show_projects`, `show_project`, `show_models`, `show_threads`, `show_thread` and `wait_on_thread`. Tools with the level `change` are `begin_thread`, `write_to_thread` and `halt_thread`.
- B34. The baseline has more access levels, for tools that wait. Each tool of this slice keeps the checks that it has in the baseline, in the order of B142.
- B35. A tool with the level `read` needs a valid session tool credential. It needs no in-flight run on the thread of the tool caller. It keeps working after the run of that thread ends, while its credential stays live.
- B36. A tool with the level `change` needs an in-flight run on the thread of the tool caller. This is a run with the status preparing, starting or running, as the terms of `04-orchestration-core.md` say. That run must use the configured provider of the session tool credential.
- B37. A tool with the level `change` with no in-flight run on the configured provider of its credential fails with label `caller-inactive`. The message says only that the tool caller has no active run on its configured provider. It changes nothing.
- B38. `show_projects`, `show_project` and each tool with the level `change` fail with label `absent-thread` when the thread of the tool caller is missing or deleted. They change nothing. The other tools make no such check, as in the baseline. When a person deleted the thread of the tool caller, `show_models` and `show_threads` take its values from its stored record.
- B39. No tool of this slice takes an environment target field or reaches another environment. Environment targeting waits for a later part of this area.

### Permission limit

- B40. The permission limit of a tool caller is the permission mode and work style of its thread at the check. Area 04 owns the order of permission modes and work styles. `04-orchestration-core.md` B46 also says what the limit is when the provider of this thread does not support its permission mode.
- B41. `begin_thread` accepts a permission mode and a work style equal to or narrower than the permission limit. An omitted value inherits the value of the thread of the tool caller. `04-orchestration-core.md` B54 says which mode a thread passes on when its provider does not support its own mode. A named permission mode that the provider of the new thread does not support fails with `invalid-call` and creates nothing. The message names the supported modes. `05-provider-engine.md` B195 holds for an inherited mode without support.
- B42. `begin_thread` with a permission mode wider than the permission limit fails with label `permission-above-limit` and creates nothing.
- B43. `begin_thread` with a work style wider than the permission limit fails with label `work-style-above-limit` and creates nothing.
- B44. `write_to_thread` and `halt_thread` act on a target thread only when its permission mode and work style are equal to or narrower than the permission limit. The thread of the tool caller itself is always a permitted target, as `04-orchestration-core.md` B48 says.
- B45. `write_to_thread` or `halt_thread` to a wider target fails with label `permission-above-limit` or `work-style-above-limit`. The server creates no approval request.
- B46. The server checks the limit of `write_to_thread` and `halt_thread` before the command and again at commit under the thread lock. A person may raise target modes between the checks. The server then refuses at commit with the label of B45 and changes nothing. The second check also uses the permission limit at commit, as `04-orchestration-core.md` B111 says.
- B47. The refusal message names the target thread, its modes and the permission limit of the tool caller. A refusal at commit names the modes of the target thread and the permission limit at commit. The message states that they are above the permission limit of the tool caller. A `begin_thread` refusal names the mode or the work style of the new thread and the permission limit.
- B48. A refusal under B42, B43, B45, B46 or B140 stores no rejected command id. A later try checks the limit again.
- B49. `show_projects`, `show_project`, `show_models`, `show_threads`, `show_thread` and `wait_on_thread` do not check the permission limit. They reach threads of another project and threads with wider modes.
- B139. The server checks the permission limit of `begin_thread` before the command and again at commit. The second check uses the modes that the thread of the tool caller has at commit. `04-orchestration-core.md` B107 to B110 own this rule. This is a rule of Raktar Code, not baseline behaviour. For a new thread, the baseline checks this limit one time, before the command.
- B140. When the second check of B139 fails, the call fails with the label of B42 or B43 and creates nothing.

### Slice 2: Order of the checks and life of a call

- B141. The server checks a request to the tool endpoint in this order, and the first check that fails gives the reply. The `Origin` header of B10 comes first. The address of B134 and the proxy header of B136 come next. Then comes the credential of B13 and B14. A notification of version `2026-07-28` with a method that this version does not define gets its HTTP 202 at this place. No later check holds for it, also when it has no request metadata. The server reads the body to know this. So a wrong content type or `Accept` header does not matter for such a notification. A body that is no JSON is no notification, and the later checks hold for it. For each other request the method of B2 comes next. For a POST, the content type comes before the `Accept` header. Then come two checks of the headers. One is for a protocol version that the endpoint does not speak, and the other is for an unknown or ended protocol session. After them comes the JSON text of the body. The other rows of the table Protocol rejections in Data need this text, so they come after it. The input schema of the tool under E13 comes last. The place of B134 and B136 is a rule of Raktar Code. The order of the version and the protocol session among each other is a build choice. The rest is baseline behaviour.
- B142. After the checks of B141, a tool makes the checks of the table Order of the checks of a tool in Data. It makes them from the left to the right, and the first check that fails gives the label. A repeat makes the checks up to the one that names a repeat. The checks after that one hold for a new call only. This is baseline behaviour. The second checks of B46 and B139 come at commit.
- B143. The server checks the credential and the thread of the tool caller one time, at the start of a call. So a call that passed these checks goes on when the credential ends or when the run of the tool caller ends. It also goes on when a person deletes the thread of the tool caller. A wait goes on until B109, B110, B113 or B114 ends it. This is baseline behaviour. A person can also delete the target thread during the call. In this case `write_to_thread` fails with `absent-thread` and changes nothing. This label is a rule of Raktar Code, because the baseline gives a general failure there. In the same case `halt_thread` succeeds with the status `none` and changes nothing, as `04-orchestration-core.md` B123 says for the command. This is baseline behaviour. The connection of the request can also close during a call. Once the server has made the checks of B142, the tools `begin_thread` and `halt_thread` go on to their end. Before that the call ends and changes nothing. The tool `write_to_thread` changes nothing when the server has not committed the message yet. A committed change stays. No reply arrives, so the tool caller sends the call again with the same repeat id. A read has no repeat id and changes nothing, so the tool caller sends it again too. An orderly stop of the server closes the connection too. This is baseline behaviour.

### Slice 2: Text of the items and more fields

- B144. The JSON object of a reply holds only the fields of Data in this slice. The baseline has more fields, and they wait.
- B145. The field `text` of an item in `show_thread` has the form of the table Text of an item in Data. A part that an item does not have drops out with its line. The cut of B79 holds for the whole text. This is baseline behaviour. The names and the order of the fields in a JSON text are a build choice.
- B146. An activity item kind and an item status have one fixed word each in the replies. The words are a build choice. The description of `show_thread` names them, and they stay the same in later versions.

### Slice 2: Stops in a run entry

- B147. A run entry of `show_thread` also has `stopped_by` and `stop_reason` when the run record holds them. So another agent can see who stopped a run and why. The baseline gives the reason as the text of an item in the `activity` view. The place in the run entry is a build choice.

### Slice 2: Input texts and counts

- B148. The server trims white space at both ends of the id of a thread, a project, a run and an item before it uses them. It does the same with `provider` and `model`. Data says it for each other input that the server trims. This is baseline behaviour.
- B149. The field `newest_run` names the presented run of `13-thread-operations-and-status.md` B2. The field `items_total` counts the timeline items that the app can show, also the ones of a cancelled run. The field `run_total` counts each run of the thread, also a queued and a cancelled one. This is baseline behaviour.

### Tool project results

- B50. `show_projects` lists active projects in pages. The list leaves out deleted projects. The order is oldest `created_at` first, then `project_id` ascending. `cursor` is an offset into this list, and `next_cursor` follows B69.
- B51. `show_projects` returns entry fields of the Project record under `03-durable-state.md` and `07-projects-workspaces.md`. The fields are `project_id`, `title`, `workspace_root`, `created_at` and `updated_at`. A listed project is never deleted, so the entry holds no deletion time.
- B52. `show_project` returns the Project entry of one project. An unknown or deleted project fails with label `invalid-call` and changes nothing.

### Tool model results

- B53. `show_models` lists every configured provider of the environment in server order. Each provider entry names its `provider`, `driver` and optional `name`. A provider that is disabled, needs a sign-in or has an error shows too, with its reasons under B60. The server order is a build choice.
- B54. Each provider entry lists models in the order of the model list of `06-provider-onboarding.md`. A model entry has `id`. It has `label` only when the model name differs from the id, ignoring letter case.
- B55. Without `search`, a provider entry lists its first 8 models. The model of the thread of the tool caller stays in the list for its configured provider even when it lies past the first 8. It then comes on top of the 8, at its own place in the order, so the entry lists 9 models.
- B56. With `search`, the server splits the text at white space into terms. It compares in Unicode NFD form and ignores letter case. For each provider entry it first takes out the terms that name the provider. A term names the provider when it is a whole word of its id, its driver or its display name. A word ends at white space and at each sign that is no letter, no digit and no mark. The whole id counts as one word too. A term that is only a part of these texts names the provider too. This does not hold when the id or the label of one of its models holds the term. A model matches when its id or its label holds each other term. One provider entry lists up to 8 matches. When each term names the provider, the entry lists the models of B55. This is baseline behaviour.
- B57. `not_shown` is present when a provider entry leaves out models. Its value is the count of models left out. With `search` it counts only the models that match. A model that B55 adds on top is not left out. A provider entry with no match has an empty `models` list and no `not_shown`.
- B58. `show_models` names the configured provider and the model of the thread of the tool caller. `begin_thread` uses both when the call names neither.
- B59. A provider entry names no permission modes in this slice. `05-provider-engine.md` B195 and B196 say which modes a provider supports and how a thread with another mode runs.
- B60. A provider entry has `constraints`. Each entry is one reason in safe text why the provider cannot start a thread now. The reasons come from the provider record of `06-provider-onboarding.md`. The provider is disabled, its executable is not found, the record has the status error, or the provider needs a sign-in. A disabled provider has only the first reason. The list is empty when no reason applies.
- B61. `show_models` returns the permission limit of the tool caller as `permission_mode` and `work_style`.

### Tool thread list results

- B62. `show_threads` uses the project of the thread of the tool caller by default. `project_id` names another project. `every_project` true uses all projects and returns `project_id` null. When `every_project` is true the server ignores `project_id`.
- B63. A `project_id` that names an unknown or deleted project fails with label `invalid-call` and changes nothing.
- B64. `statuses` filters by thread status. An empty list means no status filter. A thread status is `idle` or a run status value of `13-thread-operations-and-status.md` B5.
- B65. `title_has` filters by a substring of the thread title. The match ignores letter case and uses Unicode NFC form for both texts.
- B66. The list holds active threads and retired threads. `retired` true keeps only the retired threads, and `retired` false keeps only the active threads. The list leaves out deleted threads. It shows threads of another project when B62 allows it. It shows threads with wider modes than the caller.
- B67. The order is newest `updated_at` first. A tie orders the higher `thread_id` first.
- B68. `total` is the count of threads after filters and before the page. `cursor` is an offset into that filtered list. Pages shift when threads change between calls. The server adds rows until the reply would pass 30,000 UTF-8 bytes of JSON. It always returns the first row of a non-empty page.
- B69. `next_cursor` is null when no thread remains after the page. It is the cursor of the next page otherwise. The next page starts at the first row left out.
- B70. A list entry has the fields of Data under Thread list entry. `needs_answer` is true when a request of `12-requests-and-approvals.md` is pending on the thread.

### Tool thread read results

- B71. `show_thread` reads an active or retired thread by id. An unknown or deleted thread fails with label `absent-thread` and changes nothing.
- B72. The `messages` view returns only user messages and assistant messages. The `activity` view returns every visible timeline item. The default view is `messages`.
- B73. The returned `items` are in ascending `position` order. A position counts the visible timeline items of the thread.
- B74. A call with no position bound returns the newest page. The server returns up to `limit` items. `older_at` is present when older items exist and equals the position of the first returned item. A later call with `before` equal to `older_at` reads the older page.
- B75. `after` equal to -1 reads from the oldest item. `last_at` is the position of the last returned item. `more` is true while newer items remain. A later call with `after` equal to `last_at` reads the newer page.
- B76. A `before` equal to a number reads items with a lower position. An `after` equal to a number reads items with a higher position. Both bounds give a window. The page then holds the newest items inside that window.
- B77. `more` is true when items newer than the returned page exist. `older_at` is present when items older than the returned page exist. A page can have no item, for example with a `before` of 0. Then `last_at` is null and `older_at` is absent. On such a page the flag `more` is true in one case only. The call has a `before`, and the view holds an item at this position or after it.
- B78. `item_id` selects one visible item, and no position bound leaves this item out. An unknown or hidden `item_id` gives an empty `items` list and no failure. `text_from` starts the text slice of that item. The default offset is 0. Without `item_id` the server ignores `text_from`. With `item_id`, `older_at` is absent. The flag `more` is false, except when the call also holds `before` and the item stands at this position or after it.
- B79. The server cuts the text of one item to `char_limit` UTF-16 code units. A cut does not split a surrogate pair. The page may hold one extra code unit to keep a pair together. B145 gives the text of each kind of item. For a command item, `shell_text` and `terminal_out` are the two parts of this one cut text. They have no cut of their own.
- B80. `is_cut` is true when the item text continues after the page. Then `next_text_from` is the first code unit after the page. A later call with the same `item_id` and `text_from` equal to `next_text_from` reads the rest.
- B81. `note` is present only when an item of the page has `is_cut` true. It is one fixed text for each page. It says how to read the rest with the fields `item_id`, `text_from` and `char_limit`, and it names no item.
- B82. The server gives the read reply a JSON budget of 30,000 bytes. The item budget is 30,000 minus the rest of the reply, with a floor of 15,000 bytes. The server reads items from the reading end until the next item would exceed the item budget. It always returns at least one item for a non-empty page. It cuts that one item to fit. It makes the text of this item shorter. When the item is still too large with one code unit of text, the server also cuts the title. The item with this title and one code unit of text then takes at most half of the item budget. The rest is for the text.
- B83. The `runs` list holds runs of the thread in descending ordinal order. The first newest page returns one run by default. Other pages return no run unless `run_cap` is explicit. An explicit `run_cap` returns that many runs on any page. Each run entry has `run_id`, `ordinal`, `status`, `provider`, `model`, `requested_at`, `started_at` and `completed_at`.
- B84. A read returns only visible timeline items. It never returns a queued user message before its run starts. Items of a rolled back run wait with the rollback of `19-git-and-checkpoints.md`. It never returns internal records such as events, attempts, provider turns or credentials.
- B85. A read of a thread of this environment never returns data of another environment. It returns no credential secret and no secret value.

### Tool thread commands

- B86. `begin_thread` creates one top-level thread in the project of the tool caller by default. It creates no parent link and no fork link.
- B87. `begin_thread` with no configured provider and no model uses both from the thread of the tool caller. A named configured provider and model count together or not at all. The model must equal an id in the model list of the chosen configured provider, with exact letter case. This check holds for a named model only. The server does not check the model of the thread of the tool caller. When the provider no longer offers this model, the run fails under `05-provider-engine.md`.
- B88. `begin_thread` with no project id uses the project of the thread of the tool caller. It may name another existing project. The new thread runs in the workspace folder of that project.
- B89. `begin_thread` requires a title. The title gives the first nonblank line as the new thread title.
- B90. `begin_thread` with a nonblank first message commits the thread, message and first run together under `04-orchestration-core.md`. A first message with no nonblank text counts as no first message. Without a first message the thread is idle and has no run.
- B91. A new thread from `begin_thread` has the mark that an agent made it under `04-orchestration-core.md`. A first message carries the mark that an agent sent it and the id of the sending thread.
- B92. `begin_thread` returns `thread_id`, `link`, `project_id`, `provider`, `model`, `run_id` and `status`. `run_id` is null without a first message. `status` is null without a run. With a run, `status` is the run status at the reply time.
- B93. `begin_thread`, `write_to_thread` and `halt_thread` take an optional repeat id. The server trims it at both ends with white space. It must be nonblank after trim and at most 256 UTF-16 code units. `04-orchestration-core.md` owns its key, conflicts and stored results. Every repeat passes the caller and permission checks of `04-orchestration-core.md`. A repeat of `begin_thread` with its repeat id names the same thread and run. A changed project fails with label `repeat-conflict` and creates nothing. Other changed fields return the first result. A repeat can add a first message to a thread created with none. The server then commits that message and starts one run. The reply names the new run. Each later repeat finds this message, adds nothing and names the same run. A retired thread returns to the active list first. When the thread has another message or run by then, the new message goes in like one with the delivery `automatic`. When a person deleted the thread by then, the repeat fails with `absent-thread` and adds nothing. This last label is a rule of Raktar Code. The baseline gives a general failure there.
- B94. A repeat of `begin_thread` reports the status of its run at the time of the repeat. It is not the status stored from the first call.
- B95. `write_to_thread` sends to a thread as the Send message command from a tool caller of `04-orchestration-core.md`. It may target the own thread. The server trims white space at both ends of `text`. A call with no nonblank text or text over 120,000 UTF-16 code units fails validation and changes nothing.
- B96. `write_to_thread` returns `thread_id`, `link`, `message_id`, `run_id`, `delivery` and `status`. `delivery` is `started`, `queued` or `steered`. `status` is the run status at the time of the reply.
- B97. A valid `write_to_thread` to a retired thread returns it to the active list before the run starts. A pending approval request does not block the send by itself.
- B98. `write_to_thread` with a `steer` choice needs a running provider turn on the target thread. With no running provider turn, or on a run that Stop reached, it fails with label `cannot-steer` and changes nothing. The message tells the caller to use `automatic` or `queue`.
- B99. A repeat of `write_to_thread` returns the first `message_id`, `run_id` and `delivery`. A changed target thread fails with label `repeat-conflict` and changes nothing. The server ignores other changed fields. The `status` field is the run status at the time of the repeat.
- B100. `halt_thread` stops a thread as the Stop thread command from a tool caller of `04-orchestration-core.md`. It has one form only, the stop of the thread.
- B101. `halt_thread` returns `thread_id`, `run_id` and `status`. The `status` is `requested` when the call reports a stop request for a run. The `status` is `none` when the thread has no run in flight. The `run_id` is null when the status is `none`.
- B102. A `halt_thread` call on a running provider turn reports `requested` with the interrupted run. The run ends interrupted when the provider turn ends. A call before the provider turn starts ends the run and its attempt interrupted at once and reports `requested`.
- B103. `halt_thread` marks that an agent made the stop and includes the reason when the caller gives it. It may stop the own thread. The run record of `03-durable-state.md` keeps both, and `11-conversation-timeline.md` B64 says how a person sees them.
- B104. A repeat of `halt_thread` returns the first result. A changed target thread fails with label `repeat-conflict` and changes nothing. The server ignores other changed fields.
- B105. The path that carries the three command messages from the tool endpoint to the orchestration core is a build choice of Raktar Code.

### Wait for a thread

- B106. `wait_on_thread` takes a thread id, an optional run id and an optional `wait_limit_ms`. The default `wait_limit_ms` is 30,000. The shortest is 1. The longest is 45,000. A number outside this range fails with label `invalid-call` and changes nothing. A value that is no number fails under E13. A number with a fraction is a good value.
- B107. Without a run id, `wait_on_thread` picks the newest run of the thread. It skips a queued run that Stop holds. It also skips a run that someone cancelled before its start while an earlier run was at work. With no run left, it returns at once with `run_id` null, `status` `idle` and `timed_out` false. When someone cancels the picked run in this way during the wait, the wait moves to the newest run that remains. The reply names that run.
- B108. A named run id that does not exist on the thread fails with label `absent-run` and changes nothing.
- B109. A wait ends when the chosen run reaches `completed`, `failed`, `interrupted` or `cancelled`. It returns immediately when the run already has one of those statuses.
- B110. At the time limit, the server reads the run once more. When the run has ended by then, the reply has `timed_out` false and that status. Otherwise the reply has `timed_out` true and the run status at that time. The wait does not stop the run and does not change the thread.
- B111. A pending question or approval request does not end a wait for a tool caller. The wait continues until the run ends or the time is over. The baseline also tells an outside client which questions are pending. That client type waits for a later part of this area. The tool caller sees the pending request in `needs_answer` of `show_threads` and in `requests_pending` of `show_thread`. A person answers it.
- B112. The reply of `wait_on_thread` has `thread_id`, `run_id`, `status` and `timed_out`. `status` is `idle` or a run status value of `13-thread-operations-and-status.md`.
- B113. The wait has no effect on the target thread. When the connection of the request closes, the server stops waiting and sends no reply. The target run continues. A stop of the tool caller ends the wait only when it closes this connection.
- B114. When the target thread reaches the deleted state during a wait, the wait fails with label `absent-thread`. It changes nothing.

### Result and failure forms

- B115. A successful tool call returns a Model Context Protocol call result with `isError` false. The field `structuredContent` holds the reply object. The field `content` holds one text block with the same object as JSON text.
- B116. A tool failure returns a call result with `isError` true and no `structuredContent`. Its one text block holds JSON text with `code` and `message`. `code` is one of the failure labels of this spec. `message` is safe text.
- B117. A protocol failure returns a JSON-RPC error object with `code`, `message` and optional `data`. It is not a call result with `isError` true.
- B118. Malformed JSON gets the protocol parse code. A schema violation gets JSON-RPC code -32602. A schema violation is an unknown argument or a missing required field. It is also a wrong field type, a bad enum value, a non-positive count or a text over its declared limit. No tool runs and nothing changes. An unknown method gets JSON-RPC code -32601. Version `2026-07-28` also gives it HTTP 404.
- B119. A call to a tool name that is not in the tool list returns a protocol failure with JSON-RPC code -32602. The message says that the tool was not found.
- B120. The failure labels of this spec are `invalid-call`, `caller-inactive`, `permission-above-limit`, `work-style-above-limit`, `absent-thread`, `absent-run`, `provider-not-usable`, `model-not-offered`, `cannot-steer`, `repeat-conflict` and `endpoint-fault`.
- B121. The message of a protocol failure that names an unknown argument lists the accepted arguments. A validation message names the condition that failed.
- B122. The message of `invalid-call` names the field and the rule that it breaks. For an unknown project it says that the project was not found. The message of `model-not-offered` names the configured provider and up to 8 model ids that it offers. The message of `provider-not-usable` names the configured provider and the reason.
- B123. The message of a mode refusal, of `cannot-steer` and of `repeat-conflict` also names the next step that the tool caller can take. The words of each message are a build choice. The next step is a rule of Raktar Code, not baseline behaviour. In the baseline, some of these messages name no next step.
- B124. `endpoint-fault` also covers an unexpected fault inside the server, and it has the form of every other tool failure. In the baseline, such a fault gives a fixed text with no label. The label is a rule of Raktar Code, not baseline behaviour. The message holds safe text only. It holds no internal path, no stack, no provider output and no credential.

### Limits of the endpoint

- B125. At most two calls of `show_threads` or `show_thread` run at the same time in the whole server. A further call waits its turn.
- B126. One thread list reply stops adding rows at 30,000 UTF-8 bytes of JSON as B68 states. One thread read reply uses the JSON budget of B82. These are limits of one call.
- B127. One `wait_on_thread` call waits at most 45,000 milliseconds as B106 states. This is a limit of one call.

### Logs of a call

- B128. The server writes a warning when it refuses a request under B13, B14, B134 or B136. The warning holds the reason category only. It holds no header value, no token and no secret.
- B129. The server records a trace span for each tool call with the tool name and the protocol method `tools/call`. It records no tool arguments and no tool result in the span. It writes no access log line for a successful call. Area 05 owns the activity item of a call.
- B130. A failed stop command writes a warning with the thread id and the internal cause. The caller gets only the safe failure text.
- B131. No log line of the tool endpoint carries the secret value of a session tool credential, a tool argument, tool text or a secret value. Area 05 owns the removal of the exact credential value from the error output of an agent.

## States and transitions

Protocol sessions under version `2025-06-18`:

- Active. The server holds the session in memory.
- Ended. The session is gone.

Transitions:

- New to Active on a successful `initialize` call.
- Active to Ended on DELETE and on server restart.
- When the server holds 10,000 sessions and a new one starts, it drops the session with the oldest last use. It never drops a session with a request in work, so the count can pass 10,000 for a time.
- Active stays Active with no idle time limit while the server runs.

Version `2026-07-28` has no protocol session state.

Session tool credential states: `live`, `expired` and `revoked`.

Transitions:

- A new credential starts `live` when the provider engine issues it.
- `live` stays `live` when a passing tool request or a provider turn of its thread renews it.
- `live` moves to `expired` after 24 hours with no passing tool request and no provider turn of its thread.
- `expired` stays `expired` on every tool request and provider turn. This is a rule of Raktar Code, not baseline behaviour.
- `live` or `expired` moves to `revoked` when the provider engine revokes it under `05-provider-engine.md`.
- `revoked` has no way back to `live` or `expired`.
- A server restart removes every record.

## Data

### Failed credential reply

Fields of the JSON body of the HTTP 401 reply. They are visible.

- `error`: text, required. The value `invalid-tool-credential`.
- `message`: text, required. The fixed text `A valid session tool credential is required.`

### Session tool credential record

Fields are internal and not visible to a client.

- Credential id: text, required. Random unique id made at issue.
- Secret digest: text, required. SHA-256 digest of the secret value.
- Environment id: text, required. The environment of the endpoint.
- Thread id: text, required. The thread of the tool caller.
- Configured provider id: text, required. The configured provider bound to the credential.
- State: text, required. `live`, `expired` or `revoked`.
- Last live mark: two timestamps, required. Wall time and monotonic time of the latest renewing use.
- Plain secret: secret text, held in memory only. It is not stored in the record. It appears only in the injection entry of `05-provider-engine.md` or in the environment of the tool helper process.

### Protocol rejections

| Case | HTTP status | JSON-RPC code |
|:---|:---|:---|
| `Accept` header does not list both `application/json` and `text/event-stream` | 406 | -32600 |
| `Content-Type` is missing or is not `application/json` | 415 | -32600 |
| Malformed JSON body with valid media headers and no session error | 200 | -32700 |
| Stateful POST without `Mcp-Session-Id` and not `initialize` | 400 | -32600 |
| DELETE without `Mcp-Session-Id` | 400 | None, empty body |
| Unknown or ended `Mcp-Session-Id` | 404 | -32600 |
| `MCP-Protocol-Version` is a version that the endpoint does not speak | 400 | -32022 |
| A header does not match the body or the request metadata | 400 | -32020 |
| Required request metadata is missing on a method that the version defines | 400 | -32602 |
| Request with an unknown method on `2025-06-18` | 200 | -32601 |
| Unknown method on `2026-07-28` | 404 | -32601 |
| `GET` or another unsupported method, with empty body and `Allow: POST, DELETE` | 405 | None |

A notification with an unknown method gets HTTP 202 with an empty body, as B11 says. B141 says which checks come before this reply in each version.

### Tool display table

Each tool has one display label and the same tool endpoint icon for its timeline item. The icon is the tool endpoint mark.

| Tool | Purpose | Access level | Display label | readOnlyHint | destructiveHint | idempotentHint | openWorldHint |
|:---|:---|:---|:---|:---|:---|:---|:---|
| `show_projects` | List projects | `read` | List projects | true | false | false | true |
| `show_project` | Read one project | `read` | Read project | true | false | false | true |
| `show_models` | List providers and models | `read` | List providers and models | true | false | true | true |
| `show_threads` | List threads | `read` | List threads | true | false | true | true |
| `show_thread` | Read one thread timeline | `read` | Read thread | false | false | true | true |
| `begin_thread` | Create a thread | `change` | Create thread | false | true | false | true |
| `write_to_thread` | Send to a thread | `change` | Send to thread | false | true | false | true |
| `wait_on_thread` | Wait for a thread run | `read` | Wait for thread | true | false | true | true |
| `halt_thread` | Stop a thread | `change` | Stop thread | false | true | false | true |

### Order of the checks of a tool

| Tool | Checks in their order |
|:---|:---|
| `show_projects` | The thread of the tool caller (`absent-thread`) |
| `show_project` | The thread of the tool caller (`absent-thread`). The project (`invalid-call`) |
| `show_models` | None |
| `show_threads` | The named project (`invalid-call`) |
| `show_thread` | The target thread (`absent-thread`) |
| `wait_on_thread` | The target thread (`absent-thread`). The time limit (`invalid-call`). The run id (`absent-run`) |
| `begin_thread` | The thread of the tool caller (`absent-thread`). Its in-flight run (`caller-inactive`). The permission mode (`permission-above-limit`). The work style (`work-style-above-limit`). Another project in a repeat (`repeat-conflict`). The project (`invalid-call`). The named model (`model-not-offered`). The provider (`provider-not-usable`). A mode that the provider does not support (`invalid-call`) |
| `write_to_thread` | The thread of the tool caller (`absent-thread`). Its in-flight run (`caller-inactive`). The target thread (`absent-thread`). Its permission mode (`permission-above-limit`). Its work style (`work-style-above-limit`). Another target in a repeat (`repeat-conflict`). The steer (`cannot-steer`) |
| `halt_thread` | The thread of the tool caller (`absent-thread`). Its in-flight run (`caller-inactive`). The target thread (`absent-thread`). Its permission mode (`permission-above-limit`). Its work style (`work-style-above-limit`). Another target in a repeat (`repeat-conflict`) |

### Tool input fields

All fields are visible. A field that breaks its declared rule fails as a protocol validation failure under E13. A limit in characters uses the Length limit of `00-overview.md`. When the field is absent, the default applies.

`show_projects`:

- `cursor`: integer, optional, default 0. Minimum 0.
- `limit`: integer, optional, default 20. Minimum 1. Maximum 100. A value over 100 clamps to 100.

`show_project`:

- `project_id`: text, required. Nonblank after trim.

`show_models`:

- `search`: text, optional. Trimmed at both ends with white space. Nonblank after trim. At most 200 UTF-16 code units.

`show_threads`:

- `project_id`: text, optional. Default is the project of the thread of the tool caller. Nonblank after trim.
- `every_project`: boolean, optional, default false.
- `retired`: boolean, optional. Without it, the list holds both kinds.
- `statuses`: list of text, optional. At most 10 entries. Each entry is a thread status.
- `title_has`: text, optional. Trimmed at both ends with white space. Nonblank after trim. At most 256 UTF-16 code units.
- `cursor`: integer, optional, default 0. Minimum 0.
- `limit`: integer, optional, default 10. Minimum 1. Maximum 100. A value over 100 clamps to 100.

`show_thread`:

- `thread_id`: text, required. Nonblank after trim.
- `view`: text, optional, default `messages`. Values `messages` and `activity`.
- `item_id`: text, optional. Nonblank after trim.
- `text_from`: integer, optional, default 0. Minimum 0.
- `after`: integer, optional. Minimum -1.
- `before`: integer, optional. Minimum 0.
- `limit`: integer, optional, default 10. Minimum 1. Maximum 100. A value over 100 clamps to 100.
- `run_cap`: integer, optional. Minimum 1. Maximum 50. A value over 50 clamps to 50. Its default is 1 on the first newest page. It is 0 when `item_id` or `after` is present. It is also 0 when the page is not the first newest page. A `before` at or above the total visible items counts as the first newest page.
- `char_limit`: integer, optional, default 500. Minimum 1. Maximum 20,000. A value over 20,000 clamps to 20,000.

`begin_thread`:

- `project_id`: text, optional. Default is the project of the thread of the tool caller. Nonblank after trim.
- `title`: text, required. Trimmed at both ends with white space. Nonblank after trim. At most 512 characters, counted as UTF-16 code units, as in the baseline. The count is after the trim.
- `permission_mode`: text, optional. One permission mode of area 04. Default is the mode of the thread of the tool caller.
- `work_style`: text, optional. One work style of area 04. Default is the work style of the thread of the tool caller.
- `provider`: text, optional. Nonblank after trim. It counts together with `model` or not at all.
- `model`: text, optional. Nonblank after trim. It counts together with `provider` or not at all. Exact letter case counts.
- `message`: text, optional. At most 120,000 UTF-16 code units. No nonblank text counts as no first message. The server keeps this text as given and trims nothing.
- `repeat_id`: text, optional. Trimmed at both ends with white space. Nonblank after trim. At most 256 UTF-16 code units.

`write_to_thread`:

- `thread_id`: text, required. Nonblank after trim.
- `text`: text, required. Trimmed at both ends with white space. Nonblank after trim. At most 120,000 UTF-16 code units.
- `delivery`: text, optional, default `automatic`. Values `automatic`, `queue` and `steer`.
- `repeat_id`: text, optional. Trimmed at both ends with white space. Nonblank after trim. At most 256 UTF-16 code units.

`wait_on_thread`:

- `thread_id`: text, required. Nonblank after trim.
- `run_id`: text, optional. Nonblank after trim.
- `wait_limit_ms`: number, optional, default 30,000. It must be at least 1 and at most 45,000. A number outside this range fails with `invalid-call`.

`halt_thread`:

- `thread_id`: text, required. Nonblank after trim.
- `reason`: text, optional. At most 2,000 UTF-16 code units. The server keeps it as given.
- `repeat_id`: text, optional. Trimmed at both ends with white space. Nonblank after trim. At most 256 UTF-16 code units.

### Tool reply records

All fields are visible unless stated.

Project entry. Fields of the Project record in `03-durable-state.md` and `07-projects-workspaces.md`.

- `project_id`: text, required.
- `title`: text, required.
- `workspace_root`: text, required.
- `created_at`: timestamp, required.
- `updated_at`: timestamp, required.

Project page, reply of `show_projects`.

- `projects`: list of Project entries, required.
- `next_cursor`: integer or null, required. Null when no project remains.

Model catalogue, reply of `show_models`.

- `permission_mode`: text, required. The permission mode of the permission limit of the tool caller.
- `work_style`: text, required. The work style of the permission limit of the tool caller.
- `own_provider`: text, required. The configured provider of the thread of the tool caller.
- `own_model`: text, required. The model of the thread of the tool caller.
- `providers`: list of provider entries, required. Each entry has `provider`, `driver`, optional `name`, `models` and `constraints`. It also has optional `not_shown`.
- `models`: each model entry has `id` and optional `label`.
- `constraints`: list of text, required.

Thread list entry.

- `thread_id`: text, required.
- `project_id`: text, required.
- `title`: text, required.
- `link`: text, required. A link that opens the thread under the thread route of `08-desktop-shell-and-frame.md`. `11-conversation-timeline.md` B70 gives its form.
- `maker`: text, required. `user`, `agent` or `system`.
- `status`: text, required. `idle` or a run status of `13-thread-operations-and-status.md`.
- `newest_run`: text or null, required.
- `provider`: text, required.
- `model`: text, required.
- `permission_mode`: text, required.
- `work_style`: text, required.
- `retired`: boolean, required. True for a retired thread.
- `retired_at`: timestamp or null, required. The retirement time of a retired thread.
- `needs_answer`: boolean, required.
- `items_total`: integer, required. Minimum 0.
- `created_at`: timestamp, required.
- `updated_at`: timestamp, required.

Thread list page, reply of `show_threads`.

- `project_id`: text or null, required. Null when `every_project` is true.
- `caller`: text or null, required. The thread of the tool caller.
- `threads`: list of thread list entries, required.
- `next_cursor`: integer or null, required.
- `total`: integer, required. Minimum 0.

Thread detail, field `thread` of the reply of `show_thread`.

- `thread_id`, `project_id`, `title`, `link`, `maker`, `status`, `newest_run`, `in_flight_run`, `provider`, `model`, `permission_mode`, `work_style`, `retired`, `retired_at`, `created_at` and `updated_at` as for a thread list entry.
- `in_flight_run`: text or null, required. The in-flight run of the thread.
- `requests_pending`: integer, required. Minimum 0. Count of pending requests of `12-requests-and-approvals.md`.
- `run_total`: integer, required. Minimum 0.
- `items_total`: integer, required. Minimum 0.

Run entry.

- `run_id`: text, required.
- `ordinal`: integer, required. Minimum 1.
- `status`: text, required. A run status of `13-thread-operations-and-status.md`.
- `provider`: text, required.
- `model`: text, required.
- `requested_at`: timestamp, required.
- `started_at`: timestamp or null, required.
- `completed_at`: timestamp or null, required.
- `stopped_by`: text, optional. `person` or `agent`.
- `stop_reason`: text, optional. The reason that an agent gave with its stop.

Timeline item entry.

- `position`: integer, required. Minimum 0.
- `item_id`: text, required.
- `type`: text, required. An activity item kind of `11-conversation-timeline.md`.
- `status`: text, required. An activity item status of `11-conversation-timeline.md`.
- `run_id`: text or null, required.
- `message_id`: text or null, required.
- `title`: text or null, required. The title of the activity item. Null when the item has none, as for a message or a thought.
- `maker`: text or null, required. `user`, `agent` or `system` for a message. Null for an item that is not a message.
- `sending_thread_id`: text, optional. The thread that sent a tool caller message.
- `change_kind`: text, optional. The change kind of a file change item.
- `text`: text or null, required. The text form of the item, cut to the page.
- `shell_text`: text, optional. The part of the cut text that belongs to the command of a command item.
- `terminal_out`: text, optional. The part of the cut text that belongs to the output of a command item.
- `is_cut`: boolean, required.
- `next_text_from`: integer, optional. Minimum 0. Present only when `is_cut` is true.
- `updated_at`: timestamp, required.

Thread read page, reply of `show_thread`.

- `thread`: Thread detail, required.
- `runs`: list of Run entries, required.
- `items`: list of Timeline item entries, required.
- `last_at`: integer or null, required. Position of the last item, or null for no item.
- `more`: boolean, required.
- `older_at`: integer, optional. Present only when older items exist.
- `note`: text, optional. Present only when an item of the page has a cut text.

Thread created reply, reply of `begin_thread`.

- `thread_id`: text, required.
- `link`: text, required.
- `project_id`: text, required.
- `provider`: text, required.
- `model`: text, required.
- `run_id`: text or null, required.
- `status`: text or null, required. Null without a run. Otherwise a run status of `13-thread-operations-and-status.md`.

Message sent reply, reply of `write_to_thread`.

- `thread_id`: text, required.
- `link`: text, required.
- `message_id`: text, required.
- `run_id`: text, required.
- `delivery`: text, required. `started`, `queued` or `steered`.
- `status`: text, required. A run status of `13-thread-operations-and-status.md`.

Thread stopped reply, reply of `halt_thread`.

- `thread_id`: text, required.
- `run_id`: text or null, required.
- `status`: text, required. `requested` or `none`.

Wait reply, reply of `wait_on_thread`.

- `thread_id`: text, required.
- `run_id`: text or null, required.
- `status`: text, required. `idle` or a run status of `13-thread-operations-and-status.md`.
- `timed_out`: boolean, required.

Tool failure payload.

- `code`: text, required. One of the failure labels of B120.
- `message`: text, required. Safe text.

### Text of an item

| Item | Text |
|:---|:---|
| Message, reasoning | Its text |
| Plan as a text | Its Markdown text |
| Plan as a list of steps | Its explanation, then one line for each step with the state in square brackets and the step |
| File change | Its path. Then the count of added and removed lines, such as `+2 -1`. Then its diff or its new text. Each part stands on its own line |
| Command | `$ ` and the command, then its output on a new line |
| Search, web search | JSON text with the pattern or the patterns and the results |
| Other tool call | JSON text with the tool name, the input and the output |
| Approval request | The text of its card, then the reason on a new line |
| Notice | Its words, then its detail on a new line |
| Error | Its safe message |

### Performance limits

- History reads: at most 2 calls of `show_threads` or `show_thread` run at the same time in the whole server. This is a limit of the server.
- Thread reply size: a list stops adding rows at 30,000 UTF-8 bytes of JSON, and it always returns the first row. The items of one read reply get 30,000 bytes minus the rest of the reply, and at least 15,000 bytes. So one reply can be larger than 30,000 bytes.
- Wait time: default 30,000 milliseconds, shortest 1 millisecond and longest 45,000 milliseconds for one `wait_on_thread` call. This is a limit of one call.

## Messages and protocols

This area uses the Model Context Protocol over HTTP. Docs: https://modelcontextprotocol.io/specification

Model Context Protocol exchanges:

- Tool list request. Tool caller to tool endpoint. Method `tools/list`. Reply: the nine tool entries of this spec.
- Tool call request. Tool caller to tool endpoint. Method `tools/call` with the tool name and an arguments object. Reply: a successful call result, a tool failure, or a protocol failure.
- Protocol session start. Tool caller to tool endpoint. Method `initialize` on version `2025-06-18`. Reply: session id header, negotiated version and server capabilities.
- Protocol session end. Tool caller to tool endpoint. HTTP DELETE with the session id header. Reply: HTTP 204 with an empty body.
- Stateless request. Tool caller to tool endpoint on version `2026-07-28`. Content: version, method and name headers and request metadata. Reply: the protocol reply or a protocol failure.
- Discovery request. Tool caller to tool endpoint. Method `server/discover`. Reply: supported versions and server details.
- Tool endpoint call from the agent. The agent sends a tool call directly over HTTP or through the tool helper process of `05-provider-engine.md`. The entry and credential arrive through the injection of `05-provider-engine.md`. In the helper case the helper carries the endpoint address and credential in its process environment.

Internal exchanges:

- Create thread from a tool caller: tool endpoint to orchestration core. Content: the fields of `begin_thread` and the thread of the tool caller and configured provider. Reply: the thread created reply or a failure. Follow `04-orchestration-core.md`.
- Send message from a tool caller: tool endpoint to orchestration core. Content: the fields of `write_to_thread` and the thread of the tool caller and configured provider. Reply: the message sent reply or a failure. Follow `04-orchestration-core.md`.
- Stop thread from a tool caller: tool endpoint to orchestration core. Content: the fields of `halt_thread` and the thread of the tool caller and configured provider. Reply: the thread stopped reply or a failure. Follow `04-orchestration-core.md`.
- Thread read: tool endpoint to the projections of `03-durable-state.md` and the services of `04-orchestration-core.md`, `07-projects-workspaces.md` and `13-thread-operations-and-status.md`. Content: the filter or target of the tool. Reply: the records of the reply.
- Credential issue and revoke: provider engine to the credential records of this area. Follow `05-provider-engine.md`.
- The transport of each internal exchange between two parts of Raktar Code is a build choice of Raktar Code. Its content and reply follow this spec.

## Errors and edge cases

- E1. A call that passes B134 and B136 has no `Authorization` header, a non-Bearer scheme or an empty Bearer value. It gets the HTTP 401 reply of B13. No tool runs.
- E2. A call has an unknown, wrong, expired or revoked secret. It gets the HTTP 401 reply of B14 with `WWW-Authenticate: Bearer error="invalid_token"`. No tool runs.
- E3. A call that passes B134 and B136 carries the token of a local desktop session or a remote session. As a Bearer credential it gets the HTTP 401 reply of B14. With another scheme it gets the reply of B13. No tool runs.
- E4. A wire protocol call of area 02 carries a session tool credential. Area 02 refuses it as a bad access session token. No wire call runs.
- E5. A request carries an `Origin` header. It gets HTTP 403 with an empty body before the credential check.
- E6. A request matches a case of the Protocol rejections table. It gets the HTTP status and JSON-RPC code of that row. No tool runs.
- E7. A request from another machine reaches the endpoint in Network mode. It gets the HTTP 401 reply of B14, with or without a session tool credential. No tool runs. The server issues no credential to another machine in this slice.
- E8. A call uses a protocol session id that falls in the unknown or ended session row of the Protocol rejections table. The client starts a new session with `initialize`.
- E9. A caller ends a protocol session with DELETE. The credential stays live under B8.
- E10. A credential has no renewing use for 24 hours. Its next request gets the HTTP 401 reply of B14. It stays expired. The next turn of its thread gets a new credential under `05-provider-engine.md`.
- E11. The provider engine revokes a credential or the server restarts. Its next request gets the HTTP 401 reply of B14.
- E12. A call names a tool outside the nine tools, or a tool hidden from this caller. It gets a protocol failure with code -32602 and a message that the tool was not found.
- E13. Input violates its declared schema. This covers an unknown argument, a missing required field, a wrong type, a bad enum and a non-positive count. It also covers a required text that is blank after trim and text over a declared limit. It gets a protocol failure with code -32602. No tool runs.
- E14. A repeat id is blank after trim or over 256 UTF-16 code units. It fails schema validation under E13 and changes nothing. A repeat id with half of a surrogate pair fails in the same way.
- E15. `begin_thread` names an unknown or deleted project. It fails with `invalid-call` and creates nothing.
- E16. `begin_thread` names only a configured provider or only a model. It fails as a protocol validation failure under E13 and creates nothing.
- E17. `begin_thread` names a model outside the model list of the chosen configured provider or in another letter case. It fails with `model-not-offered` and creates nothing.
- E18. `begin_thread` names an unknown or disabled configured provider. It fails with `provider-not-usable` and creates nothing.
- E19. `begin_thread` names a configured provider that is not ready for another reason. It creates the thread and run. The run fails under `04-orchestration-core.md` and `05-provider-engine.md`.
- E20. `begin_thread` first message has no nonblank text. It counts as no first message and returns an idle thread with `run_id` null.
- E21. A repeat of `begin_thread` names another project. It fails with `repeat-conflict` and creates nothing. A repeat with other changed fields ignores them.
- E22. A repeat of `begin_thread` adds a first message to a thread created with none. It starts one run and names it in the reply. B93 says what happens with a retired thread, with a deleted one and with a thread that has another message by then.
- E23. `write_to_thread` text is blank after trim or over 120,000 UTF-16 code units. It fails validation under E13 and changes nothing.
- E24. `write_to_thread` names an unknown or deleted thread. It fails with `absent-thread` and changes nothing.
- E25. `write_to_thread` with `steer` finds no running provider turn or a run that Stop reached. It fails with `cannot-steer` and changes nothing.
- E26. A repeat of `write_to_thread` names another target thread. It fails with `repeat-conflict` and changes nothing. The server ignores other changed fields.
- E27. `halt_thread` names an unknown or deleted thread. It fails with `absent-thread` and changes nothing.
- E28. `halt_thread` finds no run in flight. It succeeds with `status` `none` and `run_id` null. No run status changes.
- E29. A repeat of `halt_thread` names another target thread. It fails with `repeat-conflict` and changes nothing.
- E30. A call of a tool with the level `change` has no in-flight run on the configured provider of its credential. It fails with `caller-inactive` and changes nothing.
- E31. A call of a tool with the level `change` names a target thread with wider permission mode or work style. It fails with the label of B45 and changes nothing.
- E32. A person raises the target modes between the check and commit of B46. The call fails with the label of B45 at commit and changes nothing. The server stores no rejection, so a later try checks again.
- E33. A tool of B38 finds the thread of the tool caller missing or deleted. It fails with `absent-thread` and changes nothing.
- E34. `wait_on_thread` gets a number below 1 or above 45,000 as `wait_limit_ms`. It fails with `invalid-call` and changes nothing.
- E35. `wait_on_thread` names a run id not on the thread. It fails with `absent-run` and changes nothing.
- E36. `wait_on_thread` finds no run. It returns at once with `run_id` null, `status` `idle` and `timed_out` false.
- E37. The wait reaches its time limit. The reply has `timed_out` false and the end status when the run ended. Otherwise it has `timed_out` true and the run status at that time. The run continues.
- E38. The target thread reaches the deleted state during a wait. The wait fails with `absent-thread` and changes nothing.
- E39. The connection of the request closes during a wait. The server stops waiting and sends no reply. The target run continues.
- E40. `show_project` names an unknown or deleted project. It fails with `invalid-call`.
- E41. `show_threads` names an unknown or deleted project. It fails with `invalid-call`.
- E42. `show_threads` returns a page limited by its byte budget. The `next_cursor` points to the first thread left out. A later call continues from there.
- E43. `show_thread` names an unknown or deleted thread. It fails with `absent-thread`.
- E44. `show_thread` names an `item_id` that is unknown or hidden. It returns an empty `items` list and no failure.
- E45. `show_thread` reads an item with more text than `char_limit`. It returns the cut text, `is_cut` true, `next_text_from` and the `note`.
- E46. `show_thread` text offset points past the end of the item text. It returns an empty text string and no failure.
- E47. A `show_thread` or `show_threads` reply exceeds its byte budget. The server cuts the page as B68, B69 or B82 states. A later call continues from the cursor or `older_at`.
- E48. `show_models` search matches no model of a provider. That provider has an empty `models` list and no `not_shown`.
- E49. More than two calls of `show_threads` or `show_thread` arrive at once. Two run and the rest wait their turn.
- E50. A caller requests a tool that is closed to a thread caller or waits for a later part. It gets the protocol failure of E12.
- E51. An agent calls the endpoint at a network address of the server machine and not at the address of its entry. The connection does not come from a loopback address. The agent gets the HTTP 401 reply of B14. It works again with the address of its entry.
- E52. A proxy on the server machine stands between an agent and the endpoint, and it adds a `Forwarded` or an `X-Forwarded-For` header. The agent gets the HTTP 401 reply of B14. It works again when its calls to loopback addresses do not go through the proxy.
- E53. A person makes the modes of the thread of the tool caller narrower between the two checks of B139. The call fails at commit with the label of B42 or B43 and creates nothing. The server stores no rejection, so a later try checks again.

## Acceptance criteria

- A1. (B1, B2, B3, B4, B5, B10, B11, E5, E8) Check path, POST, DELETE, 405 Allow, versions, stateful start, fallback, Origin and notification.
- A2. (B6, B7, B8, B9, E6, E7, E9) Check stateless headers, discovery, session life, DELETE, restart, eviction and Network mode.
- A3. (B12, B13, B14, B15, B16, B17, B18, E1, E2, E3) Check bearer rules, 401 status, headers, body, no secret echo and cross tokens.
- A4. (B19, B20, B21, B22, B23, B24, B25, B26, E4, E10) Check record, digest, secret hiding, binding, idle 24 hours, clock rule and expiry.
- A5. (B27, B28, B29, B30, E11) Check revoke cases, one credential per thread, restart discard and rejection after end.
- A6. (B31, B32, B33, B34, B35, B36, B37, B38, B39, E12) Check tool list, hints, levels, read without run, change needs run and missing caller. Check that the description of each tool names the points of B32 that hold for this tool.
- A7. (B40, B41, B42, B43, B44, B45, B47, B48, B49, E30) Check limit order, defaults, refusals, messages, no approval request and read without limit. Name the mode Routine actions for a new thread of the local agent. Check the label `invalid-call`. Check that no new thread exists.
- A8. (B46, E31, E32) Check limit before command and at commit, target raise, refusal and no stored rejection.
- A9. (B50, B51, B52, B70, E40) Check project page, record fields, deleted exclusion, unknown project and entry fields.
- A10. (B53, B54, B55, B56, B57, B58, B59, B60, B61, E48) Check providers, labels, short list, pinned model, search, omitted count, own pair, constraints and limit.
- A11. (B62, B63, B64, B65, B66, B67, B68, B69, E41, E42) Check list range, project rules, filters, retired rows, order, totals, cursors and byte budget.
- A12. (B71, B72, B73, B74, B75, B76, B77, B78, E43, E44) Check read access, views, order, paging bounds, flags, item selection and unknown thread.
- A13. (B79, B80, B81, B82, E45, E46, E47) Check text cuts, surrogate pairs, rest reading, note, byte budget and offset past end.
- A14. (B83, B84, B85, B115) Check recent runs, hidden items, no internal data, no other environment and success form.
- A15. (B86, B87, B88, B89, B90, B91, B92, E15, E16, E17) Check project, provider, model, title, first message, mark and reply fields. Send a title of 512 characters and of 513 characters. Check that the schema refuses the longer one.
- A16. (B93, B94, E18, E19, E20, E21, E22) Check repeat conflict, repeat status, provider unavailable, not ready, blank first message and added message.
- A17. (B95, B96, B97, B98, B99, E23, E24, E25, E26) Check send text, reply, retired target, pending request, steer and repeat.
- A18. (B100, B101, B102, B103, B104, B105, E27, E28, E29, E33) Check stop form, states, marks, repeat and missing caller.
- A19. (B106, B107, B108, B109, B110, E34, E35, E36) Check timeout range, run choice, idle reply, terminal ends, timeout and missing run.
- A20. (B111, B112, B113, B114, E37, E38, E39) Check pending request, reply fields, timeout state, connection loss and deleted thread.
- A21. (B116, B117, B118, B119, B120, B121, B122, B123, B124, E13) Check failure forms, schema errors, unknown tool, labels, messages and unexpected endpoint fault.
- A22. (B125, B126, B127, E14, E49, E50) Check history concurrency, reply bytes, wait limits, repeat id, queued history calls and closed tools.
- A23. (B128, B129, B130, B131) Check credential warning, trace span, stop failure warning and no secret in logs. Send a call of `write_to_thread` with a rare word in its `text`. Read this thread with `show_thread`. Check that no log line of the tool endpoint holds this word.
- A24. (B132, B133, B134, B135, B136, B137, B138, E7, E51, E52) In Network mode, call the endpoint from a loopback address. Also call it from a network address of the server machine and from another machine. Use a good credential and no credential each time. Send a `Forwarded` and an `X-Forwarded-For` header from a loopback address with a good credential. Check the reply, the log warning and that no tool runs. Check that a refused request does not start the idle time of the credential again. Send a request through a plain port forward on the server machine and check that the endpoint accepts it. Run an agent in both modes and check that its tools work.
- A25. (B139, B140, E53) Make the modes of the thread of the tool caller narrower between the two checks of `begin_thread`. Check the labels `permission-above-limit` and `work-style-above-limit`, also for an inherited mode. Check that no thread exists after the refusal and that a later try works with the new limit.
- A26. (B10, B11, B14, B134, B141, E13) Send a request with an `Origin` header and a wrong credential. Check HTTP 403. Send a GET with a wrong credential. Check HTTP 401. Send a GET with a good credential. Check HTTP 405. Send a POST with a wrong content type and no `Accept` header. Check HTTP 415. Send a broken JSON text with an ended protocol session. Check HTTP 404. Send a broken JSON text with no protocol session. Check HTTP 200 and the code -32700. Send the notification `notifications/roots/list_changed` under version `2026-07-28` with no request metadata. Check HTTP 202. Send a notification with an unknown method under version `2025-06-18`. Check HTTP 202. Send a call with a bad input schema and a wrong credential. Check HTTP 401. Delete the thread of the tool caller. Send a call with a bad input schema and the credential of this thread. Check the failure of E13.
- A27. (B37, B38, B42, B43, B142) Use a new thread of a tool caller for each step. Name a permission mode and a work style that are both wider than the limit. Check `permission-above-limit`. Name an unknown target thread and call `write_to_thread` from a thread with no in-flight run. Check `caller-inactive`. Call `wait_on_thread` with an unknown thread and a time limit of 0. Check `absent-thread`. Create a thread with a repeat id and a named model. Take this model out of the list of its provider and repeat the call. Check that the call returns the first result. Delete the thread of the tool caller and call `begin_thread`. Check `absent-thread`.
- A28. (B143) Start a wait and let the credential of the tool caller end. Check that the wait still gives its reply. Start a wait and delete the thread of the tool caller. Check that the wait goes on until the run ends or the time is over. Check that the next request with this credential gets HTTP 401. Hold a `write_to_thread` call between its first checks and its commit, and delete its target thread. Check `absent-thread`. Do the same with `halt_thread`. Check the status `none`.
- A29. (B53, B55, B56, B57) Use a provider with 20 models and a tool caller whose model is the fifteenth. Call `show_models` with no search. Check 9 models with this one at the end, and 11 in `not_shown`. Search with the name of the provider only. Check the same 9 models. Search with the name of the provider and a part of one label. Check that only the models with this part show. Search with a term that no model holds. Check an empty list and no `not_shown`. Turn the provider off. Check that its entry still shows with one reason.
- A30. (B78, B79, B81, B82, B144, B145, B146) Read a command item with the default limit. Use a command of 300 characters and an output of 1,000. Check that `text` holds 500 characters. Check that `shell_text` and `terminal_out` together hold no other text. Read this item with its `item_id`. Check that `more` is false and that `older_at` is absent. Read it again with its `item_id` and with `before` at its own position. Check that `more` is true and that `older_at` is absent. Read a page with two cut items. Check one `note` that names no item. Read an item of each kind. Check its text against the table. Check the fixed words of the item kind and status. Check that the description of `show_thread` names them. Check that the reply holds only the fields of Data.
- A31. (B87, B93, E16, E22) Call `begin_thread` with a provider and no model. Check a protocol failure with -32602. Take the model of the tool caller out of the list of its provider and call `begin_thread` with no provider and no model. Check that the thread exists. Create a thread with no first message and retire it. Repeat the call with the same repeat id and a first message. Check that the thread is active and has one run. Repeat the call one more time. Check that the thread still has one message and one run. Do the same with a deleted thread. Check `absent-thread`.
- A32. (B106, E13, E34) Call `wait_on_thread` with the time limit 0 and then with 45,001. Check `invalid-call` for both. Send a text as the time limit. Check a protocol failure with -32602. Send 1.5. Check that the call works.
- A33. (B83, B103, B147) Let an agent stop a run of another thread with a reason. Read this thread with `show_thread` from a third thread. Check that the run entry names an agent and holds the reason. Let a person stop a run. Check that its entry names a person and has no reason.
- A34. (B44, B57, B77, B78, B143, B148, B149) Search for a word that 10 models of one provider match, while other models do not match. Check that `not_shown` is 2. Take a thread with several items. Read it with a `before` of 0. Check that the page is empty, that `last_at` is null and that `more` is true. Read this thread with a `text_from` of 5 and no `item_id`. Check that each text starts at its first character. Send this read again with a space at both ends of `thread_id`. Check the same reply. Close the connection during `begin_thread`. Send the call again with the same repeat id. Check that only one new thread exists. Queue a message in a thread with a finished run and a held queue. Check that `newest_run` names the finished run. Give the thread of the tool caller the mode Routine actions, which its provider does not support. Call `write_to_thread` with the id of this thread. Check that the call works.

## Open questions

None. Each rule of this part follows the baseline or carries a mark as a rule of Raktar Code.
