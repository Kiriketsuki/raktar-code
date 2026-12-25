# Changelog

This file lists the notable changes in each release of Raktar Code.

## 0.2.0

### Features

- Build the desktop main window with local server startup and live environment data (#308, #228, #459).
- Open the desktop app on Linux with a window frame, placement restore, app identifier and folder dialog (#707, #718).
- Follow the system clock format on Linux (#728).
- Add the Linux x64 release package (#719).
- Start the local server with no console window on Windows (#175).
- Fit the first window into the free area of the display (#566).
- Focus the running window on a second start of the desktop app (#516).
- Add the app routes, top bar, home route views and shared dialogs, menus and notices (#383, #450, #313).
- Add the sidebar frame, overlay and thread list (#412, #529).
- Show the welcome gate until a local agent is ready (#538).
- Add the first project setup step and create projects from local folders (#491, #227).
- Add keyboard navigation and focus highlights across controls (#606).
- Show control hints and copy the reason text of a notice (#633).
- Add scroll bars and keyboard scrolling to the timeline, sidebar and composer (#576, #652).
- Add the draft route, shared text field and unsent draft rows in the sidebar (#490, #422, #561).
- Save unsent draft text and sent text locally, and discard a draft with undo (#360, #622).
- Create a thread on the first send of a draft and send messages from the composer (#547, #534).
- Rename, delete and retire threads in the desktop app and server (#630, #232, #607).
- Add the model chooser and permission mode selector in the composer (#552, #579).
- Queue, edit and remove follow-up messages while a run is active (#625, #602).
- Steer an active run with a new message and fold cut work separately (#621, #608, #628).
- Stop a run, trigger an emergency stop and change permission mode during a run (#558, #528, #157).
- Keep thread rows updated during runs and record thread visits on the server (#454, #539).
- Build the conversation timeline with streamed text, formatting marks and code blocks (#413, #393, #350, #445).
- Select text across several blocks in the timeline (#680).
- Show links and file path references in messages (#638).
- Show tool rows, changed file names and declined tool calls in the timeline (#560, #556, #644).
- Fold tool rows and completed runs in the timeline (#577).
- Show approval cards with the reason of the agent, and decline waiting requests on a new message (#520, #677, #666, #609, #483).
- Show a notice in the timeline when a run fails (#582).
- Load older thread history pages in the timeline (#623, #302).
- Add the work panel with tabs, file preview and text selection (#470, #533, #675, #428).
- Open a one-file diff in the work panel from a timeline row (#594, #613, #429, #137).
- Add the settings screen with search and keyboard bindings settings (#480, #693, #658, #187, #194, #153).
- Add the providers page with the local agent form and display name (#531, #328).
- Apply saved settings to a live agent worker and reset a rejected settings file from the app (#627, #642, #254, #207, #212).
- Store sensitive agent environment variables outside plain settings events (#241).
- Check local agent readiness, models and version in the server (#218, #115).
- Run local ACP agents with session start, turns, approvals, tool outputs and process tree stop (#97, #118, #215, #226, #229, #138, #184, #636).
- Recover runs in flight when the server restarts (#461).
- Use the machine name when no environment display name is set (#697).
- Start the local server in the home folder with allowed workspace paths (#255, #399).
- Save local server logs and failed agent start steps in the app logs folder (#485, #667).

### Bug Fixes

- Show the cause text in the error window when startup fails (#744).
- Drop old thread data after a server identity change (#720).
- Ask for a worktree folder when a folder holds only worktree metadata, and keep timeline note height (#736).
- Keep the timeline scroll position steady when rows change during a drag (#716).
- Read message table cells with escaped bars from the parser (#724).
- Remove the WSL mark from a pretty host name (#730).
- Make selected text in the conversation easy to see (#723).
- Keep the server version and migration head on each catalog snapshot (#700).
- Mark only the affected provider unavailable on a bad driver setting (#671).
- Pass shifted copy and paste keys to shortcuts and stop paste into a hidden composer (#705).
- Give screen readers the text of failure views and route views (#701).
- Show the plan row with 0 of 0 steps after an empty plan update (#687).
- Repair history page edge cases with many requests or hidden rows (#674).
- Stop sending from a read-only draft and remove cleared drafts from disk (#673).
- Name the cause when saving fails on a full disk (#657).
- Keep an approval request and its tool call on one history page (#654).
- Give each label a name for screen readers on Windows (#647).
- Keep streamed text block grouping fast and safe across clock changes (#641).
- Scroll only the part under the pointer in the timeline (#640).
- Stop logging dropped host event warnings during normal agent shutdown (#639).
- Tell the user what to do when an agent does not know the model of a started thread (#637).
- Show the permission mode control of a draft below the composer (#634).
- Clear the message field after an environment identity change (#635).
- Answer an approval request on the first event that shows it (#631).
- Keep counting working time in the timeline during an active run (#617).
- End the server with exit code 0 after an orderly stop (#593).
- Wait ten seconds before retrying a refused thread visit (#600).
- Keep server rules for reused command IDs, repeated checks and missing folders (#587).
- Fix permission mode notices and small chooser issues (#591).
- Show the marked line at once after a jump in the file preview (#581).
- Poll a second app start more slowly and pass foreground focus first (#578).
- Show the command text on command items instead of raw input (#573).
- Take the last visit time of a thread from the server alone (#565).
- Return wire field names in error replies and typed answer refusals (#513).
- Prevent one broken run from stopping server startup during recovery (#488).
- End each started agent on Windows if the server stops during startup (#521).
- Load the agent conversation again after a server restart (#510).
- Write the panic line to the app log before the app exits (#501).
- Open files with safe flags on ARM systems and in cloud folders (#498).
- End the local server when the desktop app stops unexpectedly (#464).
- Tidy error paths for first messages and approval requests (#507).
- Start the first turn when a thread starts with an initial message (#496).
- Move the caret and selection with sideways scroll in text fields (#482).
- Cancel running ready checks when disabled and fix empty PATH lookups (#460).
- Show the command text on an approval card instead of hiding it behind a title (#430).
- Let concurrent check requests share one running ready check (#433).
- Resolve links before checking Accept Edits file permissions (#374).
- Send the complete item when a streamed text chunk stops (#385).
- Keep agent exit waits working on macOS when a process group signal fails (#272, #369).
- End the ACP early update phase in wire order (#314).
- Refuse server start when the state home or database file is not writable (#201).

### Performance

- Make live catalog rows cheaper to update (#717).
- Read only the rows that a thread history page needs (#424).

### Documentation

- Write the Slice 1 and Slice 2 behaviour specs and the first-slice manual check guide.

### Testing

- Add upgrade tests for v0.1.0 saved data, real-window desktop tests, real-agent tests and server and app test suites.

### CI/CD

- Add Windows and Linux desktop package workflows and cross-platform Rust checks (#532, #719, #177, #411, #679).
