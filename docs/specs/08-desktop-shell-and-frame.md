# 08 Desktop shell and frame

## Purpose

This area owns the main window and the frame around the thread view. It covers window creation, size, position and close, the top bar, sidebar show and hide and the default send, new thread and stop shortcuts. Local interface state belongs to area 14.

## Scope and out of scope

In scope for Slice 1:

- Main window creation, startup visibility, fatal startup error and window close.
- Main window default size, minimum size, saved position, size and maximized state.
- Window title bar, window chrome and window title.
- The title bar, the edges and the place of the window on Linux.
- One thread route, its loading, missing and failed results, and the result of an unknown route.
- The route history, with no control for it in Slice 1.
- The home route with a project and with no project.
- Top bar with project identity, thread title and the sidebar show and hide control.
- Sidebar show and hide by control and shortcut, the saved open state and the narrow window form.
- Default send, new thread and stop shortcuts, their keys and conditions.
- The close window shortcut and its assignment to tabs and panels.
- The frame of the sidebar: its width, its parts and the place of its control.
- Escape while a menu, a list, a dialog or a modal screen is open.
- The place, the time and the close of a notice, for all specs.
- The log files of the local server on the device.
- A second start of the app.
- The way through the window with keys and pointer: focus, look of a control, pointer, hints, scroll bars and text fields.

In scope for Slice 2:

- The home route over several environments.
- The view for a thread of an environment that the app does not know.

Waiting after Slice 1:

- A later part of this area owns popouts, menus, native context menus and updates. It also owns startup recovery, custom interface, command palette, recovery of a window whose view failed, zoom and fullscreen.
- A later part of this area owns OS integration and file pickers, except the folder dialog of `07-projects-workspaces.md` B44. It also owns deep links, launcher, history controls, view reopen and sidebar resize. The link of a second start and a second start of another release channel wait too.
- A later part of this area owns the check of the spelling and the contrast themes of the system. It also owns the copy of a link address from a menu, and the shortcuts that move the focus between the areas of the window. The messages to a screen reader on the work of a thread wait for it too.
- OS notices and badges: `13-thread-operations-and-status.md` and a later part of this area.
- A control that opens the folder of the log files, their view and their export: `25-observability-and-policy.md`.
- Remote and WSL boot and connecting splash: `18-environments-and-access.md`.
- Version view: `15-settings-and-preferences.md`.
- Keybinding editor, conflicts, conditions, overrides and other bindings: `15-settings-and-preferences.md` and a later part of this area.
- Draft route: `10-thread-creation-and-composer.md`. Settings route: `15-settings-and-preferences.md`. Welcome gate: `07-projects-workspaces.md`.
- Linked thread, pairing and connection routes: `18-environments-and-access.md`.
- Pull request and issue screens: `20-pull-requests-and-issues.md`. Workflow screens: `23-scheduling-and-workflows.md`. Usage screen: `24-usage-accounting.md`.
- Top bar project actions: `07-projects-workspaces.md` and `09-sidebar-and-threads.md`.
- Parent navigation, thread actions and rename: `13-thread-operations-and-status.md`.
- Details toggle and find: `11-conversation-timeline.md`.
- Panel and terminal toggles: `16-work-panel-and-files.md` and `17-terminals-and-previews.md`.
- Sidebar content, rows, groups, search and actions: `09-sidebar-and-threads.md`.
- Composer input, draft lifecycle and send: `10-thread-creation-and-composer.md`.
- Stop behavior, queue edits and states: `13-thread-operations-and-status.md`.
- The shortcuts that open the settings and quit the app wait with the menus. The options of the quit shortcut belong to `15-settings-and-preferences.md`.

Outside this area:

- Local server launch, readiness, port choice and server stop: `01-environment-runtime.md`.
- Local interface state storage and sync: `14-interface-state-and-sync.md`.
- Settings values and shortcut overrides: `15-settings-and-preferences.md`.
- The Agent Client Protocol: `05-provider-engine.md` and `06-provider-onboarding.md`.

## Actors

- Person. User at the desktop app who opens threads, shows or hides the sidebar and presses shortcuts.
- Desktop app. Client that draws the frame, the top bar, the route view and the sidebar.
- Desktop shell. Native layer that creates the main window, applies the title and chrome and owns window close.
- Server. Local process that owns thread and project state.
- Operating system. Source of display bounds, window controls and app activation.
- No outside tool takes part in this area.

## Terms

Use the terms in `00-overview.md`. This spec also uses these local terms.

- Route. One view that the main window can open, with the ids that the view needs. A route is no web address, and a person never types one.
- Home route. The app route with no environment id and no thread id. Its view is the home view of `07-projects-workspaces.md`.
- Route history. The ordered list of the routes that the app opened. In Slice 1 the open route is its newest entry.
- Boot screen. The screen shown in the main window before the app view is ready.
- Window placement record. The saved position, size and maximized state of the main window.
- App display name. The name the app uses when no thread is open.
- Window manager. The part of a Linux system that places the windows and can draw their title bars. On Wayland the compositor does this work.

