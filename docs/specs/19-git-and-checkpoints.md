# 19 Git and checkpoints

## Purpose

The Git and checkpoints area reports local Git state and supplies change data for the work panel. In Slice 1 it covers repository state for one workspace folder and the change and diff data for one read-only file. Area 16 renders that data. All Git actions and checkpoints wait.

## Scope and out of scope

In scope for Slice 1:

- Repository state for one workspace folder.
- The change and diff data for one file with uncommitted changes.
- Errors for a folder that is not a repository and for a folder outside allowed workspace folders.

Waiting for a later part of `19-git-and-checkpoints.md`:

- Branch creation and switch, commit, push and pull.
- Chained Git commands and progress streams.
- Git hooks and approval of push hooks. Approval cards belong to `12-requests-and-approvals.md`.
- Capturing, comparing and restoring checkpoints.
- Worktree sweep.
- Generated text for branch names, commit messages and pull request text.
- Repository state and worktree update subscriptions. Client subscription handling belongs to `14-interface-state-and-sync.md`.
- Diff views for a thread, a turn, a checkpoint, a branch, a commit or several files.
- Full file content for diff expansion.

Outside this area:

- Project folders, workspace roots and worktree paths belong to `07-projects-workspaces.md`.
- File access, file preview and diff rendering belong to `16-work-panel-and-files.md`.
- Conversation rollback belongs to `21-conversation-context.md`.
- Pull request, review and source host state belong to `20-pull-requests-and-issues.md`.
- Wire encoding, access scopes and error envelopes belong to `02-wire-protocol.md`.
- Durable records for threads, events and stored artifacts belong to `03-durable-state.md`.

## Actors

- Person. User at the desktop app who views a file diff in the work panel.
- Desktop app. Client that asks for repository state and file diffs.
- Server. Process that reads Git state and computes the change and diff data.
- Git. Outside tool that reads the repository and its working tree over its command line. Public docs: https://git-scm.com/docs.

## Terms

This spec uses the terms of `00-overview.md`. Shared terms added there for this area are Repository state, Changed file, File change and File diff. It also uses these local terms.

- Repository. A folder under Git version control.
- Repository root. Top folder of the repository that holds the workspace folder.
- Branch. Named line of commits that Git can have checked out.
- Detached checkout. A checkout of a commit with no branch checked out.
- Working tree. The files in a checkout as they stand now.
- Untracked file. A file Git does not track and does not ignore.
- Patch. Unified diff text for one file.

## Behaviour

Repository state:

- B1. A client reads repository state for one workspace folder with the `state-read` scope.
- B2. For a repository, repository state sets is repository true and gives the repository root and branch name.
- B3. The branch name is the checked out branch. It is null when no branch is checked out.
- B4. Repository state compares the working tree with the current commit. Staged and unstaged edits to one file count once, with combined line counts.
- B5. The has working tree changes flag is true when Git reports a changed or untracked path. It is false otherwise.
- B6. Each changed file gives its path, added lines and removed lines. Paths are relative to the repository root and use `/` separators.
- B7. A path that Git reports as changed but without line counts has zero added lines and zero removed lines.
- B8. Changed files are sorted by path.
- B9. In a repository with no commit, repository state gives the branch name and lists staged and untracked changes.

File diff:

- B10. A client reads a file diff for one file in a workspace folder with the `files-read` scope. The request names the folder, the file path and an optional previous path.
- B11. File diff compares the file with the current commit. It covers staged changes, unstaged changes and untracked files that Git does not ignore.
- B12. File diff returns one file change with its path, previous path, change kind, added lines and removed lines. The change kind takes one value: added, deleted, changed or renamed.
- B13. For a renamed file, the previous path holds the old path. Added and removed lines count edits against the old content.
- B14. The patch holds unified diff text for the one file against the current commit. It uses `a/` and `b/` path prefixes.
- B15. When the request sets ignore white space true, a whitespace-only difference gives no file change and an empty patch.
- B16. Both reads change no file content, branch, commit or staged entry.

## States and transitions

This area stores no durable object in Slice 1. Each read computes a fresh result from the folder. These states describe what Git reports at read time.

- Not a repository. Git finds no repository for the folder.
- Repository. Git finds a repository for the folder.
- Branch checkout. A branch is checked out.
- Detached checkout. No branch is checked out.

Changes come from outside this area:

- Not a repository to Repository when a person or agent starts version control for the folder.
- Repository to Not a repository when a person or agent removes the folder or its repository metadata.
- Branch checkout to Detached checkout when Git checks out a commit without a branch.
- Detached checkout to Branch checkout when Git checks out a branch.

The next read reflects the new state.

## Data

The server computes these records on each read and stores none of them. All fields are visible to clients.

### Repository state

- `is repository`: boolean, required. True when the folder is inside a repository.
- `repository root`: path string, optional. Absolute path of the repository root. Present when the folder is in a repository and the root resolves.
- `branch name`: string or null, required. Checked out branch, or null when no branch is checked out or the folder is not a repository.
- `has working tree changes`: boolean, required. True when at least one changed file exists.
- `changed files`: list of Changed file, required. Empty when the folder is not a repository or has no changes.
- `added lines`: integer, required. Total added lines across changed files.
- `removed lines`: integer, required. Total removed lines across changed files.

### Changed file

- `path`: string, required. Path relative to the repository root with `/` separators.
- `added lines`: integer, required. Added line count. Zero when Git gives no line count for the path.
- `removed lines`: integer, required. Removed line count. Zero when Git gives no line count for the path.

