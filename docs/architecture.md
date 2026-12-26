# Raktar Code architecture plan

This plan gives the Rust architecture for Raktar Code.
It follows [00-overview.md](specs/00-overview.md) and [areas.md](specs/areas.md).
It sets the port boundaries for the later moves to Rattle and Blood.
This change adds one file: `docs/architecture.md`.

## Fixed owner decisions

The Owner fixed these decisions. The plan keeps them fixed.

- **D1.** Two processes. One server runs for each environment. The desktop app is a client of the wire protocol. For the first slice, the desktop app starts one local server and connects over loopback.
- **D2.** The logic core is one crate of pure functions. Commands go in. Events and follow-up actions come out. Projections come from events. The core has no IO, no clock, no random source, no async runtime and no thread. Time and identifiers enter as inputs.
- **D3.** The logic core moves to Rattle later. Rattle accepts a Rust dialect with limits. So the core uses no third-party crate, no procedural macro, no build script and no unsafe code. The core also uses no dyn trait object, no static mut and no union. It uses standard derives only. A panic aborts in Rattle, so the core returns each error as a value.
- **D4.** Process control, pseudo-terminals, Git commands and file watching move to Blood later. Put them in one host crate behind a message interface. Each call and each reply is plain data that can cross a process boundary. No callback and no borrowed data crosses that interface. After the first trial the parts stay in Rust until a new trial.
- **D5.** Adapter crates may use the Rust ecosystem: an async runtime, SQLite, JSON and a socket library. Each adapter crate lists its allowed dependencies.
- **D6.** The first provider is ACP over standard input and output. A small fake ACP agent in the workspace proves the slice in tests.
- **D7.** The desktop app targets Windows and Linux. macOS comes after the first version. The server and the core stay portable to macOS.
- **D8.** Each crate name starts with "raktar-".
- **D9.** The core boundary is message shaped, like the host boundary. The message types and one codec for commands, events, follow-up actions and read model changes live in `raktar-messages`. That crate uses the standard library only and follows every Rattle rule of the core. The store saves core data as the text that this codec writes. After the move to Rattle, the Rust server and the Rattle core both compile this one crate. So no second definition of an event exists. In the first slice the server calls the core in process with typed values. Later the server sends the same messages to a core process.
- **D10.** The store holds no rule. Decision state is the small state that the core needs to decide a command. The decision state holds no text of a conversation. It lives in memory in the command task, and startup rebuilds it. Read models are the records that clients read in snapshots and history pages. The core computes each read model change as plain data: a kind, a key, the record text, or a delete. The store applies those changes in the commit transaction and serves ordered reads by kind and key. It holds no read model rule and needs no core type.
- **D11.** Unsafe code stands only in `raktar-win32` and `raktar-wayland`. Every other crate forbids it.

## 1. Workspace layout

The workspace holds one crate per purpose.
Each crate owns one boundary.
The table lists each crate, its purpose, its allowed dependencies and the later language for the boundary.

