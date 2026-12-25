# 19 Git and checkpoints

## Purpose

The Git and checkpoints area reports local Git state and supplies change data for the work panel. In Slice 1 it covers repository state for one workspace folder and the change and diff data for one read-only file. Area 16 renders that data. All Git actions and checkpoints wait.

## Scope and out of scope

In scope for Slice 1:

- Repository state for one workspace folder.
- The change and diff data for one file with uncommitted changes.
- Errors for a folder that is not a repository and for a folder outside allowed workspace folders.

In scope for Slice 2:

- Repository state and file diff reads for a remote session.
- Errors for a folder or file outside the Allowed workspace folders.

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
- Saving a refreshed copy of the Git index after a read of repository state, which makes later reads faster.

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

- B1. A client reads repository state for one workspace folder with the `state-read` scope. B44 limits this read for a remote session, as a rule of Raktar Code.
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

### Slice 1 clarification: Output bounds and time limit of a Git query

- B17. Each output bound of a Git query holds for its normal output and, counted apart, for its error output. Output that is exactly as long as the bound passes.
- B18. The query for the status list of repository state has a bound of 16 MiB, which is 16,777,216 bytes.
- B19. The query for the line counts of repository state has a bound of 16 MiB.
- B20. The short queries that find the repository root and the place of the index have a bound of 1,000,000 bytes.
- B21. The query for the line counts of a file diff has a bound of 16 MiB.
- B22. The query that lists untracked files for a file diff has a bound of 16 MiB.
- B23. The query for the patch of a file diff has a bound of 1 MiB, which is 1,048,576 bytes. The server cuts a longer patch under E5. It also cuts a longer error output of this query, and the read goes on.
- B24. Each Git query of B18 to B23 has a time limit of 30 seconds. The server ends a query at this limit, and the query fails.
- B25. At output over the bound of B18 to B22, the server ends the query, and the query fails.
- B26. When a query of B18, B19 or B20 fails under B24 or B25, the repository state read fails with reason `git-error` under E9. It returns no partial list.
- B27. When the short query or the line count query of a file diff fails under B24 or B25, the read fails under E11. Its reason is `git-error`. The same holds for the query of the patch at its time limit. The read returns no data.
- B28. When the query that lists untracked files fails under B24 or B25, the read gives the partial result of E10. It holds the patch of the tracked change, or an empty patch when there is none, and the truncation flag true. The baseline sends no line counts with it. The content of file change is a build choice there.
- B29. An untracked file over 256 MiB, which is 268,435,456 bytes, stays out of the file diff. The read gives the partial result of B28.

### Slice 1 clarification: Git settings of a read

- B30. The file diff turns off every external diff program, for the patch and for the line counts. It uses the Git option `--no-ext-diff`.
- B31. The file diff turns off every text conversion, for the patch and for the line counts. It uses the Git option `--no-textconv`.
- B32. The line counts of repository state run no external diff program and no text conversion. The Git command `git diff-index` gives them in this way.
- B33. No query of the two reads runs the file system monitor of Git. The setting `core.fsmonitor` is false for each of them. The settings of a repository can name a program for it. The baseline leaves this setting in force for some queries of a file diff. For these queries this is a rule of Raktar Code, not baseline behaviour.
- B34. The server sets `safe.bareRepository` to `explicit` for each query. So Git opens no bare repository that it finds inside a project folder, and the settings of that repository do not count. Git before version 2.38 ignores this setting.
- B35. The server removes inherited variables of its own process that select a repository, such as `GIT_DIR` and `GIT_WORK_TREE`. So Git finds the repository from the folder of the read.
- B36. Git takes no optional lock for these queries, with `GIT_OPTIONAL_LOCKS` set to 0.
- B37. The patch has no color and the prefixes of B14, also when the Git settings say otherwise. It keeps the leading space of a blank context line, and it shows a submodule in the short form.
- B38. The file diff finds renames, also when the Git settings turn this off.
- B39. A clean filter of the Git settings still runs, because Git needs it to compare a file with its stored content. Git LFS uses such a filter.
- B43. Repository state lists untracked files also when the Git setting `status.showUntrackedFiles` hides them. An untracked folder gives one path. That path keeps its last `/`. With the value `all` of this setting, each file in the folder gives a path of its own.

