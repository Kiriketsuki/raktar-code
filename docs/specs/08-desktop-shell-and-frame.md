# 08 Desktop shell and frame

## Purpose

This area owns the main window and the frame around the thread view. It covers window creation, size, position and close, the top bar, sidebar show and hide and the default send, new thread and stop shortcuts. Local interface state belongs to area 14.

## Scope and out of scope

In scope for Slice 1:

- Main window creation, startup visibility, fatal startup error and window close.
- Main window default size, minimum size, saved position, size and maximized state.
- Window title bar, window chrome and window title.
- One thread route and its loading, missing, failed and unknown path results.
- Top bar with project identity, thread title and the sidebar show and hide control.
- Sidebar show and hide by control and shortcut, the saved open state and the narrow window form.
- Default send, new thread and stop shortcuts, their keys and conditions.
- The close window shortcut and its assignment to tabs and panels.

Waiting after Slice 1:

- A later part of this area owns popouts, menus, native context menus and updates. It also owns startup recovery, custom interface, native bridge, command palette, renderer recovery, zoom and fullscreen.
- A later part of this area owns OS integration, file pickers, deep links, second instance handling, launcher, history controls, view reopen and sidebar resize.
- OS notices and badges: `13-thread-operations-and-status.md` and a later part of this area.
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

- Home route. The app route with no environment id and no thread id.
- Boot screen. The screen shown in the main window before the app view is ready.
- Window placement record. The saved position, size and maximized state of the main window.
- App display name. The name the app uses when no thread is open.

## Behaviour

Main window and startup:

- B1. The desktop shell starts the local server before it creates the main window.
- B2. The desktop shell creates the main window hidden and shows it when the first paint is ready.
- B3. The main window can show before the local server reports ready. While waiting, it shows the boot screen or the connection state of area 14.
- B4. The boot screen shows the app icon. During server database migrations it also shows the step count and elapsed time.
- B5. A fatal startup error before the main window shows an error dialog and quits the app.
- B6. The main window opens at 1100 by 780 logical pixels when no saved placement applies. It cannot shrink below 400 by 360 logical pixels.
- B7. The shell saves placement 500 milliseconds after a change and on close. It flushes on quit. Normal bounds save while the window holds the maximized state.
- B8. The shell restores saved bounds only when the whole rectangle fits one connected display. It allows one pixel at an edge and restores the maximized state.
- B9. The desktop shell hides the native title bar. The desktop app draws the top bar in its place.
- B10. On macOS the native window buttons sit over the top bar. On Windows and Linux the window uses a title bar overlay with light or dark symbols.
- B11. The top bar is a drag region for moving the window, except for its controls.
- B12. Closing the last window quits the app on Windows and Linux. On macOS the app stays running and activation reopens the main window.
- B13. The close window shortcut belongs to tabs and panels and does not close the main window.
- B14. The window title shows project and thread title separated by a slash. With no project it shows the thread title. With no open server thread it shows the app display name.
- B15. The thread route names one environment id and one thread id. The desktop app keeps route history in the URL hash.
- B16. The thread route shows the sidebar and the thread content of areas 09, 10 and 11.
- B17. Once the catalog is live, an unknown, deleted or archived thread returns the app to the home route. While it waits, it shows no thread content.
- B18. When the thread fails to load, the app shows a thread load failure view with the cause.
- B19. A path with no matching route shows a page not found view with a control to the home route.
- B20. The top bar shows the project icon and display title, a slash separator and the thread title. The draft title comes from area 10.
- B21. The top bar holds a sidebar show and hide control when the screen has a sidebar. The control tooltip names its purpose and its effective shortcut.
- B22. The default sidebar show and hide shortcut is primary modifier plus B. The shortcut toggles the sidebar.
- B23. At 768 pixels and wider, the sidebar starts shown without a saved choice. Area 14 keeps that state on the device.
- B24. A window under 768 pixels starts with the overlay closed. The sidebar opens as an overlay panel over the main content.
- B25. A screen with no sidebar, such as the welcome gate, shows no sidebar control and ignores the sidebar shortcut.
- B26. The default send shortcut is Enter on every platform.
- B27. The send shortcut applies when the composer has focus. The send action belongs to area 10.
- B28. Enter with Shift or Alt held does not send. It inserts a line break in the composer.
- B29. The default new thread shortcuts are primary modifier plus N and primary modifier plus Shift plus O.
- B30. The new thread shortcuts apply when no terminal has focus and no modal page covers the thread. They open a draft thread through area 10 in the current or default project.
- B31. The default stop shortcut is Escape. The stop shortcut applies when neither a terminal nor a preview has focus.
- B32. The stop shortcut applies when focus is outside an editable field. It also applies when focus is in the composer and the composer is empty.
- B33. While the open thread has work that area 13 can stop, the stop shortcut asks area 13 to stop it. It shows the same pending state as the stop control. A key repeat asks once.
- B34. Shortcut labels use the effective keyboard binding for the platform. The primary modifier label is Command on macOS and Control elsewhere.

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

