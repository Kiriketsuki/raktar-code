# 06 Provider onboarding

## Purpose

Provider onboarding detects one local ACP agent, checks readiness and lists its models. A person and a client see each result. Slice 1 runs one local agent over the Agent Client Protocol.

## Scope and out of scope

In scope for Slice 1:

- Detection of one local ACP agent from its configured executable.
- The ready check: launch, handshake, test session and result states.
- The model list from the agent and the default model choice.
- What the person sees: provider record state, message, version and sign-in status, and the model list in the model chooser.
- When the ready check runs again and how long a result remains reusable.

Waiting after Slice 1 in this area:

- Install flows, sign-in methods, registry agents, managed homes and usage probes wait for a later part of this area. Usage accounting belongs to `24-usage-accounting.md`.

Outside this area:

- The running provider, worker, conversation, turns and streamed activity belong to `05-provider-engine.md`.
- The settings screen onboarding entry belongs to `15-settings-and-preferences.md`.
- The welcome gate ready step belongs to `07-projects-workspaces.md`.
- Wire rules belong to `02-wire-protocol.md`, startup to `01-environment-runtime.md` and durable state to `03-durable-state.md`.
- Composer model choice belongs to `10-thread-creation-and-composer.md`.
- Sign-in request cards belong to `12-requests-and-approvals.md`.

## Actors

- Person. Desktop app user who configures the local agent and reads its status and model list.
- Desktop app. Client that shows the provider record and model list.
- Client. Program that reads provider records and asks for a fresh check.
- Server. Environment process that finds the executable, runs the ready check and builds the provider record.
- Local ACP agent. Local provider executable that speaks the Agent Client Protocol over standard input and output.
- Outside system. Operating system filesystem and PATH for executable search and launch.

## Terms

Use the terms in `00-overview.md`. This spec adds Local ACP agent, Provider record and Ready check there. It also uses these terms.

- Test session. Short session a ready check opens to read the agent identity, sign-in methods and models.
- Default model entry. The one model entry the server adds when the agent lists no model.
- Check request. Client request for a fresh ready check and model list.
- Check cache. Saved result of a successful ready check for later reuse.

## Behaviour

### Detection

