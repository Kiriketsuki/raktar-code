# Read Git state and one file

Use `Git.system()` to find Git on the server search path.
Use `Git.at(executable)` for a trusted installation.
Keep this choice outside the request.

Provide `raktar_git.GitHost` at the host boundary.
Grant the package the capabilities of `raktar_host` and allow its native calls.
The Git package declares no native symbols.

## Requests

The server checks the scope before each read.
It supplies a `Workspace` with the absolute request folder, session kind, project roots and optional server start folder.

- For `state-read`, call `git.repository_state(workspace)`.
  A local session needs no folder grant for this operation.
  A remote session needs a project root.
  The result lists changes for the whole repository, including paths outside a nested project.
- For `files-read`, call `git.file_diff(workspace, request)`.
  Both sessions need a folder grant.
  Only the local session can use the start folder as a grant.
  The server must pass the start folder separately from project roots.

Supply `DiffRequest.file_path` as a literal name from the repository root or as an absolute path.
For a rename, supply `previous_path` too.
If a rewrite hides a staged rename, Git compares the committed source with the working file.
If the index drops a file that remains on disk, Git compares it with its committed content.
An untracked file that reuses a rename source counts as a separate addition.

The default comparison includes white space.
With `ignore_white_space`, a change to white space alone gives an empty diff.
Git can keep a nearby blank line in a hunk that also changes content.
The counts include each line that Git shows as added or removed.
For both file names, a remote read checks the repository path and its resolved target against the project roots.
Use `ReadError.reason()` to send a refusal without a path or Git diagnostic.

## Limits

Each query has 30 seconds and a separate byte limit for each output stream.

| Query | Bytes per stream | Result on overflow |
| --- | ---: | --- |
| Repository and index paths, branch, commit and settings | 1,000,000 | The read fails. |
| Status, index entries, line counts and deleted names on Windows | 16,777,216 | The read fails. |
| Untracked files | 16,777,216 | The read keeps only the tracked patch. |
| Patch | 1,048,576 | The read cuts each stream separately. |

A patch cut sets `is_truncated`.
Excess diagnostics alone leave the patch complete.
A failed untracked scan or an untracked file larger than 256 MiB gives a partial result.
It has `is_truncated` set and no `file_change`.
A missing Git executable gives an empty file diff and a repository state error.
