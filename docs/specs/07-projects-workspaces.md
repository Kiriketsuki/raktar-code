# 07 Projects and workspaces

## Purpose

The projects and workspaces area gives one local project a home folder. It gives every thread of that project a root workspace path. It checks project folder paths on the desktop app and on the server. It also shows the welcome gate with the simple provider ready check step.

## Scope and out of scope

In scope for Slice 1:

- One local project folder per project.
- Adding a project from a local folder path.
- The project record fields that Slice 1 uses.
- The workspace root of a project and of its threads.
- Project folder path checks on the desktop app and on the server.
- Known workspace folders for file reads and file diffs.
- The welcome gate on a first-run workspace.
- The simple provider ready check step in the welcome gate.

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
- The welcome completion record waits for a later part of `07-projects-workspaces.md`.
- Saved local interface state belongs to `14-interface-state-and-sync.md`.
- Project rename, removal, pin and archive wait for a later part of this area and `09-sidebar-and-threads.md`.
- Project settings and shared settings scopes wait for `15-settings-and-preferences.md`.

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

## Actors

- Person. User at the desktop app who adds a project and reads the welcome gate.
- Desktop app. Client that checks folder paths and shows the welcome gate.
- Client. Program that speaks the wire protocol. It reads projects and sends the project create command.
- Server. One environment process. It checks and stores workspace roots and sends the startup report.
- Local ACP agent. Local provider executable that the ready check tests through area 06.
- Outside system. Operating system filesystem.

## Terms

This spec uses the terms of [00-overview.md](00-overview.md). It adds the shared term Known workspace folder there. It also uses these local terms.

