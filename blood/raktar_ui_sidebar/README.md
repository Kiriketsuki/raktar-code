# Thread sidebar

`raktar_ui_sidebar` draws one list of active threads from all enabled environments.
It uses the [sidebar specification](../../docs/specs/09-sidebar-and-threads.md) for Slice 1 and Slice 2.
It needs no capabilities for product code or tests.

## Prepare the window

1. Create one `Sidebar.new()` for each window.
   If a saved preference exists, set `frame.inline_open` to that value.
   Set `available` to false on a screen without a sidebar.
2. Set `shortcuts` to the current shortcut context.
   By default the sidebar resolves the two actions from `raktar_view.default_bindings()`.
   For saved shortcuts, supply `SidebarBindings` with the effective chords for this context.
   The first supported chord of each action appears in its tooltip.
3. Set `draft_title` from the composer.
   Delete requires confirmation by default.
   If a device preference exists, set `confirm_delete` to that value.
4. Build a `SidebarSource` with the route history, catalogs, drafts, unsent thread text, saved project order and time in milliseconds.
   Include each held catalog.
   Call `refresh` on changes and clock ticks.
   Refresh on entry to a draft before the first edit to preserve its opening preview.
   When an environment is off, keep its drafts in the source.
   The opening preview stays fixed until the route changes.
   If a project leaves the catalog, its saved drafts stay available in the enabled environment.
   The project name returns when the catalog includes it again.

## Draw and handle input

Use a stable window key and its `ui.Id` as the root.
Select a shared palette and apply `Palette.theme()` to the window.
Call `sidebar` in the outer window view.
Pass a function that wraps `SidebarEvent` in the window message and draw the main content in the callback.

1. Pass the latest source, root, command buffer, event and message wrapper to `handle`.
   Apply each returned `raktar_view.ViewIntent` in order. Each intent takes effect once.
   After applying changes, update the source and call `refresh`.
2. After layout call `sync_scroll` with the scene and root.
   If it returns true, draw again and repeat this step.
3. Call `next_step` when layout settles.
   Send an `Input` to the scene. Pass an `Event` through the window update function as in step 1.
   Repeat steps 2 and 3 until `next_step` returns `None`.
   This reveals the rename field before it receives focus.
   During a rename, Home and End move the caret. Page Up and Page Down scroll the list.
   If the window or the list hides the field, the sidebar submits the edit once.
   Escape or loss of edit access cancels the edit.
4. Call `advance_hints` with elapsed milliseconds.
   Invalidate the scene when it returns true.
   Use `raktar_ui_base.pointer_cursor` for the window pointer.

The scene handles Shift plus F10 and secondary pointer events.
Tab and Shift plus Tab move between the enabled menu actions.
If access or the connection returns, the last focused menu action receives focus again.
Escape or an outside click closes the menu even when both actions are disabled.
Clicks on disabled actions or empty space inside the menu leave it open.
If you cancel a press or release outside the window, the menu stays open.
The dismissal area never keeps keyboard focus.
Use `menu_key` for the Windows or Linux Menu key.
If the host receives secondary presses outside the scene, pass their logical coordinates to `context_event`.
Dispatch a returned event once.
The [native scene tests](scene_tests.blood) show the update and layout sequence.

The drawer waits 401 milliseconds after a thread click before it opens the thread.
This lets a second press start a rename while the drawer still covers the main view.
The window must deliver the scheduled message from `ui.Cmds.after`.
Keyboard activation opens the thread immediately.

## Apply results

Keep the current catalog until the server supplies a change.
After a successful local delete, pass the original thread key and project ID to `SidebarSource.deleted`.
For a removal by another client, use `SidebarSource.remote_removal` with the readiness of the saved environment entries.
Both functions check the current route before requesting a replacement.
If the title changes during a delete confirmation, the sidebar updates the warning.
It cancels a held Delete press and ignores an acceptance from an earlier warning.
After each update, finish the layout and input steps before you deliver the next pointer event.

For a failed rename, delete or navigation, use `SidebarFailure.notice` with a public reason.
Send the resulting notice to the window notice queue.
The window owns the clipboard, persistence, network requests and timers.
Keep `raktar_view.VisitState` with the open thread.
Schedule a visit from the actual visibility, focus and connection of that view.
A sidebar selection requests navigation.

Discard and Undo return local writes.
Apply the writes before the next event and refresh the source.
The sidebar retains discarded content for five seconds after the last discard.
A missing project does not interrupt this interval.
Removing an environment clears its discarded drafts and text.
Undo checks for newer text and removed threads before it restores content.

## Run the native tests

Use Blood 0.0.23 and the [native desktop setup](../../docs/architecture.md#native-desktop-gates).
Use fresh stores outside the checkout and set `BLOOD_NO_VERDICT_CACHE` to `1`.
From `blood/`, run `blood pkg fetch` and then `./test-ui.ps1 -Expected @{ raktar_ui_sidebar = 102 }`.
The script checks the pinned sources and removes its temporary workspace.
