# 07 Projects and workspaces

## Purpose

The projects and workspaces area gives one local project a home folder. It gives every thread of that project a root workspace path. It checks project folder paths on the desktop app and on the server. It also shows the welcome gate with the simple provider ready check step.

## Scope and out of scope

In scope for Slice 1:

- One local project folder per project.
- Adding a project from a local folder path.
- The add step for a local folder on the empty home view.
- The project record fields that Slice 1 uses.
- The workspace root of a project and of its threads.
- Project folder path checks on the desktop app and on the server.
- Allowed workspace folders for workspace writes and file diffs.
- The welcome gate on a first-run workspace.
- The simple provider ready check step in the welcome gate.
- The letter tile that stands for the icon of a project.

In scope for Slice 2:

- The allowed workspace folders of a remote session.
- The welcome gate over several environments, and the saved mark that the gate is done.
- The add step for a project on another environment, with a typed path.

Waiting after Slice 1 in this area:

- Watched folders, also called tracked folders, wait for a later part of `07-projects-workspaces.md`.
- Repository identity and repository grouping wait for a later part of `07-projects-workspaces.md` and `19-git-and-checkpoints.md`.
- Worktrees, base refs and multi-repository task folders wait for a later part of `07-projects-workspaces.md`.
- Worktree sweep belongs to `19-git-and-checkpoints.md`.
- Setup commands and project scripts wait for a later part of `07-projects-workspaces.md`.
- Terminal execution belongs to `17-terminals-and-previews.md`.
- Approved host commands wait for a later part of `07-projects-workspaces.md`.
- Approval cards belong to `12-requests-and-approvals.md`.
- Clone flows, full import, history scan, import selection and outside history import wait for a later part of `07-projects-workspaces.md`.
- Saved local interface state belongs to `14-interface-state-and-sync.md`.
- Project rename, removal, pin and archive wait for a later part of this area and `09-sidebar-and-threads.md`.
- More parts of the add step wait for a later part of `07-projects-workspaces.md`. They are the list of sources and the list of folders with its call. A setting for the first folder of the path field waits for a later part of `15-settings-and-preferences.md`.
- Seven more ways to add a project wait for a later part of `07-projects-workspaces.md`. They are the sidebar, the draft project picker, the command palette, the settings page, the import list, a dropped folder and the command line.
- A thread with no project waits for a later part of `07-projects-workspaces.md`.
- An icon that a person chooses and an icon from an image file wait for a later part of `07-projects-workspaces.md`. That part states where the file can be and its bounds.
- Project settings and shared settings scopes wait for `15-settings-and-preferences.md`.
- The control that turns a disabled agent on in the welcome gate waits for a later part of `07-projects-workspaces.md`.

Outside this area:

- Provider detection, model list and the ready check logic belong to `06-provider-onboarding.md`.
- Install and sign-in flows belong to `06-provider-onboarding.md`.
- Provider connect flows beyond the ready check step wait for later parts of `06-provider-onboarding.md`.
- The settings entry to provider onboarding belongs to `15-settings-and-preferences.md`.
- The sidebar list of projects and threads belongs to `09-sidebar-and-threads.md`.
- Repository state and repository change computation belong to `19-git-and-checkpoints.md`.
- File access, preview and diff rendering belong to `16-work-panel-and-files.md`.
- Thread records, runs and turns belong to `03-durable-state.md` and `04-orchestration-core.md`.
- WSL and remote environments belong to `18-environments-and-access.md`.
- Place, time and close of a notice belong to `08-desktop-shell-and-frame.md` B49 and B50.

## Actors

- Person. User at the desktop app who adds a project and reads the welcome gate.
- Desktop app. Client that checks folder paths and shows the welcome gate.
- Client. Program that speaks the wire protocol. It reads projects and sends the project create command.
- Server. One environment process. It checks and stores workspace roots and sends the startup report.
- Local ACP agent. Local provider executable that the ready check tests through area 06.
- Git. Outside tool that serves repository metadata over its command line.
- Outside system. Operating system filesystem.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It uses the shared term Allowed workspace folder defined there. It also uses these local terms.

