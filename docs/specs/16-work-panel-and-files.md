# 16 Work panel and files

## Purpose

The work panel and files area shows the work panel and its read-only views. Slice 1 owns the panel toggle, the read-only file preview from a path reference and the one-file diff view. Area 19 supplies the File diff record.

## Scope and out of scope

In scope for Slice 1:

- The panel toggle and default shortcut.
- Per-thread panel state: open state, tabs, active tab.
- A preview tab from a path reference with optional Line target, read-only and up to 1 MiB.
- The new read of a file that a preview shows already.
- File content read request, result and errors.
- The protected server files and the network paths that the File content read refuses.
- Rendering one File diff record from 19 in a read-only one-file diff.
- Empty, loading and error views.

In scope for Slice 2:

- The files that a remote session can read and the errors for a refused path.

Waiting for a later part of `16-work-panel-and-files.md`:

- Other panel tabs and actions: reorder, close others, reopen, move to main view, maximize, resize, tab chooser and empty panel actions.
- Thread, turn, tool call, branch, commit and multi-file diffs. Full file text, hunk loading, large-file viewer, large-file copy and save actions. Slice 1 shows the first 1 MiB with a limit notice.
- The view of the change of one tool call comes with that part. The owner of that part decides if the control of `11-conversation-timeline.md` B65 then stays.
- File edit, save, editor controls, open in editor, reveal, file tree, folder browser, search, picker and breadcrumbs. Restoring the saved scroll position when a file preview opens again waits for a later part of this area.
- Review comments, annotations and line selection.
- Attachments, uploads, previews, assets and signed asset URLs.
- Documents, extraction and extra formats: image and document previews, audio, video, PDF, office, EPUB, notebooks, fonts, archives, tables and rendered Markdown.
- Preview of files that are not UTF-8 text, including legacy text encodings and binary data.

Waiting for another spec or area:

- Saved work panel local state: `14-interface-state-and-sync.md`.
- Thread, turn and checkpoint views, branch, commit and multi-file diff data: `19-git-and-checkpoints.md` and `21-conversation-context.md`.
- Pull request review comments: `20-pull-requests-and-issues.md`. Composer attachments: `10-thread-creation-and-composer.md`.
- Diff settings: `15-settings-and-preferences.md`. Preview tabs: `17-terminals-and-previews.md`. File pickers: `08-desktop-shell-and-frame.md`.
- Other tabs: pull request and issue (`20`), subagent (`13`), linked thread (`18`), companion thread (`21`), workflow and queue (`23`).

Outside this area:

- Allowed workspace folders and project workspace roots: `07-projects-workspaces.md`.
- Repository state, Changed file, File change and File diff data: `19-git-and-checkpoints.md`.
- Wire envelopes, scopes, error tags and `files-read`: `02-wire-protocol.md`.
- Main window, route, top bar and sidebar frame: `08-desktop-shell-and-frame.md`.
- Saved local interface state: `14-interface-state-and-sync.md`.
- Which text is a path reference: `11-conversation-timeline.md` B53 to B59.
- No outside protocol runs in this area.

## Actors

- Person. User who toggles the work panel and reads previews and one-file diffs.
- Desktop app. Client that draws the panel, preview and one-file diff.
- Client. Program speaking the wire protocol that reads files.
- Server. Process that reads files from disk.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It uses Work panel, Work panel tab, Path reference, File preview, Allowed workspace folder, File change, File diff and Primary modifier. It adds these local terms.

- Work panel toggle. Control for panel show and hide.
- File preview tab. Tab showing the read-only file preview.
- One-file diff view. Tab rendering one File diff record.
- File content read. Client request for one file as text.
- Protected server file. A file of the server that the File content read never returns. B55 names these files.
- Network path. A path that starts with two separators, such as `\\server\share\a.md`. B58 and B60 give its forms.
- Line target. Optional line number in a path reference.

## Behaviour

### Work panel toggle and tabs

