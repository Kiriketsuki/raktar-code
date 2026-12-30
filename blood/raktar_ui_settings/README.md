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

Replies can arrive out of order.
Earlier replies cannot undo a later confirmed change or overwrite a new edit.
A successful device save also confirms the appearance mode.
Each environment keeps its own shortcut revision. A newer set of rules takes precedence over a late shortcut reply.

A successful provider save confirms the full configuration.
When you return to Providers, the form shows pending and queued edits for that environment in order.
A queued name or empty sensitive value takes precedence over earlier text.
Later saves keep pending additions and removals. A refusal from an earlier visit cannot discard a new edit.
The form never shows a pending private replacement on a new visit.

The editor uses the same row and switch as the form. Erase temporary text to leave the pending save unchanged.
If a previous visit turned on Sensitive, the field explains that new text follows the result of that switch.
Later value edits follow the same switch until its reply arrives.
An untouched mask keeps the earlier plain value if the switch fails.
A second rename keeps your new name while the earlier reply updates the flag and the untouched value.

If an earlier addition fails while you type, erase your temporary input to discard that row.
You can still click Close or another control if it stays in place and keeps the same target.
Wait for the stored mark before you enter private text.

Direct and queued saves can include a pending plain variable edit.
If either save succeeds first, it confirms that value before the original reply.
The form keeps a refused Sensitive flag change separate from the confirmed value.

When a save changes a sensitive value or flag, the screen queues later edits for that provider in that environment.
After each reply, the screen checks access and builds the next request from the confirmed configuration.
The queue uses the original environment and provider even when you open another page.
A replacement provider has its own queue, even if it uses the same ID.
It can start Check immediately. A reply for the earlier provider cannot change the new check time.
The screen checks the stored mark again before it sends a waiting rename.
Other environments can still save changes.

The screen assigns each row a local ID and tracks the server revision for each save.
It matches arguments by value and launch position. A removal keeps the identity of each remaining argument.
An earlier save can update an unchanged row. It cannot replace a later change to that row.
New rows stay visible while the user edits another row.
If the server changes one row, the form still applies replies and warnings for the other rows in that save.

Each refused field keeps its reason while another request waits for a reply.
If that request saves the same edit, the warning clears.
If the server removes a row, only the warnings for that row disappear. This applies to arguments and variables.
After you close Settings, a refusal still gives a notice if the server has removed the row.
Temporary text and the mask on a sensitive value cannot hide that reason.

If you make a value sensitive, the screen replaces any warning that quotes it with a general warning.
It also removes the copy action and replaces unread announcements for that warning.
The same rule applies to late replies after you close Settings or remove the row.
A later request that repeats the same text for that row keeps this protection.
The screen checks whole values, including values inside quotation marks. It keeps other reasons and their copy actions.
The word ranges use Unicode 17 letters, marks, numbers and connector punctuation.

If you undo a refused edit, only its warning clears.
Other replies preserve the undo until you press Enter or leave the field.
Restoring a submitted draft before a refusal keeps the warning when the draft differs from the saved value.
Leaving Providers clears the draft and its warnings.

An invalid variable name blocks changes to the variable list. You can still save other agent fields.
When you correct the last invalid name, the form saves the waiting changes together.

While you correct a name, the form keeps the latest server value unless you edited that value.
If the server locks or removes the corrected name, press Enter or Tab to save the waiting changes.
Clicking another field also saves them.
If you undo all waiting changes, the form sends no request.

Restoring a name does not repeat a pending or refused removal.
The removal warning clears when the server confirms that the variable is absent.
If the server changes the variable instead, the form shows the new value or its stored mark.
The row shows a warning. Other saves preserve the new value.
A queued rename cannot repeat a refused removal on another row.
A successful Enable change cannot clear a removal warning, even if the refusal arrives later.
Review the row before you edit it or remove it again.

If the server refuses a name, plain value or Sensitive change, the form keeps that edit for retry.
The other fields still receive server updates.
An Enable or argument save can confirm a variable edit from an earlier request.
The form clears only the edits that the server confirmed.

Each field keeps its own ticket when a later request repeats that edit.
For example, a rename can include a value that still awaits a reply.
If another save confirms the value, a refused rename leaves only the name unsaved.
If a retry fails, the form keeps each remaining edit and masks sensitive values.
If you reverse the refused change while a name is invalid, the next correction saves only the remaining edits.

The form compares your edit with the latest queued or pending change for that row.
When no request applies, the form uses the current server value.
A pending Enable or argument save can carry a refused variable edit. You can still retry that edit.
If you undo temporary typing, the pending save keeps its ticket. The form sends no duplicate request.
If you return to an earlier server value during a retry, the form saves that change.

The screen trims variable names with the same Unicode rules as the server.
Spaces at either end of a name do not cause a save or unlock a stored value.
If the server adds the new name before you submit a rename, the form keeps both variables.
This also applies when an invalid name in another row blocks the save.
The new variable keeps its own value and sensitive flag, even if you already submitted the rename.
An earlier value change stays with the original variable while its save awaits a reply.

If a stored value locks the name field during an edit, focus moves to the value field.
A later save keeps the stored reference without sending a value.
If the server removes the row during an edit, focus moves to another text field.
Enter cannot remove another row.

If a private value fails to save, enter a replacement to retry.
Edits to other rows never resend that value.
Erasing an unsaved replacement keeps the stored value.
If a value becomes private during a rename, the form keeps the stored variable and adds the new name separately.

You can type another replacement while the first save awaits a reply.
The form keeps your new input when the server reports the stored value.
If you erase a temporary edit and leave, the form still tracks the pending save.
If you type the same replacement again before the reply, the form sends no duplicate.

If the server changes the row to plain text, the field keeps your private draft masked.
Erase that draft to restore the plain server value.
If a newer server update replaces a pending save, the form releases its lock.
If the server then reports a stored value, the form discards the earlier masked draft.
The name and Sensitive controls stay locked until you type a replacement.

To rename a sensitive variable, enter a replacement and move directly to its name.
If the server confirms your replacement while you type the name, the form keeps your edit.

To make the replacement plain, move directly to the Sensitive switch and turn it off.
Only a replacement you entered during this visit allows that switch on a stored row.
Correcting an invalid name keeps this choice, even if you cleared the plain text.
If you turn Sensitive on again, the form saves your replacement as a sensitive value.
If both saves fail, the form keeps your plain text and the reason for the second refusal.

The first private reply preserves this switch and your next plain edit.
If you clear the plain field, the form saves an empty string even when the switch awaits a reply.
If you then turn Sensitive on, earlier replies leave the field empty and sensitive.
Temporary typing that you erase preserves this choice. A rename keeps the same row.
The screen never reveals the old stored value.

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
./test-ui.ps1 -Expected @{ raktar_ui_settings = 823 }
```

The tests use `ui.Scene`, `ui.FakeShell` and `ui.OutlineText`.
They open no windows.
