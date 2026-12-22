# 12 Requests and approvals

## Purpose

This area shows approval requests to the person and sends their answers back. In Slice 1 it covers approval cards for commands and file changes. It also covers approve and decline answers, the pending wait state, the request row in the timeline and the stale notice.

## Scope and out of scope

In scope for Slice 1:

- The approval card for command and file change requests.
- The approve and decline answers.
- The pending wait state of a pending approval request.
- The request row in the timeline.
- The stale notice when a request has no live answer path.

Waiting after Slice 1, in this area:

- User input questions and their answers: a later part of this area and `11-conversation-timeline.md`.
- Secret asks: `22-tool-gateway-and-secrets.md` and a later part of this area.
- Sign-in cards: a later part of this area and `22-tool-gateway-and-secrets.md`.
- Standing approvals: a later part of this area and `15-settings-and-preferences.md`.
- Feedback on a decline: a later part of this area and `05-provider-engine.md`.
- Child requests: a later part of this area and `13-thread-operations-and-status.md`.
- Expiry cleanup: a later part of this area and `03-durable-state.md`.
- Approval before hook commands run: `19-git-and-checkpoints.md`.
- Other approval kinds, request answers and stale states: a later part of this area.

Outside this area:

- How a request reaches the agent and the request end states: `05-provider-engine.md`.
- Runs and Stop: `04-orchestration-core.md`.
- The timeline as a whole: `11-conversation-timeline.md`.
- Wire encoding, scopes and error tags: `02-wire-protocol.md`.
- Thread status labels and notices: `13-thread-operations-and-status.md`.
- The composer and its controls: `10-thread-creation-and-composer.md`.
- Permission modes and their settings: `05-provider-engine.md` and `15-settings-and-preferences.md`.

## Actors

- Person. User who reads the approval card and chooses approve or decline.
- Client. Program that reads requests and sends answers. The desktop app is first.
- Server. One process for one environment. It accepts answers and records the result.
- Orchestration core. Server part that owns runs, Stop and the thread summary.
- Provider engine. Server part that records approval requests and delivers the approval decision to the agent.
- Agent. Local program that asks for approval and waits for the approval decision.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md) and the terms Approval request and Approval decision of [05-provider-engine.md](05-provider-engine.md). It adds these local terms.

- Approval card. The card in the timeline that shows one pending approval request and its actions.
- Request row. The activity item in the timeline that holds one approval request.
- Pending wait state. The state in which a run waits for a person to answer an approval request.
- Stale notice. A notice that an approval request has no live answer path.
- Pending request summary. The thread summary entry for the newest pending approval request.

## Behaviour

### Approval card

- B1. A client reads approval requests and request rows from the thread snapshot and thread updates of `02-wire-protocol.md`.
- B2. The timeline shows one approval card for each pending approval request. The card names the request kind.
- B3. The request kinds in Slice 1 are command and file change. A command card shows the command text the agent sent. A file change card shows the changed file paths the agent sent.
- B4. The card shows the reason the agent sent when a reason is present.
- B5. A pending request with a live answer path shows an Approve action and a Decline action.
- B6. The card disables both actions while the client sends an answer. A client without the `state-operate` scope sees both actions disabled.
- B7. Approve resolves the request with the approval decision approve. Decline resolves the request with the approval decision decline. One answer changes no other pending request.
- B8. A client answers with the Answer approval request command. The command carries a thread id, a request id and an approval decision of approve or decline. The command needs the `state-operate` scope. The reply reports commit and carries the commit cursor.
- B9. The server accepts an answer only for a pending request with a live answer path. On acceptance it records the approval decision, sets the request state to resolved and sets the resolved time.
- B10. The server hands the approval decision to the provider engine under `05-provider-engine.md` B38 and B39.
- B11. After an accepted answer the pending card goes away. The request row stays in the timeline as a normal activity row with its prompt. The approval decision stays on the approval request record. The agent continues its turn under `05-provider-engine.md`.
- B12. An approval applies to one request only. Slice 1 offers no session wide or project wide approval.

