# Thread composer

`raktar_ui_composer` draws the editor for a draft or a started thread.
It follows the [composer specification](../../docs/specs/10-thread-creation-and-composer.md).
The window supplies snapshots, time in milliseconds, identifiers and results.
The package needs no capabilities.

## Open and draw

1. Create one `Composer` per window with a `Book` of saved drafts, thread text and the last device choice.
2. Supply the complete environment catalogs and provider profiles in `ComposerSource`.
   Include held catalogs while a machine is away.
   Omit a profile while it loads. An empty profile has no enabled provider.
3. Call `open` for a route. Call `create` for a new thread, including an empty draft that the sidebar offers again.
   Give the sidebar `DRAFT_TITLE` for the draft title.
4. Supply the run in progress for each thread in `runs`.
   Use `raktar_view.queue_rows` for the queue.
   Pass the current stop states from thread operations in `stops`.
5. Call `refresh` for each catalog observation. The default covers a new snapshot of all catalogs.
   Pass `.Environment(id)` for a full snapshot of one environment.
   Pass `.Thread(key)` for one thread update, even when the permission value repeats.
   Pass `.Removed(key)` for an explicit thread removal in a live update.
   Pass `.None` for a change outside the catalog, such as a new focus owner.
   Actions use `.ChangedRecords` to check for a new thread record supplied with the action.
   Call `removed` only when the device removes an environment.
   A missing snapshot alone does not remove a draft.
   A removed draft returns home. An open thread keeps its route and clears the editor.
   The composer ignores the old environment until its entry leaves the catalog.
   When `face.no_connection` is true, show the connection view from the shell.
   When `face.deleted` is true, let the shell choose the next route.
6. Draw `composer` in the area below the top bar.
   Give `Space` the size of this area and of the window in logical pixels.
   Draw the timeline in the callback.
   Call `queue_slot` inside its scroll area after the stop line.
   Thread operations supplies the row controls.

Pass each `ComposerEvent` to `handle` with the latest source.
Apply each returned effect once and in order.
After layout, call `sync_scroll` with the scene and the composer root.
When it returns true, draw again.
Once the layout settles, send each result of `next_input` to the scene.
Repeat this sequence until it returns no input.

The window supplies the current focus owner and any text selection.
Call `activated` when the window regains focus.
Pass unclaimed typed text or pasted text to `unfocused` only when no control has focus.
For a successful cut or paste, pass the visit and edit target from `Clipboard` to `clipboard`.
For a cut, use an empty replacement.

## Deliver a message

- For `Send`, allocate fresh identifiers and call `begin` with the revision from the effect.
  Give a permission change its own command identifier.
- For `Approvals`, let the request cards handle the visible approvals before the editor clears.
  Pass the original thread, text and ticket through this step.
  Reply with `Released` only for the matching send.
  Reply with `Cancelled` when the request cards stop the send.
  Another press of Send during this step shows a notice and starts no further work.
- For `Store`, persist the supplied record before any server call.
  Reply with `Saved` or `Failed` on the same ticket even after thread or environment removal.
  Apply the cleanup effects from this reply before you close the window.
- For `Command`, send the intent with its command identifier to its named environment.
  Reply with `Accepted` or `Failed` for a known outcome.
  Use `Lost` for a connection break when the composer manages retries.
  If the client manages retries, use `Failed` when it exhausts them.
  Use `CreateInterrupted` when cancellation or a blocked retry leaves a dispatched Create without a known outcome.
- For `Stop`, dispatch the command and share the pending state with thread operations.
  For `Check`, request the agent check and publish its progress in the profile.
- Route `Intent` through the window.
  Send each choice and text write to device storage.
  The book already holds these edits.
  Use `AddProject` to open the project step.

Pass each completion to `reply` once.
Use public failure text.

The composer tracks permissions by environment and thread across visits.
The server can accept several changes before the catalog shows the first one.
The chooser follows the last accepted mode while earlier updates arrive.
A live snapshot replaces the displayed catalog history for its environment.
A later click takes priority over an earlier reply.

Catalog updates and command replies share no commit cursor.
A newer thread row can replace an older one before delivery.
The composer can receive only the last row, even when its mode matches the original mode.
The reply can arrive before or after that row.

Before Send or Steer, the composer requests the selected mode if it differs from the server mode.
It also requests confirmation after a lost reply or a conflict with an accepted mode.
If any live row for that thread conflicts with the request, the composer stops the send and keeps the text.
This rule also applies when the row matches an earlier request.
A later matching row cannot settle the conflict.
The next send requires fresh confirmation of the displayed mode, even without another click.
A rejection keeps the text and the choice for a retry.
Confirming the current mode can produce no row.
After confirmation, sends proceed directly until a new conflict or choice.

Stop stays available for an active run with an empty editor while a message awaits its reply.

Call `tick` on reconnect, on thread deletion and at each send deadline.
Deletion clears saved text, pending copies and drafts that point to the deleted thread.
Use the local draft identifier for `RemoveDraft`.
For `SaveThreadText`, empty text clears the saved text for one environment and thread.
The composer ignores delayed edits and waits for pending writes before it removes the stored records.

The composer checks for missing threads only in live catalogs from connected machines.
It waits for a new thread to appear before it treats a missing row as deletion.
A snapshot with 25 or more retired threads can omit older rows.
Removing or reactivating one of those threads does not fill the gap.
The same rule applies when a held snapshot resumes with a row update.
The composer keeps the omitted text and pending records until it receives evidence for that thread or a complete snapshot.
Only a new live snapshot with fewer than 25 retired rows confirms a complete list for that environment.
Use `omitted` to check whether the catalog can omit the selected thread.
Supply `TargetRead.row` from a live page so the app can open the thread after recovery.

A thread message has 60 seconds per try. A first send has no reply deadline.
A connection break permits two more tries with the same command.
Use `early` for the timeline preview and `observed` for evidence of the first message or a run.
After the person closes a copy notice, call `close_notice`.

The composer checks the current live catalog when it receives `CreateInterrupted`.
After a restart or an interrupted Create, call `recover_drafts` as live catalogs and thread reads arrive.
The draft keeps its original message and identifiers until the app can check the target thread.
The target editor keeps any later text, even if it matches the original message.
While Create still waits for a reply, use `observed` for evidence from the thread.
For each pending message, call `recover_message` with its thread and live message evidence.
Removal of an environment cancels its pending recovery work for this window.
If a first send failed, the draft keeps any newer text and offers the earlier text for copying.
Keep the original text until the server accepts it or the person can recover it.

## Native checks

Use Blood 0.0.23 with the [native desktop setup](../../docs/architecture.md#native-desktop-gates).
From `blood/`, run `blood pkg fetch` and `./test-ui.ps1 -Expected @{ raktar_ui_composer = 352 }`.
The tests use a headless scene and a fake shell.
