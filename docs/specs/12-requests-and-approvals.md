# 12 Requests and approvals

## Purpose

This area shows approval requests to the person and sends their answers back. In Slice 1 it covers approval cards for commands, file changes and fetches. It also covers approve and decline answers, the pending wait state, the request row in the timeline and the stale notice.

## Scope and out of scope

In scope for Slice 1:

- The approval card for command, file change and file read requests.
- The approve and decline answers.
- The pending wait state of a pending approval request.
- The request row in the timeline.
- The stale notice when a request has no live answer path.
- A message that a person sends while a request waits.
- The text of a command on the card: a long text, a cut text and a character that a screen does not draw.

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
- Place, time and close of a notice: `08-desktop-shell-and-frame.md` B49 and B50.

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
- B3. The request kinds in Slice 1 are command, file change and file read. A file read card comes from a fetch only, as `05-provider-engine.md` B31 and B188 say. It shows the text that the agent sent, such as a web address. A command card shows the command text of `05-provider-engine.md` B202. With no command text it shows the title of the tool call. It shows one text only, so a title never stands beside a command text and never takes its place. With no title either, the card says that the agent gave no text for this call. This is a rule of Raktar Code, not baseline behaviour. The baseline shows a general label for the kind of the call. A file change card shows each path that the agent named for this call. These are the changed paths of `05-provider-engine.md` B190 and the paths of B194 there. A path that makes the changed paths unknown shows too. B29 to B31 say how the card shows this text. The changed paths can count as unknown under `05-provider-engine.md` B191. A file change card then also says that the server could not read one or more paths of this change. The paths of earlier updates, the paths deeper in the input and this note are a rule of Raktar Code, not baseline behaviour. The baseline shows the paths of the request only. When the input of a file change also holds a command, the card shows the paths and, below them, the command text of `05-provider-engine.md` B202. The server cannot know if this text is a real command or only the name of the edit, such as `create`. This is a rule of Raktar Code too. The baseline shows the command only.
- B4. When the request row has a reason, the card shows it separately from the detail of B3. When the reason is missing, empty or blank, the card shows no reason. The client never uses the tool name, title, command, paths or option names in its place. The permission ask of Slice 1 supplies no reason under `05-provider-engine.md` B30.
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

- B17. When a pending request has no live answer path, the card hides the Approve and Decline actions. It shows a stale notice that the agent connection is gone and the run must stop or restart before the person can answer. The server of Slice 1 leaves no request in this state, because `05-provider-engine.md` B41 ends each request with its connection.
- B18. When a request ends as cancelled or expired before an answer, the pending card goes away. The request row stays in the timeline as a normal activity row with its prompt.

### Slice 1 clarification: Limits of the inputs

- B19. The table of input limits in Data gives the bounds of this area that no other rule states.
- B20. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B21. An input with no maximum length or with the entry None has no bound of its own, as in the baseline. For a message of the agent, `05-provider-engine.md` B112 still bounds the line.
- B22. The server waits for the answer with no time limit, as in the baseline. An answer ends the wait. Stop, an agent exit and an orderly close cancel the request.

### Slice 1 clarification: Message while a request waits

- B23. A person can send a message while an approval request waits. The composer then says that a message declines the request and gives the agent a new direction. This is baseline behaviour.
- B24. The send first declines each pending request whose card shows in the timeline. A card that B28 holds back does not count. The app sends one Answer approval request of B8 for each of them, with the decision decline, and waits for each reply. It leaves out a request with no live answer path. After the last reply, the app sends the text with the Send message command of `04-orchestration-core.md`. This is baseline behaviour.
- B25. The server has no command that does both. It does not know that these commands belong together, and it checks each one on its own. Send message names no approval request. This is baseline behaviour.
- B26. After the declines, the app sends no message in each of these cases. An answer failed. Another answer to one of these requests is on its way. A new approval request arrived in the view of the app during the declines. The person changed the text. The text then stays in the draft, and the app shows the reason. A decline that the server accepted stays a decline. When the person opens another thread during the declines, the app sends no message either. It keeps the text and shows no notice. When the person opens another thread before the first decline, the app declines nothing and sends the message to the first thread. This is baseline behaviour. `14-interface-state-and-sync.md` B166 says how the app keeps this text.
- B27. The check for a new request is a check of the app in its own view. A request can reach the server after this check, and then the message still goes out. In Slice 1 the message replaces the active attempt under `04-orchestration-core.md` B20. The provider engine then cancels each request of the old attempt that is still pending. This is baseline behaviour.
- B28. A new approval request stays out of view while the person types. This holds while the composer has the keyboard focus and the last change of its text is less than 1.5 seconds old. The card and the words of B23 show after 1.5 seconds with no change. They show at once when the composer loses the focus and when a send starts. So a send declines no request that the person did not see. This is baseline behaviour.
- B33. A message never approves a request. It declines each request whose card shows. The provider engine cancels each other pending request of the attempt that the message replaces. This is baseline behaviour.
- B34. B31 also holds for a title and any other text of the agent on a card, including a reason under B4. Raktar Code names the characters that a screen does not draw because they can turn or hide words. The baseline shows the reason as it stands in the request row.