## Behaviour

Main window and startup:

- B1. The desktop shell starts the local server before it creates the main window.
- B2. The desktop shell creates the main window hidden and shows it when the first paint is ready.
- B3. The main window can show before the local server reports ready. While waiting, it shows the boot screen or the connection state of area 14.
- B4. The boot screen shows the app icon. During server database migrations it also shows the step count and elapsed time. How the boot screen shows the progress is a build choice.
- B5. A fatal startup error before the main window shows an error dialog and quits the app.
- B6. When no saved placement applies, the main window opens at 1100 by 780 logical pixels. It is never larger than the free area of the main display, and it stands in the middle of this area. The free area leaves out the taskbar, the dock and the menu bar. The window cannot shrink below 400 by 360 logical pixels, also when the free area is smaller. This is baseline behaviour. B76 gives the exception on Wayland.
- B7. The shell saves placement 500 milliseconds after a change and on close. It flushes on quit. Normal bounds save while the window holds the maximized state.
- B8. The shell restores saved bounds only when the whole rectangle fits one connected display. It allows one pixel at an edge and restores the maximized state. B76 gives the exception on Wayland.
- B9. The main window shows no title bar of the operating system. The top bar of the app takes its place. B74 gives the exception on Linux.
- B10. The window buttons sit over the top bar. On macOS they are the native buttons at its left end. On Windows and Linux they are the minimize, maximize and close buttons at its right end. Their symbols there are light with the dark palette and dark with the light palette. How the app draws them is a build choice. B74 says when they do not show on Linux.
- B11. A drag on the top bar moves the window. A drag that starts on a control of the top bar does not move it.
- B12. Closing the last window quits the app on Windows and Linux. On macOS the app stays running and activation reopens the main window.
- B13. The close window shortcut belongs to tabs and panels and does not close the main window.
- B14. The window title shows project and thread title separated by a slash. With no project it shows the thread title. With no open server thread it shows the app display name.
- B15. The thread route names one environment id and one thread id. The app keeps a route history under B35 to B40.
- B16. The thread route shows the sidebar and the thread content of areas 09, 10 and 11.
- B17. Once the catalog is live, an unknown, deleted or archived thread returns the app to the home route. While it waits, it shows no thread content. B55 gives the exception for an unknown environment.
- B18. When the thread fails to load, the app shows a thread load failure view with the cause.
- B19. When the app must open a route that it does not know, it shows a page not found view. The view has a control to the home route. Deep links can lead there, and they wait for a later part of this area. So no action of a person leads there in Slice 1. The form of this view is a build choice.
- B20. The top bar shows the project icon and display title, a slash separator and the thread title. The draft title comes from area 10. `07-projects-workspaces.md` B34 to B40 state the icon. The height of the top bar and the cut of a long title are build choices.
- B21. The top bar holds a sidebar show and hide control when the screen has a sidebar. The control tooltip names its purpose and its effective shortcut.
- B22. The default sidebar show and hide shortcut is primary modifier plus B. The shortcut toggles the sidebar.
- B23. At 768 logical pixels and wider, the sidebar starts shown without a saved choice. Area 14 keeps that state on the device.
- B24. A window under 768 logical pixels starts with the overlay closed. The sidebar opens as an overlay panel over the main content. B53 gives the form of this panel.
- B25. A screen with no sidebar, such as the welcome gate, shows no sidebar control and ignores the sidebar shortcut.
- B26. The default send shortcut is Enter on every platform.
- B27. The send shortcut applies when the composer has focus. The send action belongs to area 10.
- B28. Enter with Shift or Alt held does not send. It inserts a line break in the composer.
- B29. The default new thread shortcuts are primary modifier plus N and primary modifier plus Shift plus O.
- B30. The new thread shortcuts apply when no terminal has focus and no modal page covers the thread. They open a draft thread through area 10 in the current or default project.
- B31. The default stop shortcut is Escape. The stop shortcut applies when neither a terminal nor the work panel has the keyboard focus. B48 comes before this rule.
- B32. The stop shortcut applies when focus is outside an editable field. It also applies when focus is in the composer and the composer is empty.
- B33. While the open thread has work that area 13 can stop, the stop shortcut asks area 13 to stop it. It shows the same pending state as the stop control. A key repeat asks once.
- B34. Shortcut labels use the effective keyboard binding for the platform. The primary modifier label is Command on macOS and Control elsewhere.

### Slice 1 clarification: Route history

