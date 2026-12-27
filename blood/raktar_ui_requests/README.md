# Approval requests

This package draws approval cards and ended request rows for a thread.
It has no host capabilities. The caller supplies each snapshot, the current draft, and time in milliseconds.

## Draw a thread

1. Keep one `Requests` value for the window. Call `refresh` after each change to `RequestSource`.
2. Supply the current thread, its environment, and the request records and activity items in `timeline`.
3. Use `requests` for a list. Use `request_row` at the matching activity item for a mixed timeline.
4. Draw `composer_warning` near the composer. Pass the composer focus and the time of its last edit through `RequestSource`.
5. Schedule the next refresh with `reveal_in`. Refresh on blur even if the timer has time left.
6. After each layout, call `sync_scroll` with the parent of the rows. It records which cards appeared. Redraw when it returns true.
7. Pass each result of `next_input` to the scene. Supply the same parent and the composer control id.

The parent owns timeline scrolling. Each long prompt and reason has its own scroll box.
The view package names invisible characters and counts hidden UTF-16 code units.
The card draws those names in a separate style and keeps only the visible lines in the scene.

## Answer a request

Route each `RequestEvent` to `handle` with the latest source.
An `Answer` effect carries one server command and a ticket.
Send the command once. Pass the ticket and any failure reason to `reply`.
Include other pending answers in `RequestSource.answering`.

Send each `Intent` effect to the window. The shared notice stack handles dismissal, copy, and the five second timer.
A failed answer leaves the prompt in place. The person can retry it.

## Send a message

Call `send` before the composer clears the draft or loses focus.
If navigation can occur before the first decline, use `prepare` and `start` separately.
The plan checks the cards from the last layout against the latest request records.
Before the first layout, Send declines no request. Send reveals held cards once.
Later requests wait while the person types, even during a decline.

Handle one effect at a time. Only a `Send` effect releases the text to the composer for delivery.
Use the thread in that effect. Keep each draft until the composer accepts the message.
Continue to call `refresh` during declines so that a temporary change can stop delivery.

## Checks

Run the native UI checks from the Blood workspace with the pinned toolchain.
The tests use a headless scene and a fake shell. They open no window.
