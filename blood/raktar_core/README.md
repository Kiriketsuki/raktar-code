# Core decisions

`raktar_core` decides commands and folds committed events. It imports only `raktar_messages`.
It has no host capabilities. The caller supplies all times, identifiers and observations.

## Command order

1. Start with `empty_state()` or call `replay_events` with committed envelopes in sequence order.
2. Check access outside the core. Look up the command id before deciding new work.
3. For a stored command, call `repeat_command` with its target, name and recorded events.
4. For new work, pass the state, command and `DecisionFacts` to `decide`.
5. Commit the returned events, read model changes, action cancellations, actions and reply together.
6. Install `DecisionOutcome.state` only after the commit succeeds. Discard the outcome if the commit fails.

A `DecisionError` carries a domain error. Record the rejection only when `storable` is true.
A missing fact means the caller must supply the missing input before a decision can succeed.

## Facts and observations

Supply a fresh id for each allocation the command needs.
The writer supplies a unique `source_id` for each provider observation and recovery pass.
The command id or source id and the action position identify each new action.
Times count signed milliseconds since the Unix epoch.

| Input | When to supply it |
| --- | --- |
| `workspace_root` | Supply the absolute folder after home expansion, relative path resolution and folder checks. |
| `workspace_error` | Supply a safe failure message if the host cannot use the folder. |
| `providers` | Supply current readiness, choices and delivery support. Include disabled providers so a named choice can be checked first. |
| `messages` | Supply queued messages for hold changes, joins and promotions in send order. |
| `items` | Supply the previous rows for text changes, approval endings, interrupted work and a first message that awaits its workspace. |
| `checks` | Supply the results of a completed provider check. |

A decision can use more than one queued message when a start fails.
The state keeps ids and positions. Conversation text belongs to the supplied rows and the returned events and changes.
For a single envelope, call `project_event` on the prior state and then call `apply_event`.
Both paths use the same fold as a new decision.

Call `workspace_ready`, `turn_started`, `turn_ended` and `turn_start_failed` with the observed ids.
For a failed worker connection during a turn, call `worker_connection_failed` with the run id and attempt id.
It expires pending approvals and marks their rows failed. A prior Stop keeps its interruption and holds the queue.
For a process exit, use `turn_ended` with the failed status. This cancels pending approvals and their rows.
Use `refresh_start` before dispatch so a waiting start takes the current permission mode.
Use `provider_message_text` for the outgoing text. Keep the original text for display.
Apply `cancels` to existing actions before adding the new actions. Pass actions to `action_eligible` in queue order.

Run slots stay in send order through promotion and recovery. The run ordinal gives the display order at each start.
Each run reserves space before its first message for conversation notices. Each replacement keeps its own id and position.

## Caller limits and repeats

Call `admit_call` before the write. Use `repeat_key` with the credential record id.
Join concurrent calls with the same key at the writer. A missing key means a new call.
At commit, call `commit_call` with current facts, or `repeat_call` with the record for that key.
Both paths check current permission limits. Store a new reply if a repeat adds the first message.

## Settings

Pass known settings through the event fold. For an unreadable stored value, call `unreadable_setting` with its key at that position.
The latest value for each key applies. A reset leaves the saved keyboard rules in place.

Use `effective_bindings` to read the available shortcuts and their problems. Problem positions start at zero.
A chord uses `+` between its parts. The modifiers are `Primary`, `Command`, `Control`, `Shift` and `Alt`.
Conditions use names, parentheses and `!`, `&&` and `||`. The words `not`, `and` and `or` have the same meanings.
Pass the active names and the platform choice for `Primary` to `binding_action`.
Report each problem and any nonzero `dropped_bindings` count outside the core.