- X and Y. Integer logical pixels. Required when saved. Visible as the restored position.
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

- E1. Saved placement is missing, invalid or off every display. The window opens at 1100 by 780 with no saved position.
- E2. The window closes during startup on macOS. The app keeps no main window. Activation later creates and shows one.
- E3. A fatal startup error occurs before the main window. The app shows an error dialog and quits.
- E4. The window has a blank title. The desktop shell falls back to the app display name.
- E5. The route names an unknown, deleted or archived thread and the catalog is live. The app returns home and replaces history.
- E6. The thread load fails. The app shows the failure view with the cause and sends no action.
- E7. The route path matches no route. The app shows the page not found view with a home control.
- E8. The new thread shortcut fires over a modal page or with terminal focus. It does nothing.
- E9. The new thread shortcut fires with no project. In Slice 1 it starts no thread and changes nothing.
- E10. The person presses Enter during composition, key repeat, Shift or Alt. The composer sends nothing.
- E11. The stop shortcut fires with no work that area 13 can stop. It sends no stop request.
- E12. A key repeat of the stop shortcut fires. It sends no second stop request.
- E13. The sidebar shortcut fires with terminal focus on Windows or Linux. The terminal keeps the chord.
- E14. The sidebar shortcut fires on a screen with no sidebar. The app changes nothing.
- E15. The app quits with a pending placement save. The shell flushes it before exit. Server stop follows area 01.

## Acceptance criteria

- A1. (B1, B2, B3, B4) Slow server: start order, hidden window, boot screen, migration progress, reveal.
- A2. (B5, E3) Fatal startup error: error dialog and quit.
- A3. (B6, E1) First size, minimum size, bad placement fallback.
- A4. (B7, B8, E1) Move, resize, maximize, close, restart, display removal: bounds, maximized state, fallback.
- A5. (B9, B10, B11) Title bar and top bar per platform: hidden bar, overlay symbols, drag region, control exclusion.
- A6. (B12, B13, E2) Last window close per platform: quit, kept app, reopened window, close shortcut scope.
- A7. (B14, E4) Thread with project, without project, no thread: title, blank fallback.
- A8. (B15, B16) Thread route: ids, hash history, sidebar, thread content.
- A9. (B17, E5) Unknown, deleted and archived routes: loading content, replace navigation home.
- A10. (B18, B19, E6, E7) Failed load and unknown path: failure view, not found view, home control.
- A11. (B20) One project thread: project icon, title, separator, thread title.
- A12. (B21, B22, B23, E13, E14) Sidebar control and shortcut: tooltip, visibility, wide start, terminal focus, no-sidebar, saved state.
- A13. (B24) Window below 768 pixels: overlay starts closed, opens on toggle.
- A14. (B25) Welcome gate: no sidebar control, no shortcut effect.
- A15. (B26, B27, B28, E10) Enter with Shift, Alt, composition, repeat: send calls, line breaks, no duplicate send.
- A16. (B29, B30, E8) New thread shortcuts per platform: chord, terminal focus, modal cover, draft creation, label.
- A17. (E9) New thread shortcut with no project: starts no thread.
- A18. (B31, B32, B33, E11, E12) Escape per focus condition and no work: stop calls, pending state, repeat handling.
- A19. (B34) Shortcut labels per platform: Command and Control.
- A20. (E15) Quit with pending placement save: saved placement next start.

## Open questions

- Q1. What does the new thread shortcut do when no project exists? Owner lane: spec, area 08 and area 09. Blocking requirement: B30 and E9. Current default: starts no thread. The baseline opens the command palette chooser. Status: open.
- Q2. Who owns the saved shown or hidden sidebar state? Owner lane: spec, area 14. Blocking requirement: B23. Current default: area 14 owns it. Status: answered.
- Q3. Does Slice 1 include the thread status prefix in the window title? Owner lane: spec, area 15 and area 08. Blocking requirement: B14. Current default: off in Slice 1. Status: open.
