# ACP provider

This package runs one ACP process for one thread. It keeps the native conversation ID across process exits.

## Run a turn

1. Create an `Agent` for the thread. Supply its saved native ID when the thread has one.
2. Call `start_from` with the provider list and the turn request.
3. Call `poll` while the worker lives, including between turns. Pass a wait time in nanoseconds.
4. Use `worker.take_observations` to collect changes to the worker, conversation, turn, activity and requests.
5. Call `worker.answer` to answer an approval request. Call `worker.stop` to cancel the turn.
6. Call `settings` when the provider changes. Dispose of the agent on every exit path.

Use `shutdown_all` to close workers under one server deadline. Stop each ready check with `stop_ready_check` before the wait.

## Replace a conversation

Process observations in order. When reactivation fails, the worker reports `ConversationReplaced` after the new session opens.
Pass its run, attempt and new conversation IDs to `conversation_replaced` in the core before you report the turn start.
The core places one notice before the user message. Use the new conversation ID on later turns.
Save the native ID from the next `Conversation` observation for future sessions.

## Connect the tool endpoint

Supply the bound host, port and helper path in `Provider.endpoint`. The server implements `Ports` for policy and credential storage.

- Before the start, claim a live credential for the thread and provider. Issue one when none matches.
- `acquire` returns the claimed credential. Keep its secret in memory.
- `attach` promotes that claim after the session opens. Reject a stale claim before the first prompt.
- `refresh` returns false for an expired credential. A turn refreshes a live credential each hour.
- `release` removes the worker as a holder. Keep the credential while another worker uses it or holds a claim.
- `deny` checks the policy before any automatic approval.

## Test with the local peer

From `blood/`, build `raktar_fake_agent.main`. Set `RAKTAR_PROVIDER_PEER` to the absolute path of the executable.
Set `RAKTAR_PROVIDER_TEST_DIR` to a temporary folder. Run `blood test raktar_provider`.

The tests send the [approval cases](../../docs/specs/cases/README.md) over standard streams.
Linux runs 480 cases. Windows runs 496. The two sets cover all 502 cases.
Set `RAKTAR_PROVIDER_REPORT` to a file path to record the count and any link skips.