### Slice 1 clarification: Paths of a file diff

- B40. The server reads the file path as one literal path from the repository root. The signs `*`, `?`, `[` and a leading `:` have no special meaning.
- B41. The previous path follows B40 too.
- B42. A File diff record holds one file. So a file path that names a folder gives the result of E3. The baseline returns every changed file below the folder. The app sends no such path. This is a rule of Raktar Code, not baseline behaviour.

### Slice 2: Git reads of a remote session

- B44. A remote session reads repository state only for a folder inside an Allowed workspace folder. This rule and E12 are rules of Raktar Code, not baseline behaviour. The baseline makes no check of the folder for this read.
- B45. The repository can be larger than the Allowed workspace folder. The changed files of repository state then also name files outside this folder, with their line counts. They hold no file content.
- B46. A remote session reads a file diff only for a file inside an Allowed workspace folder. The server joins the file path to the repository root and removes dot segments. It then resolves each link as in `16-work-panel-and-files.md` B45 and checks the result. The server checks a link with no target by the path that it names. When the file does not exist, the server resolves the part of the path that exists. The previous path follows the same rule. This rule and E13 are rules of Raktar Code, not baseline behaviour. The baseline checks the folder of the request and not the file path.
- B47. `16-work-panel-and-files.md` B44 says how the start folder of the server counts for a remote session.

### Slice 1 clarification: Absolute path of a file diff

- B48. The `file path` of a File diff read can also be an absolute path, as an agent gives it. The server resolves each link in this path and in the repository root, and takes the path from the root. `05-provider-engine.md` B192 says how it does this for a missing file and for another letter case on Windows. For a remote session, B46 checks the result. A relative path keeps the meaning of B40. This is a rule of Raktar Code, not baseline behaviour. The baseline takes only a path from the root.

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
- File diff read. Sender is a client and receiver is the server. Content: `folder`, an absolute path string, and `file path`, an absolute path string or a path string from the repository root. Optional fields are `previous path`, a path string or null, and `ignore white space`, a boolean with default false. Reply: a File diff record or an error. The read needs the `files-read` scope.
- Git read. Sender is the server and receiver is Git. The server runs read-only Git queries over its command line. Git names its output fields. The server maps them to Raktar Code fields. Public Git docs: https://git-scm.com/docs.

These reads send no command and write no event.

## Errors and edge cases