- B35. The route history starts with one entry, the home route, each time the app creates the main window. The app saves no route history. This is baseline behaviour.
- B36. A route that a person opens becomes the newest entry. Examples are a thread from the sidebar and a new draft. The route that is already open adds no second entry. This is baseline behaviour.
- B37. To replace history means that a route takes the place of the newest entry. The number of entries stays the same, and no way back leads to the route that stood there. This is baseline behaviour.
- B38. The app replaces history when it returns home under E5 and when a person selects the home control of B19. It does so for the new thread of a first send, and for the next route after the delete of the open thread. It does so for a draft that does not exist, and when the home route opens a draft on its own. `10-thread-creation-and-composer.md` B30, B68 and E6 and `09-sidebar-and-threads.md` B27 state the cases of other areas. B41 says when the home route opens a draft. This is baseline behaviour.
- B39. When the settings screen closes, it leaves the route history. No way back or forward leads to it. This is baseline behaviour.
- B40. The controls that go back and forward in the route history wait for a later part of this area. They are two buttons, two shortcuts and gestures. So the route history has no visible effect in Slice 1. The form in which the app keeps it is a build choice.

### Slice 1 clarification: Home route

- B41. When a project exists, the home route opens a draft of the project with the newest activity. It opens the empty draft of this project again, or it makes a new one, as `09-sidebar-and-threads.md` B17 says. The draft route replaces history under B37. The welcome gate of `07-projects-workspaces.md` B16 comes before the home route and waits for the catalog. This is baseline behaviour. What the main area shows until the draft opens is a build choice.
- B42. The activity of a project is the newest time among its threads. A retired thread counts too while the catalog holds it under `02-wire-protocol.md` B209. An archived thread does not count. `10-thread-creation-and-composer.md` B40 says how a thread counts. A project with no such thread counts with its update time. Equal times sort by project title, environment id and project id. This is baseline behaviour. The picker of `10-thread-creation-and-composer.md` B40 ends its order with the workspace root in place of the project id. The picker of the baseline does so for a project that is in no project group.
- B43. The home route opens this draft only while the person is still on the home route. When the person opened another route in the meantime, the app keeps that route. This is baseline behaviour.
- B44. When no project exists, the home route shows an empty view that asks the person to add a project. This is baseline behaviour. In Slice 1 the view has one control, which opens the add step of `07-projects-workspaces.md` B41. The baseline can show a second control there, which starts a thread with no project. It waits for a later part of area 07.
- B45. When the first project appears while the empty view shows, the home route opens a draft of it under B41. This holds for a project from the add step and for a project from another client. This is baseline behaviour.

### Slice 2: Home route over several environments

- B46. The home route counts the projects of every switched-on environment. A project of a connected environment comes first, and the local environment counts as connected while it starts. When no such project exists, a held project of an away environment counts. B42 gives the order inside each group. This is baseline behaviour.
- B47. The home route waits for the first catalog of the local environment for at most 5 seconds, while its connection starts or is connected. The empty view shows only after the first catalog of every switched-on environment. An environment that is away after three failed attempts, or that has a blocking failure, does not hold it up. This is baseline behaviour.

### Slice 2: Thread of an unknown environment

- B55. The route of a thread can name an environment that the app does not know, such as one that the person removed. The route then stays, and the app does not return to the home route. In place of the thread, the view says that the app has no connection to the environment of this thread. A control there opens the Environments page of `15-settings-and-preferences.md`. The same view shows for an environment that is off, when the app holds no row of the thread. With a held row, the thread stays on screen under `14-interface-state-and-sync.md` B126 and B130. The app waits for its saved environment entries before it decides. This is baseline behaviour.

### Slice 1 clarification: Escape, notices and sidebar frame

- B48. An open menu, list, dialog or modal screen takes Escape first. The open overlay of B24 and a work panel that lies over the chat do so too, as `16-work-panel-and-files.md` B53 says. The same key press does not stop the run under B31. Escape that ends a text composition does not stop a run either. This is baseline behaviour.
- B49. This rule holds for each notice except the ones of B54. A notice shows at the top right of the window, below the top bar. It is at most 360 logical pixels wide. The newest notice comes first, and at most three show at one time. Each notice has a close control. A notice goes away after 5 seconds, except when its own rule says that it stays. This is baseline behaviour.
- B50. The 5 seconds of B49 stand still while the pointer is over a notice and while a notice has the keyboard focus. They stand still too while the window is not the active window. This is baseline behaviour.
- B51. The sidebar is 256 logical pixels wide. It has a header, a list and a footer. The header and the footer keep their place, and only the list scrolls. This is baseline behaviour. `09-sidebar-and-threads.md` owns what they hold.
- B52. The control of B21 sits at the left end of the top edge of the window, also while the sidebar shows. So it keeps its place when the sidebar hides. On macOS it sits to the right of the window buttons. This is baseline behaviour.
- B53. The overlay of B24 starts at the left edge of the window and ends 12 logical pixels before its right edge. The app dims the rest. The control of B21 does not show while the overlay is open. The overlay closes on Escape and on a press outside of it. It closes too when the person opens a thread, a draft or the settings from it. This is baseline behaviour.
- B54. B49 and B50 do not hold for a notice that stands at the part that it describes. Such a notice stays as long as its cause, except when its own rule lets the person close it. In a thread these are the notices of `10-thread-creation-and-composer.md` B24 and B81, `11-conversation-timeline.md` B35 and `12-requests-and-approvals.md` B17. They are also the notices of `13-thread-operations-and-status.md` B22, B47 and E19. In the work panel they are the notices of `16-work-panel-and-files.md` B20, B39 and B40. In other places they are the notices of `07-projects-workspaces.md` E13 and E14, and of `15-settings-and-preferences.md` B97 and E5. This is baseline behaviour.