- B1. The app shows the work panel toggle in the thread view header with a project open.
- B2. Its tooltip names its purpose and the effective shortcut.
- B3. The default toggle binding is primary modifier plus Alt plus B.
- B4. The toggle shows or hides the panel. Its pressed state follows the open state.
- B5. With no project open the toggle is disabled and the shortcut does nothing.
- B6. Each thread keeps its open state, tabs and active tab. Area 14 owns saved state. In Slice 1 this state lasts until the app quits. The baseline keeps it after a restart too, and this part waits.
- B7. Hiding the panel keeps its tabs and active tab. Showing it restores both.
- B8. Slice 1 tab kinds are the file preview tab and the one-file diff tab.
- B9. With no tabs the panel shows an empty state and no file content. The tab chooser waits.
- B10. A tab shows title and close control. A preview title is the last path segment. A diff title names the diff view. The look of the tabs, of the empty panel and of the headers is a build choice.
- B11. Closing a tab removes it. Closing the active tab selects its neighbor or the last remaining tab.
- B12. Closing the last tab hides the panel and keeps no tabs.
- B13. With focus outside a terminal, the close window shortcut closes the active panel tab. While the panel stays hidden or has no tab, the shortcut does nothing, so a hidden tab stays. A held key closes one tab only. While a menu, a list or a dialog is open, this shortcut and the shortcut of the toggle do nothing. This is baseline behaviour.

### Path reference and file preview

- B14. A path reference names a file path and an optional Line target.
- B15. Activating it opens the panel and adds or activates one preview tab for that path.
- B16. A thread has one preview tab per path. A later reference activates it and updates the Line target.
- B17. Opening a preview sends the File content read. The preview shows loading while the reply waits.
- B18. The preview shows returned text read-only with line numbers and highlighting.
- B19. A Line target centers and marks that line after load. A line past the end moves to the last line.
- B20. A truncated read shows returned text and a first-1-MiB limit notice.
- B21. Text is selectable. Copy contents copies loaded text when not truncated and not empty.
- B22. The preview has a word wrap toggle. Word wrap starts on under default settings.
- B23. A read error that opens the error view shows the reason and no text. A workspace path also shows the folder path. The error view shows the attempted path when the error carries a resolved path.

### File content read

- B24. A client reads file contents with the File content read request. It names `folder` and `file path` and needs `files-read`.
- B25. The reply returns `file path`, `contents`, `size in bytes`, `is truncated` and optional `is read only`.
- B26. `folder` is an Allowed workspace folder. A relative `file path` resolves against it. A link that resolves to a local host file outside `folder` reads it with `is read only` true when the read succeeds. In Slice 2, B43 to B50 limit this rule for a remote session.
- B27. A `file path` may be an absolute host path or home marker path. The read uses that host file. In Slice 2, B43 to B50 limit this rule for a remote session.
- B28. `contents` holds up to 1 MiB of UTF-8 text. `is truncated` is true past 1 MiB and `size in bytes` is the full size.
- B29. The read changes no file and returns no text for a directory, special file, binary file or failed read.

### One-file diff view

- B30. The view renders one File diff record from [19-git-and-checkpoints.md](19-git-and-checkpoints.md). It adds no fields and computes no diff.
- B31. The view shows loading while the File diff read waits.
- B32. The file header shows path, change kind, line counts and copy path. A rename shows `previous path`. Copy path copies the file path. The copied path has the separators of the operating system of the environment, also when the app runs on another system. This is baseline behaviour.
- B33. The view parses `patch` into hunks with old and new lines, context, added and removed lines and highlighting.
- B34. The one-column layout is default. A control switches between one-column and split layouts.
- B35. The diff has a word wrap toggle, on by default.
- B36. The diff has an ignore whitespace toggle, on by default. It sets `ignore white space` and reads again.
- B37. The file header toggles the file body. A diff that opens from a row of the timeline shows its body open. This is baseline behaviour for the diff of one tool call. The baseline folds the files in each of its other diff views by default, and those views wait.
- B38. With `file change` null and empty `patch`, the view shows a no net changes note.
- B39. With `is truncated` true, the view shows hunks and a notice. Shown changes are incomplete and totals include all changes.
- B40. A binary file has zero line counts and a binary-file notice in `patch`, with no hunks. The view shows it.
- B41. When the view cannot parse `patch`, it shows raw text and a format note. The note says the patch has an unsupported format or a parse failure.
- B42. The diff view allows no edit, comment or annotation control.

### Slice 2: Files that a remote session can read