- Workspace root. The absolute local folder path that a project stores as its home folder.
- Explicit relative path. A path equal to `.` or `..`, or one that starts with `./`, `../`, `.\` or `..\`.
- Startup project. The project that the server creates for its start folder during startup.
- Startup thread. The empty thread that the server creates under the startup project during startup.
- Startup report. The server report of its start folder, startup project and startup thread.
- Letter tile. A small coloured square with one or two signs of the project title. It stands for the icon of the project.

## Behaviour

### Project folder and record

- B1. A client adds a local project with a project create command. The command needs the `state-operate` scope.
- B2. A project has a title and a workspace root. The desktop app sets the title from the last folder name of the path. A network share with no folder gives the name of the share. Another path with no folder name, such as the root of a drive, gives the path itself as the title. This is baseline behaviour.
- B3. The server stores the workspace root as an absolute path. It expands a leading home marker to the user home folder.
- B4. The server resolves a relative path against its working folder. It removes trailing separators and resolves dot segments.
- B5. The desktop app trims outer white space on a typed path. It resolves an explicit relative path against the open project workspace root. It refuses that path when no project is open.
- B6. The desktop app refuses a Windows-style path when the target environment platform is not Windows.
- B7. When the create command asks for a missing folder, the server creates it and its missing parents. The path must resolve to a directory.
- B8. Adding a folder that matches an active project workspace root opens that project. The desktop app sends no create command.
- B9. The server refuses a create command when another active project holds the same workspace root. On Windows, path comparison ignores letter case and accepts either separator.
- B10. A created project starts active with its title, workspace root, creation time and update time. Its deleted time is null.
- B11. Project records reach clients in the catalog snapshot and catalog updates of area 02.

### Root workspace path and allowed workspace folders

- B12. In Slice 1 a thread has no worktree. Every thread runs in the workspace root of its project.
- B13. A turn whose workspace root is missing or not a directory fails with an error that names the folder. The turn uses no other folder.
- B14. An allowed workspace folder follows the definition in `00-overview.md`. The server resolves symlinks before it checks the folder. It resolves a directory junction of Windows in the same way.
- B15. A file diff allows a folder inside an allowed workspace folder, including the server start folder. A folder outside the set fails with reason `folder-not-allowed` and returns no data. For a remote session, `16-work-panel-and-files.md` B44 limits the start folder.
- B27. In Slice 1 a workspace file write requires a folder inside a project workspace root.

### Slice 1 clarification: Startup project and allowed workspace folders

- B28. The server that the desktop app starts creates no startup project and no startup thread. Only a server that a person starts from the command line can create them for its start folder. In the baseline, an environment variable can change this for the desktop app. This slice leaves that variable out. A start from the command line waits for `18-environments-and-access.md`, so Slice 1 has no startup project and no startup thread.
- B29. The root of a file system, of a drive or of a network share is no allowed workspace folder. This holds also when it is the workspace root of a project. Such a project adds no allowed workspace folder at all. For the local desktop session, the server start folder is an exception. It counts under B15 also when it is such a root.

### Welcome gate

- B16. The desktop app shows the welcome gate before the home view when a workspace needs setup as B17 defines. In Slice 2 it does not show with the mark of B54. It waits for local settings, the catalog, live environment data and the startup report. The four seconds of E14 start when the app has read its local settings.
- B17. A workspace needs setup when it holds no project and no thread. It also needs setup when it holds only the startup project, with no thread or the unused startup thread.
- B18. The startup project counts only when the server created it on this start and its root matches the start folder. The startup thread counts only when the server created it on this start. The startup thread has no run, no user message and no active work.
- B19. The welcome gate skips when the workspace holds any other project or thread. The app opens as normal.
- B20. The welcome gate owns only the home route. Each other route, such as settings or a thread, opens as asked.
- B21. When available, the welcome gate shows the provider record of the local ACP agent from area 06. It shows the name, status, message, version and sign-in status.
- B22. While no ready check has finished, the welcome gate shows a checking note.
- B23. The primary start action is enabled only when the local ACP agent provider record has status ready.
- B24. While no provider is ready, the welcome gate offers a start without an agent action. That action leaves the gate and opens the home view.
- B25. The primary start action leaves the welcome gate and opens the home view.
- B26. A provider record update from area 06 changes the welcome gate at once, with no action of the person.

### Slice 1 clarification: Limits of the inputs

- B30. The table of input limits in Data gives the bounds of this area that no other rule states.
- B31. The server checks an input against its bound before it uses the input. An input outside its bound has the result in the table, and the server changes nothing else.
- B32. An input with no maximum length or with the entry None has no bound of its own, as in the baseline.
- B33. A project title has at most 1,000 characters and a workspace root has at most 4,096 characters, both after the trim. The server counts the path as the client sends it, before B3 expands the home marker. This is a rule of Raktar Code, not baseline behaviour. The baseline has no bound for them.

### Slice 1 clarification: Project icon

- B34. In Slice 1 the icon of each project is its letter tile. The tile stands before the project title in the top bar of `08-desktop-shell-and-frame.md` and in the picker of `10-thread-creation-and-composer.md` B38. A place with no project title shows no tile. A thread row of `09-sidebar-and-threads.md` shows no project icon yet. The baseline shows this tile for each project that has no icon.
- B35. The app makes the letter tile from the project title. In Slice 1 the server looks for no icon file and sends no icon, so Slice 1 states no bound for such a file. In the baseline, a chosen icon or an icon from an image file takes the place of the tile.
- B36. The letter tile shows two signs in capital form. A sign is a digit or a letter with its accents. A word of the title is a run of such signs, and each other character ends a word. This is baseline behaviour. For a script that joins several letters into one sign, the place of the cut is a build choice.
- B37. The first sign of the tile is the first sign of the first word. The second sign is the next digit in this word. With no such digit, it is the first sign of the last word. With no such digit and one word only, it is the last sign of this word. This is baseline behaviour.
- B38. When the first sign is a Chinese, Japanese or Korean character, the tile shows this character alone. These are the Unicode scripts Han, Hiragana, Katakana and Hangul. When the title is one single sign that joins several letters, the tile shows this sign alone. A title with no letter and no digit shows two fixed letters. This is baseline behaviour. The choice of the two letters is a build choice.
- B39. The colour of the letter tile comes from the project title. The same title has the same colour after each start and on each device. Letter case and outer white space do not change it. This is baseline behaviour. The set of colours and the way to choose one are build choices.
- B40. The letter tile adds no screen reader text, because the title stands beside it. This is baseline behaviour.

### Slice 1 clarification: Add step

- B41. The add step adds a project from a local folder. The control of `08-desktop-shell-and-frame.md` B44 opens it. The step has a path field, an add button and a button for the folder dialog of the operating system. The add button sits at the end of the path field. This is baseline behaviour.
- B42. The path field starts with the home marker, so it names the home folder of the person. The field has the keyboard focus when the step opens. This is baseline behaviour. In the baseline, a setting can name another folder. `15-settings-and-preferences.md` has no such setting yet, so this part waits.
- B43. The add button shows while the path field holds a path. A text is a path when it starts with the home marker, a slash, `./`, `../`, `.\` or `..\`. When the platform of the environment is Windows, a text with a drive letter or a network share counts too. The add button adds the folder of this path, and Enter in the field does the same. B5 to B9 hold for it. The app sends the create command with the create folder flag on, so B7 creates a missing folder. This is baseline behaviour.
- B44. The person chooses one folder in the folder dialog, and the app adds it at once with no more step. A cancel changes nothing. While the dialog is open, its button is disabled. This is baseline behaviour. E18 says what happens when no dialog opens. In the baseline, the dialog starts at the folder part of the path in the field, up to its last separator. Slice 1 leaves this part out, so the operating system chooses the first place of the dialog.
- B45. After success the step closes, and the app opens a draft of the new project under `08-desktop-shell-and-frame.md` B45. When a project already has the folder, B8 holds, and the app opens the newest thread of that project. It opens a draft when the project has no thread or when this thread left the active list. `08-desktop-shell-and-frame.md` B42 says how a thread counts. This is baseline behaviour.
- B46. When the app or the server refuses a folder, the app shows an error notice. The notice says that the app added no project, and it gives the reason. The step stays open and keeps its path. E4, E6 to E10, E16 and the folder dialog case of E2 name the cases. One more case is a folder from the folder dialog in a session without the scope `state-operate`, when no project has this folder. E1, E3 and a typed text of E2 give no notice in this step, because B43 and B47 stop them before the add. This is baseline behaviour.
- B47. The add button is disabled while the environment is not connected, and in a session without the scope `state-operate`. It is also disabled while the field holds an explicit relative path and no project is open. Enter has no effect while the button is disabled or does not show. Without the scope, the button says that this connection cannot add projects. For the relative path, a note in the step says that such a path needs an open project. This is baseline behaviour.
- B48. In the baseline the add step is a part of the command palette. In Slice 1 it stands outside of the command palette, and its place is a build choice. The step moves into the command palette when that part of `08-desktop-shell-and-frame.md` comes. The person leaves the step with Escape, with a back control or with a press outside of the step. Nothing changes then. This is baseline behaviour. In the baseline, Escape and the back control lead to the list of sources, and an empty path field does so too. This part waits with the list of sources.
- B49. Before the add, the step tells the person when the folder of a typed path does not exist yet. A note says that the app creates this folder, and the words of the add button say it too. Both show only while the add button is enabled. This is baseline behaviour. The app of the baseline knows it from the list of folders below the path field. In this app the way in which the app learns it is a build choice. The app can look at the local file system, because this note shows for the local environment only, as B58 says. This way ends when the list of folders comes.
- B50. After the first project, Slice 1 has no control that adds another project. It has no control that removes a project either. The reason is `09-sidebar-and-threads.md` B1, because its list shows the threads of one project.

### Slice 1 clarification: Parts of the welcome gate

- B51. While the local agent is on and not ready, its row in the welcome gate has a control that opens the providers page. The page shows the form of `15-settings-and-preferences.md` B206. When the person closes the settings screen, the gate shows again. B26 then shows the new state of the agent. This is baseline behaviour. What stands behind the settings screen here is a build choice.
- B52. The parts of the welcome gate stand in one column that scrolls. The headline comes first, then the agent row, then the start actions. The primary start action is the last one. While an agent is ready, the baseline also shows a part for projects and a part for the mobile app before the start actions. Both parts wait. An empty bar at the top holds the window buttons and moves the window, as `08-desktop-shell-and-frame.md` B10 and B11 say for the top bar. This is baseline behaviour. The width and the look of the column are build choices.

### Slice 2: Welcome gate over several environments

- B53. In Slice 2, the workspace of B17 holds the projects and threads of each environment that is on. The gate waits for the first catalog of each of them. An environment that is away after three failed attempts, or that has a blocking failure, does not hold it up. E14 holds for this wait too. The startup project and the startup thread of B18 count for the local environment only. With two or more projects or two or more threads, the gate skips at once and waits for no other data. This is baseline behaviour.
- B54. The app saves a mark on the device that the welcome gate is done. It does so when the person leaves the gate with one of its start actions. It also does so after the gate skips under B19, once the data of B16 and B53 is there. The startup report is not needed when the workspace holds two or more projects or threads. With this mark the gate never shows again on this device, also when no environment holds a project. The app then waits for its local settings only. This is baseline behaviour.
- B55. The save of the mark can fail. After a start action the gate then stays, and an error notice asks the person to try again. After a skip no notice shows, and the app opens as normal. The gate decides again at the next start of the app. This is baseline behaviour.

### Slice 2: Add step over several environments

- B56. In Slice 2 the add step can add a project to each connected environment. With more than one connected environment, the step starts with the question for the environment. It lists the connected ones by name. Pinned environments come first. The local environment comes before the others in its group. The other environments follow in the order of their names. The order stays while the list is open. An environment that loses its connection in the meantime goes out of the list. With one connected environment the step asks nothing. With none, its only control opens the Environments page. This is baseline behaviour.
- B57. After the question the step works for the chosen environment. The home marker of B42 names the home folder there, and B43 takes the platform of that environment. The create command goes to the server of that environment. The scope of B47 counts on the session of the app there. The rules of B2 to B9 govern the path. An explicit relative path needs an open project of the chosen environment under B5. The server of that environment creates a missing folder on its own machine. The app then opens a draft in that environment under B45. This is baseline behaviour.
- B58. The button for the folder dialog shows for the local environment only. This is baseline behaviour. The note of B49 shows for the local environment only too. For another environment it needs the list of folders of that server, so it waits there with this list.
- B59. When the step started with the question, Escape and the back control lead back to the question. A second Escape leaves the step. This is baseline behaviour with one difference, because the list of sources waits. In the baseline this list stands between the two.

## States and transitions

Project states in Slice 1:

- Active. The project appears in the project list and its workspace root serves its threads.
- A new project becomes active on create through the project create command. Project removal waits for a later part of this area.

Welcome gate states:

- Pending. The desktop app waits for local settings, the catalog, live environment data and the startup report.
- Welcome. The gate shows the provider ready check step.
- App. The gate lets the app view render.
- Settings Recovery. The desktop app cannot read local settings and the gate offers Retry.
- Settings Retry. The desktop app runs another local settings read and the gate disables Retry.
- Connection Recovery. No startup evidence arrives within four seconds and the gate offers Reload.

Allowed transitions:

- Pending to Welcome when the workspace is first-run and the device holds no mark of B54.
- Pending to App when the workspace holds any other project or thread.
- Pending to App when the device holds the mark of B54.
- Welcome to App when the person selects start or start without an agent.
- Pending to Settings Recovery when the local settings read fails.
- Pending to Connection Recovery after four seconds without startup evidence.
- Settings Recovery to Settings Retry when the person selects Retry.
- Settings Retry to Settings Recovery when the read fails.
- Settings Retry to Pending when the read succeeds.
- Connection Recovery to Pending when the person selects Reload.
- Provider record states come from `06-provider-onboarding.md`.

## Data

### Project record

This spec uses the Project record of `03-durable-state.md`. Slice 1 fills these fields.

- Project id: text, required, visible. Unique identifier.
- Title: text, required, visible. Non-empty text after trim.
- Workspace root: path text, required, visible. Absolute normalized folder path.
- Created at and updated at: timestamps, required, visible.
- Deleted at: timestamp or null, required, visible. Null in Slice 1.

Other project fields wait for later parts.

### Startup report

All fields are visible to the desktop app.

- Start folder: path text, required. The folder from which the server starts.
- Start folder name: text, required, visible. Last folder name of the start folder.
- Startup project: project id, optional. Present when the server has a startup project.
- Startup project created: boolean, optional. Present with the startup project.
- Startup thread: thread id, optional. Present when the server has a startup thread.
- Startup thread created: boolean, optional. Present with the startup thread.

### Slice 1 clarification: Input limits

| Input | From | Bound | Outside the bound |
|:---|:---|:---|:---|
| Project create: command id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Project create: project id | Client | 1 to 256 characters after the trim, as `02-wire-protocol.md` B189 states. | Fails with `invalid-request`. |
| Project create: title | Client | 1 to 1,000 characters after the trim. | Fails with `invalid-request`. |
| Project create: workspace root | Client | 1 to 4,096 characters after the trim. | Fails with `invalid-request`. |
| Number of projects | Client | None | No refusal. |

## Messages and protocols

- Project create command. Sender is a client and receiver is the server. Content: command id, project id, title, workspace root and an optional create folder flag with default false. Reply: the Project record or an error. The command needs the `state-operate` scope and follows repeat safety in `03-durable-state.md`.
- Project read. Sender is a client and receiver is the server through the catalog snapshot and updates of `02-wire-protocol.md`. This area adds no read message.
- Startup report. Sender is the server and receiver is the desktop app at server startup. Content: the Startup report fields. The report has no reply. Field names belong to Raktar Code. It arrives on the environment profile stream of `02-wire-protocol.md`.
- Provider record read and update. These messages belong to `06-provider-onboarding.md`. The welcome gate reads provider records and applies provider record updates.
- Git command line. Sender is the server and receiver is Git. The server runs Git commands to check project folders and read project metadata. Git names its output fields. Public Git docs: https://git-scm.com/docs.

This area speaks no outside RPC protocol. Area 06 drives the Agent Client Protocol. Docs: https://agentclientprotocol.com/.

## Errors and edge cases

- E1. The folder path is empty or white space only. The desktop app sends no command and adds no project.
- E2. The folder dialog returns a Windows-style path for an environment whose platform is not Windows. The app shows an error notice and adds no project. A typed text of this kind is no path under B43, so the add button does not show.
- E3. The typed path is an explicit relative path and no project is open. The add button is disabled, or it does not show under B43. In both cases a note in the step gives the reason under B47. The app adds no project.
- E4. The folder dialog returns a non-Windows path whose last name ends in white space. The app shows an error notice and adds no project.
- E5. The folder is missing and the create folder flag is false. The server refuses the command and adds no project.
- E6. The path exists but is not a directory. The server refuses the command and adds no project.
- E7. The server cannot create the missing folder. The server refuses the command and adds no project.
- E8. A create command names a workspace root held by another active project. The server refuses the command and adds no project.
- E9. On Windows, the path is inside a WSL network share. The server refuses the command with a message about WSL environments.
- E10. The folder holds only repository worktree metadata and is not a checkout. The server refuses the command with a message that asks for a worktree folder.
- E11. A turn starts when the workspace root is missing or not a directory. The turn fails with a missing workspace error that names the folder.
- E12. A file diff names a folder outside the allowed workspace folders. It fails with reason `folder-not-allowed` and returns no data.
- E13. The desktop app cannot read its local settings. The welcome gate shows a recovery notice with Retry. Retry starts a new read and stays disabled until the read finishes. The form of this notice is a build choice. A missing file of local settings is no error, and the app starts with the default values. The saved drafts and views of `14-interface-state-and-sync.md` E11 are other data, and the gate does not wait for them.
- E14. The catalog, live environment data or the startup report does not arrive within four seconds. The welcome gate shows a recovery notice with a Reload control. When the person selects it, the notice goes away and the gate is Pending again. The app opens its connection again and reads the local settings, the catalog and the startup report again. The four seconds start again too. How the app does this is a build choice. So is the form of this notice.
- E15. The local ACP agent provider record is not ready. The gate shows its status and message and disables the primary start action. The start without an agent action stays available. B51 gives the control that opens the form of the agent.
- E16. The environment is not connected when the app adds a folder. The app shows an error notice and adds no project.
- E17. A create command carries a project id that an active or a deleted project already has. The server refuses the command and changes no project. `03-durable-state.md` B18 holds for a repeat of this command. This is baseline behaviour. The error has the tag `conflict`, as a build choice.
- E18. The operating system opens no folder dialog. On Linux, for example, the desktop service for it can be missing. The app adds no project. The step stays open and keeps its path, so the person can still type a path and add the project. This is baseline behaviour. The app also shows an error notice in the form of B46, with this reason. The notice is a rule of Raktar Code, not baseline behaviour.

## Acceptance criteria

- A1. (B1, B2, B10, B11) Add a folder with a normal path. Confirm the scope, title, active record fields and catalog entry. On Windows, add the root of a drive. Check that the title is the path. Add a network share with no folder. Check that the title is the name of the share.
- A2. (B3, B4) Add paths with a home marker, trailing separators and dot segments. Confirm absolute normalized workspace roots.
- A3. (B5, E1, E3) Try an empty path and a path that starts with `./`, with no open project. Confirm no command and no project. Confirm the disabled add button and its note for the relative path. Try a relative path with an open project and confirm its root.
- A4. (B6, E2, E4) Use a stand-in for the folder dialog. Choose a Windows-style path for an environment whose platform is not Windows. Confirm an error notice and no project. Choose a path whose last name ends in white space, for the same environment. Confirm the same result.
- A5. (B7, E5, E6, E7) Add a missing folder with and without the create flag, a file path and an uncreatable folder. Confirm creation and refusals.
- A6. (B8, B9, E8, E9, E10) Add a folder already held by an active project and a case or separator variant on Windows. Add a WSL share path and a folder that holds only worktree metadata. Confirm open, refusal and messages.
- A7. (B12, B13, E11) Run a thread turn and confirm its folder is the project workspace root. Remove the folder and start a turn. Confirm the missing workspace error.
- A8. (B14, B15, B27, E12) Read a file diff for a project root, a subfolder, the server start folder and a folder outside them. Confirm access and `folder-not-allowed`. Try a workspace file write outside the project root and confirm refusal.
- A9. (B16, B17, B18, B19, B20) Start on a new state home with a startup project and an existing project. Start again with a startup project that has no thread and with a route other than the home route. Confirm gate show and skip.
- A10. (B21, B22, B23, B24, B25, B26, E15) Open the welcome gate with checking, ready and not ready records. Confirm fields, live updates, start enablement and both start actions.
- A11. (E13, E14) Fail the local settings read and delay startup evidence past four seconds. Confirm both recovery notices and their actions. Select Reload with no evidence. Check that the notice goes away. Check that it shows again after four seconds. Select Reload again and let the evidence arrive. Check that the gate leaves Pending with no notice.
- A12. (B28) Start the desktop app on a new state home. Check that the catalog holds no project and no thread. Check that the startup report names no startup project and no startup thread.
- A13. (B14, B15, B29) Add a project with the root of a drive or of the file system as its workspace root. Start the server in another folder. Check that a file diff in this root and in a folder inside it fails with `folder-not-allowed`. Check that a file content read of a remote session fails the same way in both folders. Start the server at such a root and check that the local desktop session reads a file diff there. On Windows, use a directory junction in a project that leads to a folder outside as the folder of a file diff. Check that it fails with `folder-not-allowed`.
- A14. (B30, B31, B32) Add many projects. Check that the server takes them.
- A15. (B30, B31) For each row with a size, a length, a count or a character set, send two values. Send one at the bound and one a step outside it. Check that the first one passes. Check that the second one has the result of its row and that nothing else changes.
- A16. (B33) Create a project with a title of 1,000 characters and of 1,001 characters. Do the same with a workspace root of 4,096 characters and of 4,097 characters. Check that each longer value gets `invalid-request` and creates no project and no folder. The path at the bound passes this check and can still fail under E5 to E7.
- A17. (B34, B35, B36, B37, B38, B39, B40) Add projects with the titles of this check and open a thread in each one. Check the signs of the letter tile in the top bar. `Harbor` shows `HR`, `harbor lights` shows `HL`, `Harbor Light Works` shows `HW` and `map7 tools` shows `M7`. `élan-vital` shows `ÉV` and `q` shows `QQ`. A title that begins with a Chinese character shows this character alone. The title `क्त` joins two letters in one sign, and the tile shows this sign alone. A title of three hyphens shows the two fixed letters. Add a project with the title `harbor`. Check the same signs and the same colour as for `Harbor`. Start the app again and check the same colours. Put an image file with the name `icon.png` in one project folder. Check that its tile stays the same. Check that the tile adds no screen reader text of its own.
- A18. (B41, B42, B43, B44, B45, B48) Use a new state home for each folder of this check, and leave the welcome gate first. A test can use a stand-in for the folder dialog. Open the add step from the empty home view. Check a path field with the home marker, an add button and a button for the folder dialog. Check that the path field has the keyboard focus. Check that the add button sits at its end. Press Escape. Check that the empty home view shows. Check that no project exists. Do the same with the back control and with a press outside of the step. Open the step again. Type the path of a folder and press Enter. Check that the project exists, that the step is closed and that a draft of the project is open. Do the same with the add button. Open the folder dialog. Check that its button is disabled while the dialog is open. Cancel the dialog and check that nothing changes. Open the dialog again and choose a folder in it. Check that the app adds this folder with no more step. Type the path of a missing folder and add it. Check that the folder exists and that the project has it.
- A19. (B43, B47, B49, E1, E3) Use a new state home, leave the welcome gate and open the add step. Empty the path field. Check that no add button shows and that Enter has no effect. Do the same with a text that is no path. With an environment whose platform is not Windows, do the same with a path that has a drive letter. Type a path that starts with `./`. Check that the add button is disabled, that Enter has no effect and that a note gives the reason. Type `..` alone. Check that no add button shows and that the same note stays. Type the path of a missing folder. Check that a note and the words of the add button say that the app creates it. Type the path of a folder that exists. Check that the note is gone and that the words of the add button no longer say that the app creates the folder. End the connection. Check that the add button is disabled. Use a session without `state-operate`. Check that the add button is disabled and gives the reason.
- A20. (B45, B46, B50, E2, E4, E16, E18) Use a new state home, leave the welcome gate and open the add step. A test can use a stand-in for the folder dialog. With an environment whose platform is not Windows, choose a folder of E4 and then a Windows-style path. Check for each one an error notice with the reason and no new project. Check that the step stays open with its path. Let the server refuse a path in each case of E6 to E10. Check the same result. End the connection and choose a folder. Check the same result. Use a session without `state-operate` and choose a folder. Check the same result. In a test, open the add step while a project exists. Add the folder of this project. Check that the app sends no create command and opens the newest thread of this project. Do the same for a project with no thread, and for a project whose newest thread left the active list. Check that a draft opens in both cases. Check that the app shows no control for a second project and none that removes a project. Use a new state home again, leave the welcome gate and open the add step. Let the system open no folder dialog. Press the button for it. Check an error notice with this reason and no new project. Check that the step stays open with its path. Type the path of a folder and press Enter. Check that the app adds this folder.
- A21. (B26, B51, E15) Use a new state home with no executable for the local agent. Check that the agent row has the control. Select it. Check that the providers page shows the form of the local agent. Type the path of a local agent, press Enter and wait for the ready check. Close the settings screen. Check that the gate shows again. Check that the row shows a ready agent. Check that the row has no such control.
- A22. (B52) Open the welcome gate in a window of 400 by 360 logical pixels. Scroll the column. Check that the start actions come last. Check that the primary start action is the last one. Drag the window at the top edge of the gate. Check that the window moves.
- A23. (E17) Create a project with the id of an active project. Check that the command gets `conflict` and that no project changes. Send this command again with the same command id. Check that it gets the same refusal. Delete a project in the store of the test. Create one with its id. Check that this command gets `conflict` too.
- A24. (B16, E13, E14) Use a new state home, so that a workspace needs setup. Start with no file of local settings. Check that the welcome gate shows. Write a valid file of local settings and take the right to read it away. Start again. Check the recovery notice with Retry. Give the right back, hold back the live environment data and start again. Check the recovery notice with Reload after four seconds. Let the data arrive. Check that the notice goes away.
- A25. (B17, B19, B53) Use a local environment with no project and a second environment with one project. Take the mark of B54 away before each start of this check. Start the app. Check that no gate shows. Delete this project in the store of the test and start again. Check that the gate shows. Stop the server of the second environment and start again. Check the recovery notice of E14 after four seconds. Check that the gate shows after the third failed attempt.
- A26. (B54, B55) Use a new state home. Start the app and check the gate. Leave it with the start without an agent action. Start the app again. Check that no gate shows. Take the mark away and add a project. Start the app two times. Between the two starts, delete the project in the store of the test. Check that no gate shows at the second start. Take the mark away and start again with no project in the store of the test. Let the save of the local settings fail and select a start action. Check an error notice. Check that the gate stays. Let the save work and select the action again. Check that the gate goes away. Take the mark away and add a project. Let the save fail and start the app. Check that the app opens with no notice. Delete the project in the store of the test and start again. Check that the gate shows.
- A27. (B56, B58, B59) Connect a second environment and open the add step from the project picker. Check a list with both environments and the local one first. Pin the second one. Check that the open list keeps its order. Open the step again. Check that the pinned one stands first. Choose the second environment. Check a path field and no button for the folder dialog. Press Escape. Check that the question shows. Choose the local environment. Check that the button for the folder dialog shows. End the connection of the second environment and open the step again. Check that the path field shows at once.
- A28. (B43, B47, B57) Use a second environment on a machine with another platform. Choose it in the add step. Type a path under its home marker that does not exist there. Add it. Check that the folder exists on that machine and not on this one. Check that a draft in that environment opens. Use a session with no `state-operate` there. Check that the add button is disabled and says that this connection cannot add projects.

## Open questions

- Q1. Does Slice 1 save a welcome completion record? Owner lane: spec, area 07. Blocking requirement: B16. Current default: no record. The gate shows again on a later start of a workspace that needs setup. Status: answered. Answer: not in Slice 1. In Slice 2 the app saves the mark of B54.
- Q2. What maximum length should a project title have? Owner lane: build, area 07. Blocking requirement: B2. Current default: no fixed limit in Slice 1. Status: answered. Answer: 1,000 characters under B33.