### Slice 1 clarification: Log files of the local server

- B56. The desktop app keeps the log lines of its local server in files on the device. They stand in the folder `logs` of the state home. Each start of the app begins a new file. A full file starts the next one, and the oldest file goes away. So the newest lines always stay. Each file begins with the version of the app and the operating system. The size of a file and the number of files are build choices. The files also hold the failures of the app itself. They hold no secret, no prompt, no content of a file and no output of a tool. The text of a failure of the app or of the server stands in them only up to its first quoted part. The app does not wait for the disk to write a log line, with one exception. When the app itself fails, it waits at most 250 milliseconds, so that the line of the failure reaches the file. When it drops lines for this reason, the next line says how many are missing. A failed write stops nothing. The error window of B5 names the folder. The baseline keeps files with these lines too, and the oldest one goes away. It writes the lines only after a failure of the server. The time of the write, the file for each start and the first line are rules of Raktar Code. The failures of the app and the wait after one are rules of Raktar Code too. So are the count of missing lines and the limits on the content. The length of the wait is a build choice.

### Slice 1 clarification: Second start of the app

- B57. A second start of the app for the same state home shows the main window of the running app, also a minimized one. The window comes to the front and gets the focus. The second process then ends with no message. Two starts at the same moment leave one app with one window. An app that ended in any way, also by a crash, blocks no later start. This is baseline behaviour. The way between the two processes is a build choice. It opens no network port, and this limit is a rule of Raktar Code.
- B58. A second start can come while the first app still closes. The app then opens again as soon as the first one has ended. This is baseline behaviour. A start of the app waits in the same way for a server that still ends under `01-environment-runtime.md` B50. It waits too when the running app gives no answer. These two waits are rules of Raktar Code. After 15 seconds the wait ends, and `01-environment-runtime.md` E1 and B32 hold. This limit is a rule of Raktar Code too.

### Slice 1 clarification: Scale of the display

- B59. On Windows and macOS, the window follows the scale of the display. The scale can change while the app runs, and the person can move the window to a display with another scale. The texts and the controls then change their size at once, and they stay sharp. Each size in logical pixels stays the same. This is baseline behaviour. The way on Linux is a build choice.

### Slice 1 clarification: Keys, pointer and scroll