- B43. A remote session reads a file only inside the Allowed workspace folders. B43 to B50 and E21 to E23 are rules of Raktar Code, not baseline behaviour. In the baseline, a remote session with the scope `files-read` reads every text file that the account of the server can read. It refuses a relative path that leaves the folder, a path to a protected server file and a network path outside the folder. E6 and E7 state these cases, and they hold for every session.
- B44. For a remote session, the start folder of the server is no Allowed workspace folder by itself. It can be the home folder of the person. It counts when it is the workspace root of a project or lies inside one. `07-projects-workspaces.md` B28 says which server can create a startup project.
- B45. The server resolves each link in the path before the check. A directory junction of Windows is a link too. The server resolves each Allowed workspace folder in the same way. The resolved file must lie inside an Allowed workspace folder. This can be another folder than the `folder` of the request. A relative path that leaves `folder` fails under E6, also when it leads into another Allowed workspace folder.
- B46. The limit holds for each form of `file path`: a relative path, an absolute host path and a home marker path. The path as written is the full path before the server resolves its links.
- B47. For a remote session, the `folder` of the request must be an Allowed workspace folder. The local desktop session has no such check, as in the baseline. The server makes this check before it looks at the `file path`.
- B48. The limit holds for the file that the server opens. A link that changes between the check and the read gives no file outside the folders.
- B49. The reply to a refused path does not tell if the file exists. It names no resolved path and no target of a link. An absolute host path or a home marker path that is outside the folders as written gets the reply of E21. This holds with or without a link in it, unless the link leads to a file inside the folders. It also holds when the server cannot resolve the path. A link inside a folder that leads outside gets the reply of E22, with or without a target.
- B50. The kind of the session counts, not the address of the client. A remote session on the server machine has the same limit.
- B51. The local desktop session keeps B24 to B29 without a change.

### Slice 1 clarification: Place and size of the work panel

- B52. The work panel stands at the right side of the thread view, beside the chat. It is 540 logical pixels wide. When the chat would then get less than 360 logical pixels, the panel gives way and gets narrower. This is baseline behaviour.
- B53. In a window of 980 logical pixels or less, the panel lies over the chat at the right side of the window. The rest of the window gets dim. The panel takes 42 percent of the window, but at least 320 and at most 448 logical pixels. In a window less than 760 logical pixels wide, it takes 88 percent and at most 384 logical pixels. On Windows and Linux it starts below the top bar, so the window buttons stay free. On macOS it starts at the top edge of the window, because the window buttons stand at the left there. Escape and a press outside the panel hide it under B7. The panel keeps its tabs and its open state when the window crosses 980 logical pixels. This is baseline behaviour.

### Slice 1 clarification: What a one-file diff shows

- B54. The header of the one-file diff view says that the view shows the changes of the file since the last commit. When the file has no such change, the note of B38 says this in words. While the toggle of B36 is on, the note also says that the view leaves white space out. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Protected server files

- B55. A protected server file is a file of one of three kinds. The first kind is each file directly in the state home whose name holds the ending of the file name of the state database. It covers the database, the files of its write-ahead journal and a copy that a person put beside it. The state home lock counts too. The second kind is each file in a folder where the server keeps its secrets, at any depth, also a half written one. A file with a value record of `15-settings-and-preferences.md` B189 is one. The third kind is each entry of the folder `/dev/fd` on macOS. Such an entry opens a file that the server holds open, and macOS does not tell its real path. This is baseline behaviour.
- B56. After the check of B59, the server resolves each link in the path. Then it checks the resolved path against B55. It resolves the state home in the same way. So the rule holds for a relative path, an absolute host path and a home marker path. It also holds for a path with a link, with another letter case on Windows or with a short file name of Windows. It holds for every session. The read fails under E6. This is baseline behaviour.
- B57. No other file of the state home is a protected server file. The log files, the settings file, the environment identity and the owner runtime record are none. The local desktop session reads them like each other host file. B43 limits a remote session. This is baseline behaviour.

### Slice 1 clarification: Network paths

