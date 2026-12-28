# Thread operations

This package draws thread status, notices, queue rows and the composer action.
The window supplies snapshots, identifiers, shortcut context and time in milliseconds.
The server owns run changes, queue holds, message content and visit times.

## Update a window

1. Keep one `Operations` value for each window. When the window closes a thread, call `leave(closed_at)` with the closure time in milliseconds.
2. Build `OperationSource` from one thread and its environment. Set `thread_cursor` to the cursor of the thread snapshot or latest applied update.
   Supply the time of the last server change in `changed_at`.
3. Pass the current approval summary as `pending_approval`. Without a summary, the header checks the request records.
4. If the page lacks the error item, pass the reason of the presented failure in `failure_reason`.
5. Call `refresh` after each change. Pass `timeline.now` in milliseconds. Refresh each second while a stop line shows.
6. Pass person and agent stop events through `raktar_view.StopState.event` and `observe_stop`. Use the original stop time on each client.
7. Call `visit` on open, on changes, on focus and connection changes, and on timer ticks.
8. Give each `Command` effect to the server once. Pass its ticket, the current window source and the result to `reply`.
   For a successful queue command, pass `Committed(cursor)` with the commit cursor from the reply.
9. Send each `Intent` effect and any intent from `reply` to the window. The window owns timed notices.

The window keeps each thread view for five minutes from closure. The environment and thread ids identify the view.
On a thread switch, `refresh` uses the new source time in `timeline.now` to close the previous view.
Idle time before closure does not shorten the five minutes. Stop timers still count from the original request.
When the view expires, the window clears stop timers and unsent edits.
The window keeps pending queue commands and updates that await a snapshot.
It also keeps refused edits with an open notice and text that needs recovery.
Each reply applies to the ticket of the original command, even while the window shows a different thread.

The window tracks Emergency stop tickets until their replies arrive, even if the run or view has ended.
Pass the `Idle` result of `EmergencyStopped` only for the matching run.
After a successful Emergency stop, the window blocks another stop for that run while the snapshot catches up.
Each retry starts a new ten-second wait. A late event from an earlier request cannot shorten it.

The visit uses the server change time. The clock only controls throttling and retries.
Apply the server visit time from each new snapshot. A visit only moves that time forward.
The server sets the first visit one millisecond before the first message.
The client method `mark_unread` requests a time one millisecond before the presented finish.
The desktop has no control for that command.

## Place the controls

Draw `status_header` in the thread header and `operation_banners` below the top bar.
Keep the error row in the timeline. Call `copied` after a successful copy of the notice details.
Draw `timeline_end` after the activity rows inside the timeline scroll area.
The stop line comes before the queue. Draw `operation_button` at the right end of the composer.
When `main_action` returns `Composer`, draw the ordinary composer action there.

Register `stop_binding` with the current shortcut context.
Route each `OperationEvent` to `handle` with the latest source.
Pass the three control parents and the composer field id in `OperationAreas`.
After layout, call `sync_scene`. Redraw when it returns true.
Pass each input from `next_input` through the scene and repeat the layout steps before the next pointer event.
Keyboard focus follows the same message and control. A change to the action or its data cancels a pointer press.
Narrow rows reserve space for Open sender so that nearby controls stay in place.

## Edit a message

Keep the original draft in `OperationSource.draft` throughout an edit.
Show `composer` in the same field. Use `edit_id` to bind field changes to this edit.
Call `change` with that id and the complete field text. Keep the field read only while the update waits for a reply.

During an edit, route the send shortcut to `update_button`. Never send a new message from this shortcut during an edit.
After an update or cancellation the field shows the original draft again.

The server can accept an update before the thread stream reports it.
Until the thread cursor reaches the commit cursor, the window disables Edit for that message.
The same rule keeps an accepted removal out of the queue.
An earlier change can have the same text as the accepted edit, so always pass the commit cursor.

After each update, check `take_recovery` for a message that left the queue.
Check again whenever the window returns to a thread.
Apply any recovered text to the draft of the named thread. Post the notice once.
The server reports the new text or the cancellation through the thread snapshot.

## Test the controls

Run the native UI tests with the pinned Blood packages and fresh stores.
The tests use a headless scene and a fake shell. They open no window.