| Crate | One purpose | Allowed dependencies | Later language |
|:---|:---|:---|:---|
| `raktar-messages` | One definition of core message types and the codec for commands, events, follow-up actions and read model changes. | None. It uses only the Rust standard library and follows the core rules. | Rust and Rattle |
| `raktar-core` | Pure decision logic for all state. Commands enter. Events, follow-up actions and read model changes leave. | `raktar-messages` only. | Rattle |
| `raktar-launch` | One protocol between a parent process and its child over private streams: the local launch message, the readiness report, the startup secret rules and the startup token check. | `serde`, `serde_json`, `hmac`, `sha2` | Rust |
| `raktar-wire` | Wire protocol envelope, framing limits and version rules for clients and server. | `serde`, `serde_json` | Rust |
| `raktar-store` | SQLite event log, read models, repeat-safe command records and follow-up action queue. It stores text and holds no rule. | `rusqlite` | Rust |
| `raktar-host` | One message interface for process control, pseudo-terminals, Git commands and file watching. | `process-wrap`, `serde`, `serde_json`, `tokio`, `winapi-util` on Windows, `libc` on Unix for constants only, later `portable-pty` and `notify` | Blood after a new trial |
| `raktar-win32` | Safe Windows helpers for process control. The crate is empty on macOS and Linux. | `windows-sys` on Windows | Rust |
| `raktar-wayland` | Safe Wayland activation helper for a second app start. The crate is empty on Windows and macOS. | `raw-window-handle`, `rustix`, `wayland-backend`, `wayland-client` and `wayland-protocols` on Linux | Rust |
| `raktar-provider-acp` | ACP provider protocol driver for one provider worker. It uses the official ACP types and connection engine. | `agent-client-protocol` without default features with `unstable_session_fork`, `futures`, `serde_json` | Rust |
| `raktar-server` | One environment server process. It owns tasks, command order, storage, host link and provider workers. | `raktar-messages`, `raktar-core`, `raktar-launch`, `raktar-wire`, `raktar-store`, `raktar-host`, `raktar-win32` on Windows, `raktar-provider-acp`, `tokio`, `axum`, `futures`, `serde`, `serde_json`, `tracing`, `tracing-subscriber`, `getrandom`, `uuid` | Rust |
| `raktar-client` | Client side of the wire protocol for the desktop app and tests. It owns connection, access session, subscriptions and cursor resume. | `raktar-wire`, `serde`, `serde_json`, `tokio`, `futures`, `reqwest`, `tokio-tungstenite` | Rust |
| `raktar-fake-agent` | Small fake ACP agent binary. Tests use it as one local ACP agent. | `agent-client-protocol` with `stdio`, `tokio` | Rust |
| `raktar-app` | Native desktop app and desktop shell. The crate exists on main as an empty window. It is a client of one local server. | `raktar-client`, `raktar-wire`, `gpui`, `gpui_platform`, `pulldown-cmark`, `serde`, `serde_json`, `getrandom`, `icu_properties`, `icu_normalizer`, `jiff`, `unicode-segmentation`, `raktar-win32` and `windows-registry` (Windows only), `raktar-wayland` and `raw-window-handle` (Linux only), `embed-resource` (build script) | Rust |

### Core and message rules for Rattle

`raktar-core` depends only on `raktar-messages` and has no build script.
`raktar-messages` depends on nothing and has no build script.
Both crates use standard derives only: `Debug`, `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`, `Ord`, `Hash` and `Default`.
Neither crate uses `unsafe`, `dyn` trait object, `static mut`, union or procedural macro.
Both crates have no IO, no clock, no random source, no async runtime and no thread.
Time, identifiers and all other inputs enter as command values.

`raktar-messages` owns one codec for its commands, events, follow-up actions and read model changes.
The codec uses the standard library only. The codec writes one versioned text form for each core value.
The store saves core data as the text that the codec writes. No second definition of an event exists in another crate.
The wire crate carries read model records and never defines event types.

After the move to Rattle, the Rust server and the Rattle core both compile `raktar-messages`.
The server maps core commands and read model changes to wire messages. It passes core text to the store.
The wire crate and store crate never leak their types into these crates.

Both crates return every error as a value. Production paths use no `panic!`, `unwrap` or `expect`.
The core owns thread, run, attempt and turn decisions. It also owns queue, steer, stop, request, retirement, recovery and read model rules.
A guard test in `raktar-server` checks both crate manifests and source for banned dependencies and constructs.

## 2. Dependency graph

The graph has no cycle.
The arrows point from a crate to each crate it uses.
The core depends on no other crate.

| Crate | Workspace dependencies | Third-party dependencies |
|:---|:---|:---|
| `raktar-messages` | None | None |
| `raktar-core` | `raktar-messages` | None |
| `raktar-launch` | None | `serde`, `serde_json`, `hmac`, `sha2` |
| `raktar-wire` | None | `serde`, `serde_json` |
| `raktar-store` | None | `rusqlite` with `bundled` |
| `raktar-host` | None | `process-wrap`, `serde`, `serde_json`, `tokio`, `winapi-util` on Windows, `libc` on Unix for constants only, later `portable-pty` and `notify` |
| `raktar-win32` | None | `windows-sys` on Windows |
| `raktar-wayland` | None | `raw-window-handle`, `rustix`, `wayland-backend`, `wayland-client`, `wayland-protocols` on Linux |
| `raktar-provider-acp` | None | `agent-client-protocol` without default features with `unstable_session_fork`, `futures`, `serde_json` |
| `raktar-server` | `raktar-messages`, `raktar-core`, `raktar-launch`, `raktar-wire`, `raktar-store`, `raktar-host`, `raktar-win32` on Windows, `raktar-provider-acp` | `tokio`, `axum` with `ws`, `futures` without default features, `serde`, `serde_json`, `tracing`, `tracing-subscriber`, `getrandom`, `uuid` |
| `raktar-client` | `raktar-wire` | `tokio`, `futures` without default features, `reqwest` without default features, `tokio-tungstenite`, `serde`, `serde_json` |
| `raktar-fake-agent` | None | `agent-client-protocol` with `stdio`, `tokio` |
| `raktar-app` | `raktar-client`, `raktar-wire`, `raktar-win32` on Windows, `raktar-wayland` on Linux | `gpui`, `gpui_platform`, `pulldown-cmark`, `serde`, `serde_json`, `getrandom`, `icu_properties`, `icu_normalizer`, `jiff`, `unicode-segmentation`, `windows-registry` (Windows only), `raw-window-handle` (Linux only), `embed-resource` (build script) |