### Pending wait state

- B13. While an approval request is pending, its request state is pending and its request row shows the approval card.
- B14. When approval requests are pending, the pending request summary holds the newest one with its request id, kind and created time. Area 13 shows the thread wait state from this summary.
- B15. While an approval request is pending, its run stays open. The run does not end before the request ends.
- B16. The request row stays in turn order for the life of the thread. The row stays readable after the request ends.

### Stale notice

- B17. When a pending request has no live answer path, the card hides the Approve and Decline actions. It shows a stale notice that the agent connection is gone and the run must stop or restart before the person can answer.
- B18. When a request ends as cancelled or expired before an answer, the pending card goes away. The request row stays in the timeline as a normal activity row with its prompt.

### Slice 1 clarification: Limits of the inputs

- B19. The table of input limits in Data gives the bounds of this area that no other rule states.
- B20. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B21. An input with no maximum length or with the entry None has no bound of its own, as in the baseline. The server takes every length that `02-wire-protocol.md` B5 allows for an HTTP body. For a message of the agent, `05-provider-engine.md` B112 still bounds the line.
- B22. The server waits for the answer with no time limit, as in the baseline. An answer ends the wait. Stop, an agent exit and an orderly close cancel the request.

## States and transitions

Approval request states are pending, resolved, cancelled and expired.

- New request to pending on the agent permission ask under `05-provider-engine.md` B30.
- Pending to resolved on an accepted approve or decline answer.
- Pending to cancelled on Stop, an agent exit or an orderly close of the provider worker under `05-provider-engine.md` B12, B40 and B41.
- Pending to expired on a failed worker connection or a server restart under `05-provider-engine.md` B41.
- Resolved, cancelled and expired are final. No state returns to pending.

Request row states are activity item states: waiting, completed, cancelled, failed and interrupted.

- New row to waiting when the request becomes pending.
- Waiting to completed on an approve answer.
- Waiting to cancelled on a decline answer, an agent exit, an orderly close or a server restart.
- Waiting to interrupted on Stop.
- Waiting to failed on a failed worker connection or a worker error.
- The timeline shows the approval card while the row waits. Otherwise it shows a normal activity row with the prompt.

## Data

All fields below are visible to clients.

### Approval request

- Request id. Text, required. Unique id of the approval request.
- Kind. Text, required. `command` or `file change`.
- State. Text, required. Pending, resolved, cancelled or expired.
- Approval decision. Text, optional. `approve` or `decline`. Set when an answer resolves the request.
- Answer state. Text, required. On a pending request, live while the provider worker can receive an answer. Otherwise it holds an unavailable reason. A resolved request keeps its stored value.
- Created at. Timestamp, required.
- Resolved at. Timestamp, optional. Set when the request leaves pending.

### Request row

- Row id. Text, required. Unique id of the activity item.
- Run id. Text, required. Run that holds the request.
- Request id. Text, required. Approval request shown by the row.
- Kind. Text, required. `command` or `file change`.
- Detail. Text, optional. The command text or changed file paths the agent sent.
- Reason. Text, optional. The reason the agent sent.
- State. Text, required. Activity item state: waiting, completed, cancelled, failed or interrupted.
- Started at and completed at. Timestamps, optional. Start and end time of the row.

### Pending request summary

- Request id. Text, required. The newest pending approval request.
- Kind. Text, required. `command` or `file change`.
- Created at. Timestamp, required. When the request became pending.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Answer approval request: thread id and request id | Client | No maximum length. Nonblank after the trim. | Blank text fails with `invalid-request` under `02-wire-protocol.md` E6. |
| Approval card: detail and reason | Agent | No maximum length. An empty value is absent. | No refusal. |
| Pending approval request: wait for the answer | Person | None | The wait has no time limit of its own. |

## Messages and protocols

This area uses the wire protocol of [02-wire-protocol.md](02-wire-protocol.md) and adds one command. Field names belong to Raktar Code.