### Slice 1 clarification: Answer that fails and second send

- B35. An answer can fail, for example because the connection is not ready. The thread then shows an error notice with the reason. The card stays, and both actions work again. The app does not repeat the answer on its own. The call has no time limit, so both actions stay disabled while no reply comes. This is baseline behaviour.
- B36. While the app declines requests under B24, another press of Send sends nothing and declines nothing. When the composer holds a text, a notice says that the app still sends the message before. This is baseline behaviour.

### Slice 1 clarification: Text of a request on the card

- B29. The text of a command, of file paths or of a file read stands in a box of at most 160 logical pixels in height. A longer text scrolls inside the box. A hint says so while a part of the text is out of view. This is baseline behaviour.
- B30. The card shows at most 100,000 UTF-16 code units of the text, and it cuts a longer text in the middle. It shows the start, then the number of code units that it hides, then the last 4,000 code units, or fewer under B31. So the end of a command always shows. A cut never splits a character of two code units. This is baseline behaviour.
- B31. A character that a screen does not draw shows by its name, and the name looks different from the text beside it. These are the control characters other than line feed and tab, and the line and paragraph separators. They are also the format characters and the default ignorable characters of Unicode. Three characters stay as they are when they are a part of an emoji. They are the joiner `U+200D` and the selectors `U+FE0E` and `U+FE0F`. A carriage return shows as `\r`, a backspace as `\b` and an escape character as `\e`. Each other character shows as `U+` with its code point in capital hexadecimal digits, at least four, such as `U+0000` or `U+E0072`. The start of a text shows at most 2,000 groups of such names, and the end of a cut text at most 200. The card cuts a text with more groups as B30 says. This is baseline behaviour. Docs: https://www.unicode.org/reports/tr44/.
- B32. No keyboard shortcut approves or declines a request. This is baseline behaviour. The order and the look of the parts of a card are a build choice.

## States and transitions

Approval request states are pending, resolved, cancelled and expired.

- New request to pending on the agent permission ask under `05-provider-engine.md` B30.
- Pending to resolved on an accepted approve or decline answer.
- Pending to cancelled on Stop, an agent exit or an orderly close of the provider worker under `05-provider-engine.md` B12, B40 and B41. A message that replaces the active attempt does the same under B27.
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
- Kind. Text, required. `command`, `file change` or `file read`.
- State. Text, required. Pending, resolved, cancelled or expired.
- Approval decision. Text, optional. `approve` or `decline`. Set when an answer resolves the request.
- Answer state. Text, required. On a pending request, live while the provider worker can receive an answer. Otherwise it holds an unavailable reason. A resolved request keeps its stored value.
- Created at. Timestamp, required.
- Resolved at. Timestamp, optional. Set when the request leaves pending.

### Request row

- Row id. Text, required. Unique id of the activity item.
- Run id. Text, required. Run that holds the request.
- Request id. Text, required. Approval request shown by the row.
- Kind. Text, required. `command`, `file change` or `file read`.
- Detail. Text, optional. The text of the card under B3. This is the command text or the title for a command. For a file change it is each path, and below them the command text when the input holds a command. For a file read it is the text that the agent sent.
- Paths unknown. Boolean, optional. True for a file change whose changed paths count as unknown under `05-provider-engine.md` B191.
- Reason. Text, optional. Why the agent asks for approval. The request row of a Slice 1 permission ask omits it.
- State. Text, required. Activity item state: waiting, completed, cancelled, failed or interrupted.
- Started at and completed at. Timestamps, optional. Start and end time of the row.