```text
raktar-app -> raktar-client -> raktar-wire
raktar-app -> raktar-wire
raktar-app -> raktar-wayland
raktar-core -> raktar-messages
raktar-server -> raktar-messages
raktar-server -> raktar-core
raktar-server -> raktar-launch
raktar-server -> raktar-store
raktar-server -> raktar-wire
raktar-server -> raktar-host
raktar-server -> raktar-win32
raktar-server -> raktar-provider-acp
```

The topological order is messages, core, launch, wire, store, host, win32, wayland, provider-acp, fake-agent, server, client, app.
Tests of `raktar-fake-agent` use `raktar-provider-acp`, `futures`, `raktar-server` and `raktar-client` as dev dependencies.
Tests of `raktar-server` use `raktar-client` as a dev dependency.
Tests of `raktar-client` use a scripted server inside that crate.
No test edge forms a cycle.
The store needs no core type and depends on no workspace crate.
`portable-pty` and `notify` are later dependencies outside the first slice.

## 3. Wire protocol technical frame

The wire protocol spec defines each message later.
This section fixes the transport, framing, message shape and versioning.

### Transport

Loopback TCP carries the wire protocol for the first slice.
Unary commands use HTTP/1.1 request and reply pairs.
A connection pass opens a socket channel.
The socket channel uses WebSocket on the same loopback listener.
The server binds `127.0.0.1` and writes its port for the environment runtime.
The handshake trades the pass for an access session with scopes.
The server checks the scope of every command.
Remote routes and TLS wait for area 18.

### First sign-in

The desktop shell generates one startup secret from OS random bytes for each app run.
The shell picks the port.
The shell starts the server as a child process with standard input piped.
The shell sends one local launch message on standard input.
The message carries the home path, bind host, port, startup secret and startup token.
The startup secret never appears in process arguments or logs.
The server checks the startup token against the startup secret and the current or adjacent twelve-hour window.
The server sends the readiness report as one line on standard output.

### Framing

One HTTP body holds one UTF-8 JSON message envelope.
One WebSocket text message holds one UTF-8 JSON envelope.
HTTP bodies use the `application/json` content type.
The wire protocol spec sets body and frame size limits.
Oversize input gets an error tag.
The server closes the socket channel on a framing failure.

### Message shape

The envelope holds five fields.
They are `version`, `kind`, `id`, `name` and `payload`.
`kind` is one of `command`, `reply`, `error`, `subscribe`, `unsubscribe`, `snapshot` or `update`.
`id` matches a command with its reply or error.
`name` names the operation or stream.
`payload` is an operation object.
Commands and replies use HTTP.
Subscribe and unsubscribe frames, snapshots and updates use the socket channel.
The wire protocol spec defines every operation, field and error tag.
The server owns the mapping from read model text to wire messages.
Every command carries a client command id for repeat-safe retries.
Snapshots and updates carry a cursor.
The cursor equals the last event sequence number in the message.
Resume sends the last cursor and replays ordered updates.
When replay cannot fill the gap, the server sends a fresh snapshot.
A command reply carries the cursor after its commit.
The client uses that cursor to order the reply against socket channel updates.
The server closes a slow client.
The client reconnects from its last cursor.

### Thread events

Each thread event payload is the whole record after the change. A record has the same form in a snapshot and in an event.

| Event type | Payload | Part of the thread view |
|:---|:---|:---|
| `thread.created`, `thread.renamed`, `thread.retired`, `thread.reactivated` | The thread record | `thread` |
| `thread.deleted` | The thread record | The view ends |
| `run.created`, `run.updated` | The run record | The run with this id in `runs` |
| `attempt.created`, `attempt.updated` | The attempt record | The attempt with this id in its run |
| `activity_item.changed` | `item` and optional `continues_from` | The item with this id in `items`, in the order of `ordinal` |
| `approval_request.pending` | The approval request record of spec 12 | The request with this id in `pending_requests` |
| `approval_request.ended` | The request id and the outcome | The request leaves `pending_requests` |
| `thread.capabilities_updated` | The thread capabilities record of spec 05 | `capability_report` |

