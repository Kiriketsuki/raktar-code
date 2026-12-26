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
3. Pass the supervisor to `Client.new`. Call `pump()` on each client every event loop turn.
   Network workers send replies and frames to a separate queue for each client.
   The pump signs remote calls and saves credentials through the device store.
4. Read `client.supervisor.state` and `reason`. A matching environment snapshot starts the connected state.
   Wait for `session` before enabling controls that need a scope.
5. Call `retry()` for a manual retry. Call `network_changed()` after a network change or a return to the app.
   Call `set_enabled(false)` to pause a remote entry.

Use the device storage layer for the platform. Supply the clock, random source, file system, threads, network, poller, trust roots and host lookup.
A host lookup must respect the transport deadline.
Use `current_time()` for calls that take a time. Use its `ms` field for subscriptions.
Monotonic time controls waits. Unix seconds control proof times and expiry.

## Add and remove routes

Run `join_environment(store, input)` outside the event loop. It reads the public card before it sends the invitation.
A successful call returns the saved entry. Start a new supervisor or call `refresh(entry)` on the existing one.
The caller must keep the entry private. It contains credentials.

Use `reorder`, `remove_route` and `forget` on the supervisor.
Pump the client after removal to dispatch one session end if the entry was connected.
Use `stop()` to take ownership of any remaining workers at shutdown.
The host can join them outside its shutdown deadline.
Use `close()` when the caller can wait for every pending operation.

## Read and send

Call `streams.watch(topic, ms)` for each reader and `streams.release(topic, ms)` when it leaves.
Read `streams.status(topic)` for the cursor and marker state.
The environment subscription starts automatically. Other subscriptions wait for the profile and the required scope.
Read `streams.catalog`, `streams.access`, `streams.environment` or `streams.thread(id)` for the held data.

Call `submit(call, current_time())` and keep the ticket. Use `older(thread_id, current_time())` to prepend a history page.
Call `take(ticket)` to collect the outcome once. A missing outcome means the request is still pending.
Only Send message repeats after a connection break. It keeps the command ID and has a fresh 60 second limit per try.
A socket close ends other open command tickets. A late reply cannot complete a new ticket.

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