### Pending request summary

- Request id. Text, required. The newest pending approval request.
- Kind. Text, required. `command`, `file change` or `file read`.
- Created at. Timestamp, required. When the request became pending.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Answer approval request: thread id and request id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Approval card detail | Agent | No maximum length of its own. An empty value is absent. B21 bounds the line. | A line above the bound fails under `05-provider-engine.md` E18. |
| Approval card reason | Request row | No maximum length of its own. An empty text or one with only white space counts as absent. | No refusal. |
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
- E8. The agent exits during a turn or the provider worker closes in order. Area 05 cancels pending approval requests. The pending card goes away and each request row stays as a normal activity row with its prompt. An orderly stop of the server closes the worker in order too.
- E9. The provider worker connection fails, or the server starts after a stop that was not orderly. Area 05 expires pending approval requests. The pending card goes away and each request row stays as a normal activity row with its prompt.
- E10. The connection to the server is not ready while a card shows. The card and its actions stay. An answer then fails under B35.
- E11. Answer approval request omits the approval decision. The server refuses it with `invalid-request` and changes nothing. The card stays with both actions. This is a rule of Raktar Code, not baseline behaviour. The baseline takes such an answer. The card then goes away, and the agent waits with no answer.
- E12. An answer of B24 fails, for example because another client answered the request. The app sends no message and shows the reason. The text stays in the draft.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Under Ask first, let the local agent ask for a command, a file change and a fetch. Use different texts for the command, tool name, title and option names. Open the thread while the requests wait. Check one card for each request with its kind and detail. Check that no request row or card has a reason. Let an agent ask for a change with an inside path in `path` and an outside path in `newPath`. Check that the card shows both paths. Let an agent ask for a change with one good diff and one diff with no path. Check that the card shows the good path. Check that the card says that the server could not read one or more paths of this change. Let an agent name an outside path in an earlier update of a call and an inside path in the request. Check that the card shows both paths. Let an agent ask for a command with the title `Run the tests` and another command in its input. Check that the card shows the command of the input. Check that the title shows nowhere on the card. Let an agent ask for a change with a good path and the path `~/x`. Check that the card shows both paths. Check that the card says that the server could not read one or more paths of this change. On Windows, do the same with the path `file.txt:hidden`. Let an agent ask for a change with a path and a command in its input. Check that the card shows the path and the command. Let an agent ask for a command with neither a title nor a command text. Check that the card says that the agent gave no text for this call.
- A2. (B5, B6) Check Approve and Decline on a pending card. Check both actions disable during send and for a client without the scope.
- A3. (B7, B8, B9, B10, B11, B12) Answer one of two pending requests with approve and the other with decline. Check the decision, resolved state, commit cursor, normal work row with its prompt, one changed request and the continued turn.
- A4. (B13, B14, B15, B16) Keep a request pending. Check pending state, pending request summary, open run, row order and row after the request ends.
- A5. (B17) Open a pending request with no live answer path. Check the hidden actions and the stale notice.
- A6. (B18, E7, E8, E9) Stop a run, end the agent, close the worker, fail the worker connection and restart the server. Check that the pending card goes away. Check that the work row remains with its prompt and the end state follows area 05.
- A7. (E1, E2, E3, E4, E5) Send answers with an unknown id, an ended request, no live path, a bad decision and no scope. Check each error and no change.
- A8. (E6) Repeat one answer command id. Check the stored reply and a single resolution.
- A9. (E11) Send an answer with no decision. Check that it gets `invalid-request`. Check that the card stays with both actions. Approve the request. Check that the agent goes on.
- A10. (B1, B3, B4, B19, B21) Check server acceptance and delivery in a snapshot separately. Live updates have their own limit under `02-wire-protocol.md` B7. B29 to B31 cover how the card shows the detail.
  - Under Ask first, let the local agent ask permission for a command. Put the command in the tool input under `05-provider-engine.md` B202. Make the whole request line exactly 16 MiB (16,777,216 UTF-8 bytes). Count all fields and the JSON syntax. Exclude the line end under `05-provider-engine.md` B112. Check that the server records a pending request. Check that the waiting row holds the whole command as its detail and no reason. Repeat in a new turn with a line of 16,777,217 bytes. Check the transport error of `05-provider-engine.md` E18 and no new request.
  - Supply a waiting request row with a short command and a reason of 16 MiB. Make it the newest row of the thread. Check that the client gets both texts in full in a fresh snapshot under `02-wire-protocol.md` B184 and B191. The size of this reason is a test value. This checks delivery from the row to the client only. It cannot prove that the agent sent a reason.