- Answer approval request. Client to server, with the `state-operate` scope. Content: thread id, request id and approval decision of approve or decline. Reply: commit cursor, or an error.
- Thread updates. Server to client on the thread update channel. Approval requests and request rows arrive in thread snapshots and updates from area 02.
- Request answer. Orchestration core to provider engine under `05-provider-engine.md`. Content: request id and approval decision. Reply: no content or an error.

The Agent Client Protocol drives the permission ask. Its method names, request fields and option kinds belong to `05-provider-engine.md` and `06-provider-onboarding.md`. Docs: https://agentclientprotocol.com/

## Errors and edge cases

- E1. Answer approval request names an unknown request id. It fails with an error envelope and changes nothing.
- E2. Answer approval request names a request that holds the resolved, cancelled or expired state. It fails with an error envelope and changes nothing.
- E3. Answer approval request names a pending request with no live answer path. It fails with an error envelope and changes nothing. The card shows the stale notice under B17.
- E4. Answer approval request has an unknown approval decision. It fails validation and changes nothing.
- E5. Answer approval request comes from a client without the `state-operate` scope. It fails with `scope-denied` under area 02 and changes nothing.
- E6. A client repeats an answer command id. The stored reply returns under area 02 and the request resolves at most once.
- E7. A run stops while an approval request is pending. Area 05 cancels the request. The pending card goes away and the request row stays as a normal activity row with its prompt.
- E8. The agent exits during a turn or the provider worker closes in order. Area 05 cancels pending approval requests. The pending card goes away and each request row stays as a normal activity row with its prompt.
- E9. The provider worker connection fails or the server restarts. Area 05 expires pending approval requests. The pending card goes away and each request row stays as a normal activity row with its prompt.
- E10. Offline: no case. Area 14 owns a missing local connection.
- E11. Answer approval request omits the approval decision. The server resolves the request with no decision and marks its row completed. The provider engine cannot deliver the answer. The timeline adds an error row that reports the answer delivery was not confirmed.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Open a thread with a pending command request and a pending file change request. Check one card each with kind, detail and reason.
- A2. (B5, B6) Check Approve and Decline on a pending card. Check both actions disable during send and for a client without the scope.
- A3. (B7, B8, B9, B10, B11, B12) Answer one of two pending requests with approve and the other with decline. Check the decision, resolved state, commit cursor, normal work row with its prompt, one changed request and the continued turn.
- A4. (B13, B14, B15, B16) Keep a request pending. Check pending state, pending request summary, open run, row order and row after the request ends.
- A5. (B17) Open a pending request with no live answer path. Check the hidden actions and the stale notice.
- A6. (B18, E7, E8, E9) Stop a run, end the agent, close the worker, fail the worker connection and restart the server. Check that the pending card goes away. Check that the work row remains with its prompt and the end state follows area 05.
- A7. (E1, E2, E3, E4, E5) Send answers with an unknown id, an ended request, no live path, a bad decision and no scope. Check each error and no change.
- A8. (E6) Repeat one answer command id. Check the stored reply and a single resolution.
- A9. (E11) Send an answer with no decision. Check the resolved request, completed row and error row for unconfirmed delivery.
- A10. (B19, B21) Send a long value that `02-wire-protocol.md` B5 allows. Check that the server takes it. Check that the agent prompt fields have no bound of their own beyond `05-provider-engine.md` B112.
- A11. (B20, B22) Leave the approval request unanswered and let no stop, agent exit or orderly close occur. Check that the wait has no time limit of its own and the run stays open. Then answer, stop, let the agent exit or close in order. Check each ends the wait.

## Open questions

- Q1. Should the composer also show the pending approval card and its actions in Slice 1? Owner lane: spec lane for areas 10 and 11. Blocking requirement: B2 and B5. Current default: the timeline card only. Status: open.
- Q2. What exact words should the stale notice show? Owner lane: build. Blocking requirement: B17. Current default: a short notice that the run must stop or restart before an answer can arrive. Status: open.