### File change

- `path`: string, required. Path relative to the repository root with `/` separators. For a rename this is the new path.
- `previous path`: string or null, required. Old path for a rename. Null for each other change kind.
- `change kind`: value, required. One of added, deleted, changed or renamed.
- `added lines`: integer, required. Added line count. Zero for a binary file.
- `removed lines`: integer, required. Removed line count. Zero for a binary file.

### File diff

- `file change`: File change or null, required. Null when the file has no uncommitted change or the folder is not a repository.
- `patch`: string, required. Unified diff text for the file against the current commit. Empty when there is no change. A binary file gives a binary-file notice instead of hunks.
- `is truncated`: boolean, required. True when the server cuts the patch or returns a partial diff.

The work panel in area 16 renders the File diff record. It uses the file change for the file header. It parses the patch for lines and hunks. It uses the truncation flag for a cut or partial diff.

## Messages and protocols

Wire encoding belongs to `02-wire-protocol.md`. Field names belong to Raktar Code.

- Repository state read. Sender is a client and receiver is the server. Content: `folder`, an absolute path string. Reply: a Repository state record or an error. The read needs the `state-read` scope.
- File diff read. Sender is a client and receiver is the server. Content: `folder`, an absolute path string, and `file path`, a path string relative to the repository root. Optional fields are `previous path`, a path string or null, and `ignore white space`, a boolean with default false. Reply: a File diff record or an error. The read needs the `files-read` scope.
- Git read. Sender is the server and receiver is Git. The server runs read-only Git queries over its command line. Git names its output fields. The server maps them to Raktar Code fields. Public Git docs: https://git-scm.com/docs.

These reads send no command and write no event.

## Errors and edge cases

- E1. The folder is not inside a Git repository. Repository state returns is repository false, branch name null, has working tree changes false, empty changed files and zero totals. File diff returns file change null, an empty patch and the truncation flag false. No error occurs.
- E2. File diff names a folder outside the allowed workspace folders. The request fails with reason `folder-not-allowed` and returns no data. Area 07 owns the allowed workspace folders.
- E3. The file has no uncommitted change or the path is absent. File diff returns file change null, an empty patch and the truncation flag false. No error occurs.
- E4. The file is binary. Added lines and removed lines are zero. The patch gives a binary-file notice with no hunks.
- E5. The patch reaches 1 MiB. The server cuts the patch and sets the truncation flag true. A shorter complete patch has the truncation flag false.
- E6. Git ignores an untracked file. The file does not appear in changed files. File diff for that file returns no change.
- E7. A file diff request omits the previous path for a renamed file. The result covers the given path alone and reports no rename.
- E8. A lock holds the Git index of the repository. Repository state read fails with reason `index-locked` and returns no data.
- E9. Repository state read fails with reason `git-failed` when Git is missing or a required Git query fails. It returns no data.
- E10. File diff treats missing Git as no change. It returns file change null, an empty patch and the truncation flag false. No error occurs. An untracked scan failure gives a partial result with the truncation flag true.

## Acceptance criteria

- A1. (B1, B2, B3, B16) Read repository state for a branch checkout and a detached checkout. Confirm the scope, is repository, repository root, branch name and no change to file content, branch, commit or staged entry.
- A2. (B4, B5, B6, B7, B8) Stage and edit one file, add an untracked path and leave another file clean. Confirm combined counts, working tree flag, relative paths, zero counts and path order.
- A3. (B9) Create a repository with no commit, stage one file and add an untracked file. Confirm the branch name and both changes.
- A4. (B10, B11, B12, B13, B16) Read a file diff for an edited file and for a rename. Confirm the scope, staged and unstaged coverage, file change fields, previous path and no change to file content, branch, commit or staged entry.
- A5. (B14, E4) Read a text diff and a binary diff. Confirm `a/` and `b/` prefixes, unified diff text, binary-file notice, no hunks and zero line counts.
- A6. (B15) Edit only white space and read the diff with ignore white space true and false. Confirm no change for true and a change for false.
- A7. (E1, E2) Read both operations for a folder that is not a repository and for a folder outside allowed workspace folders. Confirm the non-repository values and the `folder-not-allowed` error.
- A8. (E3, E6, E7) Read an unchanged path, an ignored file and a rename without previous path. Confirm no change, an absent ignored file and no rename origin.
- A9. (E5) Create a file patch over 1 MiB and one under 1 MiB. Confirm the cut and the truncation flag.
- A10. (E8, E9, E10) Lock the Git index and make Git unavailable. Confirm the `index-locked` and `git-failed` errors. Make an untracked scan fail and confirm a partial result with the truncation flag true. Confirm file diff returns no change for missing Git.

## Open questions

- Q1. Should Slice 1 include the ignore white space request field? Owner lane: spec, area 16. Blocking requirements: B10 and B15. Current default: include the optional field with default false. Status: open.
- Q2. Does area 16 need to tell a pure rename from a rename with edits? Owner lane: spec, area 16. Blocking requirements: B12 and B13. Current default: one renamed kind with line counts. Status: open.
- Q3. Which folders count as workspace folders for a read? Owner lane: spec, area 07. Blocking requirement: B1. Current default: the allowed workspace folders of projects and worktrees. Status: open.
- Q4. Should Slice 1 cap the changed file list size? Owner lane: build, area 19. Blocking requirement: B6. Current default: return the full list in Slice 1. Status: open.