- A11. (B20, B22) Leave the approval request unanswered and let no stop, agent exit or orderly close occur. Check that the wait has no time limit of its own and the run stays open. Then answer, stop, let the agent exit or close in order. Check each ends the wait.
- A12. (B23, B24, B25) Let two requests wait and show both cards. Check that the composer says what a message does. Send a message. Check that the server gets one decline for each request and then the message. Check that both requests have the state resolved and the decision decline.
- A13. (B24, B26, E12) Let two requests wait. Let the server refuse the second answer. Send a message. Check that the server gets no message. Check that the first request stays declined. Check that the text is still in the composer. Do the same with a new request that arrives before the last reply. Check that a notice gives the reason. Do the same again and open another thread before the last reply. Check that the server gets no message. Check that the draft of the first thread holds the text.
- A14. (B27) Keep the update with a new request from reaching the app. Send a message during the run. Check that the server takes the message. Check that the new request has the state cancelled. Check that the agent did not run the command of this request.
- A15. (B28) Type in the composer and let a request arrive. Check that no card shows while the keys follow each other in less than 1.5 seconds. Stop the typing. Check that the card shows after 1.5 seconds. Type again and let another request arrive. Send the text at once with the send shortcut. Check that the server gets no answer to this request.
- A16. (B29, B30, B31, B32) Show a command of 50 lines. Check that the box is at most 160 logical pixels high. Check that a hint asks the person to scroll. Show a command of 100,001 code units. Check that the card shows the number of hidden code units. Check that it shows the last 4,000 code units. Show a command with a carriage return, a zero width space and the character U+202E. Check that the card shows the name of each one. Press each default shortcut except the stop shortcut while the card shows. Check that no key answers the request.
- A17. (B33) Let two requests wait. Show the card of the first one, and keep the update with the second one from reaching the app. Send a message. Check that no request has the decision approve. Check that the agent ran the command of no request.
- A18. (B4, B34) Give the client a waiting request row with a reason that differs from the detail. Include `U+202E` and a zero width space in the reason. Check that the card shows the reason separately and names both characters. Check that the words of the reason keep their order. Repeat with no reason, an empty reason and a reason with only white space. Check that the detail stays and no reason shows.
- A19. (B6, B24, B35, B36, E10) End the connection while a card shows. Check that both actions are active. Activate Approve. Check the error notice. Check that the card stays with both actions. Let the connection come back and activate Approve. Check that the agent goes on. Let another request wait, and keep the server from its reply to the answer. Type a text and press Send two times. Check that the server gets one answer. Check the notice of the second press.

## Open questions

- Q1. Should the composer also show the pending approval card and its actions in Slice 1? Owner lane: spec lane for areas 10 and 11. Blocking requirement: B2 and B5. Status: answered. Answer: no, as in the baseline. The card shows in the timeline only, and the composer shows the words of B23.
- Q2. What exact words should the stale notice show? Owner lane: build. Blocking requirement: B17. Current default: a short notice that the run must stop or restart before an answer can arrive. Status: answered. Answer: the words are a build choice, and B17 gives their meaning.
- Q3. Which input supplies the reason in B4 and A10? The spec lane answered this question for Slice 1. No input of the local agent supplies a reason through the Agent Client Protocol in this slice. In the baseline, some providers outside Slice 1 send a separate explanation. The baseline trims white space at both ends and omits a blank explanation. It sets no length limit on the explanation itself.