`activity_item.changed` carries the whole activity item record of spec 03.
The body of a message item holds role, maker, text and created_at.

`continues_from` is the length of the text before the step, in UTF-16 code units.
It is present only when the new text continues the old text.
A text step has no event type of its own.
Such a step changes only the text, the time of the change, and the status from `running` to `completed`.
The server sends a text chunk only for an item with status `running` or `completed`.
For another status it sends the whole item.
See `docs/specs/02-wire-protocol.md` B32 and `docs/specs/05-provider-engine.md` B140 and B141.

### Versioning

Major version one appears in the URL path `/v1/`.
The envelope `version` field also carries the major version.
The server rejects a different major version at the handshake.
Within one major version, new optional fields can appear.
Clients ignore unknown fields.
A breaking change needs a new major version.

## 4. Storage approach

The state home holds one SQLite database.
`raktar-store` is the only crate that opens it.
The store enables write-ahead logging, foreign keys and a busy timeout.
Bundled SQLite gives the same version on Windows and Linux.

A projection and a read model are the same thing. This plan uses read model for that record.

The architecture keeps two kinds of state.
Decision state is the small state that the core needs to decide a command.
It lives in memory in the command task, and startup rebuilds it.
Read models are the records that clients read in snapshots and history pages.
The store holds read model rows by kind, key and record text.
A row can also carry its thread id and place in that thread.
It holds no read model rule and needs no core type.

The event log is the source of truth.
The `events` table holds `seq`, `event_id`, `kind`, `schema_version`, `time`, `payload`, `command_id` and `actor`.
The core codec writes the event text in `payload`.
The version in the codec text is the authority for the value format.
The `schema_version` column copies that version for each event row.
No other crate defines event types.
The store appends rows and never updates or deletes them.

The `command_records` table keys the client command id to the stored reply text.
A repeated command id returns the stored reply and commits no new event.

The `follow_up_actions` table holds queued action text with a status. The status values are pending, started, done and failed.
A restart returns started actions to pending.

The core computes each read model change as plain data.
One change holds a kind, a key, the record text and optional thread id and place. Another change holds a kind and a key and deletes that record.
The store applies read model changes in the commit transaction.
It serves ordered reads by kind and key for snapshots and history pages.
It also serves one kind of one thread, newest first, below a place and with a limit.
The same read returns the projection position.

The store task commits one transaction for each command.
The transaction appends events, applies read model changes, writes the command record and queues follow-up actions.
A crash leaves all rows or no rows.

To rebuild read models, the command task replays event text through the core codec.
The store then receives the computed read model changes.
Startup replays event text to rebuild decision state.
Tests assert that rebuild equals incremental state.

Environment settings use the same command and event path.
Client settings and local interface state stay on the desktop app.
Search index, cleanup tasks and space reports wait for later area 03 work.

## 5. Concurrency model

The server uses one Tokio multi-threaded runtime.
Each task owns its state.
Tasks exchange plain data over bounded channels.

| Task | State it owns | Interfaces |
|:---|:---|:---|
| Command task | Decision state in memory, current cursor, pending command ids and core inputs | Store task, host task, provider tasks, follow-up task, connection tasks |
| Store task | One SQLite connection and its open transaction | Command task for commits and connection tasks for ordered reads |
| Host task | Child processes, pipes, pseudo-terminals, Git child processes and file watches | Command task, provider tasks and server router through host messages |
| Provider task, one per provider worker | One provider protocol driver state, worker request ids and turn stream | Command task and host task |
| Follow-up task | Dispatch of committed follow-up actions | Command task, provider tasks and host task |
| Connection task, one per connection | Socket, access session, scopes and subscription list | Command task and stream tasks |
| Stream task, one per socket channel | Bounded update queue and subscriber cursor | Command task and connection task |
| Startup task | State home lock, listener, migrations gate, readiness report and shutdown | All tasks |

In Slice 1 the host crate runs as one task inside the server process.
After a new trial the host task can become a Blood process behind the same messages.
In Slice 1 the server calls the core in process with typed values. Later the server sends the same messages to a Rattle core process.

### Command order

All commands and external facts enter the command task through one bounded inbox.
Sources are connection tasks, provider tasks, host task and follow-up task.
A server clock stamps time.
The server boundary supplies new identifiers.