- E1. The folder is not inside a Git repository. A folder that does not exist gets the same replies. Repository state returns is repository false, branch name null, has working tree changes false, empty changed files and zero totals. File diff returns file change null, an empty patch and the truncation flag false. No error occurs.
- E2. File diff names a folder outside the allowed workspace folders. The request fails with reason `folder-not-allowed` and returns no data. Area 07 owns the allowed workspace folders.
- E3. The file has no uncommitted change or the path is absent. File diff returns file change null, an empty patch and the truncation flag false. No error occurs.
- E4. The file is binary. Added lines and removed lines are zero. The patch gives a binary-file notice with no hunks.
- E5. The patch is longer than 1 MiB. The server cuts it at 1 MiB and sets the truncation flag true. A patch of up to 1 MiB is complete, and its truncation flag is false.
- E6. Git ignores an untracked file. The file does not appear in changed files. File diff for that file returns no change.
- E7. A file diff request omits the previous path for a renamed file. The result covers the given path alone and reports no rename.
- E8. A lock holds the Git index of the repository. Repository state read fails with reason `index-locked` and returns no data.
- E9. Repository state read fails with reason `git-error` when Git is missing or a required Git query fails. It returns no data. B26 states the bounds and the time limit.
- E10. File diff treats missing Git as no change. It returns file change null, an empty patch and the truncation flag false. No error occurs. An untracked scan failure gives a partial result with the truncation flag true. B28 and B29 state this partial result.
- E11. A query of File diff fails under B27, or Git reports an error for it. The read fails with reason `git-error` and returns no data. The diff view of `16-work-panel-and-files.md` shows the error message and no diff, as in E10 there.
- E12. A remote session asks for repository state of a folder outside the Allowed workspace folders. The read fails with reason `folder-not-allowed` and returns no data. This check comes before E1 and before any Git query, so the reply does not tell if the folder exists.
- E13. A remote session names a file path or a previous path outside the Allowed workspace folders for a file diff. A link that leads outside counts too, with or without a target. The read fails with reason `path-outside-folder` and returns no data. The reply does not tell if the file exists or has a change. It names no resolved path and no target of a link. The diff view of `16-work-panel-and-files.md` shows the error message and no diff, as in E10 there.
- E14. An absolute `file path` leads to a file outside the repository of `folder`. The read fails with reason `path-outside-repository` and returns no data. The diff view of `16-work-panel-and-files.md` shows the reason and no diff. For a remote session, E13 comes first. This is a rule of Raktar Code, not baseline behaviour.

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
- A10. (E8, E9, E10) Lock the Git index and make Git unavailable. Confirm the `index-locked` and `git-error` errors. Make an untracked scan fail and confirm a partial result with the truncation flag true. Confirm file diff returns no change for missing Git.
- A11. (B17, B18, B19, B20, B26, E9) Use a stand-in for the Git program that writes an exact number of bytes. Give the status list query 16,777,216 bytes and then one byte more. Give the line count query of repository state the same two sizes. Give the short path queries 1,000,000 bytes and then one byte more. Repeat each case with the same size on the error output. Check that the exact size passes in each case. Check that the larger case ends the query and fails with `git-error` under E9. Check that the read returns no partial list.
- A12. (B21, B22, B23, B27, B28, B29, E5, E10, E11) Repeat the stand-in for the file diff read. Give the line count query and the untracked list query 16,777,216 bytes and then one byte more. Give the patch query 1,048,576 bytes and then 1,048,577 bytes. Add an untracked file of 268,435,456 bytes and then one file of 268,435,457 bytes. Check that the 1,048,577 byte patch is cut at 1,048,576 bytes with the truncation flag true. Check that the 1,048,576 byte patch is complete with the truncation flag false. Check that a longer error output of the patch query is cut and the read goes on. Check that a patch query with an error exit fails with `git-error` under E11 and returns no data. Check that the one-file diff view shows the reason and no diff. Check that the line count query over its bound fails with `git-error` under E11 and returns no data. Check that an untracked list over the bound gives the partial result of E10. Check that it holds the patch of the tracked change and the truncation flag true, with no line counts. Check that the 268,435,456 byte file is in the diff and the 268,435,457 byte file is out. Check that the larger file gives the partial result of B28.
- A13. (B24, B25) Use a stand-in Git that runs past 30 seconds for each query. Check that the server ends the query at 30 seconds and that the query fails. Run the timeout case for the status list, line counts, short queries, untracked list and patch. Use a stand-in Git that writes one byte over each bound of B18 to B22. Check that the server ends each query and that the query fails.
- A14. (B30, B31, B32, B33, B34, B35, B36) Set repository settings that name a program for external diff, text conversion and the file system monitor. Let each program write a mark file when it runs. Run both reads. Read the patch and the line counts of the file diff. Check that neither read runs any of the programs. Plant a bare repository inside the project folder and check that Git does not open it. Record the environment of each query and check `safe.bareRepository` is `explicit`. Set `GIT_DIR` and `GIT_WORK_TREE` for the server to another repository. Check that both reads use the folder of the request. Record the environment of each query and check `GIT_OPTIONAL_LOCKS` is 0. Check that no query takes an optional lock. Do not hold the index lock here, because E8 covers that case.
- A15. (B37, B38, B39, B43) Set `color.ui` to always, `diff.noprefix` to true, `diff.mnemonicPrefix` to true, `diff.suppressBlankEmpty` to true, `diff.submodule` to log and `diff.renames` to false. Set a clean filter that writes a mark file. Change a file with a blank context line, a submodule and a rename. Check that the patch has no color and has `a/` and `b/` prefixes. Check that it keeps the leading space of a blank context line and shows the submodule in the short form. Check that it finds the rename. Check that the clean filter ran. Set `status.showUntrackedFiles` to `no`. Check that repository state lists an untracked file and one path for an untracked folder. Set it to `all` and check one path for each file of the folder.
- A16. (B40, B41, B42, E3) Change the files `b[1].txt` and `b1.txt` and read a diff of `b[1].txt`. Check that the result holds only `b[1].txt`. On systems that allow the names, add files with `*`, `?` and a leading `:` and check each path reads as one literal path. Rename a file with a special sign and pass its previous path. Check that the previous path follows B40. Read a diff for a folder with two changed files. Check that it returns the result of E3 with no change. On Windows leave out names that Windows does not allow.
- A17. (B44, B45, B46, E12, E13) Use a project in a subfolder of a larger repository. Read repository state of the project folder from a remote session. Confirm changed files outside the subfolder give line counts and no content. Ask for a file diff of a changed file and of an untracked file outside the subfolder. Confirm both get `path-outside-folder` and no data. Repeat both diffs from the local desktop session and confirm the contents. Ask for repository state of a folder outside every project from the remote session. Confirm `folder-not-allowed` and no data. Put a link to a folder outside every project into the project, and on Windows a directory junction. Ask for the diff of a file behind it from the remote session. Confirm `path-outside-folder`, no data, no resolved path and no target. Do the same with a link to a missing file outside every project. Ask for the diff of a deleted file in the project and confirm the patch.
- A18. (B47) Start the server in the home folder with no project for it. Ask for repository state of the start folder from a remote session. Confirm `folder-not-allowed` and no data. Ask for a file diff in the start folder and confirm `folder-not-allowed`. Add a project with the start folder as its workspace root. Repeat both reads from the remote session and confirm they succeed.
- A19. (B48, E14) Use a project whose workspace root is a subfolder of a repository. Read a file diff by the absolute path of a changed file. Check the diff. Use a project whose workspace root is a link to a repository. Read a file diff by a path through this link and by the real path. Check that both give the same diff. Delete a file of the repository. Read its diff by its absolute path. Check the removed lines. Read a file diff of a file outside the repository. Check the reason `path-outside-repository`. On Windows, read a file diff by a path in capital letters. Check the diff.

## Open questions

- Q1. Should Slice 1 include the ignore white space request field? Owner lane: spec, area 16. Blocking requirements: B10 and B15. Current default: include the optional field with default false. Status: answered.
- Q2. Does area 16 need to tell a pure rename from a rename with edits? Owner lane: spec, area 16. Blocking requirements: B12 and B13. Current default: one renamed kind with line counts. Status: answered. Answer: no. B12 and B13 give one kind with line counts.
- Q3. Which folders count as workspace folders for a read? Owner lane: spec, area 07. Blocking requirement: B1. Current default: the allowed workspace folders of projects and worktrees. Status: answered. Answer: the baseline makes no check of the folder for repository state. The local desktop session keeps the baseline, with no check of the folder. A remote session follows B44. E2 holds for File diff.
- Q4. Should Slice 1 cap the changed file list size? Owner lane: build, area 19. Blocking requirement: B6. Current default: return the full list in Slice 1. Status: answered. Answer: Slice 1 has no limit on the number of files. B18 and B19 bound the output.
