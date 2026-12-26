# Session tool endpoint

`raktar_tools` handles requests to `/mcp`. The server owns the HTTP listener, clocks, identifiers and command writer.
Use one `Endpoint` and one [credential store](../raktar_tool_keys/README.md) per server.
Give each a single owner. Close the store on every exit path. Start with a new endpoint after a restart.

## Accept a request

Call `Endpoint.new()` once. It registers nine tools with the MCP package.
Pass the following values to `Endpoint.handle`.

- Pass the credential store and a `Request` with the HTTP method, path, headers and body.
  Preserve duplicate headers and empty values.
- Set `peer_is_loopback` from the connection address. Ignore proxy headers when you determine this value.
- Pass the environment ID and the current `ClockReading`.
- Supply a fresh, unpredictable `fresh_session_id` for initialization. Use visible ASCII characters.
  Each session belongs to the credential that opened it.

A stateful client uses version `2025-06-18`. A stateless client uses `2026-07-28`.
Deleting a protocol session leaves its credential live.

| Action | What the server does |
| --- | --- |
| `Reply(response)` | Send the status, headers and body. Record only the optional warning category. |
| `Dispatch(call)` | Keep the connection by ticket and call `call.plan` with the current snapshot. |
| `Queued(ticket)` | Keep the connection until a slot opens. Call `cancel_queued` if the connection closes first. |

Use `call.trace()` for the method and tool name. Never log headers, arguments, results or credentials.
Use `call.stop_warning` for the thread ID and cause of a failed stop.
Wipe the authorization value after admission.
The endpoint checks IDs and arguments against the digests of all credentials in the store.
Each call keeps that snapshot until it ends. The check still covers credentials revoked during the call.
For a delayed reply, pass `.Some(keys.credential_filter())` as the last argument of `complete` and `stop_warning`.
This also covers credentials issued since admission. Omit this argument only if the store did not change.

## Supply the snapshot

Supply public records from one environment. Remove secrets and private provider data before constructing a `Snapshot`.
Keep the stored record of a deleted caller for provider choices and the default project.
List providers and their models in display order. An empty `modes` list means the provider supports every mode.

Include the runs of each selected thread. Supply `turn_running`, `stop_requested` and the number of pending requests.
For thread lists, supply `items_total` when the items are absent.
For a timeline, supply the complete visible history and its ordinals.
The endpoint excludes queued messages and records from another thread.

Use `ActivityBody.text` for message text, Markdown, commands and safe error text.
Use `steps` for a plan and `reason` for an approval request.
Use `label` for an item title or tool name. Store command output in `output`.
Search items use `pattern` or `patterns` in `input` and `results` in `output`.
A notice takes its detail from a string in `detail`.
A file change takes `path`, `added`, `removed`, `diff` or `new_text`, and `change_kind` from `detail`.

## Handle a plan

Look up `repeat_key(call.caller, call.intent)` before planning a change.
Supply a matching `Prior` when one exists. A repeat key combines the credential ID, tool and trimmed repeat ID.

- `Answer` holds the reply object. Pass it to `complete`.
- `Waiting` holds the selected run. Call `poll` with a fresh snapshot, total elapsed milliseconds and the connection state.
  Read once more at the deadline. A disconnected wait leaves the run alone.
- `Join` waits for a command with the same key. Resolve its result against the latest run status.
- `Execute` holds a command from `raktar_messages`. Call `recheck` under the writer lock with current records and any competing repeat.
  Only a second `Execute` permits a commit.
- `Disconnected` ends the call without a response.

The command fixes inherited choices at admission. `choices` identifies the values that the caller supplied.
For a repeated creation, `append_to` identifies the thread that takes the first message.
At commit, compare that thread with the current caller limit. The original creation choices no longer apply.
Use automatic delivery there. Keep the same repeat key. Never create another thread for that key.
Store committed results with the resolved target. A creation targets a project. A send or stop targets a thread.
Leave mode refusals out of the repeat store so a later call checks the modes again.

Use `continue_after_disconnect` to decide whether a command can finish after a disconnect.
Pass the committed reply and current snapshot to `command_reply`.
Pass failures to `complete` as errors. Use `endpoint_fault()` for unexpected failures.

Call `complete` once per dispatched call. Use `abandon` instead when the connection has closed.
Both release the session lease and any history slot. Dispatch the returned waiting call when one exists.
The endpoint admits two history reads at a time across all sessions.

## Read pages

Thread links use `raktar://thread/<environment>/<thread>` with each part encoded separately.
History budgets count the UTF-8 bytes of the reply object. Text offsets and limits count UTF-16 code units.
The endpoint keeps item IDs intact. If a minimum row cannot fit, the call returns `endpoint-fault`.

## Search tables

Search starts with canonical decomposition and mark ordering over the whole string.
It applies full case folding, then normalizes again. Model search uses NFD. Thread title search uses NFC.

The tables use Unicode 15.1.0 from the Python standard library.
Check `unicodedata.unidata_version` before generating them. Visit each scalar in ascending order.

1. For `DECOMPOSITIONS`, record each scalar that changes under `unicodedata.normalize("NFD", scalar)` and its result.
   Omit Hangul syllables. The code handles them directly.
2. For each scalar unchanged by NFD, normalize `scalar.casefold()` to NFD. Record changed results in `FOLDS`.
3. For `CLASSES`, record the nonzero results of `unicodedata.combining`.
4. For `PAIRS`, take the two-scalar canonical mappings from `unicodedata.decomposition`.
   Keep a pair only if NFC maps it back to the original scalar. Sort by the pair.
5. For `WORDS`, combine consecutive letters, marks and decimal digits into inclusive ranges.
   Use the categories `L*`, `M*` and `Nd` from `unicodedata.category`.

Write the first two tables in `fold_data.blood`. Write the others in `canonical_data.blood`.
Encode each number with five lowercase hexadecimal digits. Pad each decomposition and fold to four output scalars with zeros.
Use a space between records and six records per row. Set each count to the number of records.
