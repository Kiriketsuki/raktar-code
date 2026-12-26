# Changelog

This file lists the notable changes in each release of Raktar Code.

## 0.2.0

### What is new

- Open the desktop app on Windows and Linux with an automatic local server and live workspace status (#308, #228, #459, #707).
- Restore your Linux window frame, window size and maximized state across restarts, and open the native folder chooser (#707, #718).
- Follow the system 12 hour or 24 hour clock format on Linux (#728).
- Start the local server on Windows with no flashing console window (#175).
- Fit the main window inside the free screen area on first start (#566).
- Bring the running window to the front when you start the app a second time (#516, #753).
- Move through the app with the top bar, home screen, dialogs, menus and status notices (#383, #450, #313).
- Browse and switch conversations in the sidebar or narrow-window overlay (#412, #529).
- Follow the welcome screen until a local coding agent is ready (#538).
- Add projects from local folders during setup or at any time (#491, #227).
- Navigate every control with the keyboard and see a clear focus highlight (#606).
- Read short hints on icon buttons and copy the cause text from an error notice (#633).
- Scroll the conversation, sidebar and message field with scroll bars or the keyboard (#576, #652).
- Start unsent drafts from the sidebar, keep draft text across restarts and undo a discarded draft (#490, #422, #561, #360, #622).
- Send your first message from a draft to start a conversation (#547, #534).
- Rename, delete and retire conversations from the app (#630, #232, #607).
- Pick the model and permission mode directly below the message field (#552, #579).
- Queue, edit and remove follow-up messages while an agent is working (#625, #602).
- Steer an active run with a new message while earlier cut work folds cleanly (#621, #608, #628).
- Stop a run, trigger an emergency stop and change permission mode during a run (#558, #528, #157).
- See live activity status on conversation rows as agents work (#454, #539).
- Read streamed replies with headings, lists, tables, links, file references and code blocks (#413, #393, #350, #445, #638).
- Select and copy text across several blocks in a conversation (#680).
- Inspect tool runs, changed file names and declined tool calls right in the conversation (#560, #556, #644).
- Fold tool groups and finished runs to keep long conversations easy to scan (#577).
- Approve or decline agent requests with clear reasons, and decline waiting requests when you send a new message (#520, #677, #666, #609, #483).
- See a clear failure notice in the conversation when a run fails (#582).
- Load older messages on demand as you scroll up in long conversations (#623, #302).
- Open files in the work panel with tabs, file preview and text selection (#470, #533, #675, #428).
- Open a single-file diff in the work panel straight from a conversation tool row (#594, #613, #429, #137).
- Search settings and view or change keyboard shortcuts in the settings screen (#480, #693, #658, #187, #194, #153).
- Configure local agents, display names and ready checks on the providers settings page (#531, #328, #218, #115).
- Apply saved settings to running agents without restarting, and reset a broken settings file from the app (#627, #642, #254, #207, #212).
- Keep sensitive agent environment variables out of plain settings records (#241).
- Run local coding agents with live turns, approvals, tool output and clean process cleanup (#97, #118, #215, #226, #229, #138, #184, #636).
- Recover in-flight conversations cleanly when the local server restarts (#461).
- Use the machine name automatically when no environment display name is set (#697).
- Restrict local workspace access to allowed project folders (#255, #399).
- Download ready-to-run packages for Windows x64 and Linux x64 (#532, #719).

### What we repaired

- End a turn cleanly instead of hanging when the agent cancels on its own while text is still arriving (#766).
- Cancel any waiting approval request cleanly before stopping the agent on a normal server shutdown (#764).
- Keep your reading place steady when live updates arrive while older conversation history is loading (#760).
- Bring the running window to the front on a second start under Linux Wayland when the launcher passes an activation token (#753).
- Show bold, italic and monospace code text on Linux by picking installed text and code fonts at startup (#752).
- Refuse network paths and invalid paths outside a local project folder on every operating system (#749).
- Stop commands and late replies from crossing between different servers when the server address changes (#746).
- Ignore repeated key events from a held key on Linux X11 so one long press does not repeat an action (#745).
- Keep scrolling and redraws fast in long conversations with thousands of rows (#741, #717, #424).
- Handle trailing non-ASCII spaces safely when editing message tables (#738).
- Show the actual cause in the error window when app startup fails (#744).
- Clear stale conversation data after a local server identity change (#720, #700).
- Ask for a real worktree folder when a picked folder holds only worktree metadata, and keep note height steady (#736).
- Keep the conversation scroll position steady when rows change during a text selection drag (#716).
- Display table cells that contain escaped vertical bars accurately (#724).
- Strip the WSL suffix from Linux host display names (#730).
- Make selected text in conversations easier to read (#723).
- Mark only the broken provider unavailable when one provider setting is invalid (#671).
- Keep shifted copy and paste shortcuts working and block accidental paste into a hidden message field (#705).
- Expose failure views, screen views and Windows labels accurately to screen readers (#701, #647).
- Show 0 of 0 steps cleanly when an agent sends an empty plan update (#687).
- Load older history pages reliably even with many requests or hidden rows, keeping approvals beside their tool calls (#674, #654).
- Block sending from a read-only draft and remove cleared drafts from disk (#673).
- Explain the real cause when saving fails on a full disk (#657).
- Keep streamed text grouping fast and safe across system clock jumps (#641).
- Scroll only the panel under your pointer inside the conversation view (#640).
- Stop harmless shutdown warnings from filling the logs during normal agent exit (#639).
- Tell you what to do when an agent does not know the model of an active conversation (#637).
- Show the permission mode selector below the message field for drafts and fix small chooser glitches (#634, #591).
- Clear the message field after switching to a different server identity (#635).
- Let you answer an approval request as soon as it appears (#631).
- Keep the active working timer ticking smoothly while an agent runs (#617).
- Exit the local server cleanly with code 0 on normal stop, and stop it if the desktop app exits unexpectedly (#593, #464).
- Back off before retrying a refused conversation visit update (#600).
- Jump straight to the highlighted line when opening a file preview (#581).
- Raise the running window reliably on a second start on Windows (#578).
- Show the real command text on command rows and approval cards (#573, #430).
- Take conversation last-visit times from the server consistently (#565).
- Keep server startup working even if one older run record fails to recover (#488).
- Stop started agents cleanly on Windows if the server exits during startup (#521).
- Reload agent conversation history after a server restart (#510).
- Write crash details to the app log before exit (#501).
- Open workspace files safely on ARM devices and inside cloud-synced folders (#498).
- Run the first turn automatically when you create a conversation with an opening message (#496).
- Keep the text cursor and selection visible when scrolling sideways in text fields (#482).
- Cancel pending ready checks when a provider turns off, and share one check across simultaneous requests (#460, #433).
- Resolve symbolic links before checking file edit permissions (#374).
- Deliver the complete final message when streamed text ends (#385).
- Keep agent shutdown reliable on macOS and refuse server startup when the data folder is not writable (#272, #369, #201).
- Return clear error messages on refused actions and keep agent startup updates in order (#587, #513, #507, #314).

### What to know

- Saved workspaces, drafts and settings from v0.1.0 open in 0.2.0 with no data loss.
- The Linux x64 package needs glibc 2.35 or newer and the runtime libraries in `README.md`, including `xdg-utils` for web links (#719, #752).
- Install `fonts-noto-cjk` on Linux if you read Chinese, Japanese or Korean text (#752).
- App and local server logs stand in the `logs` folder inside your app data folder (#485, #667).
- Automated engine and desktop tests cover the first-slice user steps on Windows and Linux (#463, #477).
- Automated checks run the real desktop window on Windows and Linux for startup, errors, console windows and idle connections (#737, #740, #759, #762).

### Known limits

- No macOS package exists yet, and the desktop app shows no text on macOS yet (#706).
- On Linux X11, an empty window can show for a moment at startup (#765).
- On Linux X11, resizing the window and maximizing it within 500 ms keeps the previous window size (#718).
- On Linux Wayland, starting the app again from a terminal does not raise the window. Wayland needs an activation token from a launcher (#753).
- On Linux Wayland, window size and maximized state restore on restart, while the window manager chooses the window position.
- On Linux Wayland, GNOME and KDE desktop sessions have no automated test run yet (#753).
- The Windows programs have no code signature yet, so Windows may show a warning on first run.