The command task handles one input at a time.
It checks the scope, the command id and the current decision state.
It calls one pure core function with the input and current state.
The core returns events, follow-up actions, read model changes, a reply or an error.
The command task encodes events and follow-up actions with the core codec.
The command task sends the batch to the store task and waits for the commit.
The store returns committed events with sequence numbers and the commit cursor.
After commit, the command task applies events to its decision state and moves the cursor.
It sends the reply with the commit cursor and queues ordered updates for stream tasks.
The command task hands follow-up actions to the follow-up task after commit.
Follow-up work never runs inside the core.
Follow-up results return to the command task as new inputs.
Their place in the inbox sets their order.

One command at a time makes command order, commit order and event sequence order the same. The core needs no lock.
A duplicate command id gets the stored reply with its cursor and creates no event.
A full stream queue closes that socket channel.
It never blocks the command task.

Startup recovery loads event text and the cursor. It replays event text through the core codec to rebuild decision state.
It then queues pending follow-up actions.
The host task stops stale provider workers.
The core receives a recovery input with the restart time.

The desktop app keeps local interface state on the GPUI main thread.
`raktar-client` owns its connection state and Tokio runtime on one background thread.
It sends plain updates to the app through a channel.
The UI never blocks on network IO.

## 6. Error and logging model

### Error model

| Layer | Error rule |
|:---|:---|
| Core | Each fallible function returns a `CoreError` value. The codec returns an error value on bad text. The core validates inputs and uses checked arithmetic. A panic is a defect. |
| Adapters | Each adapter returns an error value with a stable tag and safe detail. It maps OS, SQLite, JSON and protocol failures. |
| Server | The server maps core and adapter errors to wire error replies. Each reply has a tag, a message and a retryable flag. Internal details stay in logs. |
| Task failure | A failed connection or stream task closes its socket channel. A failed command, store or host task stops the server process. |
| Retry | A retry uses the same command id. Repeat-safe command records make the retry safe. |

Wire error tags use stable kebab-case strings.
The wire protocol spec owns the tag list.
A tag keeps its meaning for a major version.
Error replies carry no secret, no connection pass, no raw file path and no prompt text.
The core emits no log and returns every failure as a value.

### Logging model

`raktar-server` writes one structured JSON log line per record to standard error.
`tracing` and `tracing-subscriber` format the line.
The desktop app captures the server output when it starts the local server.
Area 25 later owns log files, traces and export.

Every line carries time, level, component, event name and environment identity.
It carries error tag, request id, command id, event sequence number and thread id when known.
Info records cover startup, shutdown, migration, access session open, access session close and state changes.
Debug records cover each command, event and host call.
Logs exclude secrets, connection passes, startup secrets, prompts, file contents and tool output.
Log fields use identifiers and tags in place of secret or user text.
The host crate, provider protocol driver and core return error values.
The server logs them at the boundary.

## 7. Test strategy

| Layer | Test kind | What the test proves |
|:---|:---|:---|
| `raktar-core` | Unit tests with fixed time and identifiers | Command rules, event rules, read model rules, error values and boundary inputs. Codec round trip covers each core value. Read model rebuild equals incremental state. A guard test checks banned dependencies and constructs. |
| `raktar-wire` | JSON contract tests | Envelope round trip, unknown field tolerance, version rejection, size limits and error reply shape. |
| `raktar-store` | SQLite integration tests in a temp folder | Atomic commit, repeat-safe command ids, read model change apply, ordered reads, migration gate, restart and follow-up recovery. |
| `raktar-host` | Process integration tests | Spawn, pipes, kill, timeout and Git call. Later tests cover pseudo-terminal echo and file watch. Message data survives serialization. |
| `raktar-provider-acp` | Scripted ACP tests | Initialize, provider conversation start, turn stream, request answer, cancel, turn end, malformed frame and end of file. |
| `raktar-server` | Loopback integration tests and contract tests | Connection pass, scopes, command order, duplicate command id, snapshot plus update, cursor resume, slow client close and restart recovery. A contract test covers each read model record kind. |
| `raktar-client` | Client integration tests | Access session open, reconnect, cursor resume and error mapping against a real server and a scripted server inside `raktar-client`. |
| `raktar-app` | Headless state tests and a window smoke run | Draft, composer, panel and theme state. A Windows or Linux window run opens the window and exits with code 0. |
| `raktar-fake-agent` | End-to-end slice test | The full flow below. |

### End-to-end test with the fake agent

