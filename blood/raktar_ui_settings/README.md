# Settings screen

`raktar_ui_settings` draws the settings modal and returns requests for the window to dispatch.
The package and its tests need no capabilities.
They use Blood 0.0.23, `ui`, `raktar_view` and `raktar_ui_base`.

## Open settings

Keep one `Settings` value per window.
Pass the device preferences, platform and current server snapshots to `Settings.new`.
Give it the ID of the opener and a fallback ID for the composer or main area.
For the next visit, call `open` with the current IDs.
To open Providers directly, also pass the environment ID.

Supply the resolved system appearance and clock format.
On Linux, the shell reads the desktop or locale clock preference.
Update `system_clock`, `system_appearance` and `now` when the observations change.
Use milliseconds for `now` and `checked_at`.

## Connect the scene

1. Draw the main view inside `raktar_ui_base.modal_background` with `blocks_background()`.
2. Draw `settings` above it with a stable key. Keep the window buttons above the modal.
   Supply one callback for settings events and one for scroll requests.
   Wrap each scroll request in `SettingsEvent.Scroll`.
3. Before each native input, call `intercept` with the scene, root ID, input and key repeat flag.
4. If it returns an event, send that event to `handle`. Otherwise, pass the input to the scene.
5. Send each settings message from the scene to `handle`. Dispatch the returned requests in order.
6. If `take_sidebar_toggle()` returns true, toggle the sidebar behind the modal.
7. Apply any `scroll_input` to the scene.
8. After layout, call `sync_scroll`. If it returns true, repeat the layout.
9. Apply each `focus_input` to the scene and repeat step 8 until it returns `None`.

Use the same root ID for input and layout.
The headless fixture in [fixture_tests.blood](fixture_tests.blood) shows this loop.
The dim region has no focus target.
The input handler checks both ends of a press and drops stale releases.

## Apply changes

A request carries a `raktar_view.ViewIntent` and a ticket.
For each nonzero ticket, return the outcome to `complete` once.
Use `Saved`, `Failed` with a safe reason, or `NoLongerRejected` for a competing file reset.
Dispatch the requests that `complete` returns, even after the modal closes.
After close, keep the screen state. A late refusal can still show a notice.
Never log a provider request. It can contain a replacement for a sensitive value.

A successful device save also confirms the appearance mode.
Each environment keeps its own shortcut revision.
New rules take precedence over a late shortcut reply.

### Save a provider

Each visit to Providers starts with the confirmed configuration.
The form keeps one ordered draft for the selected environment.
Enter, a change of focus or Close submits changed text.
A switch, addition or removal also submits its change.
A new argument holds an empty string until the user enters text.
After a save, the form uses the trimmed executable and display name.
The provider heading shows the confirmed display name or the default name.

Each environment, provider and profile generation can have one save in progress.
While it runs, the form keeps later changes together.
After the reply, the screen checks access and builds the next request from the draft and the latest confirmed values.
Other environments can save independently.
A replacement provider can start a save or Check immediately.
Replies for the earlier provider cannot change the replacement.

Close takes effect immediately, even if a save is in progress.
The screen keeps the remaining changes with that request until the reply.
This also applies when the user changes pages or environments.
A new visit starts without the earlier draft and its warnings.
A late failure still gives a notice.
A newer server value keeps its place without an earlier list warning.

The screen checks the final variable names together so two rows can exchange names.
When a snapshot confirms a rename, later edits follow the submitted row.
A second visit can supply the missing value for a new variable without adding a duplicate.
If the first save finishes during typing, the form waits for the final name before it joins the two additions.
Reusing a removed name keeps the value and identity of the new owner.
Changes to separate fields of a plain row share the next save.
A private replacement keeps the name and sensitive flag that the user saw during that visit.
The form distinguishes an untouched value, an explicit clear and new text.
Erasing temporary input keeps the stored value.
Clearing a committed edit removes that value, even after another visit changes the name.
The clear survives a selection change or a save reply before the user leaves the field.

A refusal restores the confirmed switch, display name or executable.
During the visit, the form keeps unsaved list edits and marks each affected list with a reason.
A successful retry clears the warning for the confirmed edit.
A server change to another row leaves the draft in place.
The form tracks each argument separately, even when two arguments have the same text.

The screen trims spaces around variable names.
An empty or invalid name blocks variable changes until the user corrects the name or removes the row.
The form marks the affected fields. Other agent settings can still save.

A stored sensitive value has a fixed mark of six bullets.
Local text shows one bullet per grapheme cluster, including text in an open composition.
The screen reader gets the field name and the same bullets.

Click to place the cursor. Drag to select text. Scrolling keeps the selection until the pointer moves again.
Word keys treat the mask as one word. Two or three clicks select the whole line.
Clicking the field cancels an open composition.

A successful save clears Undo and Redo for that value. A version update alone keeps both.
The field keeps any newer edit or clear.
Retyping the submitted value before the reply cancels a queued replacement or clear when the save succeeds.
The form keeps other changes to the row and edits to other rows.

Replacing a full protected selection starts with an empty history.
Enter a replacement before changing its name or turning off Sensitive.
A save for another row uses the stored reference. It never repeats a refused private value.

The screen keeps safe reasons for a refusal.
If a reason quotes a private value, the screen replaces it with a general warning.
It also removes the copy action and replaces unread announcements for that warning.
The same rule applies after close and when a user makes a plain value sensitive.
The screen checks whole values with Unicode 17 letters, marks, numbers and connector punctuation.

When the catalog or profile changes, call `observe` with a complete list of server snapshots.
Include offline environments and the scopes of each session.
Supply the local agent configuration, its check result and the catalog with in-flight runs.
For a stored sensitive value, supply the redacted flag and an empty value.
Wrap each effective keyboard rule with `raktar_view.ShortcutEdit.begin`.
The keyboard page uses the target server rules to check conflicts.

Set `remote` for the environment picker and the Environments and Access pages.
Read `slot()` to select the corresponding view from the access package.
That package owns both page bodies.

## Notices

Pass elapsed milliseconds, window activity and the pointer position to `tick_notices`.
Read `announcements()` once per update and send the returned messages to the screen reader.
After a successful copy, call `copied` with the notice ID.

## Native tests

From `blood/`, fetch the locked packages and run the staged native tests.

```powershell
blood pkg fetch
./test-ui.ps1 -Expected @{ raktar_ui_settings = 895 }
```

The tests use `ui.Scene`, `ui.FakeShell` and `ui.OutlineText`.
They open no windows.