- Workspace root. The absolute local folder path that a project stores as its home folder.
- Explicit relative path. A path equal to `.` or `..`, or one that starts with `./`, `../`, `.\` or `..\`.
- Startup project. The project that the server creates for its start folder during startup.
- Startup thread. The empty thread that the server creates under the startup project during startup.
- Startup report. The server report of its start folder, startup project and startup thread.

## Behaviour

### Project folder and record

- B1. A client adds a local project with a project create command. The command needs the `state-operate` scope.
- B2. A project has a title and a workspace root. The desktop app sets the title from the last folder name of the path.
- B3. The server stores the workspace root as an absolute path. It expands a leading home marker to the user home folder.
- B4. The server resolves a relative path against its working folder. It removes trailing separators and resolves dot segments.
- B5. The desktop app trims outer white space on a typed path. It resolves an explicit relative path against the open project workspace root. It refuses that path when no project is open.
- B6. The desktop app refuses a Windows-style path when the target environment platform is not Windows.
- B7. When the create command asks for a missing folder, the server creates it and its missing parents. The path must resolve to a directory.
- B8. Adding a folder that matches an active project workspace root opens that project. The desktop app sends no create command.
- B9. The server refuses a create command when another active project holds the same workspace root. On Windows, path comparison ignores letter case and accepts either separator.
- B10. A created project starts active with its title, workspace root, creation time and update time. Its deleted time is null.
- B11. Project records reach clients in the catalog snapshot and catalog updates of area 02.

### Root workspace path and known workspace folders

- B12. In Slice 1 a thread has no worktree. Every thread runs in the workspace root of its project.
- B13. A turn whose workspace root is missing or not a directory fails with an error that names the folder. The turn uses no other folder.
- B14. A known workspace folder is a project workspace root or a folder inside one. The server resolves symlinks before it checks the folder.
- B15. A file read or a file diff for a folder outside the known workspace folders fails with reason `folder-not-allowed`. It returns no data.

### Welcome gate

- B16. The desktop app shows the welcome gate before the home view when a workspace needs setup as B17 defines. It waits for local settings, the catalog, provider records and the startup report.
- B17. A workspace needs setup when it holds no project and no thread. It also needs setup when it holds only the startup project and the unused startup thread.
- B18. The startup project counts only when the server created it on this start and its root matches the start folder. The startup thread counts only when the server created it on this start. The startup thread has no run, no user message and no active work.
- B19. The welcome gate skips when the workspace holds any other project or thread. The app opens as normal.
- B20. The welcome gate owns only the home route. A direct route to settings or a thread opens the app as asked.
- B21. The welcome gate shows the provider record of the local ACP agent from area 06. It shows the name, status, message, version and sign-in status.
- B22. While no ready check has finished, the welcome gate shows a checking note.
- B23. The primary start action is enabled only when the local ACP agent provider record has status ready.
- B24. While no provider is ready, the welcome gate offers a start without an agent action. That action leaves the gate and opens the home view.
- B25. The primary start action leaves the welcome gate and opens the home view.
- B26. A provider record update from area 06 changes the welcome gate without a reload.

## States and transitions

Project states in Slice 1:

- Active. The project appears in the project list and its workspace root serves its threads.
- A new project becomes active on create through the project create command. Project removal waits for a later part of this area.

Welcome gate states:

- Pending. The desktop app waits for local settings, the catalog and the startup report.
- Welcome. The gate shows the provider ready check step.
- App. The gate lets the app view render.
- Settings Recovery. The desktop app cannot read local settings and the gate offers Retry.
- Connection Recovery. No startup evidence arrives within four seconds and the gate offers Reload.

Allowed transitions:

- Pending to Welcome when the workspace is first-run.
- Pending to App when the workspace holds any other project or thread.
- Welcome to App when the person selects start or start without an agent.
- Pending to Settings Recovery when the local settings read fails.
- Pending to Connection Recovery after four seconds without startup evidence.
- Settings Recovery to Pending when the person selects Retry.
- Connection Recovery to Pending on reload.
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
- Startup project: project id, optional. Present when the server has a startup project.
- Startup project created: boolean, optional. Present with the startup project.
- Startup thread: thread id, optional. Present when the server has a startup thread.
- Startup thread created: boolean, optional. Present with the startup thread.

## Messages and protocols

- Project create command. Sender is a client and receiver is the server. Content: command id, project id, title, workspace root and an optional create folder flag with default false. Reply: the Project record or an error. The command needs the `state-operate` scope and follows repeat safety in `03-durable-state.md`.
- Project read. Sender is a client and receiver is the server through the catalog snapshot and updates of `02-wire-protocol.md`. This area adds no read message.
- Startup report. Sender is the server and receiver is the desktop app at server startup. Content: the Startup report fields. The report has no reply. Field names belong to Raktar Code.
- Provider record read and update. These messages belong to `06-provider-onboarding.md`. The welcome gate reads provider records and applies provider record updates.

This area drives no outside protocol. Area 06 drives the Agent Client Protocol. Docs: https://agentclientprotocol.com/.

## Errors and edge cases

- E1. The folder path is empty or white space only. The desktop app sends no command and adds no project.
- E2. The folder path is a Windows-style path on a non-Windows environment. The app shows an error notice and adds no project.
- E3. The folder path is an explicit relative path and no project is open. The app shows an error notice and adds no project.
- E4. A folder picker returns a non-Windows path whose last name ends in white space. The app shows an error notice and adds no project.
- E5. The folder is missing and the create folder flag is false. The server refuses the command and adds no project.
- E6. The path exists but is not a directory. The server refuses the command and adds no project.
- E7. The server cannot create the missing folder. The server refuses the command and adds no project.
- E8. A create command names a workspace root held by another active project. The server refuses the command and adds no project.
- E9. On Windows, the path is inside a WSL network share. The server refuses the command with a message about WSL environments.
- E10. The folder holds only repository worktree metadata and is not a checkout. The server refuses the command with a message that asks for a worktree folder.
- E11. A turn starts when the workspace root is missing or not a directory. The turn fails with a missing workspace error that names the folder.
- E12. A file read or file diff names a folder outside the known workspace folders. It fails with reason `folder-not-allowed` and returns no data.
- E13. The desktop app cannot read its local settings. The welcome gate shows a recovery notice with Retry and does not show the app.
- E14. Startup evidence does not arrive within four seconds. The welcome gate shows a recovery notice with Reload.
- E15. The local ACP agent provider record is not ready. The gate shows its status and message and disables the primary start action. The start without an agent action stays available.

## Acceptance criteria

- A1. (B1, B2, B10, B11) Add a folder with a normal path. Confirm the scope, title, active record fields and catalog entry.
- A2. (B3, B4) Add paths with a home marker, trailing separators and dot segments. Confirm absolute normalized workspace roots.
- A3. (B5, E1, E3) Try an empty path and a relative path with no open project. Confirm no command and no project. Confirm the relative path error notice. Try a relative path with an open project and confirm its root.
- A4. (B6, E2, E4) Try a Windows path on a non-Windows environment and a picked path ending in white space. Confirm error notices and no project.
- A5. (B7, E5, E6, E7) Add a missing folder with and without the create flag, a file path and an uncreatable folder. Confirm creation and refusals.
- A6. (B8, B9, E8, E9, E10) Add a folder already held by an active project and a case or separator variant on Windows. Add a WSL share path and a folder that holds only worktree metadata. Confirm open, refusal and messages.
- A7. (B12, B13, E11) Run a thread turn and confirm its folder is the project workspace root. Remove the folder and start a turn. Confirm the missing workspace error.
- A8. (B14, B15, E12) Read a file diff for the root, a subfolder and a folder outside the project. Confirm access and `folder-not-allowed`.
- A9. (B16, B17, B18, B19, B20) Start on a new state home and with a startup project, an existing project and a direct route. Confirm gate show and skip.
- A10. (B21, B22, B23, B24, B25, B26, E15) Open the welcome gate with checking, ready and not ready records. Confirm fields, live updates, start enablement and both start actions.
- A11. (E13, E14) Fail the local settings read and delay startup evidence past four seconds. Confirm both recovery notices and their actions.

## Open questions

- Q1. Does Slice 1 save a welcome completion record? Owner lane: spec, area 07. Blocking requirement: B16. Current default: no record. The gate shows again on a later start of a workspace that needs setup. Status: open.
- Q2. What maximum length should a project title have? Owner lane: build, area 07. Blocking requirement: B2. Current default: no fixed limit in Slice 1. Status: open.
