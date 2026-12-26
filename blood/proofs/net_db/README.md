# Blood 0.0.23 network and storage tests

Run these commands from `blood/proofs/net_db` with Blood 0.0.23 and Clang 16 or later.
On Windows, use an x64 MSVC developer shell with the Windows SDK and LLVM on the path.
Set `BLOOD_NO_VERDICT_CACHE` to `1` before the run.

```sh
blood pkg fetch
blood check
blood lint --frozen
blood test --engine native --frozen --timeout 90 --json
```

The [workflow](../../../.github/workflows/ci-blood.yml) runs the full suite on Windows and Linux.
It checks the native observation of each test and rejects cached, skipped or missing results.
The lock file pins the packages to the [0.0.23 source](https://github.com/anomalyco/blood/tree/f3fc22cb0beab5bef698feaf274a7d472deb61af).

| Test name prefix | Minimum | What runs |
| --- | ---: | --- |
| `http` | 3 | HTTP/1.1 requests, replies, shutdown and both socket addresses |
| `websocket` | 3 | Upgrade, frames, reconnect and queue overflow |
| `tls` | 7 | Trust, HTTPS, rejected certificates, rejected upgrade and secure WebSocket |
| `bsqlite` | 8 | Files, transactions, recovery, queries, locks and the SQL adapter |

## Connection checks before HTTP

[Area 01 B52](../../../docs/specs/01-environment-runtime.md) requires both addresses before any request read.
The standard [BoundServer](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/http/server/server.blood) has no public accept hook with those addresses.
Its TCP accept service is private.
`Exchange.check_head` runs after the parser reads headers.
`RequestMeta` has a connection ID and lacks both addresses.

[The accept tests](net_db/accept_tests.blood) use `http.listen(0)` on IPv4 loopback and `std.sys.Net.accept`.
`std.os.peer_addr` supplies the IPv4 peer address.
`Net.local_port` supplies only the local port.
The tests read both complete socket addresses with `getpeername` and `getsockname`.
Linux uses `std.os.Libc`.
Windows uses `std.os.with_win32_socket` to pin the Winsock handle during each call.
A Blood descriptor on Windows is a table key.

The tests deny each endpoint separately while the client sends no bytes.
The client must receive EOF without a reply.
On acceptance, the WebSocket tests pass the socket to `http.Socket` and the request bytes to `http.next_request`.
This proves the order of checks on loopback.
The test allowlist does not cover the full public address policy, IPv6 or warning limits.

## HTTP and WebSocket

[HTTP](net_db/http_tests.blood) uses `BoundServer` and `ClientFetch` on an ephemeral port.
Both the authorization header and the session header must arrive.
The server accepts 32 bytes of JSON and rejects 33 bytes with HTTP 413.
The client also limits the response size.
Cases include HTTP 200, 201, 400 and 401.

[std/ws](https://github.com/anomalyco/blood/blob/v0.0.23/std/ws/api.blood) defines compiler diagnostics and traces.
Blood provides WebSocket support in [pkg/http](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/http/websocket.blood).
[The client and server](net_db/websocket_tests.blood) exchange UTF-8 JSON, ping, pong and close code 1000.
The client detects EOF without a close frame and connects again to the same port.

[The slow reader](net_db/backpressure_tests.blood) stops after the upgrade until the nonblocking socket reports a blocked write.
The test uses a two-item `std.sync.Channel` for the unsent frame tail and the next frame.
It rejects a third item, resumes reads and checks the exact frames and EOF.
The application owns this queue limit.

## TLS and remote routes

**Do not use Blood TLS in production.**
[Blood marks its TLS implementation as early pre-alpha and unaudited](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/tls/README.md).
The same warning covers the cryptography in the WebSocket handshake.
The tests establish transport capabilities only.

[The TLS tests](net_db/tls_tests.blood) generate a fresh CA and leaf certificate in memory.
A local resolver maps the test name to `127.0.0.1`.
The server uses SNI to select the identity and ALPN to select HTTP/1.1.
`tls.io.Handshake` and `http.tls.Live` exchange data over TLS 1.3 sockets.
The HTTPS client fetches JSON from the same server.
The test root stays in a scoped `TlsRoots` provider.
The provider rejects an unknown CA and a host outside the certificate names.
A separate test loads the real system roots without changing them.

`BoundServer.run_tls` returns HTTP 501 for `Outcome.Upgrade`.
The [upgrade path](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/http/server/exchange.blood) cannot transfer TLS session keys with a detached descriptor.
The secure WebSocket test checks both endpoints before the TLS handshake.
It then uses `tls.io.Handshake.server_manual`, `http.Socket.handshake` and the same upgrade parser as plain WebSocket.
This path keeps the TLS session with the socket.
The built-in server alone cannot meet both remote route requirements.

Blood supports TLS 1.3 only.
It lacks client certificate authentication, session resumption, 0-RTT and OCSP or CRL checks.

## Storage and restart

[bsqlite](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/bsqlite/README.md) implements SQLite in Blood.
Neither the database nor [sql.sqlite](https://github.com/anomalyco/blood/blob/v0.0.23/pkg/sql/sqlite/README.md) needs a C SQLite library.
The foreign symbols in this proof serve the Windows address checks.

- [Storage](net_db/storage_tests.blood) verifies WAL mode, foreign keys and a 120 ms busy timeout by reading all three settings.
  The WAL file must contain more than its header.
  WAL mode persists after close. Each new connection needs the foreign key and timeout settings again.
- [Events](net_db/events_tests.blood) commits four tables together and forces a foreign key error in the last write.
  It checks for zero partial writes before and after reopen.
  A repeated command returns its saved reply.
  The log uses `INTEGER PRIMARY KEY AUTOINCREMENT` and never reuses the deleted high sequence.
  Recovery resets only started actions to pending.
- [Queries](net_db/query_tests.blood) checks `WITHOUT ROWID`, both forms of `ON CONFLICT`, key order and a descending thread index.
  It checks the access plan and the page below a cursor with a bound limit.
  The replay table rejects a repeated proof ID across reopen and retains it for one day under [Area 02 B221](../../../docs/specs/02-wire-protocol.md).
  This test covers storage only. It does not validate signed proofs.

Windows holds an exclusive file lock until the writer closes.
A competing reader and writer each get `Busy` before they can set a timeout.
Two readers can coexist after the writer closes.
Linux tests a shared WAL reader during a write, a timed writer conflict and a retry after commit.
The adapter uses its writer for reads on Windows.

The tests cover clean close and reopen. They do not simulate power loss.
The package documents limits on recursive queries, expression indexes and `EXPLAIN QUERY PLAN`.
The tests use `RowSet.outcome.plan` for index selection.
