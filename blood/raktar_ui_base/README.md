# Shared desktop controls

`raktar_ui_base` draws native controls and returns typed messages.
Its only workspace dependency is `raktar_view`.
Product code and tests request no capabilities.
The caller owns each window, its state, the clipboard and the event loop.

## Draw and route controls

Select a palette with `palette` and set the window theme to `Palette.theme()`.
The native ring blends the theme text color over the adjacent surface.
The tests check this blend and the solid focus color against each interactive surface.

Give each control a stable key within its parent.
Use the same keys for successive frames.
Use logical pixels for bounds and milliseconds for elapsed time.

| Control | Focus target under its parent |
| --- | --- |
| Button, chip or list row | The control key |
| Icon button or toggle | The control key, then `action` |
| Single line field or rename | The control key, then `field` |
| Multiline field | The control key, then `editor`, then `field` |
| Segments or choice list | The group key, then the choice key |
| Split pane | The pane key, then `divider` |

Tab follows declaration order.
For one Tab stop per choice group, connect both neighbors to `ChoiceGroup.tab_stop` with `tab_links`.
Set the group links to those neighbors.
Apply each `ChoiceEvent.target` with `cmds.focus` and update the value only when `selection` has a key.
Use `nearest_focus` when a row disappears.
For a missing timeline action, it returns the editor inside the composer under the supplied parent.
Use `area_field` to get the focus target of another multiline field.
Call `tab_links` and `scroll_keys` immediately after a switch or icon button to bind its inner action.

Call `default_shortcuts` with the current shortcut context.
Use `native_shortcut` to translate saved chords.
Pass `pointer_cursor` to the window and supply the divider identifier for a resize cursor.
Feed `hint_trigger` and elapsed time to `HintState.advance`.
Keyboard focus opens a hint immediately. A different control under the pointer takes over after 600 milliseconds.
Draw `tooltip` in the outer stack while the hint is visible.

## Edit and scroll

Apply `ui.FieldChange` to the same `ui.TextField` across frames.
For inline rename, apply each `RenameEvent` once and handle the first terminal outcome.
For `multi_line`, pass the available width and the measured monospace advance and line height in `AreaSpec`.
Use the same specification for `TextArea.input`.
Handle clipboard actions in the window.
After a successful cut or paste, pass the returned target and replacement text to `TextArea.replace`.
It rejects a change to a stale revision or selection.

Draw `scrollable` with the last `measure_scroll` result.
Refresh the measurement after layout and invalidate the scene when the result changes.
Register `scroll_keys` after each child control binds its own keys.
Route `ScrollRequest.input` through the scene so the thumb and the wheel share one offset.

## Present a dialog

1. Call `ModalStack.new()` once per window. Draw the covered content inside `modal_background` and block it while a modal is open.
2. Call `ModalStack.open` with the dialog root, the opener and `Dialog.initial_focus`.
3. Draw the active `dialog` last in the window stack. Pass validation and composition state with each field.
4. Send each `DialogEvent` through `Dialog.handle`.
5. After every layout, call `spec.sync_scroll(mut scene, root)`. If it returns true, draw again and repeat this step.
6. Once the layout settles, call `spec.focus_input(scene, root)`. Route each input through the scene and repeat steps 5 and 6 until you get `None`.
7. On acceptance or dismissal, call `ModalStack.close`. Pass a replacement target if the opener has gone away.

Long instructions and long forms scroll separately above the action row.
Tab reaches long instructions after the actions. Page Up and Page Down scroll from a field.
Home and End move the caret inside a field. They scroll to either end when the thumb has focus.
Tab normally reaches the form thumb after the last enabled field and before Cancel.
The thumb remains reachable when every field is disabled.
If scrolling hides the focused field, the thumb takes focus at that position in the Tab order.
Shift with Tab returns to that field. Tab continues to the next field.
Resizing the window reveals the active field. The dialog rejects edits and Enter submissions from hidden fields.

If the active field disappears or becomes disabled, the nearest enabled field gets focus.
At equal distances, the next field gets focus.
If the original field returns before focus moves, it keeps focus and its caret.
With no enabled fields, focus moves to the form thumb or the first available action if the form fits.

The dialog remembers the last enabled control while it is busy.
When the dialog becomes ready, that control gets focus again if available.
The form thumb also keeps its place in the Tab order across this change.

If a button or scrollbar disappears or becomes disabled, focus moves to the preceding control in the Tab order.
If that control is unavailable, the first enabled control gets focus.
For example, if validation disables the focused Save button, focus moves to Cancel. Enter then activates Cancel.

## Present notices and deliver intents

Use `notice_stack` for timed notifications and `notice_banner` for an inline notice.
Match each `NoticeStyle.id` to its queue entry.
Supply the top bar height to the stack.
For `notice_banner`, pass the available width and height before the event callback.
Subtract the top bar and any other reserved space from the container height.
For example, a 48 pixel bar in a 360 pixel window leaves 312 pixels for the inline notice.
Call `notice_tick` with the window activity, pointer position and elapsed time.
Announce the messages returned by `announcements` through the window accessibility service.

Create the selection with `NoticeSelection.new()` and apply `NoticeSelection.handle` to the current queue.
Dispatch the returned view intent once.
Call `NoticeQueue.copied` only after the clipboard write succeeds.

Long notices scroll above their action row.
After layout, call `selection.sync_scroll(mut scene, stack, queue)` and draw again if it returns true.
For an inline notice, use its parent as the stack and pass a queue with that notice.
After each input, route any `selection.scroll_input(scene)` through the scene.
Copying a selection uses line feeds. Copying details preserves the original line endings.

Keep `IntentInbox` on the UI thread.
Open one endpoint per window and reserve a ticket before starting work.
Complete each ticket even after cancellation to release its slot.
Dispatch a bounded batch and close the endpoint when the window closes.

## Run the native tests

Use the [native desktop setup](../../docs/architecture.md#native-desktop-gates) and Blood 0.0.23.
Use fresh stores outside the checkout and set `BLOOD_NO_VERDICT_CACHE` to `1`.
Set `BLOOD_PKG_CACHE` to a fresh package cache before running `blood pkg fetch` in `blood/`.
Run `./test-ui.ps1 -Expected @{ raktar_ui_base = 114 }` in PowerShell 7.2 or later.

The script checks the source digest, stages the pinned UI packages, runs native tests and removes its temporary workspace.
For another native target, use `./prepare-ui.ps1 -Destination <new-directory>` after the fetch.
Give that copy separate stores and remove it after use.
Keep external dependencies in the original manifests.