1. The test starts a server with a temp state home and one project folder.
2. It registers `raktar-fake-agent` as the one configured provider.
3. It starts `raktar-client` and opens an access session with a connection pass.
4. The client subscribes to the catalog stream and one thread update channel.
5. The client creates a project and a thread, then sends one message.
6. The fake agent starts a turn, streams activity items and asks one approval request.
7. The client answers the request and the fake agent ends the turn.
8. The test checks the timeline, thread status, catalog row and event log.
9. The client drops the socket and reconnects from its last cursor.
10. The test asserts no gap and no duplicate update.
11. The test stops and restarts the server on the same state home.
12. The client reconnects and reads the same state from its cursor.
13. All waits use timeouts and explicit conditions. The test uses no sleep race and no network beyond loopback.
14. The same test runs on Windows and Linux in CI.

The fake agent follows the public ACP docs.
It uses the official `agent-client-protocol` crate.
It has a small scripted mode for tests.
The test needs no vendor CLI.

## 8. Third-party crates

All versions come from crates.io on 2026-12-21.
Direct dependencies appear here.
The bundled SQLite binding also appears because the store enables it.

| Crate | Version | License | Used by | One reason |
|:---|:---|:---|:---|:---|
| `tokio` | 1.55.0 | MIT | server, host, client, fake-agent | Async runtime with process, TCP and channel support. |
| `agent-client-protocol` | 5.9.0 | Apache-2.0 | provider-acp, fake-agent | Official ACP SDK types and stable v1 connection engine. |
| `futures` | 0.3.34 | MIT OR Apache-2.0 | provider-acp, server, client | Line stream transport over host byte channels. Read and send WebSocket frames. Split the socket into read and write halves. |
| `axum` | 0.8.9 | MIT | server | HTTP server and WebSocket upgrade on loopback. |
| `tokio-tungstenite` | 0.30.0 | MIT | client | WebSocket client for the socket channel. |
| `reqwest` | 0.13.5 | MIT OR Apache-2.0 | client | HTTP client for unary wire calls without TLS features. |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | wire, launch, host, server, client, app | Standard derive serialization for plain data. |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | wire, launch, host, provider-acp, server, client, app | JSON for wire messages, host messages, driver lines and local state. |
| `rusqlite` | 0.44.0 | MIT | store | SQLite wrapper for the event log and read models. |
| `libsqlite3-sys` | 0.41.0 | MIT | store, through `rusqlite` | Bundled SQLite library used by `rusqlite`. |
| `hmac` | 0.13.0 | MIT OR Apache-2.0 | launch | Keyed message authentication for the startup token. |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | launch | SHA-256 digest for the startup token. |
| `portable-pty` | 0.9.0 | MIT | host, later | Pseudo-terminal support outside the first slice. |
| `notify` | 9.0.1 | CC0-1.0 | host, later | File watching outside the first slice. |
| `process-wrap` | 11.1.0 | Apache-2.0 OR MIT | host | Process groups on Unix and job objects on Windows with a safe API. |
| `winapi-util` | 0.1.11 | Unlicense OR MIT | host, Windows only | Safe Windows file identity data for the file content read check. |
| `windows-sys` | 0.101.0 | MIT OR Apache-2.0 | win32, Windows only | Raw Win32 job object and console calls behind safe wrappers. |
| `libc` | 0.2.192 | MIT OR Apache-2.0 | host, Unix only | Open flags as constants only, with no unsafe code in the host. |
| `tracing` | 0.1.45 | MIT | server | Structured fields and spans for logs. |
| `tracing-subscriber` | 0.3.24 | MIT | server | JSON log output and filtering. |
| `getrandom` | 0.4.4 | MIT OR Apache-2.0 | server, app | OS random bytes for startup secrets and connection passes. |
| `uuid` | 1.29.3 | Apache-2.0 OR MIT | server | Stable identifiers generated at the server boundary. |
| `gpui` | 0.3.0 | Apache-2.0 | app | Existing desktop UI framework and window types. |
| `gpui_platform` | 0.3.0 | Apache-2.0 | app | Platform backend selector for Windows and Linux (`x11` and `wayland` on Linux). |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 | app | Grapheme cluster boundaries for the text field cursor and selection. |
| `icu_normalizer` | 2.4.0 | Unicode-3.0 | app | Unicode NFC composition for the title from the first message. |
| `pulldown-cmark` | 0.13.6 | MIT | app | Markdown event parser for message text. |
| `jiff` | 0.2.46 | Unlicense OR MIT | app | Local time zones and time formatting for the timeline. |
| `icu_properties` | 2.4.0 | Unicode-3.0 | app | Unicode character properties for the approval card text rule. |
| `windows-registry` | 0.6.1 | MIT OR Apache-2.0 | app, Windows only | Read the operating system clock preference. |
| `embed-resource` | 3.0.12 | MIT | app, build script | Compile the Windows icon and version resource. |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | app, wayland, Linux only | Borrow raw Wayland window and display handles for activation. |
| `rustix` | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | wayland, Linux only | Poll the Wayland socket with a time limit before reading. |
| `wayland-backend` | 0.3.17 | MIT | wayland, Linux only | Borrow foreign Wayland display and surface object handles. |
| `wayland-client` | 0.31.15 | MIT | wayland, Linux only | Run one private event queue for registry lookup and flush. |
| `wayland-protocols` | 0.32.13 | MIT | wayland, Linux only | Send the `xdg_activation_v1` activate request. |

