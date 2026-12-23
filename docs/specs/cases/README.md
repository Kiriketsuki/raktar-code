# Cases for the approval rules

This folder holds cases that a test can run. The file `approval-cases.json` gives the rules B188 to B202 of `../05-provider-engine.md` as a table. The text of the spec leads. When a case and the text disagree, the case is wrong.

A case holds raw messages of the Agent Client Protocol, version 1. Some cases use a form of version 2, because the rules say what the server does with it. Docs: https://agentclientprotocol.com/

## The file

- `form`: number. The version of this form, now 1.
- `cases`: list of cases.

## A case

- `name`: text. It is unique in the file.
- `rules`: list of the ids of spec 05 that the case proves.
- `mode`: text. The permission mode of the thread. It is `ask-first`, `accept-edits`, `routine-actions` or `unrestricted`. The work style is Normal work.
- `system`: text, optional. It is `windows`, or `unix` for Linux and macOS. The case then holds on this system only.
- `make`: list, optional. The folders, files and links that the test makes before the first turn, in this order.
- `turns`: list. The turns of one conversation with one agent, in their order.

## An entry of `make`

- `kind`: text. It is `folder`, `file` or `link`.
- `path`: text. The place of the new entry. A relative path starts at the project folder. The test also makes each missing folder above it.
- `target`: text, for a link only. The place to which the link leads. A relative target starts at the project folder too. Nothing needs to stand there.

On Windows, a link to a folder can be a directory junction. When a system refuses a link, the test leaves the case out and says so.

## A turn

- `messages`: list. The messages that the agent sends while the turn runs, in their order.
- `after`: list, optional. The messages that the agent sends after the end of this turn and before the next one. The test starts the next turn only when the server has handled them. No message answers an update, so a test can send a request after them and wait for its reply.

## A message

- `method`: text. It is `session/update` or `session/request_permission`.
- `params`: record. The parameters as the agent sends them. A part can have a wrong form on purpose.
- `times`: number, optional. The agent sends the message so many times.
- `expect`: text, for an approval request only. The value `ask` means that a card shows and that the person answers. The value `pass` means that the server answers with an allow option and shows no card. The value `cancelled` means that the server answers with a cancelled outcome and shows no card. The value `error` means that the server answers with an error and shows no card.
- `card`: record, optional, for a request with `ask` only. It holds one field or none. The field `command` is the command text of B202, and the card shows it. The field `title` is the title of the tool call. The card shows it because the tool call has no command text. An empty record says that the tool call has neither of the two. The card then says that the agent gave no text, as B3 of `../12-requests-and-approvals.md` says.

The test approves each card, so the turn goes on.

## Marks

The test replaces these marks in each text of `make` and `params`:

- `{project}`: the path of the project folder, in which the agent works. The folder is there and empty at the start.
- `{outside}`: the path of a folder beside the project folder. It is there and empty at the start.
- `{project-no-drive}` and `{outside-no-drive}`: on Windows only, the same two paths from the first backslash on, so with no drive letter.
- `{session}`: the session id of the conversation.
- `{n}`: the number of the copy of a message with `times`, from 1.

A slash after a mark stays a slash on Windows too. A case that needs a backslash holds one.

## What the file leaves out

- B198, because no message shows it.
- The close of the worker in B197 and the folder with no read right in B192. The file has no entry for them.
- The list of modes in a provider record of B195.
- The command of a command item in B202, because it is no approval.

The acceptance checks of the spec hold these parts.
