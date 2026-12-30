# Raktar Code architecture for pure Blood

Slice 1 delivers one local ACP session in the native desktop app in v0.2.0.
Slice 2 adds a second machine and the thread tool endpoint in v0.3.0.
The [overview](specs/00-overview.md) defines the terms.
Use the detailed [slice scopes](specs/areas.md) and each area file for behaviour.
A specific rule in an area takes precedence over a summary in this plan.

Use the [package graph](#workspace-and-dependency-graph) to find allowed imports.
Use [spec ownership](#spec-ownership-and-test-coverage) and [merge order](#parallel-work-and-merge-order) to plan a change.
See the [open decisions](#decisions-for-owner-confirmation) before changing a release gate.

## Fixed Owner decisions

- Write both slices in Blood. Pin one verified release at or above 0.0.23 for Windows x64 and Linux x64.
- Keep two long-lived programs. Each environment runs one server. The desktop app uses the same wire protocol for local and remote servers.
- Keep one set of owned domain messages and one codec in `raktar_messages`. Keep all domain decisions in `raktar_core`.
- Give both packages zero capabilities in production and tests. Supply time, identifiers and observations as data.
- Make the event log authoritative. Commit read models, repeat-safe command records and follow-up actions with the events.
- Use ACP v1 over standard input and output for the first provider. Ship no fake agent.
- Keep the current release path green until both slices pass. Remove `crates/` only after parity and a successful release rehearsal.

## Process boundaries

Ship `raktar` and its sibling `raktar-server`. In development, honour `RAKTAR_SERVER_BIN` before the build output path.
The desktop owns windows, local interface state, credentials and the server it starts.
It never opens the server database. A remote server starts on its own machine.
Only the server owns the environment state home lock, domain decisions, provider workers and project reads.
It supervises agent processes and limits Git calls.
In Slice 2 an agent can launch `raktar-tool-helper` for a standard stream connection.
The helper has no listener or durable state. When input ends, it finishes pending calls and exits.

## Workspace and dependency graph

Use `blood/workspace.blood` and one `blood/raktar_<name>/package.blood` per package.
The table gives the target graph in dependency order. The imports column omits the `raktar_` prefix.
Each row may import only the listed workspace packages. A dash means no workspace import.
Slice 1 omits the four Slice 2 packages and their edges from `server` and `app`.
Add each edge only when its feature lands.
Keep `capture`, `group_signal`, `windows_host` and capability proofs outside the product graph.

| Package | Direct workspace imports | Responsibility |
| --- | --- | --- |
| `raktar_messages` | - | Own domain values and the versioned text codec. Use only proven pure library functions. |
| `raktar_wire` | - | Define HTTP routes, frame envelopes, cursors, limits and error tags with `std/json`. |
| `raktar_crypto` | - | Provide entropy and IDs. Use AWS-LC for hashes, HMAC, AES-256-GCM and ES256. Use `pkg/jwt` for framing. |
| `raktar_host` | - | Own locks, private streams, process trees, time and exit status through `std/sys` and host clock calls. |
| `raktar_paths` | - | Use `std/sys` to check identities, links, roots, permissions and atomic replacements. |
| `raktar_addresses` | - | Classify supplied network facts. Decide which addresses to report and which routes to allow. |
| `raktar_store` | - | Own the database, migration steps, ordered reads, commits and claims through `pkg/bsqlite` and `pkg/sql.sqlite`. |
| `raktar_provider_acp` | - | Parse and encode ACP v1 requests, replies and notifications through `pkg/jsonrpc` and `std/json`. |
| `raktar_fake_agent` | - | Act as an independent scripted ACP peer over standard streams. Use `std/json`. Tests only. |
| `raktar_checks` | `crypto` | Check package boundaries, run black-box tests and inspect archives. Tests only. |
| `raktar_core` | `messages` | Decide commands and action eligibility. Fold events into decision state and read model changes. |
| `raktar_launch` | `crypto` | Encode private launch, progress, readiness and stop messages. Derive and verify startup tokens. |
| `raktar_interfaces` | `addresses` | Read active network interfaces in system order for the shell and server. |
| `raktar_transport` | `addresses` | Own listeners and socket checks. Use `pkg/http` for parsing and AWS-LC for TLS 1.3. |
| `raktar_values` | `paths` | Read, replace, protect and recover sensitive provider values on the server. |
| `raktar_files` | `paths` | Validate projects and workspace roots. Confine and bound preview reads. |
| `raktar_git` | `paths`, `host` | Run the system Git command for status and one-file patches. Bound its output and lifetime. |
| `raktar_device` | `crypto` | Own local preferences, placement, drafts, caches, secure credentials and possession keys. |
| `raktar_sessions` | `crypto`, `wire` | Validate sessions, passes, invitations, scopes and proofs. Return proposed access record changes to the writer. |
| `raktar_queries` | `messages`, `store` | Serve committed read models, filtered records and history pages with their positions. |
| `raktar_onboarding` | `provider_acp`, `host`, `paths`, `messages` | Detect the agent. Run one readiness check and cache the result, capabilities and choices. |
| `raktar_provider` | `provider_acp`, `host`, `paths`, `messages` | Manage workers, conversations, turns, requests and streamed activity. Add tool configuration in Slice 2. |
| `raktar_view` | `messages` | Reduce device state and input into routes, presentation data, selection and intents. |
| `raktar_tool_keys` (Slice 2) | `crypto` | Keep thread credentials, leases, expiration and revocation in memory. |
| `raktar_tool_helper` (Slice 2) | `transport` | Bridge agent standard streams to loopback HTTP and server-sent events through `pkg/mcp` and `pkg/jsonrpc`. |
| `raktar_runtime` | `host`, `launch`, `paths`, `store` | Own the state home, identity, migration reports, boot and shutdown. |
| `raktar_engine` | `messages`, `core`, `store`, `values`, `sessions` | Order commands, access changes and observed facts. Commit results, recover work and dispatch actions. |
| `raktar_streams` | `messages`, `queries`, `wire` | Cut consistent snapshots. Order replay, markers and live changes. Account for waiting frames. |
| `raktar_client` | `messages`, `wire`, `transport`, `addresses`, `crypto`, `device` | Supervise each environment. Check identity, maintain subscriptions and manage reconnect, retries and remote proofs. |
| `raktar_shell` | `host`, `launch`, `addresses`, `interfaces`, `device`, `crypto` | Launch the local server. Handle activation, native windows, OS preferences, dialogs and logs through `pkg/ui` and `pkg/ui.desktop`. |
| `raktar_ui_base` | `view` | Build shared controls, keyboard handling, accessibility, layout and rendering with `pkg/ui`. |
| `raktar_tools` (Slice 2) | `tool_keys`, `messages` | Map `/mcp` requests to read and command intents through `pkg/mcp` and `pkg/jsonrpc`. Apply endpoint policy. |
| `raktar_ui_welcome` | `view`, `ui_base` | Present provider readiness, folder entry, project creation and recovery. |
| `raktar_ui_settings` | `view`, `ui_base` | Edit device preferences, server settings and provider choices. Show reset and recovery controls. |
| `raktar_ui_requests` | `view`, `ui_base` | Show approval cards, decisions and stale answers. |
| `raktar_ui_operations` | `view`, `ui_base` | Show status, visits, queue controls, stop and emergency stop. |
| `raktar_ui_sidebar` | `view`, `ui_base` | List, select, rename and delete threads. Handle draft discard and undo. |
| `raktar_ui_composer` | `view`, `ui_base` | Edit drafts, select modes, send, queue and steer. |
| `raktar_ui_timeline` | `view`, `ui_base` | Render streamed items, Markdown, folds, links and older pages with `pkg/md`. |
| `raktar_ui_files` | `view`, `ui_base` | Show thread tabs, previews and patches with `pkg/diff`. |
| `raktar_ui_access` (Slice 2) | `view`, `ui_base`, `crypto` | Manage routes, exposure, invitations, access sessions and revocation. |
| `raktar_server` | `runtime`, `engine`, `streams`, `queries`, `sessions`, `wire`, `transport`, `messages`, `provider`, `onboarding`, `addresses`, `interfaces`, `files`, `git`, `host`, `crypto`, `tool_keys`, `tools` | Compose the environment process. Route owned requests, replies, facts and action results. |
| `raktar_app` | `shell`, `client`, `device`, `view`, `ui_base`, `ui_welcome`, `ui_settings`, `ui_requests`, `ui_operations`, `ui_sidebar`, `ui_composer`, `ui_timeline`, `ui_files`, `ui_access` | Compose the native desktop. Dispatch intents and apply results on the UI thread. |

### Pure packages

Declare `caps: []` and `test_caps: []` in both `raktar_messages` and `raktar_core`.
Give `raktar_messages` no workspace dependency. Give `raktar_core` only `raktar_messages`.
Allow only audited, deterministic standard library routines in both packages.
Check `std/json`, `std/utf16` and `std/unicode` against the guards before importing a routine into the codec.
Neither package may use IO, clocks, randomness, tasks, threads, processes, native bindings, mutable globals or ambient services.
Apply the same rules to tests, generated code, initialization and indirect imports.

Pass owned commands, facts, timestamps, identifiers and deadlines into the core.
Return events, proposed actions, read model changes and typed errors as values.
Keep handles, callbacks, borrowed buffers, wire objects, storage types and UI types outside this boundary.
Only `raktar_engine` calls the core in the product.
Keep decision state small and omit conversation text. Rebuild it by replay at startup.
Encode commands, events, actions and read model changes once. Keep every released decoder.
The store handles text and index keys. The wire package carries payloads without defining domain events.

### Guard tests

1. Check manifests, resolved imports, declared capabilities and linked symbols on each target. Reject additional dependencies, implicit effects and foreign calls.
2. Compile a valid control and forbidden examples for each effect. Try direct calls, indirect imports, test code and calls from a privileged executable.
3. Require the intended diagnostic or a specific guard failure for each forbidden example. A compiler or linker failure for another reason proves nothing.
4. Check foreign declarations separately. The `group_signal` probe can declare a foreign function with empty capabilities.
5. Run identical fixtures on both hosts. Compare codec bytes, returned errors, events, actions and read model changes. Compare replay with incremental state.
6. Give each adapter the smallest capability set it needs. Check each binary against its resolved graph. Reject a product dependency on a test package.

Keep product bindings to native functions inside reviewed Blood adapters.
Use native calls for process control in `host` and network discovery in `interfaces`.
Keep socket checks and TLS in `transport` and the cryptographic operations in `crypto`.
Keep necessary platform services in `paths`, `device` and `shell`.
Record each symbol, target, purpose and failure test. No product code uses a Rust bridge.

## Startup and shutdown

1. The shell uses a private OS channel for a second start. Focus the existing window without a network port. Handle simultaneous starts and shutdown races.
2. Start the packaged server in the home folder of the person. Hide consoles for the Windows app, server, agent and other children.
3. Scan from port 28173 through 65535 when no port is set. Send the home path, bind host, port, secret and token over a private stream.
4. Generate one random secret per app run. Keep it in memory. Use HMAC-SHA256 to derive tokens for the current and adjacent twelve-hour windows.
5. Acquire the state home lock before state access or bind. Detect dead owners. Hold the lock until exit. Keep one stable environment identity.
6. Bind before migration. Answer early requests with HTTP 503, `unavailable` and `Retry-After: 1`. Check write access before opening the database.
7. Send migration start, step and finish reports on the private control stream. Rebuild state and recover work before readiness.
8. Report ready only when the listener accepts commands. The shell waits for this report while the server lives.
   Continue past three minutes while migrations show progress. After three minutes without readiness or progress, report a startup failure and keep waiting.
9. Stop automatic restarts on exit 10 for a live owner or exit 11 for an incompatible database.
   After other early exits, rescan the ports before each retry. Start with a 500 ms delay and double it up to ten seconds.
10. After three failed starts without readiness, report the failure and keep retrying. Readiness resets the delay.
    Stop the owned server on quit or parent death. Leave a manual server running.

In Slice 1 accept only loopback binds. Map `localhost` to `127.0.0.1`.
Slice 2 adds the IPv4 wildcard bind in Network mode.
Fall back to loopback when no usable address exists. Preserve the saved mode.
A new address alone causes no relaunch. Follow [01 B36 to B54](specs/01-environment-runtime.md) for exposure changes and address checks.

Close workers in parallel. Stop any ready check at once.
Use one five-second shutdown deadline for the whole server, including process groups and cleanup.
Force remaining workers down before that deadline. The shell forces the owned server down at the deadline.
Test signals, private stream closure and parent death separately.

## Storage and command order

Only `raktar_store` opens the SQLite database in the state home.
Use `pkg/bsqlite` with `pkg/sql.sqlite`. These packages need no C SQLite library.
Use write-ahead logging (WAL), foreign keys on each connection and a five-second busy timeout.
Before opening, check the home, database and existing journal files under [03 B41 to B44](specs/03-durable-state.md).
Name each unwritable path in the local startup error. A refused start must preserve the files.
Reject unknown newer migrations and divergent histories. Run known migrations once.

### One writer per environment

1. Validate bounds, identity, scope and payload in the order for the operation. Collect host facts outside the writer.
2. Send owned inputs to one bounded command queue. Serialize durable commands, provider observations, access changes and action claims.
3. Recheck current state, permissions and repeat keys in order. Ask the core for a decision. Fold tentative events without changing the published state.
4. In one transaction append events, apply read model changes, record the command outcome and queue follow-up actions.
5. After commit, install the new state, publish in sequence, dispatch actions and acknowledge the result. On failure discard the tentative state.
6. Keep provider calls, network waits and unrelated disk work outside the writer. A lost reply cannot duplicate committed work.

| Records | Contract |
| --- | --- |
| Event log | Append the event ID, environment sequence, stream and position, type, version, time, payload and applicable command, run and step references. Read in sequence order. |
| Read models | Apply an upsert or delete by kind and key. Store record text, thread and order where needed. Only thread commits advance the stored projection position. |
| Command records | Keep each ordinary ID for the database lifetime. Store target, command name, outcome sequence, reply or rejection and applicable event references. |
| Follow-up actions | Keep a unique ID, thread, kind, payload, status, owner, attempt count, retry time and last failure. Accept an outcome only from the current owner. |

Serve client reads from committed read models. Keep the environment sequence, stream position, projection position and access revision distinct.
Capture rows and cursor from one committed generation.
On Windows an active writer can return `Busy` to another handle before the timeout.
For an external lock, retry safe lock acquisition within one five-second budget. Verify no partial commit under 03 E6.
Serialize **all database reads and writes through one handle in the store task** on Windows.
Serve reads during a write from immutable pages of the last committed generation under 03 B3.
Keep pages for outstanding snapshots until release. Swap generations only after commit. Test cold pages, race conditions and memory use.
Linux may use separate WAL readers after snapshot tests pass.
The Slice 1 replay boundary stays at zero. The durability promise covers server restart. A host power loss needs separate evidence.

### Repeats and recovery

Reject another target or a different name for an accepted ID. Replay stored rejections.
Keep the state-dependent exceptions in 03 B37. Return recorded events for ordinary thread repeats.
Project repeats return their outcome without events. Environment repeats return the stored reply.
Keep the tool repeat key separate from the ordinary command ID.

Claim the first eligible action per thread and increment its attempt count.
Only stop may pass steer, even during a retry delay.
Double the retry delay from 100 ms to 30 seconds. Fail ordinary actions after five failed attempts.
An action that starts or restarts a run retries until that start finishes or fails.
On restart, requeue repeatable running work, cancel process-bound work and fail unknown action kinds.
Cancel interrupted runs, attempts and turns. Expire approvals and end unfinished items.
Hold queued user messages and a user start that never reached a turn under [04 B34 to B36](specs/04-orchestration-core.md).
Retirement needs an explicit command. A valid send can reactivate a retired thread.

### Sensitive values

Keep sensitive provider values in separate files readable only by the server account.
Pass only names and flags into settings events and stored replies. Pass values only to executable lookup and the agent process.
Use a complete temporary file and atomic replacement before the settings commit.
Restore the previous file after an ordinary commit failure. Delete obsolete files after commit.
Use [15 A58](specs/15-settings-and-preferences.md) to test these four forced stops.

| Stop point | Required result after restart |
| --- | --- |
| The server replaces an existing value before commit. | Keep the old settings and the new value. Add no event or reply for that save. |
| The server adds a new variable file before commit. | Keep the old settings and remove the orphan file. |
| After removal commits, before file deletion | Keep the removal and delete the obsolete file. |
| During a partial write | Keep the previous complete value. Remove every partial copy. |

Sweep orphan and partial files on startup and clean stop. Warn safely on deletion failure and retry at the next sweep.
Suspend cleanup during settings rejection. Use defaults and block saves until a confirmed reset with both required scopes.
Only 03 B45 and 15 B197 to B201 allow removal of sensitive data from past settings events and command replies.
Preserve event identity, positions and time. Check old stores, free pages, journals and temporary files after clean stop.
Keep device credentials separate. An agent can still echo a value in its own output under 15 B191.

## Wire protocol

Use [02](specs/02-wire-protocol.md) for the route, envelope, scope, error and stream contracts.
Use HTTP/1.1 for commands and reads. Use WebSocket for subscriptions on the same listener.
Use the HTTP parsers and `http.WsClient` from `pkg/http` on the transport channel.
The standard library module `std/ws` handles compiler diagnostics and traces. It provides no WebSocket transport.

### Accept before parsing

1. Call `http.listen` on the selected port. Tests can use `http.listen(0)`. Accept each connection with `std.sys.Net.accept`.
2. Read both peer and local addresses with `getpeername` and `getsockname` before reading any bytes.
3. Use `std.os.Libc` on Linux. On Windows use `std.os.with_win32_socket` for the two narrow Winsock calls.
4. Close the connection without a reply if either address is public under 01 B52 and 14 B172. Apply this to every route, including the card.
5. Refuse a connection if either lookup fails. For public addresses, log both addresses once. Limit later warnings to one per minute with the suppressed count.
6. Wrap an admitted descriptor in the transport channel. For TLS, complete the AWS-LC handshake before `http.next_request`.
7. Route the parsed request to HTTP or a checked WebSocket upgrade. Use the same manual path for WSS in Slice 2.

`BoundServer` has no public hook before parsing. `Exchange.check_head` runs too late.
`BoundServer.run_tls` returns HTTP 501 on WebSocket upgrade.
A proxy can hide the original addresses. Keep all session checks even on private networks.

### Frames and local access

- Use one UTF-8 JSON envelope per HTTP body or WebSocket text frame, except for split snapshots.
  Its fields are `version`, `kind`, `id`, `name` and `payload`.
- Use version 1 under `/v1/`. Ignore unknown fields. Reject another major version with `version-unsupported`, HTTP 426 or socket closure as applicable.
- Validate JSON, bounds and required fields before use. Reject malformed input with `invalid-request`. Close on a malformed socket frame.
- Limit HTTP requests to 1 MiB and socket frames to 8 MiB. Use `payload-too-large` and HTTP 413 or close the socket.
  Stop a client reply above 64 MiB. Close that connection without an automatic retry under 02 B223.
- Read `GET /v1/environment/card` before sending credentials. Check identity again on the first environment snapshot. Only then show the connection as ready.
- Exchange the startup token at `POST /v1/session/start` for a local Bearer session. It lasts 30 days without renewal.
  Replacement ends the previous local session and its sockets.
- Request a pass at `POST /v1/session/pass`. Open `/v1/socket` with the `pass` query parameter.
  A session allows 64 live passes. Each pass lasts five minutes and can open several sockets.
  The handshake adds no scope. Pass expiry leaves open sockets intact. Session expiry or revocation closes them.
- Post changes to `/v1/commands`. Match the reply or error to the command ID and name. Include the committed cursor in a successful reply.
  Check the operation scope before access. Report the missing scope with `scope-denied`.
- Give provider, repository, file and diff reads their own routes under 02 B211. Return the area reason in `details.reason` on failure.

### Subscriptions and history

Capture the committed snapshot and cursor together. Buffer later changes while sending the snapshot or replay.
Send any requested completion marker next. Then deliver live changes once in cursor order.
Resume above the last applied cursor. Fall back to a fresh snapshot when replay cannot bridge the gap.

| Stream | Initial result and continuation |
| --- | --- |
| `catalog` | Send projects, active threads and the newest 25 retired threads with ties. Replay up to 1,000 events and 8 MiB. Coalesce only newer waiting live rows. |
| `thread` | Send the projection and older page token. Replay up to 128 events and 1 MiB. Each normal update carries one committed event. |
| `environment` | Send a fresh redacted profile and changes without a cursor or marker. Include the startup report and the limited late address update. |
| `access` | In Slice 2 require `sessions-read`. Send a revisioned snapshot, whole changed records and removal IDs. Omit credentials, cursors and markers. |

Only `catalog` and `thread` accept `wait_for_marker`.
Only a catalog marker after a nonempty replay carries the verified end cursor. A catch-up with no missed changes gets a bare marker.
Keep complete activity items in storage. Send optional text chunks only when `stream_text` is set and text continues the same item.
Check the target and UTF-16 offset. Use the full item for a replacement.

Split a large snapshot into frames of at most 8 MiB. Queue one part at a time. Show it only after the last part.
Bound waiting live updates per subscription to 1,000 items and 8 MiB.
Slice 2 also limits each socket to 64 MiB across snapshots, replay and live updates. Limit each session to 32 open sockets.
Apply the subscription bound first. Exclude markers, errors, pings and pongs from both windows.
Drop the overflowing subscription and its queue. Send a retryable `internal-error` with `window-full` or `socket-window-full`.
Keep other subscriptions open and retain the displayed rows during resubscription.

Use `GET /v1/threads/{thread_id}/history` with an opaque continuation. Check `state-read` before lookup.
Fill pages from newest to oldest and present them oldest first. Preserve the newest item even if it exceeds the byte limit.

| Page | Item bytes | Items | Runs started by a person | All runs | Items without a start by a person |
| --- | --- | --- | --- | --- | --- |
| First | 512 KiB | 500 | 10 | 150 | 75 |
| Older | 2 MiB | 1,000 | 40 | 300 | 150 |

Apply the exceptions and boundary rules in 02 B191 and B197 to B208. A steer starts no run.
Answer pings immediately. The server sends a frame after 20 seconds without a write.
The client pings after ten seconds without input. Allow at least five seconds after ping before applying the 15-second silence limit.

### Remote access in Slice 2

Use TLS 1.3 and require `http/1.1` through ALPN on both sides. Refuse credential redirects.
Use system or explicit roots. With system roots, reject any certificate on the verified path that the OS distrusts.
Match DNS names and IP literals to their subject alternative names. Send SNI only for DNS names.
Request an OCSP staple and check its signature, issuer, serial number, status and validity interval.
Require both `thisUpdate` and `nextUpdate` in the staple. Allow five minutes of clock skew.
Require a staple for a leaf with the TLS status request feature. Otherwise allow an absent staple.
With explicit CRLs, require current signed lists for the entire chain. A revocation overrides a good staple.
The client makes no network request for revocation data. A connection without a staple or configured CRLs has no revocation evidence.
Follow [14](specs/14-interface-state-and-sync.md) and [18](specs/18-environments-and-access.md) for address classes, warnings and route fallback.
Never send a credential from HTTPS, loopback or the tailnet over plain HTTP outside the permitted classes.
Require secure device storage before sending even the card request for a new remote entry.

Use a fresh DPoP proof for remote start, renewal, each protected HTTP request and each socket open.
Use a header for the proof where the wire contract permits it. A remote proof failure never becomes a plain Bearer request.
Keep the private P-256 key on the device. Use a `dpop+jwt` header with ES256 and a public JWK.
The built-in `jwt.Algorithm.parse("ES256")` returns `UnsupportedAlgorithm`.
Use `raktar_crypto` for P-256 keys and 64-byte JOSE signatures. Use `pkg/jwt` with `jwt.verify_with`.
Bind the key by its RFC 7638 SHA-256 thumbprint.

Check `htm`, `htu` without query or fragment, unique `jti` and `iat` within 300 seconds.
Use unpadded base64url for digests. Require `ath` over the session token for protected calls or over the pass for socket opens.
Omit `ath` for start and renewal. Persist proof IDs for one day across restarts.
Persist access sessions, invitation digests and unexpired passes. Keep raw credentials out of domain records and logs.

- At `/v1/session/remote-start` check scope names, proof and invitation in order.
  Spend a valid code with overlapping scopes before recording the proof ID. Even a repeated proof then spends that code under 02 B59.
- For protected calls, spend the proof after session and proof checks and before scope and payload checks.
  For upgrades, check the pass too. Spend the proof before checking the socket count.
- Use the intersection of requested and granted scopes. With no requested list, use all granted scopes.
  Protect access changes with `sessions-manage`. A lost invitation or start reply needs an explicit new attempt.
- At `/v1/session/renew` check the token, key, revocation and session end before spending the proof.
  Each remote token lasts one hour. Earlier tokens work until their own expiry. Renewal extends the session to 30 days.
- Serialize `/v1/session/end` against new starts with the same key. Preserve the different revoke-others race in 02 E26.
  Test socket teardown, removal updates and the temporary expired row under 02 B217.

**Security gate.** Require independent review, fixes and native proofs on both targets before production remote use.
Blood 0.0.23 still resolves its own TLS packages through `pkg/http`.
The transport reads and writes nonblocking descriptors through `std.sys.Net`. AWS-LC handles every secure connection.

### Native interface discovery

The shell and server share the [interface reader](../blood/raktar_interfaces/interfaces.blood).
The shell bundle `InterfaceHost` supplies file access and discovery for `local_interfaces` and `LocalServer.discover`.
In Network mode the server reads interfaces for the environment snapshot and once more after subscription.
Only a change sends the full list again. Loopback mode skips both reads.
The [address rules](../blood/raktar_addresses/src/lists.blood) filter private IPv4 addresses and keep the first occurrence in system order.
IPv6 addresses can identify a tailnet. The server never reports them.
If discovery fails, the server logs a warning and reports an empty list for that read.

Linux link records establish interface order before the reader groups IP addresses by name.
The [bridge check](../blood/raktar_interfaces/bridges.blood) looks for `brif` and `bridge` in the interface directory.
If both are absent, it resolves the interface again and compares the directory path and the file ID when available.
It omits interfaces that disappear, change directories or have unreadable bridge metadata.
Each `brif` link must reach the `brport` directory of the named port.
Each `lower_` link must reach the named interface under `/sys/class/net`.
The reader requires a path to a `device` directory. It ignores missing targets, cycles and links that leave sysfs.
It visits each resolved interface once and stops at 4096 interfaces per bridge.
Windows uses the friendly name, the optional physical address and the unicast list of each active adapter.
Blood owns the Windows buffer and releases it after each attempt. The reader allows four attempts and at most 16 MiB.

The [interface checks](../blood/raktar_checks/interfaces.blood) verify each target, service signature, symbol and link.
Each interface service must appear once in the package namespace. Only direct dependencies can grant file and native access to the reader.
The device adapter also uses `memchr` and `memcpy` on Windows. The shell uses `memcpy` for Linux window data.
The checks require one `raktar_shell.AdapterLinux` declaration and reject duplicate memory operations in `raktar_device.Dpapi`.
Callbacks marked with `@c_fn` cannot export reserved symbols.

| Interface symbol | Target | Purpose | Failure test |
| --- | --- | --- | --- |
| `getifaddrs` | Linux x64 | Acquire one list of interfaces and addresses. | [Reject a failed acquisition](../blood/raktar_interfaces/linux_tests.blood) without reading or releasing a list. |
| `freeifaddrs` | Linux x64 | Release the list before the bridge checks. | [Release the list after a failed record](../blood/raktar_interfaces/linux_tests.blood). |
| `strnlen` | Linux x64 | Bound each interface name to its native field. | [Reject a null name or a missing terminator](../blood/raktar_interfaces/linux_tests.blood). |
| `memcpy` | Linux x64 | Copy the header, name and address bytes into Blood. | [Reject null pointers and invalid copy sizes](../blood/raktar_interfaces/linux_tests.blood). |
| `GetAdaptersAddresses` | Windows x64 | Read both address families through the system IP Helper library. | [Reject repeated growth, excessive sizes and failed calls](../blood/raktar_interfaces/windows_tests.blood). |
| `memchr` | Windows x64 | Locate the first byte of the live buffer for pointer checks. | [Reject a missing base and out-of-range pointers](../blood/raktar_interfaces/windows_tests.blood). |

### Native TLS and cryptography

The [build recipe](../blood/raktar_crypto/bootstrap.py) pins [AWS-LC v5.19.0](https://github.com/aws/aws-lc/releases/tag/v5.19.0) at `99ba05918ab9a80159d7404f8aefc2c21fb668ed`.
Both packages use the same verified static archives. The release contains no separate SSL or crypto library.
The Linux server requires GLIBC 2.35 or earlier. CI checks Linux and Windows imports.
The workspace checks reserve the native symbols and verify the [transport](../blood/raktar_checks/transport.blood) and [crypto](../blood/raktar_checks/crypto.blood) service signatures.
They reject direct `std.crypto` imports and calls in every workspace package, including tests.
Use `raktar_crypto` for cryptography and `std.mem` to clear temporary buffers.

The [transport adapter](../blood/raktar_transport/src/native.blood) transfers records through memory BIOs.
Blood owns the socket, cancellation and the absolute deadline. It wipes temporary plaintext after each read.
The [policy tests](../blood/raktar_transport/src/tls_policy_tests.blood) and [channel tests](../blood/raktar_transport/src/tls_io_tests.blood) exercise the same native operations as HTTPS and WSS.

| Transport symbol | Target | Purpose | Failure test |
| --- | --- | --- | --- |
| `rk_tls_identity` | Linux and Windows x64 | Load a DER chain, PKCS#8 key and optional OCSP staple. | Refuse a mismatched key and trailing bytes after the chain. |
| `rk_tls_release` | Linux and Windows x64 | Release a server identity. | Accept an empty handle after setup failure. |
| `rk_tls_accept` | Linux and Windows x64 | Start a server session. | Refuse a missing identity. |
| `rk_tls_client` | Linux and Windows x64 | Set SNI, SAN checks and the client protocol. | Refuse an embedded zero in the host. |
| `rk_tls_trust` | Linux and Windows x64 | Load roots, denied certificates and CRLs. | Reject malformed DER, invalid PEM and late changes. |
| `rk_tls_handshake` | Linux and Windows x64 | Check TLS 1.3, ALPN, the peer chain and revocation. | Refuse TLS 1.2, HTTP/2 alone, wrong SANs, bad staples and revoked leaves or intermediates. |
| `rk_tls_feed` | Linux and Windows x64 | Supply ciphertext from the socket. | Refuse a missing session. |
| `rk_tls_drain` | Linux and Windows x64 | Copy pending ciphertext to the socket writer. | Refuse a missing session. |
| `rk_tls_read` | Linux and Windows x64 | Return authenticated plaintext or a close alert. | Block reads before the handshake and reject truncated replies. |
| `rk_tls_write` | Linux and Windows x64 | Protect one part of a message. | Block writes before the handshake. |
| `rk_tls_shutdown` | Linux and Windows x64 | Send a close alert within the deadline. | Refuse a missing session. |
| `rk_tls_free` | Linux and Windows x64 | Release the session and its BIOs. | Accept an empty handle and close a silent peer on timeout. |
| `getpeername` | Windows x64 | Read the peer address before input. | Reject an invalid socket. |
| `getsockname` | Windows x64 | Read the local address before input. | Reject an invalid socket. |
| `WSAGetLastError` | Windows x64 | Report a failed address lookup. | Return a nonzero code for both invalid calls. |

The [crypto adapter](../blood/raktar_crypto/native.blood) owns these operations.
The [primitive tests](../blood/raktar_crypto/primitives_tests.blood), [AES tests](../blood/raktar_crypto/aes_gcm_tests.blood) and [P-256 tests](../blood/raktar_crypto/p256_tests.blood) cover failures.

| Crypto symbol | Target | Purpose | Failure test |
| --- | --- | --- | --- |
| `rk_sha256` | Linux and Windows x64 | Hash bytes. | Reject an incorrect output length. |
| `rk_hmac_sha256` | Linux and Windows x64 | Authenticate startup data. | Issue no token on backend failure. |
| `rk_ct_equal` | Linux and Windows x64 | Compare equal lengths in constant time. | Reject different lengths and a change at each position. |
| `rk_aes_256_gcm_seal` | Linux and Windows x64 | Encrypt a record and append its authentication tag. | Reject the wrong key, nonce or output length. |
| `rk_aes_256_gcm_open` | Linux and Windows x64 | Authenticate a record and its purpose before returning plaintext. | Reject altered inputs and clear the output on authentication failure. |
| `rk_p256_scalar` | Linux and Windows x64 | Validate a private scalar. | Reject zero and the group order. |
| `rk_p256_derive` | Linux and Windows x64 | Derive an uncompressed public key. | Refuse an invalid scalar. |
| `rk_p256_point` | Linux and Windows x64 | Check a public point. | Reject compressed, short and invalid points. |
| `rk_es256_sign` | Linux and Windows x64 | Sign a proof digest. | Reject a short digest or signature buffer. |
| `rk_es256_verify` | Linux and Windows x64 | Verify the proof. | Reject a change in either signature half. |

## Host and provider boundaries

`raktar_host` owns child handles, pipes, deadlines, process groups and jobs.
Pass arguments, working folders, environment entries, output and failures as data. Keep child handles private.
Use `pkg/jsonrpc` for bidirectional ACP v1 exchanges. Read stdout and drain stderr concurrently.
Keep request IDs separate in each direction. Handle replies, notifications and permission requests during a prompt.

- Bound each agent output line to 16 MiB without the line end. Test the boundary byte, split UTF-8 and a full stderr pipe.
- Give startup calls their 90-second limit and the ready check its 60-second budget. Give a prompt no deadline.
- Use `session/load` whenever the agent advertises it. Suppress replayed history.
  Use `session/resume` only when the agent offers it without `session/load`.
  If the agent offers neither call or returns an ordinary reactivation error, use `session/new` in the same turn.
  Test the new conversation notice under 05 B210.
- An injection refusal fails the start and turn under 05 E12. Revoke any credential issued for that attempt. Never retry without the entry.
  On process exit, connection failure or timeout during reactivation, fail the turn. Retry reactivation on the next turn under 05 B211.
- Apply the block rules of [05 B133 to B141](specs/05-provider-engine.md).
  Limit ordinary text steps to one per 400 ms. Flush held text after 800 ms of silence.
- Allow one active run in a thread. Keep attempted work, the turn, approvals, queue and steer decisions in the core.
  An unconfirmed stop after ten seconds leaves the turn open. Keep emergency stop separate.
- On process exit use one five-second drain budget. Pass the remaining time to `read_stdout_within`.
  Process complete final lines and drop a trailing partial line. A final prompt reply can finish the turn.
- On Linux signal the whole process group. Escalate from SIGTERM to SIGKILL under 05 B93 to B104.
  On Windows force the whole live tree down. End a job when its agent exits.

### Windows process limits

`std.sys.Exit.Code` still holds a `u8`.
The proof kept 7 and 255, mapped 256 to 1 and 300 to 44, and reported -1073741510 as `Signal(2)`.
Read the raw 32-bit status through a narrow `GetExitCodeProcess` binding in `raktar_host` before releasing the process handle.
Test server exits and 05 B119 and B204 against the raw value. Keep Unix signals distinct.

`WinGroupMode.KillTree` terminates the suspended child when `winp_assign_job` fails.
On that specific refusal, confirm termination before one ungrouped launch. Never run the agent twice.
Give no notice or log entry for the refusal.
Implement whole-tree termination while the ungrouped agent lives. Descendants can survive its own exit under 05 B148 to B150.
Both the wide exit binding and this fallback need product tests.

### File and Git reads

Apply server scope and workspace checks to every path form.
Check network paths before filesystem access and each link before following it. Include junctions, short names, case changes and missing targets.
Verify the opened file identity to prevent a link change from escaping the permitted folder.
For remote sessions the server start folder grants no access by itself.
If a link leads to a network path outside `folder`, refuse the read without contacting the target host.
For the local desktop session, show `path-resolves-outside-folder` and the resolved path under 16 E7.
For a remote session, show only the reason for a refused path. Hide file existence, resolved paths and link targets under 16 B49.
Keep previews read-only and enforce the 1 MiB cutoff.

Use system Git for [19](specs/19-git-and-checkpoints.md). Its status, filters and path behaviour define the contract.
The read-only `pkg/git` proof covered nested and linked worktrees, separate indexes, shared refs, HEAD, status and a patch.
Keep this library optional. Neither slice adds Git writes.
Use literal paths. Disable external diff, text conversion, file monitoring and optional locks as specified. Keep clean filters.
Bound each query to 30 seconds. Apply separate output limits, including 16 MiB for status and 1 MiB for the patch.
If status output exceeds 16 MiB or a required repository state query fails, return `git-error` without a partial list under 19 B26.
If a required diff query fails or a patch query times out, return `git-error` without data under 19 B27.
Limit partial results to these cases under 19 B23, B28, B29, E5 and E10.

- Cut a patch above 1 MiB at that limit and set the truncation flag. Cut excess patch error output separately and continue.
- If the untracked scan fails or an untracked file exceeds 256 MiB, return only the tracked patch or an empty patch.
  Set the truncation flag in either case.

If Git is missing, the file diff read returns no change, an empty patch and a false truncation flag under 19 E10.
Check both diff paths and links. Repository metadata outside an allowed folder grants no file content access.

## Tool endpoint in Slice 2

Serve Streamable HTTP at `/mcp` on the existing listener, outside `/v1/`.
Use `pkg/mcp`, `pkg/mcp.stdio`, `pkg/jsonrpc` and `pkg/http`.
Filter discovery to [22](specs/22-tool-gateway-and-secrets.md). The library also advertises `2025-11-25`. Omit that version.

| Version | Policy added by `raktar_tools` |
| --- | --- |
| `2025-06-18` | Keep protocol session IDs. Fall back to this version for an unknown initialize offer. End a session on DELETE or restart. |
| `2026-07-28` | Keep no protocol session. Check version, method and target headers and request metadata. |

At 10,000 sessions evict the least recently used idle session. Never evict a session with work in progress.
A protocol session and a thread credential have separate lifetimes.

1. Reject `Origin` first. Require an actual loopback peer. Reject `Forwarded` and `X-Forwarded-For` even on loopback.
2. Check the tool Bearer credential. Return HTTP 202 here for the unknown notification exception in 22 B141.
3. Check method, content type, `Accept`, version and session in order. Then check JSON, protocol details, schema and the ordered rules of each tool.
4. Admit the caller once. Serve six reads from committed state. Send the three changes through the normal command writer.
5. Check permission mode and work style again at commit. Cover inherited choices, delayed first messages and the self-target exception.
6. Key repeats by credential ID, operation and trimmed repeat ID. Compare targets and join concurrent calls. Return current run status where required.
7. Wait outside the writer for up to 45 seconds. Read the run again at the deadline. A lost wait connection ends only the wait.
8. Allow two concurrent `show_threads` or `show_thread` calls across the server. Queue the rest.
   Apply the 30,000-byte budgets, exceptions and UTF-16 continuation rules. Keep approvals with the person.

Inject the entry into new and reactivated conversations. Apply the exact HTTP eligibility rules of 05 B47 to B50.
For other agents pass the helper address and credential through private environment entries.
Use plain loopback HTTP even in Network mode. Keep the credential out of arguments, client records and logs.
The agent starts the helper. Forward one JSON-RPC message per line and stream replies as they arrive.
Remember the negotiated version and any protocol session ID. Recover after a line above 16 MiB.
Test missing input settings, malformed lines, notifications, errors, disconnects and end of input under 05 B64 to B71.

Keep at most one live session tool credential per thread under 22 B29.
Reuse it only when both the thread and the configured provider match.
Otherwise revoke the previous credential before issuing its replacement under 05 B57.
Verify its digest and retain the secret only in memory for injection.
On worker release, revoke the credential unless another live worker uses it or a starting worker has claimed it.
Test hourly refresh, 24-hour idle expiry and restart discard.
Use 05 B114 to B117 when a running agent holds an expired credential.
Only an agent report creates a tool activity item.

## Desktop, concurrency and logging

Run one connection supervisor per environment. Key all project, thread and draft views by environment and local ID.
Read the card on each route before releasing a credential. Reject a mismatched first profile without updating the cache.
Keep catalog and thread cursors separate. Replace a view on a fresh snapshot.

Save draft text, promotion IDs and message IDs before sending. Reconcile the pending send with live evidence after reconnect or restart.
Give each send 60 seconds. After connection loss, try the same ID at most twice more under 14 B144.
Keep device preferences, local placement, drafts, provider status and server settings in separate records.
Flush drafts, sidebar state and placement on close.

Encrypt remote entries with system secure storage.
An unreadable entry store must preserve the damaged file and allow local work.
Test Windows Data Protection API and Linux Secret Service before selecting either backend.
Refresh the remote token 60 seconds before expiry. Update scopes after each connection and token change.
Remove associated routes, credentials, cached views, drafts and unsent text when removing an environment.

Keep network, disk, provider and Git work off the UI thread.
Use bounded channels with explicit ownership, cancellation and timeouts where the specs set them.
Send **every** background result through `std.sync.Channel` and `ui.inbox` to the UI thread.
Only that thread may own or call `ui.WindowHost`.
It lacks `shareable`. Passing it into a `PoolTasks` fork causes `worker_violation`.
Use a bounded poll until an idle wake has a native test. Discard stale results by environment, request and generation.

- Return typed failures from the core and adapters. Map errors to stable wire tags at the boundary.
  Report retryable failures separately from permanent refusals. Preserve the first failed check and the required error details.
- Stop the server on loss of the writer or a fatal store failure. Isolate a failed worker, subscription or connection to its owner.
  An ordinary command failure leaves the server available.
- Write structured server lines to standard error. Reserve the private control stream for launch reports.
  Record time, level, component, event and safe IDs when permitted. Follow the narrower warning fields in 22 B128.
- Drain and discard agent stderr. For early failure record only the safe fields of 05 B119.
  Omit credentials, prompt text, file contents and tool output. Cut failure text before its first quoted part.
- The desktop starts a new file in `logs` on each launch. Rotate by size and count. Include version, OS and app failures.
  Count dropped lines and report them on the next line. Disk errors must leave the app running.
  Only an app failure can wait for the log, for at most 250 ms under [08 B56](specs/08-desktop-shell-and-frame.md).

## Blood 0.0.23 evidence and limits

[Commit c0cc05ff](https://github.com/Kiriketsuki/raktar-code/commit/c0cc05ff42e16912501afd09ad9a5cf17df2af8c) put the 0.0.23 pin and both CI jobs on `main`.
The [toolchain proof at 0313e0d8](https://github.com/Kiriketsuki/raktar-code/pull/774) selected platform packages in one workspace on Windows and Linux.
Verify the official archive before extraction. Keep the matching standard library beside the compiler.

| Target | Archive and layout | SHA-256 |
| --- | --- | --- |
| Linux x64 | `blood-0.0.23-linux-x86_64.tar.gz` with `blood` and `std-store/sysroot.k2` at the root | `22bc7b4896607dfc0d69dab91db54416b94367b81646e77d12054f682866ec9a` |
| Windows x64 | `blood-0.0.23-windows-x86_64.zip` with `bin/blood.exe` and `share/blood/std-store/sysroot.k2` | `5db3eb5c56217271f373b0000e5e6f8943a2eb22bf043af9d9da8aa95a2869dc` |
| Linux graphics | `wgpu-linux-x86_64-release.zip` for `wgpu-native v29.0.1.1` | `95a4d90c071005a98d03eab348beaa6b07e16eb00d1dcdb9f8348f75eb97ec5a` |

### Native results on each host

The proof commits establish package capabilities. Each product integration still needs its own acceptance tests.
The toolchain jobs require at least 24 Linux tests, eight Windows host tests and three Windows capture tests.
Increase the expected counts with the test suite. Verify the observed native results for each proof separately.

| Proof commit | Tests | Evidence |
| --- | --- | --- |
| [3cacc64f](https://github.com/Kiriketsuki/raktar-code/blob/3cacc64fa0d406f63eaff21b48f5615ea1092420/blood/proofs/ui/README.md) | 5 of 5 | `pkg/ui` measured and drew shaped text. The host presented eight frames, moved and resized the window, and switched dark, light and dark colours. |
| [3e2ef80c](https://github.com/Kiriketsuki/raktar-code/blob/3e2ef80ca332fb91670ea3428c59e4cd0049a417/blood/proofs/net_db/README.md) | 21 of 21 | Three HTTP, three WebSocket, seven TLS and eight database tests passed. They include both socket addresses, reconnect, overflow, HTTPS and WSS. |
| [93593759](https://github.com/Kiriketsuki/raktar-code/blob/93593759e7608bff8c5627996113e5c7702b7f0d/blood/proofs/host_proto/README.md) | 37 of 37 | Process control, Git, ACP pipes, both MCP transports, Markdown, diffs, JSON, randomness, UUIDs and P-256 proofs passed. |

- Each captured PNG had 130,560 opaque pixels. Windows wrote 14,863 bytes and Linux wrote 18,958 bytes.
  The [automated pixel test](https://github.com/Kiriketsuki/raktar-code/blob/3cacc64fa0d406f63eaff21b48f5615ea1092420/blood/proofs/ui/proof/pixels.blood) checks colour and opacity thresholds in header rows 0 through 55.
  The UI proof restored 480 by 272 after 496 by 288. It tested pointer, keys, text, selection, scrolling and delivery from a worker.
  `Get-Clipboard` and `xclip` checked system clipboard copy and Unicode paste.
- TLS tests covered SNI, ALPN, custom and system roots, wrong hosts and unknown authorities.
  The database tests covered WAL, foreign keys, busy handling, commit, rollback, reopen, replay persistence, upserts, indexes, `AUTOINCREMENT` and `WITHOUT ROWID`.
- `std/sys` passed the held-pipe test in 5.001 to 5.009 seconds. The proof also exercised bidirectional messages and process cleanup.
  `pkg/mcp` passed stateful stdio and stateless loopback HTTP calls. Product HTTP policy still belongs to `raktar_tools`.
- `std/json` derived codecs ignore unknown fields. Use `Doc.parse_with` and `.Reject` where lone UTF-16 surrogates must fail.
  `std/crypto` passed SHA-256 and HMAC-SHA256. `Random.Live` supplied system entropy. `std/uuid` passed UUID v4 tests.
- `pkg/md` returns borrowed block and inline spans. Copy them into owned data before releasing input.
  Split table rows before parsing cells. Test escaped pipes. `pkg/diff` preserved unified hunks, empty files and final newlines.
- Treat `std/utf16`, `std/unicode` and `std/time` as candidates for the remaining text and clock work.
  Verify normalization, graphemes, offsets, locale, wall clock changes, suspend and monotonic deadlines before relying on them.

### Native desktop gates

Stage the pinned official UI packages as trusted local workspace members for native builds.
Use revision `f3fc22cb0beab5bef698feaf274a7d472deb61af` for `pkg/ui`, `pkg/ui.desktop` and their pinned dependencies.
Include `pkg/abi`, `pkg/image` and `pkg/verify` in that workspace.
Verify the source digest. Change only the temporary manifests. Keep upstream source and compiler security checks intact.
External package builds reject `__asm__` with stock Clang 19 on Linux and Clang 20 on Windows.
Linux reports `shell_linux.c:12`. Windows reports SDK headers through `desktop_win.c`.

- Windows uses Win32, DirectComposition, D3D12, DirectWrite, IMM32 and UI Automation without extra DLLs.
  CI used WARP. A local style check confirmed DirectComposition. A successful present alone cannot identify the backend.
  Test a physical input method, a screen reader, file dialogs and link launch separately.
- Linux ran XCB under Xvfb with Mesa lavapipe. It needs Wayland and XCB headers, XCB RandR, Vulkan, HarfBuzz, FreeType, Fontconfig, xkbcommon and D-Bus.
  The proof uses `/usr/local/include/webgpu` and `/usr/local/lib/libwgpu_native.so`.
  Prove the installed library lookup on a clean machine before shipping.
- Linux `ui.desktop` returns `Unsupported` for links, file dialogs and PNG clipboard reads.
  Use a thin `std/sys` helper in `raktar_shell` for required desktop operations.
  Pass an approved URL to `xdg-open` as one argument. Keep typed folder entry where the spec allows it.
- Linux reports no live native chrome switch and exposes only the left button and vertical scrolling.
  This build lacks AT-SPI and Wayland text input bindings. Exercise a real Wayland compositor, activation, clipboard and the placement exceptions in 08 B74 to B76.
- Both platforms lack a standard title bar drag zone and maximized state restore.
  Close these Slice 1 gaps with reviewed native shell calls or an upstream update.
  Test placement across restarts, display scale, keyboard focus, multiline editing and updates while idle.

## Spec ownership and test coverage

Use the table to assign each declared behaviour (B), edge case (E) and acceptance criterion (A) to a package test or an integration test.
A comma continues the same letter. Each range includes both ends. The acceptance column covers both releases.
Split a mixed criterion into local and remote assertions. Keep Slice 1 tests in Slice 2.
Apply the full area text, including Data, protocol tables, transitions, answered questions and explicit deferrals.
For example, 03 B32 keeps the two queue commands out of scope.
The detailed scopes add changes in 03, 07, 08, 13, 16 and 19 for Slice 2. Keep 06 and 12 as regressions.

| Area | Package owners | v0.2.0 | v0.3.0 additions | Acceptance |
| --- | --- | --- | --- | --- |
| [01](specs/01-environment-runtime.md) | `runtime`, `shell`, `host`, `launch`, `transport`, `paths` | B1-35,48-51 E1-15,19 Lock, identity, port scan, private startup, progress, restart and shutdown. | B36-47,52-54 E16-18,20 Exposure, fallback, relaunch and both socket addresses. | A1-33 |
| [02](specs/02-wire-protocol.md) | `wire`, `transport`, `crypto`, `sessions`, `streams`, `client` | B1-37,139-153,155-170,183-211 E1-19,28 Local session, scopes, pass, HTTP, socket, streams, replay and history. | B38-138,154-155,171-182,212-223 E20-27,29-30 Proofs, remote sessions, revocation, access stream, reply and socket limits. | A1-60 |
| [03](specs/03-durable-state.md) | `messages`, `core`, `store`, `engine`, `queries`, `values` | B1-47 E1-14 Versioned log, projections, repeat records, claims, migration and recovery. | Add the sender, stop maker and reason from Data. Keep old records readable. | A1-24 |
| [04](specs/04-orchestration-core.md) | `core`, `engine`, `messages` | B1-37,112-127 E1-18 One run, attempts, turns, queue, steer, hold, stop, retirement and restart. | B38-111 E19-32 Caller checks, limits, repeat keys, attribution and command races. | A1-38 |
| [05](specs/05-provider-engine.md) | `provider_acp`, `provider`, `host`, `core` | B1-41,81-113,118-157,159-160,163-202,204,206-215 E1-11,18-20 ACP, reactivation, streaming, approval rules, limits and process cleanup. | B42-80,114-120,158,161-162,203-204 E12-17 Tool injection, credential lifetime, helper, tool reports and safe errors. | A1-85 |
| [06](specs/06-provider-onboarding.md) | `onboarding`, `provider_acp`, `ui_settings` | B1-52 E1-12 One local check, capabilities, status, selection, refresh cache and scopes. | Retain these checks for each server. | A1-24 |
| [07](specs/07-projects-workspaces.md) | `files`, `paths`, `core`, `ui_welcome` | B1-52 E1-18 Path validation, project creation, root checks, welcome, add and recovery. | B53-59 Cross-environment welcome, device completion and typed remote paths. | A1-28 |
| [08](specs/08-desktop-shell-and-frame.md) | `shell`, `app`, `ui_base`, `view` | B1-45,48-54,56-76 E1-16 Boot, placement, activation, native frame, navigation, focus, keys, notices and logging. | B46-47,55 Home route and unavailable routes. | A1-40 |
| [09](specs/09-sidebar-and-threads.md) | `ui_sidebar`, `view`, `core` | B1-30,36,65-74 E1-15 Ordering, rename, delete, unread, menus, discard and draft undo. | B31-64 E16-22 Compound keys, held rows, marks and routed actions. | A1-40 |
| [10](specs/10-thread-creation-and-composer.md) | `ui_composer`, `view`, `client`, `device` | B1-32,62,70-91 E1-15,19 Draft, choice, permission, promotion, send, queue, steer and restore. | B33-69 E16-27 Filtered picker, move draft, connection and scope changes. | A1-26 |
| [11](specs/11-conversation-timeline.md) | `ui_timeline`, `view`, `streams` | B1-36,46-69,75-80 E1-17,19 Header, optimistic and streamed rows, Markdown, links, folds, follow and prepend. | B37-45,64,70-74 E18 Sender, stop cause, thread links and tool activity. | A1-26 |
| [12](specs/12-requests-and-approvals.md) | `ui_requests`, `provider`, `core` | B1-36 E1-12 Command, edit and fetch cards, stale answers, single decisions and send races. | Retain the approval controls for the person. | A1-19 |
| [13](specs/13-thread-operations-and-status.md) | `ui_operations`, `view`, `core` | B1-53 E1-19 Presented run, stop, emergency stop, queue changes, visits and unread state. | B54-57 Agent sender, stop and limited controls. | A1-21 |
| [14](specs/14-interface-state-and-sync.md) | `client`, `device`, `view`, `shell` | B1-30,139-141,143-147,152-168 E1-13,46-47,49-50 Local identity, synchronization, reconnect, cache, drafts, placement and flush. | B31-138,142,147-151,169-174 E14-45,48 One supervisor per entry, route choice, key, renewal, scopes and cleanup. | A1-60 |
| [15](specs/15-settings-and-preferences.md) | `ui_settings`, `core`, `values`, `device`, `ui_access`, `engine` | B1-45,129-222,237-241 E1-9,21-29 Device preferences, keyboard rules, provider form, reset, migration and redaction. | B46-128,223-236 E10-20 Per-environment settings, route dialogs, exposure, access lists and controls. | A1-79 |
| [16](specs/16-work-panel-and-files.md) | `ui_files`, `files`, `paths` | B1-42,52-68,72 E1-20,24 Thread tabs, fresh bounded preview, protected paths, one file diff and focus. | B43-51,69-71 E21-23 Session-based confinement, link checks and denied reads. | A1-29 |
| [18](specs/18-environments-and-access.md) | `addresses`, `interfaces`, `server`, `streams`, `sessions`, `client`, `shell`, `ui_access` | Outside Slice 1. | B1-164 E1-29 Reported and reachable addresses, grants, warnings, join, pause, remove and revoke. | A1-43 |
| [19](specs/19-git-and-checkpoints.md) | `git`, `paths`, `host` | B1-43,48 E1-11,14 System Git status, counts, bounded patch, literal paths and errors. | B44-48 E12-13 Remote folder and both diff paths. Separate metadata from content. | A1-19 |
| [22](specs/22-tool-gateway-and-secrets.md) | `tools`, `tool_keys`, `tool_helper`, `provider`, `engine`, `queries` | Outside Slice 1. | B1-149 E1-53 Two protocol versions, six reads, three changes, paging, waits, repeats, errors and logs. | A1-34 |

The inventory contains 2,038 B entries, 460 E entries, 728 A criteria and 59 answered questions across 19 areas.
Read the IDs in the files for each check. Area 05 skips B205.
Reject a missing ID, a duplicate assignment without a shared case or a test that names an unknown ID.
Record the area, ID, slice, host, test name, result and reason for each exclusion.
Test port exhaustion in 01 E9 and a send to a missing thread in 04 E5 directly.
Record 03 E13 and 04 E18 as inapplicable offline cases.

Run the [502 approval cases](specs/cases/approval-cases.json) against the fake ACP peer.
Run 474 portable cases on each host, 22 additional cases on Windows and six additional cases on Linux.
Eleven cases need links. Report each skipped link case and run it on a capable host before release.
Add the [separate checks](specs/cases/README.md) for 05 B192, B195, B197, B198 and B202.
The spec text governs a conflict with a case.

### Test layers

- Write failing tests before product code. Use fixed time and IDs for decisions, codec fixtures and replay. Run capability guards under both targets.
- Use disposable state homes for migration, competing locks, disk failure, commit rollback, crash recovery, cleanup and concurrent snapshots.
  Include an existing Rust database with committed WAL. Prove compatibility before changing a real state home.
- Test the real server over loopback and the client against a scripted server. Inject missing, late, repeated and malformed frames.
  Use explicit conditions and bounded waits. Check each limit below, at and above its boundary.
- In the installed app, create a project and a thread. Configure the test agent from outside the release archive.
  Send through the fake agent, stream text, answer one approval and inspect status.
  Drop the socket, resume and restart on the same home. Verify the timeline, catalog and history without gaps or duplicates.
  Run the same flow with one real ACP agent before release.
- Exercise a second machine, mixed scopes, fallback routes, bad identities, renewal, replay, revocation and lost replies.
  Verify DPoP against independent fixtures. Exercise all nine tool schemas, discovery, hints, repeat races, disconnects and disclosure checks.
- Drive native windows on Windows, X11 and Wayland. Verify keyboard access, focus, clipboard, themes, text layout, long timelines and restored placement.
  Exercise settings recovery, approval races, emergency stop, held sends, unread state, file links and one-file patches.
  Compare installed results with [manual checks](manual-checks.md).

## Parallel work and merge order

Give each package one writer at a time. Use one issue, worktree, branch and draft pull request per change.
One integration owner controls the workspace manifest, shared fixtures, pins, CI and release files.
Each feature package can have a different writer. Keep app and server composition under their respective owners.

| Build lane | Exclusive package ownership |
| --- | --- |
| Domain | `messages`, `core` |
| State | `store`, `values`, `queries` |
| Platform | `host`, `paths`, `launch`, `runtime` |
| Network | `addresses`, `interfaces`, `crypto`, `wire`, `transport`, `sessions`, `streams` |
| Provider | `provider_acp`, `onboarding`, `provider` |
| Workspace | `files`, `git` |
| Server | `engine`, `server` |
| Desktop | `device`, `client`, `view`, `shell`, `ui_base`, `app` |
| Desktop features | `ui_welcome`, `ui_settings`, `ui_requests`, `ui_operations`, `ui_sidebar`, `ui_composer`, `ui_timeline`, `ui_files`, `ui_access` |
| Tools | `tool_keys`, `tools`, `tool_helper` |
| Verification | `fake_agent`, `checks` |

Land the producer contract and compatibility tests before its consumers.
Publish versioned examples for domain messages, host observations, wire frames, storage batches, provider updates and desktop intents.
Consumers can work against these examples and scripted peers in parallel. Include no temporary runtime stub in a release.

The following groups give a topological merge order within each step.
Packages in one group can merge independently. Only the direct imports in the graph block an individual package.
An existing package can gain a later feature after its new imports land.

1. `messages`, `wire`, `crypto`, `host`, `paths`, `addresses`, `store`, `provider_acp`, `fake_agent`, `checks`.
2. `core`, `launch`, `interfaces`, `transport`, `values`, `files`, `git`, `device`, `sessions`, `queries`, `onboarding`, `provider`, `view`, `tool_keys`.
3. `tool_helper`, `runtime`, `engine`, `streams`, `client`, `shell`, `ui_base`, `tools`.
4. `ui_welcome`, `ui_settings`, `ui_requests`, `ui_operations`, `ui_sidebar`, `ui_composer`, `ui_timeline`, `ui_files`, `ui_access`, `server`.
5. `app`.

### Slice 1 for v0.2.0

1. Start with 01 and 03. Land pure guards, domain fixtures, boot and storage. Prove lock ownership, migration, replay, atomic commit and restart.
2. Add 02, 14 and 15. Prove local sessions, scopes, streams, reconnect, device state, settings recovery and redaction.
3. Add 06, 05 and 19. Run an agent check, one scripted ACP turn, an approval and read-only Git queries.
4. Integrate 07 and 04. Prove welcome, project creation, first send, queue, steer, stop, retirement and recovery.
5. Add 08, 12 and 13. Prove activation, frame controls, approvals, emergency stop, queue changes, visits and status.
6. Integrate 09, 10 and 11. Prove sidebar changes, draft recovery, streaming, history and deletion.
7. Finish with 16. Verify preview and diff tabs. Run the complete installed local flow on both systems.

### Slice 2 for v0.3.0

1. Extend 03 with compatible sender and stop fields. Add the 01 network guards and 02 remote access checks. Keep external exposure off during development.
2. Add 14 secure routes, fallback and renewal. Add 15 access controls. Build remote confinement for 16 and 19 in parallel.
3. Add 05 injection contracts and 18 access management. Exercise 07, 08, 16 and 19 before enabling network use.
4. Add 04 command checks, 11 sender rows and 13 stop attribution. Integrate 09 and then 10 for routed actions and draft movement.
5. Finish 22 with both transports and all nine tools. Enable injection only with the protected endpoint. Run both machines and all Slice 1 regressions.

## Safe retirement of `crates/`

1. **Keep both builds green.** Preserve repository checks, writing checks and existing Rust CI.
   Run `blood check`, `blood lint` and `blood test` for Blood changes with a fresh `BLOOD_DB` and `BLOOD_CACHE_DIR` per workspace outside the checkout.
   Use `BLOOD_NO_VERDICT_CACHE=1` and require `executed >= expected > 0` for every target.
   Run native tests, builds and proofs on Windows and Linux. Reject missing tests, hidden failures and unplanned skips.
2. **Prove parity on copies.** Compare both builds on separate disposable homes against the same specs.
   Check transcripts, read models, settings, drafts, errors and recovery. Use fixtures where the existing app lacks a feature.
   Test a consistent protected copy with committed WAL, upgrade and rollback. Never run two writers on one home.
3. **Build parallel candidates.** Give each candidate a distinct name. Move icons, resources and desktop files out of `crates/` first.
   Port `window_picture_check` and `linux_package_proof`. Retarget `.github/scripts/app-window-run` and `app-window-run.yml`.
   Extend the manual checks to both hosts and a second machine.
4. **Rehearse packaging.** Coordinate `windows-package.yml`, `linux-package.yml` and `release.yml`.
   Replace the Cargo version source with one `VERSION` file. Match tags, executable versions, archive names and checksums.
   Preserve the Windows x64 ZIP, Linux x64 tar.gz, GLIBC 2.35 ceiling, Ubuntu 22.04 startup and Ubuntu 26.04 picture checks.
   Check archive contents, dependency licences and SHA-256 files. Include the Slice 2 helper in both packages. Exclude tests and proofs.
5. **Switch the required checks first.** Verify full Blood jobs on main, pull requests and merge groups before requiring them.
   Avoid path filters that omit a required result. Rehearse both releases without publication. Switch defaults only for a qualified slice.
   Keep the last working Rust revision and packages through Slice 2.
   Before fallback stop the writer. Use only a compatible schema or a verified snapshot. Preserve newer work.
6. **Remove Rust in a reversible change.** Wait for both slices, installed tests, data compatibility and release rehearsal.
   Preserve macOS coverage until a replacement or an explicit scope decision. Replace required Rust jobs before deleting them.
   Check remaining references. Remove `crates/`, Cargo files, `rust-toolchain.toml` and obsolete jobs, actions, scripts and licence tooling.
   Update `README.md`, `AGENTS.md`, `docs/toolchain.md` and `docs/manual-checks.md`. Verify a clean checkout and both package workflows without Cargo.

## Decisions for Owner confirmation

| Question | Recommended decision |
| --- | --- |
| How should Slice 2 handle the IPv6 loopback input accepted by 01 B37? | Accept it and bind `127.0.0.1`. This keeps the IPv4 listener required by 01 B53. |
| Which time limit applies to remote access calls? | Use ten seconds for remote start, renewal and pass under 14 B142. Use eight seconds for invitation and session management under 18 B163. Keep the separate own-session read limit of 14 B148. |
| What blocks production remote use? | Require independent security review of TLS and cryptography, fixes for findings and a repeat of the native proofs. |
| How should the desktop close required platform gaps? | Start with narrow Blood bindings in the shell. Replace them when a verified official package provides the same behaviour. |
| What replaces the Cargo release version? | Use one repository `VERSION` file and check every package and release tag against it. |
| When can the Rust jobs and files go? | Complete all six stages in order. Keep current macOS checks until equivalent coverage lands or the Owner changes the target scope. |