Every listed license allows use in an MIT project.

`reqwest` disables default features so loopback uses no TLS stack.

`rusqlite` enables the `bundled` feature.

`agent-client-protocol` uses no default feature.

`pulldown-cmark` uses no default feature.

`icu_properties` uses no default feature and enables only `compiled_data`.

`icu_normalizer` uses no default feature and enables `compiled_data`.

The `process-wrap` crate uses no default feature.

It enables `tokio1`, `process-group`, `job-object` and `kill-on-drop`.

The `process-wrap` license is Apache-2.0 OR MIT and fits this MIT project.

The `winapi-util` license is Unlicense OR MIT and fits this MIT project.

The `windows-sys` crate uses no default feature.

It enables `Win32_Foundation`, `Win32_Security`, `Win32_System_JobObjects`, `Win32_System_Threading` and `Win32_UI_WindowsAndMessaging`.

It calls the job object APIs for the server process tree and `AllowSetForegroundWindow` for the foreground right of a second app start.

The `windows-sys` license is MIT OR Apache-2.0 and fits this MIT project.

The `agent-client-protocol` license is Apache-2.0 and fits this MIT project.

The stable v1 API of `agent-client-protocol` fits the slice.

`raktar-provider-acp` leaves its `process` feature off because the host owns processes.

It enables only the `unstable_session_fork` feature.

`raktar-fake-agent` enables only `stdio` for its own standard input and output.

`rustix` in `raktar-wayland` uses no default feature and enables only `event`.

## 9. Build order of the first slice

This order follows the Slice 1 start order in [areas.md](specs/areas.md).
A step starts after its spec files land on main.
Each step ends with the three workspace checks green and its tests passing.
Each step writes tests before product code.
A crate gains a dependency only in the build step that needs it.

| Step | Spec files | Crates and scope | Done criteria |
|:---|:---|:---|:---|
| 1 | `01-environment-runtime.md`, `03-durable-state.md` | Create `raktar-messages`, `raktar-core`, `raktar-store` and `raktar-server`. Add the message types and core codec, server start, state home lock, environment identity, migrations gate, startup secret, port scan, environment profile, environment card data, readiness report, early crash restart, event log, read models, repeat-safe command records and follow-up action queue. | One local server starts for a state home and writes the readiness report. The server reads the startup secret, scans a port and writes the environment profile. The server computes the environment card data. A crash restart comes back on the same state. Store commits event text and read model changes in one transaction. A repeated command id returns the stored reply. Decision state rebuild matches replay. The guard test covers both crates. |
| 2 | `02-wire-protocol.md`, `14-interface-state-and-sync.md`, `15-settings-and-preferences.md` | Create `raktar-wire` and `raktar-client`. Extend `raktar-server` and `raktar-app`. Add HTTP calls, environment card serving over HTTP, startup secret exchange, socket channel, connection pass, scopes, catalog stream, thread update channel, cursor resume, connection supervisor, local interface state, settings and themes. | The app reads the readiness report and trades the startup secret for its first connection pass. The HTTP listener serves the environment card. Client opens an access session and receives a snapshot plus ordered updates. Reconnect resumes from the cursor without a gap. App saves drafts, window state and settings. Light, dark and system themes work. |
| 3 | `06-provider-onboarding.md`, `05-provider-engine.md`, `19-git-and-checkpoints.md` | Create `raktar-host`, `raktar-provider-acp` and `raktar-fake-agent`. Use `agent-client-protocol` in the driver and the fake agent. Add one configured provider, provider worker process, one turn, streamed activity and request answer. Add host process calls, Git status and one-file diff data. Host adds no pseudo-terminal or file watch dependency in this step. | Provider onboarding detects one local ACP agent and returns its model list. One turn streams activity and answers one approval request through the fake agent. Host computes Git status and one-file diff data. Host calls and replies cross as plain data in tests. |
| 4 | `07-projects-workspaces.md`, `04-orchestration-core.md` | Extend `raktar-core` and `raktar-server`. Add project from folder, root workspace, path checks and welcome gate provider ready check. Add thread, run, attempt, turn, queue, steer, stop, thread rename, thread delete and thread retirement. | Client creates a project and thread, sends a message, renames and deletes a thread, stops a run and queues a message. The thread becomes a retired thread at turn end. Provider ready check passes in the welcome gate. Core decision state rebuild passes. |
| 5 | `08-desktop-shell-and-frame.md`, `12-requests-and-approvals.md`, `13-thread-operations-and-status.md` | Extend `raktar-app` and `raktar-server`. Add main window, thread route, top bar, sidebar toggle and basic shortcuts. Add approval card, approve and decline, pending wait, stale notice, stop, emergency stop, queue edit and remove, status values and unread state. | Person sends a message from the app and answers one command or file edit request. Stop and emergency stop change thread status. Queue edit and remove work during a run. |
| 6 | `09-sidebar-and-threads.md`, `10-thread-creation-and-composer.md`, `11-conversation-timeline.md` | Extend `raktar-app`. Add one environment and project, thread list, new thread, and thread rename and delete calls to the server. Add draft, draft promotion on first send, provider and model chooser, permission mode, composer, queue and steer. Add timeline, streaming text, auto follow and one history page. | Person completes the slice flow in the desktop app. Sidebar shows title, status and latest activity. Sidebar renames and deletes a thread through the server. Timeline streams one turn, shows tool activity and loads one older page. |
| 7 | `16-work-panel-and-files.md` | Extend `raktar-app`, `raktar-wire` and `raktar-server` as needed. Add panel toggle, read-only file preview from a path reference and rendering of one read-only file diff. | Work panel toggles open and shows one file preview. It renders one file diff from area 19 data. The slice is complete when the end-to-end test and the app flow pass. |