- B60. Tab moves the keyboard focus to the next control of the window, and Shift with Tab moves it back. After the last control comes the first one. B73 says where the focus goes when its control goes away. The order follows the place of the controls in each area of the window. The order of the areas is a build choice. A disabled control gets no focus. An open dialog and the settings screen keep the focus inside. Enter and Space press a button that has the focus. Enter also opens a link. This is baseline behaviour. In the baseline, Tab in the composer also changes the indent of a list or of code, and it takes a suggestion. These parts wait with the rich text of `10-thread-creation-and-composer.md`.
- B61. The control that has the keyboard focus shows a mark when a key moved the focus there. After a press with the pointer, a button, a link or a row shows no mark. A text field shows its focus in both cases. The text field of the composer shows it with its text cursor only. This is baseline behaviour. The form of the mark is a build choice.
- B62. The mark of B61 has a contrast of at least 3 to 1 to its background. This holds in the light palette and in the dark palette. This is a rule of Raktar Code, not baseline behaviour.
- B63. A button, an entry of a list and a row change their look while the pointer is over them. A disabled control looks weaker than an active one, and a press on it has no effect. This is baseline behaviour. The form of each look is a build choice.
- B64. The pointer has the form of a hand over a control and over a link. It has the form for text over a text field and over each text that the person can select. This is baseline behaviour.
- B65. A control that shows only a sign has a hint with its name. The hint opens after a short rest of the pointer on the control. It opens too when a key moves the keyboard focus there. It closes when the pointer or the focus leaves. This is baseline behaviour. The length of the rest is a build choice, and it is 600 milliseconds in the baseline. The close control of a dialog or of a notice has no hint in the baseline, and a hint there is a build choice.
- B66. A part of the window can scroll up and down. While its content is longer than the part, a scroll bar shows at its right edge. The bar shows the place of the view in the content. The person can drag its thumb. The wheel and the touchpad scroll the part under the pointer. This is baseline behaviour. In the baseline, the list of the sidebar and the list of the settings pages show no bar. Some small lists show it only while the pointer is over them or while they scroll. A bar that always shows is a build choice there. The width of the bar is a build choice too, and it is 6 logical pixels in the baseline.
- B67. While the keyboard focus is in a part that scrolls, the arrow keys, Page Up, Page Down, Home and End scroll this part. A control that uses such a key itself keeps it, for example a text field or an open list. For the composer, `11-conversation-timeline.md` B75 holds. A part that scrolls and has no control inside is a stop of Tab itself. One example is the box of a long command of `12-requests-and-approvals.md` B29. This is baseline behaviour.
- B68. Each text field has the usual keys of the system. They move the text cursor by sign, by word and by line, and to both ends, each with and without a selection. They also select all, copy, cut, paste, undo and redo. A double click selects a word, and a triple click selects a line. While the person composes a sign with an input method, the field shows the open composition with a mark. B28 and E10 say what Enter does then. This is baseline behaviour.
- B69. A text can hold signs that the font of the app does not have, such as Chinese signs or an emoji. The app then takes these signs from another font of the system. So the text shows no empty box while the system has a font for the sign. This is baseline behaviour.
- B70. A screen reader gets the name and the role of each control. It also gets the state of a switch, of a choice and of a disabled control. It reads a notice of B49 when the notice shows, with no key press. This is baseline behaviour.
- B71. A double click on a free place of the top bar maximizes the window, and a second one restores its size. On macOS the setting of the system for this double click holds. This is baseline behaviour.
- B72. An error notice that gives a reason has a control that copies this reason. For a short time the control then shows that the copy worked. The notice of `10-thread-creation-and-composer.md` B25 has its own copy action, so it has no such control. The person can also select the text of a notice and copy it. This is baseline behaviour.
- B73. The control with the keyboard focus can go away, hide or become disabled. When the same control comes back at once, it has the focus again. In a list such as the sidebar, the nearest control in view gets the focus. For a control in the timeline, such as the approve control of an answered card, the composer gets it. In another place, a control in the same area of the window gets it. This is baseline behaviour.
### Slice 1 clarification: Window frame on Linux

- B74. On Linux the app asks the window manager for a window with no title bar. On X11 some window managers draw their own title bar in spite of this. The app then shows no window buttons and leaves no gap for them, so the window does not show two sets. The top bar, the bar of `07-projects-workspaces.md` B52 and the strip of `15-settings-and-preferences.md` B214 stay, and B11 and B71 hold as before. In each other case the app shows the buttons of B10. On Wayland it always shows them, because many window managers there draw no buttons. This is a rule of Raktar Code, not baseline behaviour. The baseline shows its own window buttons in each case. Some window managers on X11 keep the title bar for themselves and draw none. What the app shows then is a build choice.
- B75. A person changes the size of the window at its edges and at its corners. This is baseline behaviour. On Linux the app makes these edges itself in each case in which it shows its window buttons. A maximized window has no such edges there, so a press at its edge reaches the control under it. When the window manager draws its own title bar, the frame of the window manager has the edges. The width of the edges is a build choice.
- B76. On Wayland an app cannot choose or read the place of its window, because the window manager chooses it. So B6, B7 and B8 hold there for the size and the maximized state only. The app ignores a saved place. It uses the saved size when this size fits one connected display. The free area of B6 is the whole display there, when the system names no smaller one. This limit comes from the system, and the baseline has it too.

## States and transitions

Main window states:

- Hidden. The shell created the window and has not shown it.
- Shown. The window paints and accepts input.
- Closed. The main window closed. On macOS the app stays running.

Main window transitions:

- Hidden to Shown when the first paint is ready.
- Shown to Closed when the person closes the window.
- Closed to Hidden on activation on macOS. The shell creates a new hidden window.
- Shown to Closed on quit. Server stop follows area 01.

Sidebar states:

- Shown. The sidebar is visible.
- Hidden. The sidebar is not visible.

Sidebar transitions:

- Shown to Hidden on the control or the sidebar shortcut.
- Hidden to Shown on the control or the sidebar shortcut.

Thread route states:

- Loading. The route shows no thread content while the catalog or detail loads. It ends when the thread shows or the route returns home.
- Ready. The thread projection is available and the thread shows.
- Missing. The catalog is live and the thread is unknown, deleted or archived.
- Failed. The thread load failed.

Thread route transitions:

- Loading to Ready when the catalog lists the thread or detail loads.
- Loading to Missing when the live catalog excludes the thread and detail confirms absence. The app returns home.
- Ready to Missing on a deletion or archive. The app returns home.
- Loading to Failed when the thread load fails.

## Data

### Window placement record

- X and Y. Integer logical pixels. Required when saved. Visible as the restored position. B76 gives the exception on Wayland.
- Width and height. Integer logical pixels. Required when saved. Minimum 400 by 360. Visible as the restored size.
- Maximized. Boolean. Required. Visible as the restored maximized state.

