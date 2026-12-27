# Startup, welcome and home

`raktar_ui_welcome` draws native Blood screens.
The package and its tests request no capabilities.
The window owns the event loop, clock, server connection, clipboard and system dialogs.

## Startup

Draw `boot` with the window palette.
Pass a `Migration` report when the server starts database work.
Use the current step and total steps from the server.
Pass the elapsed milliseconds from the window clock.
Set `long_step` when the server reports a long migration step.
The screen omits the progress bar until the step and total form a valid count.

For a fatal error, create `StartupError.new` with a short title, the reason and the log folder.
Pass only public text for the title, reason and log folder path.
The window must filter out secrets and session credentials before it calls `StartupError.new`.
The screen displays and copies the supplied diagnostic text without further filtering.
Draw `startup_error` and send each `StartupEvent` to `StartupError.handle`.
The window handles `Quit` and `Retry`.
Forward `Intent` to the same handler as other view intents.
The diagnostic banner keeps the original line endings for Copy details.

## Welcome and home

Create one `Landing` per window with `Landing.new(input, catalogs, elapsed_ms)`.
Keep the palette on the window state and set the window theme to `Palette.theme()`.
Keep the current `history`, `drafts`, `input` and `catalogs` on this value.
Call `refresh_home` after catalog changes and when the local catalog wait expires.
Measure this wait from the start of the home request.

Supply the local ACP record in `provider`.
Use `raktar_view.provider_option` and the version, installation result and check time from the same check.
Set `checking` while the first request runs.
The initial warning record has no completed check, even if it has a creation time.
For a later check, keep the last result and set both `checking` and `refreshing`.
The Refresh button sets both flags when it sends a request.
Replace the record and clear both flags when the request ends.
The screen uses `input.now` to show the age of the check.
Reserve the empty `TITLE_BAR_HEIGHT` strip on the welcome screen for the window controls and drag region.

Set `remember` when the device supports the welcome mark.
Report each save result with `welcome_saved`.
A failed Start save leaves the gate open for another attempt.
A failed automatic save lets the person continue.
If Home skips setup before the last catalog arrives, keep the same `Landing` when Home opens a draft.
Continue to call `next_intent` on catalog changes so the window can save the mark when all catalogs arrive.

1. Draw `landing` with a stable key. Map each event and scroll request to a window message.
2. Pass events to `Landing.handle` with the same root ID and a fresh project ID for each create request.
3. Dispatch each returned `raktar_view.ViewIntent` once.
4. After an input, route any `scroll_input` result through the scene.
5. After layout, call `sync_scroll`. Repeat the layout if it returns true.
6. Route each `focus_input` result through the scene. Repeat from step 5 until it returns `None`.
7. After a data or route change, call `next_intent` to check for an automatic save or draft request.

Use `LandingEvent.Scroll` for the scroll request callback.
For example, a window with a `Landing` message can draw the page inside its own stack.

```blood
v.stack("app", ui.Box.fill()) { mut v =>
    raktar_ui_welcome.landing(mut v, "landing", app.page, app.palette,
        |move event| .Landing(move event), |request| .Landing(.Scroll(request)))
}
```

This example uses `ui.key("app").child("landing")` as the root ID.
The window draws draft and thread routes itself.
Apply navigation with `RouteHistory.apply`.
Apply `RouteHistory.after_draft` with the requested history change when the new draft is ready.
For a picker request, ignore the result if the person has since left the original route.
Report draft errors with `draft_failed` and the original project key.

## Add project

The empty home button opens the dialog.
From the draft picker, call `open_project` with the landing root and the ID of the picker control.
Draw the draft in `raktar_ui_base.modal_background` with `page.project_active(root)` as the block flag.
Draw `landing` last in the same window stack.
The dialog closes when the person leaves the original route.
The picker adds a history entry for the selected draft. An automatic draft replaces Home.
After an environment choice, Back and Escape return to the list. A click outside the dialog closes the whole step.
Set `project.current` to the open folder for explicit relative paths.
Pass the current input method state in `project.composing`.
Report a local folder check with `project.folder_missing` and the original environment and path.

For `FolderDialog`, keep `project.ticket` with the request.
Return the ticket and a `FolderResult` in `LandingEvent.Folder`, including on cancellation.
A folder choice submits at once.
A typed path asks the server to create a missing folder.
Return `Created` or `Rejected` with the original environment and project IDs.

## Notices

Follow the [shared notice rules](../raktar_ui_base/README.md#present-notices-and-deliver-intents).
For the startup banner, use the error root for `banner.sync_scroll`.
Route `banner.selection.scroll_input` after each input.
The landing loop handles these steps for the project banner.

After a failed Start save, send each message from `page.take_announcements()` to the window accessibility service.
Call `page.tick_notices(scene, root, elapsed_ms, active, pointer)` with the window state and pointer position in logical pixels.
Draw again when the timer expires.
The five second timer pauses when the window loses focus or the pointer or keyboard focus rests on the notice.
Dismissal and a new Start request both clear the notice.

Use the error root or `raktar_ui_base.dialog_panel(root.child("project"))` as the parent for `notice_tick`.
Keep the returned queue on the banner.
Announce new messages with `raktar_ui_base.announcements`.
Call `banner.copied` only after the clipboard write succeeds.

## Native tests

Use the [native desktop setup](../../docs/architecture.md#native-desktop-gates) with Blood 0.0.23.
Fetch the workspace dependencies into fresh stores.
From `blood/`, run `./test-ui.ps1 -Expected @{ raktar_ui_welcome = 44 }`.
The scene tests cover light and dark palettes at 400 by 360 and 1100 by 780 logical pixels.