- B1. A client reads one provider record for the configured local ACP agent.
- B2. The configured local ACP agent has an enabled flag, executable, arguments and environment settings.
- B3. The server trims white space at both ends of the executable value, with the character set of B42 in `15-settings-and-preferences.md`. An empty value means the agent is not configured.
- B4. The server expands the exact home marker in the executable to the user home folder. The marker is `~` alone, or `~` followed by `/` or `\`. Both separators count on every operating system. The server leaves a form with a user name unchanged.
- B5. The server resolves an executable name on the server PATH with the configured provider environment. It checks a value with `/` as a path on every platform. A value with `\` is a path on Windows only. The server checks a relative path against its own process folder. It makes the found path absolute before the start. The server skips a PATH entry that it cannot read. The server skips a file that cannot run and continues the search. On Linux and macOS, an empty PATH entry means the current folder of the server. On Windows, the server skips an empty PATH entry. When the whole PATH is empty, the server searches no folder.
- B6. The server marks the agent as found when the executable resolves to a runnable file.
- B7. When the executable is empty, the provider record has status warning, found false and a message that asks for a local executable.
- B8. When the executable does not resolve, the provider record has status error and found false. Its message says the executable is not available on the PATH.
- B9. When the provider is disabled, the record has status disabled, found false and a message that says it is disabled. No ready check runs. When the person turns the provider off during a check, the server ends this check and drops its result. This is baseline behaviour.

### Ready check

- B10. After detection finds the executable, the server starts a ready check.
- B11. The ready check starts the agent with its arguments over standard input and output. It starts no shell and passes no tool server.
- B12. The ready check speaks the Agent Client Protocol. It sends `initialize` and opens a new session to read agent identity, sign-in methods and models.
- B13. The test session declares no file read, file write or terminal capability.
- B14. The ready check starts no sign-in flow and completes no sign-in step.
- B15. When the test session opens with zero or one model, the ready check waits up to five seconds for a model update. B45 says which update ends this wait.
- B16. The ready check gives the agent 60 seconds to complete the handshake and test session. A timeout is a failed check. `05-provider-engine.md` B215 says what a stop of the server does to a running check.
- B17. When the agent advertises session deletion, the ready check deletes the test session within five seconds.
- B18. A successful ready check sets status ready, found true and checked at. It records the handshake agent version and keeps the last known version otherwise.
- B19. A successful ready check reports sign-in status unknown. The test session does not prove sign-in.
- B20. A ready check that fails for a sign-in requirement sets status warning, found true and sign-in status unauthenticated. The message names an advertised sign-in method when one exists.
- B21. Any other failed check sets status warning, found true and sign-in status unknown. Its message says the agent could not create a test session.
- B22. A failed detection sets status error, found false and a message that gives the cause.

### Model list

- B23. The model list comes from the agent test session. The session reports a model choice and current value, or a model list and current model.
- B24. Each model entry has a model id, a model name and a default flag. The server sets the default flag on the current agent model.
- B25. The server keeps the agent model order. It drops duplicate ids, ids with outer spaces and ids longer than 128 characters. The first entry of a duplicate id stays. The server also drops an empty id. An outer space is a character of the set of B42 in `15-settings-and-preferences.md`. The limit counts UTF-16 code units.
- B26. The server trims each model name and caps it at 160 characters. A blank name uses the model id. The trim uses the same character set and comes before the cut. The limit counts UTF-16 code units. When the cut falls inside a character of two code units, the server drops the whole character. That is a rule of Raktar Code, not baseline behaviour. The baseline keeps the first half.
- B27. The list holds at most 256 models. When the current model sits past that limit, the server puts it in place of the last entry. Only the current model has this exception.
- B28. When the agent lists no model or the check gets no model data, the record holds one default model entry. Its id is `default` and its default flag is on.
- B29. When the agent names no matching current model, the server keeps an earlier default flag on a model with the same id. It looks only at the models that the list holds after B27. A current model id that B25 drops counts as no match. When the earlier default model is past the limit, no model has the flag. A client then takes the first entry under B39.
- B30. The server accepts a model list with more than one model. A later failed ready check keeps that accepted list when detection still finds the executable and the failure needs no sign-in.

### Refresh and display

- B31. The server runs a ready check after server start, after a change to configured provider settings and on a periodic interval.
- B32. The periodic interval defaults to five minutes.
- B33. The server reuses a successful check result until the check cache expires. The cache lasts 15 minutes for more than one model. It lasts 30 seconds and doubles to five minutes for zero or one model.
- B34. A check request runs the ready check again and bypasses the check cache and model list. `15-settings-and-preferences.md` B211 gives the control for it. The server runs one check of a provider at one time. A check request can come with no provider id while the check of another such request runs. It then starts no second one, waits for this check and gets its result. Each other check request waits for the running check and then starts a new one. This is baseline behaviour.
- B35. A periodic detection failure keeps a ready record and repeats the check after 30 seconds. A second failure publishes the error.
- B36. After a server restart, the record shows the last finished result until a new check finishes.
- B37. A record change reaches clients in a provider record update.
- B38. The welcome gate and the providers page show the name of the agent, the record state, message, version and sign-in status. The name is the display name of the local agent settings. Without one, the app shows a default name. The words of this name and the look of these parts are build choices. The baseline also shows the list of the models on the providers page, and this part waits.
- B39. Clients use the model list in the provider record for model choice. A client picks the model with the default flag first and the first model otherwise.

### Slice 1 clarification: Limits of the inputs

- B40. The table of input limits in Data gives the bounds of this area that no other rule states. A length counts UTF-16 code units.
- B41. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B42. An input with no maximum length or with the entry None has no bound of its own, as in the baseline. The server takes every length that `02-wire-protocol.md` B5 allows for an HTTP body.
- B43. Where the table says cut, the server keeps the first part and drops the rest. How a cut treats a character of two code units at its edge is a build choice.

### Slice 1 clarification: Test session of the ready check

- B44. The test session uses the start folder of the server. This is the folder from which the server starts, as the startup report of `07-projects-workspaces.md` names it. The server starts the agent process of the ready check in this folder and gives its absolute path as the folder of the new session. A ready check never uses the folder of a project. `01-environment-runtime.md` B48 gives the start folder of a server that the desktop app starts.
- B45. The wait of B15 ends early only when a config option update brings a model option with more than one model. An update with zero or one model does not end it, also when it changes the model list. No other message of the agent ends it. `05-provider-engine.md` B163 says which option is the model option. B15 and this rule count the models as the agent sent them, before B25 drops an entry.
- B46. A config option update replaces all config options of the test session. After the wait, or at once when there is no wait, the server takes the model option from the last update. With no update, it takes the model option from the reply to `session/new`. An update that comes before this reply counts too, with any session id, as B48 says. When there is no model option, the separate model list of B23 in this reply applies. With no such list, B28 applies.
- B47. The wait counts in the 60 seconds of B16. When these seconds end during the wait, the check fails under E5. The time to delete the session under B17 does not count in them.
- B48. The ready check compares no session id. A config option update with any session id counts for B45 and B46, before and after the reply to `session/new`. This is baseline behaviour. The conversation of a thread is different. It counts only an update with its own session id, as `05-provider-engine.md` B182 states.

### Slice 1 clarification: Scope of a check request

- B49. A check request needs the scopes `state-read` and `state-operate`. The server checks `state-read` first and then `state-operate`. The baseline needs only `state-read`. The need for `state-operate` is a rule of Raktar Code, not baseline behaviour. The reason for it is that a ready check starts an agent process. `18-environments-and-access.md` B140 tells the person that a holder of the read only preset can start no agent.
- B50. The server also starts ready checks on its own, as B31 says. These are the check after the server start, the periodic check and the check after a change to configured provider settings. They need no scope, because no client asks for them. The save of a local agent setting needs its own scope. This scope is `providers-configure`, as in the baseline. `18-environments-and-access.md` B145 gives the text that the app shows beside this scope.
- B51. A session with `state-read` and without `state-operate` still gets the provider record with its last result. It also gets each later update of the record. This includes the result of a check that the server started on its own or that another client asked for.

### Slice 1 clarification: Permission modes in the provider record

- B52. The provider record of the local agent lists its permission modes in each status, also before the first check. The list holds the modes of `05-provider-engine.md` B196, in the order of `04-orchestration-core.md` B44. This is baseline behaviour for a provider that has a list.

## States and transitions

Provider record states:

- Checking. No check has finished. Status warning, found false and sign-in status unknown.
- Disabled. The configured provider is off. Status disabled and found false.
- Not configured. The executable value is empty. Status warning and found false.
- Not found. The executable does not resolve. Status error and found false.
- Error. Detection fails. Status error and found false.
- Ready. Detection finds the executable and the check succeeds. Status ready, found true and sign-in status unknown.
- Needs attention. Detection finds the executable and the check fails without a sign-in requirement. Status warning, found true and sign-in status unknown.
- Sign-in needed. Detection finds the executable and the check reports a sign-in requirement. Status warning, found true and sign-in status unauthenticated.

Allowed transitions:

- New to Checking when the server creates a record with no saved result.
- Checking to any result state when the first check finishes.
- Any state other than Disabled to any result state when a later ready check finishes.
- Enabled to Disabled when the person disables the provider.
- Disabled to Checking when the person enables the provider.
- Ready to Error after two failed periodic detection checks.
- On server start a saved record keeps its state until the first check finishes.

## Data

All fields below are visible to clients. A sensitive value of an environment variable is the one exception, as `15-settings-and-preferences.md` B190 says. The check cache lives in server memory only. A restart starts with an empty check cache.

### Local agent settings

- Enabled. Boolean, required, default true.
- Display name. String, optional, default none. The server trims it at both ends, and `05-provider-engine.md` gives its bound. When the field of the form is empty, the app sends no name and the stored name goes away.
- Executable. String, optional, default empty. The server trims white space at both ends with the character set of B42 in `15-settings-and-preferences.md`.
- Arguments. List of strings, optional, default empty. Each item passes as one argument without a shell.
- Environment variables. List, optional, default empty. Each entry has a name, a value, a sensitive flag and an optional redacted flag, as in `05-provider-engine.md`. They apply to executable search and the agent.

### Provider record

The server sends each provider record with the id of its configured provider. The id stands beside the record in the field `provider_id`. A client sends it with Create thread and with a check request. In Slice 1 the local agent has one fixed id, as a build choice.

- Status. One of ready, warning, error or disabled. Required.
- Found. Boolean. True when detection finds the executable. Required.
- Version. String or null. Required. Agent version from the check.
- Sign-in status. One of unknown, unauthenticated or authenticated. Required. Slice 1 uses only unknown or unauthenticated.
- Message. String, optional. Safe text about the current state.
- Checked at. Timestamp. Required. Time of the last check. Before the first check ends, it is the time at which the server made the record. A disabled agent and one with no executable have such a time too.
- Models. List of model entries. Required. Always holds at least one entry.
- Permission modes. List of permission modes, optional. The modes that this provider supports, as `05-provider-engine.md` B195 says.

### Model entry

- Id. String. Required. Agent model id or default.
- Name. String. Required. Name shown to the person.
- Default flag. Boolean, optional. It marks the current model, the default entry, or a model with an earlier default flag for the same id.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Local agent settings: executable | Stored settings | No maximum length. Trimmed at both ends. | No refusal. |
| Local agent settings: arguments | Stored settings | No maximum length or count. | No refusal. |
| Local agent settings: environment variable names | Stored settings | Trimmed at both ends, then nonblank and at most 128 code units. The first character is a letter or an underscore. Others are letters, digits or underscores. | Fails validation with `invalid-request` under `02-wire-protocol.md` E6. At the next start a stored bad value follows E11. |
| Local agent settings: environment variable values | Stored settings | No maximum length. | No refusal. |
| Local agent settings: number of environment variables | Stored settings | None | No refusal. |
| Check request: configured provider id | Client | Bound in `04-orchestration-core.md` input limits, row Create thread: configured provider. | Fails validation with `invalid-request` under `02-wire-protocol.md` E6. |
| Agent check exchange: agent version | Agent | Trimmed at both ends, then at most 128 code units. The server ignores a blank value. | The server cuts it to 128 code units. |
| Provider record saved on disk: number of models | Stored state | None | A readable saved record returns as saved. An unreadable record starts Checking under E8. The server does not check the bounds of B25 to B27 on load. |
| Provider record saved on disk: text fields and model entries | Stored state | No maximum length. Nonblank after the trim. | Blank or missing data makes the record unreadable under E8. |

## Messages and protocols

- Agent check exchange. The server speaks the Agent Client Protocol with the local ACP agent over standard input and output. It sends `initialize`, `session/new` and, when the agent advertises deletion, `session/delete`. ACP names the fields. Docs: https://agentclientprotocol.com/.
- Provider record read. Client to server, with the scope `state-read`. Reply: the provider record list.
- Provider record update. Server to subscribed clients. Content: all provider records of the environment. It follows a check or settings change that alters a record. The update arrives on the environment profile stream of `02-wire-protocol.md`.
- Check request. Client to server, with the scopes `state-read` and `state-operate` under B49. Content: optional configured provider id. It asks for a fresh check and model list. Reply: updated provider records.
- Local agent settings update. Client to server, with the scope `providers-configure`. Content: enabled flag, optional display name, executable, arguments and environment variables. Each variable carries its name, its sensitive flag, and its value or the redacted flag. Reply: saved settings with no sensitive value, and a new ready check. `15-settings-and-preferences.md` B192 to B196 state what a save does with a sensitive value.

This area names provider record, check request and settings fields. The check request and the local agent settings update are commands under `02-wire-protocol.md` B9. Transport, scope and error tags belong to `02-wire-protocol.md`.

## Errors and edge cases

- E1. The executable is empty. The record shows status warning, found false and a message that asks for a local executable. The model list holds the default model entry.
- E2. The executable does not resolve, is not executable or is a Windows batch file. The record shows status error and found false. The message names the PATH problem or asks for the underlying executable.
- E3. The agent exits, sends invalid data or refuses the test session. The record shows status warning, found true and sign-in status unknown. The message says the test session failed.
- E4. The agent reports a sign-in requirement. The record shows status warning, found true and sign-in status unauthenticated. The message names an advertised method when one exists. The earlier models stay beside the default entry until a ready check replaces them.
- E5. The test session does not finish within 60 seconds. The record shows status warning, found true and a message about the timeout and next retry.
- E6. The agent lists more than 256 models. The list holds 256 entries. When the current model sits past the limit, the server puts it in place of the last entry.
- E7. When the agent names no matching current model, the server keeps an earlier default flag on a model with the same id. A client uses the first entry when no model has the default flag. An earlier default model past the limit of B27 is not in the list, so it loses its flag.
- E8. A saved provider record is missing or unreadable at server start. The record starts in Checking and a new check runs.
- E9. A periodic detection check fails for a ready agent. The server keeps the record and repeats the check after 30 seconds. A second failure shows the error.
- E10. The environment has no network access. The ready check needs no network and gives the same result.
- E11. A stored local agent setting is outside its bound at the next start. The server rejects the whole settings file, uses default settings and keeps the file. It logs a warning. `15-settings-and-preferences.md` B160 names these settings.
- E12. A check request comes from a session that lacks a scope of B49. The server answers HTTP 403 `scope-denied` under `02-wire-protocol.md` E5. When the session lacks `state-read`, `details.required_scope` holds `state-read`, also when it lacks both scopes. When the session lacks only `state-operate`, `details.required_scope` holds `state-operate`. The server starts no ready check and changes no provider record. The reply holds no provider record.

## Acceptance criteria

- A1. (B1, B2, B3, B7, E1) Empty executable. Check fields, warning, found false, message and default entry.
- A2. (B4, B5, B6, B8, E2) Test `~`, `~/x`, `~\x` and `~user/x` home forms. Test `/` and `\` path forms, a relative path and an absolute path before start. Test a PATH entry that the server cannot read and a file that cannot run. Check expansion, lookup, found, errors and skip rules.
- A3. (B9) Disable the provider. Check disabled status, found false, message and no check.
- A4. (B10, B11, B12, B13, B14) Run a ready check. Check launch, stdio ACP, no tool server, capability or sign-in.
- A5. (B15, B16, B17, E5) Test slow model update, timeout and session deletion. Check waits, limit and warning.
- A6. (B18, B19, B22, E3) Test good and broken handshakes. Check status, found, version, sign-in status and message.
- A7. (B20, B21, E4) Fail the test session for sign-in and another error. Check status, found, sign-in status, message, method and list.
- A8. (B23, B24, B25, B26) Test flat and grouped model lists. Use ids with a tab, a no-break space or U+FEFF at an end. Use an empty id and a duplicate id with another name. Use an id of 128 and of 129 code units. Use a name of 160 and of 161 code units. Use a name whose cut falls inside a character of two code units. Check ids, order, names and default flag.
- A9. (B27, E6) Advertise more than 256 models with a current model past the limit. Check cap and current model.
- A10. (B28, B29, B39, E7) Test no model, no current model and a normal list. Test no matching current model with the earlier default model inside the list and past the limit. Check default entry, flag and client choice.
- A11. (B30, B33, B34) Test kept list, cache expiry and check request. Check list, cache lifetimes and fresh check.
- A12. (B31, B32, B35, E9) Test start, settings change, interval and periodic failure. Check timing, default, retry and error.
- A13. (B36, B37, B38, E8, E10) Test restart, missing saved record, record change and display. Check saved display, Checking, update and fields.
- A14. (B5) Run the PATH search with an empty entry and an empty whole PATH on each platform. Check the current folder on Linux and macOS, the skip on Windows and no folder search.
- A15. (B40, B41, B43, E11) For each row with a size, a length, a count or a character set, send two values. Send one at the bound and one a step outside it. Check that the first one passes and that the second has the result of its row. Check that nothing else changes, including after a restart for stored settings.
- A16. (B42) Send a long value that `02-wire-protocol.md` B5 allows. Check that the server takes it.
- A17. (B44) Start the server in a folder with no project, and add a project in another folder. Run a ready check with an agent that records its process folder and the folder of its new session. Check that both are the start folder of the server.
- A18. (B15, B45, B46, B47) Use a new ready check for each case. The agent opens the test session with one model when a case gives no other number. This model is in the model option, and there is no separate model list. Send an update with two models after one second. Check that the wait ends at once and that the record holds the two models. Send an update with two models before the reply to `session/new`. Check that the ready check does not wait and that its record has both models. Send an update with one other model after one second. Check that the wait lasts five seconds and that the record holds the other model. Send an update with one model after one second and one with three models after two seconds. Check that the wait ends at the second update and that the record holds the three models. Send an update with two entries of the same id. Check that the wait ends at once and that the record holds one model. Send an update with no model option. Check that the wait lasts five seconds and that the record holds the default model entry. Send an update of another kind only. Check that the wait lasts five seconds. Open the session with two models. Check that the ready check does not wait. Open the session after 57 seconds. Check that the check fails under E5 when the 60 seconds are over.
- A19. (E8) Make the saved provider record unreadable and start the server again. Check that the record starts in Checking. Check that the server does not reject the settings file of `15-settings-and-preferences.md`.
- A20. (B45, B46, B48) Use a new ready check for each case. The agent opens the test session with one model. Send an update with two models and another session id before the reply to `session/new`. Check that the ready check does not wait and that the record holds the two models. Send the same update one second after the reply. Check that the wait ends at once and that the record holds the two models.
- A21. (B31, B49, B50, B51, E12) Open a session with only the scope `state-read` and subscribe to the environment profile stream. Check that the snapshot holds the provider record with its last result. Send a check request in this session. Check HTTP 403 `scope-denied` with `state-operate` in `details.required_scope`. Send a check request in a session with `state-operate` and without `state-read`. Check HTTP 403 `scope-denied` with `state-read` in `details.required_scope`. Check that the reply holds no provider record. Send a check request in a session with neither scope. Check the same refusal with `state-read`. Check that the server started no agent process for these three calls and that the provider record stays the same. Send a check request in a session with `state-read` and `state-operate` and without `providers-configure`. Check that one ready check runs. Check that the first session gets the update of the provider record. Save a local agent setting in a session with `providers-configure` and without `state-operate`. Check that a ready check runs. Let the check cache expire and the periodic interval pass with only the first session open. Check that a ready check runs. Start the server again with no client. Check that a ready check runs.
- A22. (B9) Turn the agent off while its check runs. Wait until the check would have ended. Check that the record has the status disabled. Check that its time of the last check does not change again. Read the provider record in a client. Check that the id of the provider stands beside it.
- A23. (B52) Read the provider record of the local agent before its first check ends. Read it after a good check and after a failed one. Turn the agent off and read it again. Check that each record lists Ask first, Accept edits and Unrestricted, in this order.
- A24. (B34) Send three check requests with no provider id at one time. Check that the server starts one agent process for the check. Check that each request gets the result of this check. Send a check request with the id of the local agent during a check. Check that a second agent process starts, and only after the first one ended.

## Open questions

- Q1. How long may the test session take before the ready check fails? Owner lane: build. Blocking requirements: B16 and E5. Current default: 60 seconds. Status: answered.
- Q2. What maximum size should the model list have? Owner lane: build. Blocking requirements: B27 and E6. Current default: 256 models. Status: answered.
- Q3. How long should the check cache keep a successful result? Owner lane: build. Blocking requirement: B33. Current default: 15 minutes, or 30 seconds doubling to five minutes for zero or one model. Status: answered.
- Q4. What periodic interval should run the ready check? Owner lane: build. Blocking requirement: B32. Current default: five minutes. Status: answered.