- B58. A network path starts with two separators. Each of the two is a slash or a backslash. So `\\server\share\a.md` and `//server/share/a.md` are network paths. The rule is the same on Windows, Linux and macOS. A path of the request that starts with `\\?\` or `\\.\` is a network path too, also when it leads to a local file. This is baseline behaviour.
- B59. The server compares a network path with `folder` before it makes any file system call for it. It removes the parts `.` and `..` first, and it opens the path that remains. On Windows the compare ignores the letter case and takes a slash and a backslash as equal. A network path inside `folder` reads. Each other network path fails under E6, and the server does not contact its host. Windows can send the sign-in data of the person to such a host. A home marker path counts as a network path when the path of the home folder is one. This is baseline behaviour.
- B60. A link can lead a relative path to a network path outside `folder`. The server resolves the path and `folder`, and compares the two results. The read then fails under E7. This is baseline behaviour. Some system calls of Windows put `\\?\` before a resolved path. The baseline gets a resolved path with no such prefix, so the prefix does not count here. A resolved path `\\?\C:\a.md` is local. A resolved path `\\?\UNC\server\share\a.md` is a network path.
- B61. A drive letter of Windows can stand for a network share. A path with such a letter, as in `Z:\a.md`, is no network path. So an absolute host path on this drive reads. A relative path reads too when `folder` is on this drive. A link in a local folder that leads to this drive fails under E7. The reason is that Windows resolves the letter to the network path of the share. This is baseline behaviour. B43 to B50 limit a remote session.
- B62. Linux and macOS can mount a network share at a local folder. A path in such a folder is no network path, also after the server resolved its links. Its files read like local files. This is baseline behaviour. B43 to B50 limit a remote session.

### Slice 1 clarification: Forms of a path and files with no text

- B63. On Windows, the path `/c` and each path that starts with `/c/` name the drive C. The same holds for each other letter. So `/c/notes/a.md` is `C:\notes\a.md`. Some command shells that agents use on Windows write a path in this form. This is baseline behaviour. Inside WSL, the baseline also reads a path with a Windows drive. This part waits with the WSL servers of `18-environments-and-access.md`. On Windows, each other path that starts with one slash or one backslash names no drive. It is an absolute host path, and it starts at the root of the drive of `folder`. This choice of the drive is a rule of Raktar Code, because the agent works in this folder. The baseline takes the drive of the server process.
- B64. A file is no text when the bytes that the read returns hold a zero byte or are not valid UTF-8. A character that the limit of 1 MiB cuts does not count, and `contents` leaves it out. `contents` holds no byte order mark. This is baseline behaviour.

### Slice 1 clarification: One diff tab and its request

- B65. A thread has one diff tab. The control of `11-conversation-timeline.md` B65 for another file shows that file in the same tab. This is baseline behaviour. Each press of the control reads the diff again, so the tab never shows an old diff. This last sentence is a rule of Raktar Code, not baseline behaviour. The baseline reads again when files of the project change.
- B66. The diff view sends the folder of the thread as `folder` and the path of the changed file as `file path`. An agent can name a path from its folder. The app then puts the folder of the thread before it, so it always sends an absolute path. `19-git-and-checkpoints.md` B48 says how the server takes this path. The app reads no repository state for it. The request has no `previous path` in Slice 1. Version 1 of the protocol gives a diff one path only, and the old path of a move waits. This is a rule of Raktar Code, not baseline behaviour.

### Slice 1 clarification: Keyboard focus of the work panel

- B67. When a tab opens or becomes active, the work panel takes the keyboard focus. When the active tab closes, the focus goes to the next tab or to a control of the panel. When the last tab closes while the focus is in the work panel, the focus goes to the conversation, for example to the composer. This is baseline behaviour.
- B68. The sidebar and the work panel can both lie over the chat. One press of Escape then closes one of them. Which one closes first is a build choice.

### Slice 2: Links to a network path and paths of another system

- B69. The server looks at the target of each link before it follows the link. A target can be a network path that is not inside `folder`. The read then fails under E7, and the server makes no contact with the host of this target. B49 holds for a remote session. This holds for a relative path, an absolute host path and a home marker path. It holds for each link on the way, so for a chain of links and for a link inside the path of a target. It holds for a directory junction of Windows and for a drive letter that stands for a network share. Windows can write a target in another form, such as `\??\UNC\server\share`. This is a network path too, and `\??\C:\notes` is a local one. A drive letter that stands in the path of the request itself follows B61. This is a rule of Raktar Code, not baseline behaviour. The baseline follows the link first. Windows can then send the sign-in data of the account of the server to the host.
- B70. The server reads each path by the rules of its own operating system. B63 names the only other forms that it knows. Outside WSL, a path with a drive letter has no meaning on Linux and macOS, so it counts as a relative path there. B63 says what waits inside WSL. The read then fails when `folder` holds no file with this name. This is baseline behaviour.

### Slice 2: Session with no right to read files

- B71. In a session with no scope `files-read`, the file preview and the diff view show a note in place of the content. It says that this connection cannot read files there. The app sends no read, and the controls for a new read are off. The list of changed files and the state of the repository still show, because they need `state-read` only. A path reference and the control of a changed file still open their view, with this note in it. This is baseline behaviour.

### Slice 1 clarification: New read of an open file

- B72. The app reads the file of a preview again each time its tab comes to the front. The last text stays until the new reply arrives. When the file is gone in the meantime, the error view of B23 shows and not the last text. This is baseline behaviour. A path reference for the tab that already shows reads the file again too. When the new text arrives, the view keeps its place and its Line target. A reference with another Line target moves the view to that line, as B19 says. These last three sentences are rules of Raktar Code, not baseline behaviour.

## States and transitions

Work panel states:

- Hidden. The panel does not show. Tabs stay.
- Empty. The panel shows with no tabs.
- Open. The panel shows one or more tabs.

Work panel transitions:

- Hidden to Open on toggle, path reference or one-file diff tab. Hidden to Empty on toggle with no tabs.
- Empty to Open on path reference or one-file diff tab. Empty to Hidden on toggle.
- Open to Hidden on toggle. Tabs stay. Open to Hidden on last tab close. Open to Open on closing one of several tabs.

File preview states:

- Loading. Read waits.
- Loaded. Read returned text.
- Empty. Read returned empty text.
- Failed. Read returned error. Error view shows.

File preview transitions:

- Loading to Loaded on text. Loading to Empty on empty text. Loading to Failed on error. Loaded or Failed to Loading on new read.

One-file diff states:

- Loading. File diff read waits.
- Rendered. Header and hunks show. Truncated and binary records show a notice.
- No change. `file change` null and `patch` empty.
- Raw. View cannot parse `patch`.
- Failed. Read returned error.

One-file diff transitions:

- Loading to Rendered on parsed record with file change. Loading to No change on null file change and empty patch.
- Loading to Raw on unparsed patch. Loading to Failed on error.
- Rendered or No change to Loading on ignore whitespace toggle.

## Data

### Work panel view state

Local interface state for one thread. Area 14 owns its storage.

- `open`: boolean, required. True while panel shows.
- `tabs`: list of work panel tab, required, visible.
- `active tab`: tab reference or null, required, visible.
- File preview tab: `file path`, string, required. Optional Line target, integer.

### File content read request

- `folder`: absolute path string, required. An Allowed workspace folder. For a remote session, the server checks that it is an Allowed workspace folder, as B47 states.
- `file path`: path string, required, at most 4096 characters. Workspace-relative, absolute host or home marker path.

### File content result

All fields are visible.

- `file path`: path string, required. For a relative path it is the path from `folder`, with slashes and with no `.` or `..` part. For another path it is the path of the request.
- `contents`: string, required. UTF-8 text up to first 1 MiB.
- `size in bytes`: integer, required. File size. Full size with truncation.
- `is truncated`: boolean, required. True above 1 MiB.
- `is read only`: boolean, optional. True when a workspace-relative link resolves to a local host file outside the folder when the read succeeds.

### One-file diff view data

The view renders the File diff record of [19-git-and-checkpoints.md](19-git-and-checkpoints.md). It reads `file change`, `patch` and `is truncated`. Local controls cover layout, wrap, ignore whitespace and collapse.

## Messages and protocols

Field names belong to Raktar Code. Wire encoding, scopes and error tags belong to [02-wire-protocol.md](02-wire-protocol.md).

- File content read. Client to server. Content: `folder` and `file path`. Reply: File content result or an error. The read needs `files-read` and changes no file.
- File diff read. Client to server. The read of [19-git-and-checkpoints.md](19-git-and-checkpoints.md). The view sends `folder`, `file path`, optional `previous path` and optional `ignore white space`. Reply: File diff record or error.
- Work panel actions are local and send no message.
- No outside protocol runs in this area.

## Errors and edge cases

- E1. The file path is missing, the read fails or takes over 10 seconds. It fails with `file-access-failed` and no data. Preview shows reason, attempted path and folder path for a workspace path.
- E2. The path names a folder or a special file, such as a named pipe. The read fails with `not-a-file` and returns no data. It does not wait for data of a special file. In the baseline, the preview then opens the folder browser. The folder browser waits for a later part of this area. In Slice 1 the preview shows the error view with the reason and the attempted path. This error view is a rule of Raktar Code, not baseline behaviour.
- E3. The file is no text under B64. The read fails with `unreadable-as-text` and returns no data. The preview of such a file waits for a later part of this area. In Slice 1 the preview shows the error view with the reason and the attempted path. This error view is a rule of Raktar Code, not baseline behaviour.
- E4. The file is over 1 MiB. Read returns first 1 MiB, `is truncated` true and full `size in bytes`. Preview shows limited notice, no copy contents.
- E5. The file is empty. Read returns empty `contents`, size 0 and `is truncated` false. Preview shows empty view, no error.
- E6. The read fails with `path-outside-folder` and returns no data in three cases. A relative `file path` leaves `folder` or names `folder` itself. The `file path` is a network path outside `folder` (B59). The `file path` leads to a protected server file (B55, B56). The error view shows the reason and no attempted path.
- E7. A relative `file path` leads through a link to a network path outside `folder` (B60). The read fails with `path-resolves-outside-folder` and returns no data. For the local desktop session, the error view shows the reason and the resolved path. B49 holds for a remote session.
- E8. The read lacks `files-read`. Fails with `scope-denied` from area 02 and no data.
- E9. No Line target opens the first view at the top. A Line target past the end moves to the last line.
- E10. The File diff read fails with `folder-not-allowed` from area 19. The view shows the error message and no diff.
- E11. `file change` null and `patch` empty. View shows no net changes note. Includes whitespace-only change with ignore whitespace on.
- E12. `is truncated` true. View shows hunks and notice. Shown changes are incomplete and totals include all changes.
- E13. Binary file in File diff record. Line counts zero, binary notice in `patch`, no hunks. View shows it.
- E14. Unparsed `patch`. View shows raw text and a note that names an unsupported format or a parse failure.
- E15. The toggle fires with no project open. The control is disabled and the shortcut does nothing.
- E16. The close shortcut fires with terminal focus. The panel tab stays open.
- E17. No tabs and panel open. It shows empty state. Toggle or last tab close hides it.
- E18. Empty text hides copy contents. Truncated text waits for large-file copy and save actions.
- E19. The `file path` of a file content read is longer than 4096 characters. The read fails validation and returns no data. No other path of a read has a bound of its own. The size of one message under `02-wire-protocol.md` B5 is the only bound there.
- E20. A workspace-relative link resolves to a local host file outside the folder. The read returns the contents with `is read only` true when the read succeeds. No error occurs. In Slice 2, E22 replaces this result for a remote session when the file lies outside every Allowed workspace folder.
- E21. A remote session names an absolute host path or a home marker path that is outside the Allowed workspace folders as written. It leads to no file inside them. The read fails with `path-outside-folder` and returns no data. The error view shows the reason and no attempted path.
- E22. A remote session names a path that is inside an Allowed workspace folder as written, but a link in it leads outside all of them. The read fails with `path-resolves-outside-folder` and returns no data. The error view shows the reason and no attempted path.
- E23. A remote session names a `folder` outside the Allowed workspace folders. The read fails with `folder-not-allowed` and returns no data. The error view shows the reason and no attempted path.
- E24. The changed file lies outside the repository of the folder. The File diff read fails with `path-outside-repository` from area 19. The view shows the reason and no diff.

## Acceptance criteria

- A1. (B1, B2, B3, B4, B5, E15) One project and no project: toggle, tooltip, chord, pressed state, show, hide, disabled.
- A2. (B6, B7, B8, B9, B10, B11, B12, B13, E16, E17) Two file tabs and one diff tab. Check titles, close, active tab, last close, hide, reopen, empty state, close shortcut, terminal focus. Hide the panel with a tab in it and press the close shortcut. Show the panel. Check that the tab is still there. Open a second tab and hold the close shortcut. Check that one tab stays.
- A3. (B14, B15, B16, B17, B18, B19, B22, E9) Path references: two paths, repeat, line target, no line first open, past end. Panel, one tab per path, loading, source view, lines, highlight, wrap, centering, mark, top, clamp.
- A4. (B20, B21, E4, E5, E18) Empty, large and normal file: empty view, truncation, notice, copy contents, copy result.
- A5. (B23, B64, E1, E2, E3) Open a path reference to a missing file. Check that the error view shows the reason. Do the same with a file that the account of the server may not read. Open a reference to a folder and one to a file with a zero byte. Check that each one shows the error view with its own reason and the attempted path. On Linux and macOS, open a reference to a named pipe that no program writes to. Check that the error view shows its reason at once. Read a file that starts with a byte order mark. Check that `contents` holds no such mark.
- A6. (B24, B25, B26, B27, B28, B29, E6, E8, E19, E20) Reads. Check relative, absolute, home, large, same-host link outside folder, outside folder, missing scope, long path. Check scope, fields, size, truncation, no change, reasons. A18 and A19 cover the protected server files. A20 and A21 cover the network paths.
- A7. (B30, B31, B32, B33, B34, B35, B37, E10, E12, E13, E14) Diff rendering. Loading, header, rename, counts, copy path, hunks, lines, layout, wrap, collapse, truncation, binary, raw fallback, error.
- A8. (B36, B38, E11) White-space change with toggle off and on: request field, default, no net changes note, diff.
- A9. (B39, B40, B41, B42, E12, E13, E14) Truncated, binary and unparsed diff: notices, raw text, read-only controls.
- A10. (B43, B44, B50, E21) A remote session reads a private text file in the home folder by its full path. Try once with the scopes of the read only preset and once with the standard preset. It gets `path-outside-folder`. Repeat with the server of the desktop app, started in the home folder. Repeat with a client on the server machine.
- A11. (B51) The same read from the local desktop session returns the contents. A read through a link that leads outside the folder returns the contents too.
- A12. (B45, B48, E6, E22) A link inside a project to a text file outside every project gets the error. On Windows, a directory junction to a folder outside gives the same error. A link to a file of another project returns the contents with `is read only` true. A relative path that leaves the project and leads into another project fails with `path-outside-folder`. Outside the folders, name a link to a file of a project and check that the read returns the contents. Change a link during the read and check that no content from outside arrives. Use a project whose workspace root is a link and check that a remote session reads its files.
- A13. (B46) The home marker form of the path of A10 gets the same error as the full path.
- A14. (B47, B49, E21, E22, E23) A `folder` outside the folders gets `folder-not-allowed`, also with a `file path` outside the folders. Outside the folders, name a file that exists, a missing file and a link. Check that all three get equal replies with `path-outside-folder`. Inside a project, name a link to a file outside and a link to a missing file outside. Check that both get equal replies with `path-resolves-outside-folder`.
- A15. (B52) Open the panel in a window 1,600 logical pixels wide. Check that the panel is 540 logical pixels wide and stands beside the chat. Make the window 1,000 logical pixels wide with the sidebar shown. Check that the chat is 360 and the panel 384 logical pixels wide.
- A16. (B53) Open the panel with two tabs and make the window 950 logical pixels wide. Check that the panel lies over the chat and is 399 logical pixels wide. Check that the window buttons work. Make the window 759 logical pixels wide. Check that the panel is 384 logical pixels wide. Press Escape. Check that the panel is gone. Open it again and check both tabs. Press outside the panel. Check that it is gone. Make the window 1,600 logical pixels wide and open the panel. Check that it stands beside the chat with both tabs.
- A17. (B38, B54) Change a file and open its diff. Check that the header names the changes since the last commit. Close the tab, commit the file and open the diff again. Check that the view says in words that the file has no changes since the last commit. Close the tab, change only white space in the file and open the diff again. Check that the note also says that the view leaves white space out.
- A18. (B55, B56, E6) Use a state home inside the home folder. Read the state database by its absolute host path, by its home marker path and by a relative path with the state home as `folder`. Check that each read fails with `path-outside-folder` and returns no data. Read a file beside the database that belongs to its journal. Check the same result. Copy the database to a file beside it with `.bak` after its name. Read the copy. Check the same result. Put a link to the database into a project and read it by its relative path. Check the same result. On Windows, read the database by its path in capital letters. Check the same result. On macOS, read `/dev/fd/0`. Check the same result.
- A19. (B55, B57, E6) Save a sensitive variable. When a file holds its value record, read this file by its absolute host path. Check that the read fails with `path-outside-folder` and returns no data. Read the settings file by its absolute host path. Check that the read returns its text.
- A20. (B58, B59, E6) Use a local `folder` on Windows, Linux and macOS. Read `\\server\share\a.md` and `//server/share/a.md`. Check that each read fails with `path-outside-folder` and returns no data. Check that the server makes no file system call for these paths. On Windows, use a project on a network share. Read one of its files by its relative path and by its full network path. Check that each read returns the text. Read a full network path that leaves the project through `..`. Check that it fails with `path-outside-folder`.
- A21. (B60, B61, B62, E7) On Windows, put a link to a file of a network share into a local project. Read it by its relative path. Check that the read fails with `path-resolves-outside-folder` and returns no data. Put a link to a local file outside the project there. Check that the read returns its text with `is read only` true. Connect a drive letter to the share and read a file by its absolute host path on this drive. Check that the read returns the text. On Linux, mount a network share at a local folder and read a file there by its absolute host path. Check that the read returns the text.
- A22. (B63) On Windows, read a file of the drive C by a path in the form of `/c/notes/a.md`. Check that the read returns the text of this file.
- A23. (B53, B67, B68) Make the window 950 logical pixels wide and let an agent work. Open a path reference. Check that the work panel has the keyboard focus. Press Escape. Check that the panel is gone. Check that the run goes on. Put the focus into the composer and press Escape. Check that the app sends Stop thread. Open two path references. Close the active tab. Check that the focus is in the panel. Close the last tab. Check that the focus is in the conversation. Make the window 700 logical pixels wide. Open the work panel and then the sidebar. Press Escape. Check that one of the two closes. Press Escape again. Check that the other one closes.
- A24. (B37, B65, B66, E24) Open the diff of a changed file from its row. Check that the body is open. Open the diff of another file from its row. Check that the same tab shows this file. Change the file again and press its control. Check that the tab shows the new change. Use a project whose workspace root is a link to a repository. Open the diff of a changed file there. Check the diff. Let an agent change a file outside the repository and open its diff. Check that the view shows the reason and no diff. Use a project whose workspace root is a subfolder of a repository. Let an agent name a changed file by a path from its folder. Open its diff. Check the diff.
- A25. (B60, B61, B69, E7) On Windows, put a link to a file on a host of the network into a local project. Read it by its relative path, by its absolute path and by a home marker path. Check that each read fails with `path-resolves-outside-folder`. Check that the host got no connection from the server. Do the same with a link that leads to a second link with this target. Do the same with a directory junction. Do the same with a link to a folder of the machine that holds such a link. Read a file by a path that starts with the letter of a connected drive. Check that this read returns the text.
- A26. (B63, B70, E19) On Linux outside WSL, read the file path `C:\notes\a.md`. Check that the read fails and returns no data. Read a file path of 4096 characters. Check that the read fails under E1 and not in the validation. Read one of 4097 characters. Check that it fails validation. On Windows, start the server from a folder on another drive than the project. Read a file of the project by its path with no drive letter, so from the first backslash on. Check that the read returns its text.
- A27. (B32) Open a file diff of a thread on a Windows machine from an app on Linux or macOS. Copy the path. Check that it holds backslashes only. Do the same from Windows with a thread on a Linux machine. Check that it holds slashes only.
- A28. (B71) Use a session with the scopes `state-read` and `state-operate` only. Open a path reference. Check a note in place of the text. Open the diff of a changed file from its row. Check a note in place of the diff. Check that the server got no file content read and no file diff read. Check that the row still lists the changed files.
- A29. (B16, B19, B23, B72) Open a long file from a path reference and scroll down. Let an agent change this file. Select the reference again. Check that the new text shows and that the view keeps its place. Open another file, change the first file again and go back to its tab. Check that the last text shows until the new one arrives. Select a reference with a line for this file. Check that the view marks this line of the new text. Delete the file and select the reference again. Check that the error view shows and no old text.

## Open questions

- Q1. Should the File content read reject a folder outside the Allowed workspace folders? Owner lane: spec, areas 16 and 07. Blocking requirement: B26. Current default: no extra check. Status: answered. Answer: yes for a remote session, under B43 to B50. The local desktop session has no extra check, as in the baseline.
- Q2. Which control opens a one-file diff tab in Slice 1? Owner lane: spec, areas 16 and 11. Blocking requirement: B30. Current default: a client action names one file path. Status: answered. Answer: the control for each changed file of `11-conversation-timeline.md` B65.
- Q3. Should Slice 1 show the first 1 MiB with a limited notice for a truncated file? Owner lane: spec, area 16. Blocking requirement: B20. Current default: yes. Status: answered. Answer: yes, as B20 says.
- Q4. Should Slice 1 keep diff files collapsed by default? Owner lane: spec, area 16. Blocking requirement: B37. Current default: collapsed, as baseline. Status: answered. Answer: no, the body is open, as B37 says.
