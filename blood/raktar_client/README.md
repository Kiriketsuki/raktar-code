# Environment client

Create one `Client` for each environment. Keep it for the life of that environment.
The client owns its connection, subscriptions, held data and request tickets.
The desktop owns windows, server processes and views.

## Connect

1. Create the local supervisor with `Supervisor.local(store)`.
   Call `ready(port, startup_token)` only while the shell holds the readiness report.
   Call `process_ended()` as soon as the process exits.
2. Load remote entries with `store.load_environments()`.
   Keep the local client running when secure storage fails.
   Pass each entry to `Supervisor.remote(store, entry)`. A disabled entry stays offline.
3. Pass the supervisor to `Client.new`. Each client starts a worker for its own storage and network tasks.
   Call `pump()` on each turn of the event loop. The pump queues a tick and returns immediately.
   The worker combines pending ticks. Its socket queues hold at most 16 messages each.
4. Use `client.access().try_with_mutex({ mut d => d.supervisor.state })` to read the state.
   If the worker is busy, the callback does not run. Try again on the next turn.
   Use short callbacks for supervisor reads, subscriptions, request tickets and local process events.
   A matching environment snapshot starts the connected state. Wait for `session` before enabling controls that need a scope.
5. Call `client.manage(.Retry)` for a manual retry. Call `network_changed()` on the supervisor when the app resumes or the network changes.
   Use `client.manage(.SetEnabled(false))` to pause a remote entry.

Provide `raktar_device.WindowsWorkerStorage` or `raktar_device.LinuxWorkerStorage` at the host root.
The worker installs its own device storage layer. Supply the file system and the Linux process service for secure storage.
Supply the clock, random source, threads, network, poller, trust roots and host lookup.
A host lookup must respect the transport deadline.
Use `current_time()` for calls that take a time. Use its `ms` field for subscriptions.
Monotonic time controls waits. Unix seconds control proof times and expiry.

## Add and remove routes

Run `join_environment(store, input)` outside the event loop. It reads the public card before it sends the invitation.
A successful call returns the saved entry. Start a new supervisor or call `refresh(entry)` on the existing one.
The caller must keep the entry private. It contains credentials.

Queue storage changes with `manage`. Use `.Reorder`, `.RemoveRoute`, `.Forget` or `.Reload`.
If the queue is full, try again before the next pump. Collect each accepted change with `take_change()` before sending another.
When connected, the worker sends one session end before it removes the last route or entry.
It does not wait for the reply. If signing stays blocked, the worker returns a storage error and keeps the entry.
Retry the removal after the device key becomes available.
Manual retry reads the saved routes again. The client checks the saved route and credential before signing.

Use `stop()` at shutdown. It returns the environment worker so the host can join it outside the shutdown deadline.
The worker completes an accepted change, cancels HTTP waits and socket upgrades, then joins its network workers.
Use `close()` when the caller can wait for every pending operation.

## Read and send

Call `streams.watch(topic, ms)` for each reader and `streams.release(topic, ms)` when it leaves.
Read `streams.status(topic)` for the cursor and marker state.
The environment subscription starts automatically. Other subscriptions wait for the profile and the required scope.
Read `streams.catalog`, `streams.access`, `streams.environment` or `streams.thread(id)` for the held data.

Call `submit(call, current_time())` and keep the ticket. Use `older(thread_id, current_time())` to prepend a history page.
Call `take(ticket)` to collect the outcome once. A missing outcome means the request is still pending.

A late reply can move a notice across the history token or change its place among the visible rows.
The server assigns positions before it hides blank answers. The client records which rows came from history.
It requests a fresh snapshot when a new notice joins run rows.
An update can change row order or hide a reply. If history then reveals a notice, the client requests a fresh snapshot.

An answer with text or an active stream hides completed blank replies in the same run.
If the stream ends with only white space, a fresh snapshot can reveal those replies.
When a visible answer grows, the client keeps the current snapshot and any pending history request.
This rule also applies to answers on earlier pages.
History can include an edit before the socket delivers the original reply.
Beside a notice, the first socket event can move a reply across the page boundary.
If the timestamps match, the client accepts growth only when the new text starts with the full text from history.
Otherwise it requests a fresh snapshot to recover any displaced rows.

A hidden blank can leave a gap beside a notice. The client requests a fresh snapshot to check that gap.
If the next history response matches, the client can accept the page while a visible reply grows.
A change in row order or visibility requires another check.

Read a queued message from its run record. The queue hides all rows for the run.
After removal, a fresh snapshot restores conversation notices and keeps the start hidden.

Each history request belongs to one snapshot. A replacement cancels the old request even when both snapshots have the same token.
The ticket returns `Cancelled`. Call `older` again after the replacement arrives.
An ordinary replay keeps the pending request.

Send message and Create thread can repeat twice after a connection breaks.
Both keep the original command ID. Send message has a 60 second limit per try.
A pending send can expire during reconnection. Create thread has no separate time limit.
After a local restart or route change, the client checks the environment identity and the new scopes.
Pending commands resume only if these checks pass.
A socket close cancels other commands and interrupts their HTTP waits. A late reply cannot complete a new ticket.
The client sets `interrupted_create` when cancellation leaves a dispatched Create without a reply.
It sets the same flag if a later try cannot proceed because preparation, authorization or renewal fails.
The client keeps the reason for the failure. The server may already hold the new thread.
The flag stays clear for a failure before the first dispatch, a refused command or exhausted retries.

## Wire choices

Use the route and envelope names in `raktar_wire`.
A command payload contains the checked record from `raktar_messages.encode_command`.
Session calls use the Bearer header. Remote calls also use the DPoP header.
Remote start, renewal and socket open use DPoP without a Bearer header.
The socket proof binds the pass. The signed address omits the query.

The environment snapshot uses `environment_profile` and the names of its other parts in snake case.
An update carries `part` and `value`. The part name uses kebab case.
The catalog uses `project-changed`, `project-removed`, `thread-changed` and `thread-removed` for the change type.
A change contains a full `record` or the removed `id`. Thread changes also carry `location`.
The thread projection contains the thread, items, plans, runs, requests and attempts.
An event update carries the encoded domain event. A text update uses the wire text chunk.
History follows the original row positions even if an update moves a displayed row.
Unknown activity types advance the cursor without adding a row. Page limits include their encoded bytes.