### Risks

| Risk | Mitigation |
|:---|:---|
| A core pattern does not fit the Rattle dialect. | Core and message rules in part 1 and a guard test for both crates. |
| The Blood compiler changes before 1.0 and has no Windows download. | The host message interface uses plain data from step 3. |
| SQLite writes block reads. | One store task for Slice 1 and write-ahead logging. Add read connections later. |
| GPUI 0.3.0 API changes. | Keep GPUI types inside `raktar-app`. The client crate stays UI free. |
| ACP protocol v1 changes in the crate. | Use the stable v1 API, pin the major version and cover each frame with scripted tests. |
| A later codec cannot read old event text. | Keep each released decoder. Replay a frozen fixture of each version in tests. |
| The fake agent differs from a real ACP agent. | Run a smoke test with one real public ACP agent before the slice closes. |
| The app stops without a clean exit and leaves a server that holds the state home lock and the port. | Follow the environment runtime spec. Check that the lock holder is alive. |
| Startup replay grows with the event log. | Add saved decision state later. |

## 10. Answered questions for the Owner

The Owner accepted these defaults on 2026-12-21.
When a merged spec states a different behaviour, the spec wins and the plan changes.

| ID | Question | Accepted answer |
|:---|:---|:---|
| Q1 | Does the local server stop when the desktop app exits? | Yes when the app started it and no other client holds an access session. The app asks the server to stop before exit. |
| Q2 | Does an active run resume after a server restart in Slice 1? | No. The server marks the run stopped and keeps its activity. A provider worker starts fresh. Later area 04 and 05 work can add resume. |
| Q3 | Does the host call the system Git command line or link a Git library? | Call the system Git command line. The overview lists Git command line as the public Git interface. |
| Q4 | Does the store bundle SQLite or use system SQLite? | Bundle SQLite through `rusqlite`. Windows and Linux then use the same SQLite version. |
| Q5 | Does the server log to standard error only or also to a file in the state home? | Log to standard error only in Slice 1. The desktop app captures the server output. Area 25 adds log files and export. |
| Q6 | Does `raktar-fake-agent` ship in release packages? | Keep it in the workspace and run it in tests. Leave it out of release packages. |
| Q7 | Are wire error tags strings or numbers? | Use stable kebab-case strings such as `not-found` and `scope-denied`. The wire protocol spec owns the list. |
| Q8 | How does the desktop app find the server binary? | Use a sibling `raktar-server` executable in packaged builds and the Cargo target folder in development. Read `RAKTAR_SERVER_BIN` first when set. |
