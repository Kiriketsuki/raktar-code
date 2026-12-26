# Desktop views

`raktar_view` converts records and device state into the data that the desktop displays.
Each reducer returns a new value.
The caller owns the previous value and applies each requested effect once.

The package depends only on `raktar_messages`.
It needs no capabilities for product code or tests.
The caller supplies all identifiers, times, connection states and window measurements.
Times and durations use milliseconds.
Window measurements use logical pixels.

## Open a view

1. Supply one `Catalog` per environment, including each held catalog.
   Use `first_catalog` for the first snapshot and `live` for current server data.
   Keep the time of the latest message from a person separate from the time of any user message.
2. Start each window with `RouteHistory.new()`.
   Use `welcome_gate` on the home route and pass the time of the settings read.
   After the gate opens, call `home_view` with the elapsed wait for the local catalog.
3. Apply a navigation intent with `RouteHistory.apply`.
   Check `HomeView.intent` and `RouteHistory.after_draft` against the current history to ignore a late result.
   Open settings over the current route.
4. Pair each project or thread identifier with its environment identifier.
   Pass the same pair to the sidebar, composer, timeline and work panel.

## Send and recover text

Use `composer_action` for the main control and the send shortcut.
For a first send, call `start_draft` with the three identifiers.
Write `Promotion.persist()` before passing the result of the write to `Promotion.after_save`.
The saved draft keeps the original text while the visible composer accepts new text.

For a started thread, take the approval snapshot before showing cards that typing hid.
Pass each reply and the latest view to `DeclineState.reply`.
Wait for the send state before sending text.
Apply a permission change before the message in `MessagePlan`.
Keep a `PendingText` copy until the server accepts the message or the person recovers the text.

After a restart, use live server data for `Draft.recover` and `PendingText.recover`.
If the composer already has new text, the notice offers the earlier text for copy.

## Display a thread

Use `thread_rows` and `draft_rows` for the sidebar.
Use `presented_run` for status, unread checks and stop controls.
Supply the hidden run identifiers from the thread snapshot.
Keep a `VisitState` for each open thread and start a new one on reopen.

Call `timeline` for the ordered rows.
Pass the open fold keys to `Timeline.visible` and keep `TimelineMemory` in the window cache.
A message from another agent keeps its expanded state in its row.
Discard a history reply when its page token or snapshot generation no longer matches.

Thread links use `raktar://thread/<environment>/<thread>`.
Use `thread_address` to encode each identifier as one URL segment.
Only a web link produces an external open intent.
Use the server platform for file paths and the client platform for keyboard bindings.

Keep one `WorkPanelState` per thread.
Route each read reply to its thread and pass the generation from `PanelRead`.
Call `permissions` when the session scopes change.
A lost file permission clears all displayed file content and pending reads.

## Handle effects

`ViewIntent` carries navigation, notices, clipboard actions, reads, local writes and server commands.
`ServerCommand` pairs an environment identifier with a typed command body.
Use `ServerCommand.intent` with the current session before dispatch.
A queue removal goes to the server even in a read-only session.

Use `safe_text` for approval details and changed file names.
Draw escape spans with a distinct style.
Use the original path for a diff read.

Keep invitation codes only in the current `AccessPage`.
Reconcile the page with each complete invitation list and the current time.
Discard the page when the selected environment changes or the page closes.
Do not log clipboard text, invitations, variable values or command bodies.

## Text rules

The title limit counts Unicode code points after canonical composition.
A cut preserves each grapheme cluster.
The message and approval limits count UTF-16 code units.
The package uses Unicode 17 data for composition, combining classes, tile scripts and invisible characters.
The tile fallback uses `RK` and the palette has twelve positions.
