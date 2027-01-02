# Conversation timeline

The timeline draws the thread header, messages, activity and history controls.
It uses the [conversation timeline specification](../../docs/specs/11-conversation-timeline.md) for both slices.
The package and its tests need no host capabilities.

## Supply the thread

Keep one `Timeline.new()` per window.
Use `TimelineSource` for the latest state of the open thread.

- Pair the thread and environment identifiers in `timeline.key`.
- Supply the current `machine`, server title, catalog, runs, attempts, items, and requests.
- Set `timeline.optimistic` when the composer sends a message. Clear it on failure, queue, or commit.
- Supply a `ThreadRead` for each `show_thread` call with its item identifier and target key.
- Provide times in milliseconds. The timeline displays message times in UTC.
- Use the current snapshot generation. Set `older` to the next page token only when older items exist.
- Set `composing` during text composition. Set `available` to false when the thread disappears.

Before the first page, call `await_history` with the thread key, time and any failure cause.
Show `history_note` at the end of the empty view.
When `history_note_due` returns true, update the view before the next regular refresh.
After the page arrives, call `refresh` on each change and clock tick.
Keep the last records during a disconnect.
Call `leave` when the route leaves the timeline.
The window remembers scroll positions and folds for the 100 most recently visited threads.
Leaving a thread stops follow, even at the live end.
On return, the window restores the visible message and its position.
Pending history and sync requests stay with their thread during these visits.
A message from another agent closes on each visit.

## Draw and route input

Register the italic and bold italic body fonts in the window at `ITALIC_FACE` and `BOLD_ITALIC_FACE`.
The timeline uses these slots for Markdown emphasis.

1. Draw `timeline` with the chat width in logical pixels and a shared palette.
   Use `timeline_with_requests` to draw an approval card at a waiting request.
   The callback receives the request identifier and column width.
2. Pass events to `handle` with the latest source. Dispatch each returned view intent once.
3. After layout, call `sync_scroll` with the scene and the timeline root identifier.
   If it returns true, draw again and repeat this step.
4. Call `next_step` with the scene, root and composer field identifier.
   Route each input to the scene and each event through the window update.
   Repeat steps 3 and 4 until no step remains.
5. Pass composer scroll keys and current input conditions to `composer_key`.
   Apply any returned history intent before drawing again.

The title accepts a double click, F2, Enter or Space.
Use the current `rename_ticket` to match a rename reply.
Pass the ticket and any failure reason to `rename_reply`.
The server supplies the new title.
Send notices to the shared notice stack. Use the warning tone for `timeline-title-warning` and the error tone for failures.

The link hint follows the last keyboard focus change or pointer movement.
With an empty composer, Home stops follow and requests one older page when available.
End in an empty composer resumes follow even while that page loads.

## Apply results

Use `stream` for an assistant or reasoning text chunk.
Pass the resulting snapshot request to the client when the target or UTF-16 offset does not match.
The sync note appears at the end after 400 milliseconds and stays for at least 400 milliseconds.
Supply the completed record through `refresh` when the reply ends.
Replace the snapshot generation after a fresh snapshot.

For a history reply, call `prepend` with the original token and generation, the older records and the next token.
Use `failed` for an error. The retry control stays beside the error.
Pass the source of the requesting thread even when another thread is open.
Keep the updated source for the next refresh.

A copy intent contains the original message, code or selected text.
Call `copied` with the target, current time and any error after the clipboard write.
Use the system browser only for `OpenWeb`.
Pass `OpenPreview` and `OpenDiff` to the work panel.
The server checks file access. The timeline never reads a file or loads a picture.

## Tests

Run the native UI tests from the Blood workspace with the pinned dependencies.
The tests use a headless scene and a fake shell. They open no windows.