The desktop shell keeps one window placement record on the device. A missing or invalid record opens the window at the default placement.

### Sidebar visibility

Sidebar visibility is local interface state owned by area 14. This spec owns only the visible show and hide result.

## Messages and protocols

- Window title update. Sender is the desktop app. Receiver is the desktop shell. Content is the B14 window title string. The shell shows it as the window title. A blank title uses the app display name. No reply exists.
- Shortcut dispatch. Sender is the desktop app input layer. Receiver is the sidebar control or dispatcher. Content is the chord and focus conditions. The receiver acts or passes to area 10 or 13. Field names belong to Raktar Code.
- Server launch, readiness and stop messages belong to `01-environment-runtime.md`. Local interface state messages belong to `14-interface-state-and-sync.md`.
- This area speaks no outside protocol in Slice 1. The Agent Client Protocol belongs to areas 05 and 06. Docs: https://agentclientprotocol.com/.

## Errors and edge cases

- E1. Saved placement is missing, invalid, off every display, or it fits no connected display under B8. The window opens with the size and the place of B6.
- E2. The window closes during startup on macOS. The app keeps no main window. Activation later creates and shows one.
- E3. A fatal startup error occurs before the main window. The app shows an error dialog and quits.
- E4. The window has a blank title. The desktop shell falls back to the app display name.
- E5. The route names an unknown, deleted or archived thread and the catalog is live. The app returns home and replaces history under B37.
- E6. The thread load fails. The app shows the failure view with the cause and sends no action.
- E7. The app must open a route that it does not know. The app shows the page not found view with a home control.
- E8. The new thread shortcut fires over a modal page or with terminal focus. It does nothing.
- E9. The new thread shortcut fires with no project. In Slice 1 it starts no thread and changes nothing.
- E10. The person presses Enter during composition, key repeat, Shift or Alt. The composer sends nothing.
- E11. The stop shortcut fires with no work that area 13 can stop. It sends no stop request.
- E12. A key repeat of the stop shortcut fires. It sends no second stop request.
- E13. The sidebar shortcut fires with terminal focus on Windows or Linux. The terminal keeps the chord.
- E14. The sidebar shortcut fires on a screen with no sidebar. The app changes nothing.
- E15. The app quits with a pending placement save. The shell flushes it before exit. Server stop follows area 01.
- E16. The home route cannot open the draft of B41. The app shows an error view that says that the project is still there. Its retry control tries again.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Slow server: start order, hidden window, boot screen, migration progress, reveal.
- A2. (B5, E3) Fatal startup error: error dialog and quit.
- A3. (B6, E1) Start the app with no saved placement on a large display. Check that the window is 1100 by 780 logical pixels large and stands in the middle of the free area. Start the app with no saved placement on a display of 1366 by 768 logical pixels with a taskbar. Check that the window is 1100 logical pixels wide, fills the height of the free area and ends above the taskbar. Check that the settings control of `09-sidebar-and-threads.md` B65 shows. Make the window as small as it goes. Check that it stays at 400 by 360. Save a placement of 1600 by 1000 on a large display. Start the app with the display of 1366 by 768 only. Check the size and the place of B6. Put an invalid value into the window placement record. Start the app again and check the size and the place of B6.
- A4. (B7, B8, E1) Move, resize, maximize, close, restart, display removal: bounds, maximized state, fallback.
- A5. (B9, B10, B11, B74) Title bar and top bar per platform: no title bar of the operating system, place and symbols of the window buttons. Check that a drag on the top bar moves the window. Check that a drag from a control of the top bar does not move it. On Linux with X11, use a window manager that draws its own title bar. Check that the app shows no window buttons and leaves no gap for them. Check the same in the welcome gate and in a narrow settings screen. Check that a drag on the top bar still moves the window. Use a window manager that leaves the title bar to the app. Check that the window buttons show and work. Check the same on Wayland.
- A6. (B12, B13, E2) Last window close per platform: quit, kept app, reopened window, close shortcut scope.
- A7. (B14, E4) Thread with project, without project, no thread: title, blank fallback.
- A8. (B15, B16) Thread route: ids, sidebar, thread content.
- A9. (B17, E5) Unknown, deleted and archived threads: loading content, return to the home route.
- A10. (B18, B19, E6, E7) Failed load and unknown route: failure view, not found view, home control.
- A11. (B20) One project thread: project icon, title, separator, thread title.
- A12. (B21, B22, B23, E13, E14) Sidebar control and shortcut: tooltip, visibility, wide start, terminal focus, no-sidebar, saved state.
- A13. (B24) Window below 768 logical pixels: overlay starts closed, opens on toggle.
- A14. (B25) Welcome gate: no sidebar control, no shortcut effect.
- A15. (B26, B27, B28, E10) Enter with Shift, Alt, composition, repeat: send calls, line breaks, no duplicate send.
- A16. (B29, B30, E8) New thread shortcuts per platform: chord, terminal focus, modal cover, draft creation, label.
- A17. (E9) New thread shortcut with no project: starts no thread.
- A18. (B31, B32, B33, E11, E12) Escape per focus condition and no work: stop calls, pending state, repeat handling.
- A19. (B34) Shortcut labels per platform: Command and Control.
- A20. (E15) Quit with pending placement save: saved placement next start.
- A21. (B19, B35, B36, B37, B38, B39, B40, E5) Read the route history in the state of the app. Start the app with no project and check one entry, the home route. Start it with a project and two threads. Check one entry. Open a thread from the sidebar and check two entries. Open the second thread and check three entries. Open the second thread again and check that there are still three entries. Open and close the settings screen and check the same three entries. Delete the second thread from another client. Check that there are still three entries and that none of them is the second thread. Do each other case of B38 and check that the number of entries stays the same. For the home control of B19, the test opens an unknown route itself. Check that no control goes back or forward. Start the app again and check one entry.
- A22. (B41, B42, B43, E16) Use the projects P, Q and R. P has two threads. One of them has the newest message of a person. Q has a newer thread, but its newest message of a person is older. R has no thread and the oldest update time. Start the app. Check that a draft of P is open and that the route history has one entry. Open the route of the other thread of P. Delete this thread from another client. Check that the app opens the same draft of P and makes no second one. Give R the newest update time and start the app again. Check that a draft of R is open. Hold the open of the draft. Open the route of a thread. Let the draft go on. Check that the thread stays open. Make the open of the draft fail. Check an error view with a retry control. Let it work again. Select the control and check that the draft is open.
- A23. (B41, B44, B45) Start the app with no project and leave the welcome gate. Check that the home route shows the empty view with one control. Check that no control starts a thread with no project. Select the control and check that the add step opens. Add a folder and check that a draft of the new project is open. Use a new state home, start the app and leave the welcome gate. Let another client add a project while the empty view shows. Check that a draft of this project is open.
- A24. (B46, B47) Use a local environment and a second one, each with a project. The project of the second one has the newest activity. Connect both. Return to the home route under E5 and check that a draft of the second project opens. Put the second environment away. Return to the home route again and check that a draft of the local project opens. Hold the first catalog of the local environment and start the app with a held project of the second one. Check that no draft opens for 5 seconds and that the draft of the held project opens then. Use no project and hold the first catalog of the second environment. Check that the empty view does not show. Let three attempts of the second environment fail. Check that the empty view shows.
- A25. (B31, B48) Start a run. Open the settings screen and press Escape. Check that the screen closes. Check that the run goes on. Do the same with an open menu, an open list and an open dialog. Check each time that the part closes. Check each time that the run goes on. Press Escape with no such part open. Check that the app asks for a stop.
- A26. (B49, B50, B54) Let four notices come in less than 5 seconds, for example with renames that fail. Check that three notices show. Check that they stand at the top right, below the top bar, with the newest first. Check that each one has a close control. Check that each one goes away after 5 seconds. Show one notice and hold the pointer over it for 10 seconds. Check that it still shows. Take the pointer away. Check that it goes away. Show one notice and make another window the active one for 10 seconds. Check that the notice still shows. Put a text of more than 120,000 characters into the composer and send it. Check that its notice stands at the composer. Check that it still shows after 10 seconds.
- A27. (B21, B51, B52) Open a window of 1100 logical pixels with more threads than the sidebar can show. Check that the sidebar is 256 logical pixels wide. Scroll the list. Check that the header and the footer keep their place. Hide the sidebar. Check that the show and hide control keeps its place at the left end of the top edge.
- A28. (B24, B53) Open the overlay in a window of 600 logical pixels. Check that it leaves 12 logical pixels free at the right edge. Check that the rest is dim. Check that the show and hide control does not show. Press Escape. Check that the overlay closes. Open it again and press outside of it. Check that it closes. Open it again and open a thread from it. Check that it closes.
- A29. (B17, B55) Open a thread of a second environment. Open the settings and remove this environment. Close the settings. Check that the route is still the one of the thread. Check that the view says that the app has no connection to its environment. Select the control. Check that the Environments page shows. Add the environment again and go back to the thread. Check that the thread shows.
- A30. (B5, B56) Start the app. Check that the folder `logs` has a new file with the lines of the server. Check that its first line names the version and the system. Close the app and start it again. Check that a second file is there. Send a message with a rare word and run one turn. Check that no file holds this word. Let the server write lines until the files reach their limits. Check that the newest lines are there and that the oldest file is gone. Let a start fail with a fatal error. Check that the error window names the folder. Let a test build of the app fail on its main thread, with a quoted word in the text of the failure. Check that the newest file holds the line of this failure and not the word. Do the same with the server.
- A31. (B57, B58) Start the app and minimize its window. Start the app again. Check that the window comes to the front with the focus. Check that only one app runs. Close the app and start it again at once. Check that it opens with no error. Close the app and start it two times at the same moment. Check that one window shows. End the app by force and start it again at once. Check that it opens with no error. Let a test build of the app give no answer to a second start. Check that the error of `01-environment-runtime.md` E1 shows after 15 seconds.
- A32. (B59) Set the scale of the display to 150 % while the app is open. Check that the texts and the controls are larger and sharp. Check that nothing covers another part and that each text stays whole. Set the scale back to 100 %. Check that the window looks as before.
- A33. (B60, B61, B62, B73) Use no pointer until this check asks for it. Press Tab until the first control has the focus again. Check that each active control of the window got the focus one time and showed its mark. Go back with Shift and Tab. Check that a disabled control got no focus. Press one button with Enter and another one with Space. Reach the approve control of an approval card with Tab and press Enter. Check that the composer has the focus. Reach the row of a thread in the sidebar with Tab. Let another client delete this thread. Check that the nearest row has the focus. Open a dialog and press Tab more times than it has controls. Check that the focus stays inside. Do the same in the settings screen. Press a button with the pointer and check that it shows no mark. Press a text field and check that it shows its focus. Measure the contrast of the mark against its background in both palettes. Check that it is at least 3 to 1.
- A34. (B63, B64, B65) Move the pointer over a button, a row of the sidebar, a link, a text field and a message. Check the new look of the button and of the row. Check the form of the pointer at each place. Check that a disabled button looks weaker and that a press on it does nothing. Rest the pointer on a control that shows only a sign. Check that a hint names the control. Move the pointer away and check that the hint is gone. Reach the same control with Tab and check the hint again.
- A35. (B66, B67) Open a thread that is longer than the window. Check that the timeline has a scroll bar. Drag its thumb to the upper end and check that the first rows show. Open a thread with one short message. Check that the timeline has no scroll bar. Type 20 lines into the composer and check that it has one. Open the settings screen in a low window. Check that a long page has a scroll bar. Drag its thumb, and scroll the page with the wheel. Close the screen. Scroll the timeline of a long thread and a long list of the sidebar with the wheel. Let an agent ask for a command that is longer than the box of its card. Reach this box with Tab. Press Page Down and End. Check that the box shows the end of the command.
- A36. (B68, B69, B70) Type two lines in the composer. Move by word, by line and to both ends, with and without Shift. Select all, copy, cut and paste. Undo and redo each change. Select a word with a double click and a line with a triple click. Type a Chinese sign with an input method and check the mark of the open composition. Let an agent send a text with Chinese signs and an emoji. Check that no empty box shows. Start a screen reader. Go through the window and check the name and the role of each control. Open the settings screen and check the state of a switch. Close the screen. Let a rename of a thread fail. Check that the screen reader reads the new notice with no key press.
- A37. (B71, B74) On macOS, first set the double click on a title bar to zoom in the system settings. Double-click a free place of the top bar. Check that the window fills the screen. Do it again. Check that the window has its old size and place. On Linux with X11, do this with both window managers of A5.
- A38. (B72) Let a rename of a thread fail, so that an error notice with a reason shows. Press its copy control and paste the text into another app. Check that it is the reason of the notice. Select a part of this text with the pointer, copy it and paste it too. Let a send fail while the composer has a new text. Check that its notice has the copy action of `10-thread-creation-and-composer.md` B25 and no second copy control.
- A39. (B75) Drag each edge and each corner of the window. Check that the size changes there and that the opposite side keeps its place. On Linux, do this on Wayland and with both window managers of A5. Then maximize the window while the app shows its window buttons. Press the close button at its outer corner. Check that the window closes.
- A40. (B76) On Wayland, use a window manager that lets an app choose the size of its window. Start the app with no saved placement. Check the size of B6. Make the window almost as large as the display, close the app and start it again. Check that the window has this size. Maximize it, close the app and start it again. Check that the window opens in the maximized state.

## Open questions

- Q1. What does the new thread shortcut do when no project exists? Owner lane: spec, area 08 and area 09. Blocking requirement: B30 and E9. Current default: starts no thread. The baseline opens the command palette chooser. Status: answered. Answer: it starts no thread, as E9 says. The command palette waits.
- Q2. Who owns the saved shown or hidden sidebar state? Owner lane: spec, area 14. Blocking requirement: B23. Current default: area 14 owns it. Status: answered.
- Q3. Does Slice 1 include the thread status prefix in the window title? Owner lane: spec, area 15 and area 08. Blocking requirement: B14. Current default: off in Slice 1. Status: answered. Answer: no. B14 names the parts of the title.
- Q4. What does the home route show in Slice 1? Owner lane: spec, area 08. Blocking requirement: B19, B35, B38 and E5. Current default: B41 to B47, and `07-projects-workspaces.md` B41 to B50 for the add step. Status: answered.
