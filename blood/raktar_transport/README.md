# Transport

`raktar_transport` owns the listener and each HTTP or WebSocket connection.
Its only workspace dependency is `raktar_addresses`.

## Native TLS

Build the pinned [AWS-LC archives](../raktar_crypto/README.md) once.
Run `python blood/raktar_transport/prepare.py` from the repository root.
Blood requires headers and archives inside each package. The script copies the build and checks both receipts.
Provide `raktar_transport.Tls` at the client and server entry points.

Create a server identity with `TlsServer.new(chain, key, staple)`.
Concatenate DER certificates with the leaf first. Use an unencrypted PKCS#8 key and wipe the input bytes after the call.
Pass one DER OCSP response or an empty slice as the third argument.
Call `identity.close()` after the last accept.

Use `TrustStore.system()` for OS roots or `TrustStore.new()` for an empty store.
Call `insert_der` for each custom root and `insert_crl` for each signed DER revocation list.
A configured list enables CRL checks for the entire verified chain.
The client requests OCSP stapling, verifies every staple and requires one when the leaf specifies it.
It makes no separate network request for revocation data.
Without a staple or a configured CRL, the client can only check the certificate path, OS distrust and identity.

## Server

1. Bind with `listen(slice, host, port)`. Port zero lets the system choose a free port.
   Read the address and port from `listener.local`.
   For a desktop launch, `scan_loopback_port()` holds the first free port from 28173 through 65535.
2. Call `accept(listener, state)` with the previous warning state.
   The listener reads the monotonic clock after the system accepts the connection.
   Save the returned state after each call.
   Log each returned warning with both addresses and the count of suppressed warnings.
3. If the connection is absent, accept the next client.
   A public endpoint or a failed address lookup closes the socket before any read or reply.
   A failed lookup also returns the system error.
4. Call `plain()` or `secure(identity, deadline)` on the accepted connection.
   The secure path completes the TLS 1.3 handshake before it reads HTTP.
5. Call `read_request(deadline)` and check the route and session.
   Use `write_response` for HTTP or `upgrade` for WebSocket.
   Call `request.zeroize()` after the last request read or upgrade attempt.
   It wipes the target, headers and body in place. The caller owns any copies.
   On `PayloadTooLarge`, send HTTP 413 and close the connection.
   Close the connection after a parse error.
6. Call `next_frame` to read one frame.
   It answers each ping and sends a ping after 20 seconds without a write.
   Call `ping_if_idle` if a separate loop owns the timer.

Server deadlines use absolute monotonic nanoseconds.
The listener maps `localhost` and `::1` to `127.0.0.1`.
Only Slice 2 allows `0.0.0.0`.
A proxy can hide a public address, so each protected route still needs a session check.

## Client

Use `request` and `connect_websocket` with system trust roots.
Use `request_with_roots` and `connect_websocket_with_roots` for a custom trust store.
Use `connect_websocket_checked` to read the HTTP status and bounded reply when a server refuses the upgrade.
It checks the accept key and frame limit on success.
All three WebSocket calls try IPv4 and IPv6 addresses under one deadline.
They require WSS by default. Pass `true` for the last argument, `allow_insecure`, only for an approved plain WebSocket route.
The client wipes the upgrade buffer after the write or on failure.
Use `post_without_reply` to send a sign out request before local removal.
It sends one POST and closes the connection. A successful write does not confirm server acceptance.
HTTPS and WSS verify the host.
The caller selects the permitted address and supplies the headers and timeout in milliseconds.
The host resolver must respect the time budget for a synchronous lookup.

| Data | Default limit |
| --- | --- |
| HTTP request body | 1 MiB |
| WebSocket text frame | 8 MiB |
| Whole HTTP reply | 64 MiB |

A caller can lower each limit.
The HTTP client never follows a redirect or retries a request.
The reply limit counts every HTTP byte, including interim responses, status lines, headers, chunk framing and trailers.
The client charges each byte once, even when one read contains both headers and body bytes.
If the declared length cannot fit, the client closes the connection immediately.
It accepts a complete fixed-length or chunked reply at the exact limit.
For a reply without length or chunk framing, the socket can confirm the end only with another read.
Such a reply must end below the limit.
If the budget runs out first, the client returns `ReplyTooLarge` and closes the connection without another read.

## Native socket checks

Set `allow_ffi: true` on each dependency that leads to this package.
At the server root, provide `std.sys.Net.Live`, `std.sys.Clock.Live`, `std.os.Libc` and `raktar_transport.SocketNames`.
A root that provides `std.os.Libc` can use `ffi: Ffi { symbols: [] }` if it declares no native symbols.

Only the callback of `std.os.with_win32_socket` uses the native Windows socket.
Linux uses `std.os.Libc.getpeername` and `std.os.Libc.getsockname`.
Both Linux calls return `EBADF` for an invalid descriptor.
The [listener tests](src/listener_tests.blood) cover each failure.

| Symbol | Target | Purpose | Failure test |
| --- | --- | --- | --- |
| `getpeername` | Windows x64 | Read the peer address before any input. | An invalid socket returns an error. A failed peer lookup closes the connection without a reply. |
| `getsockname` | Windows x64 | Read the local address of the accepted socket. | An invalid socket returns an error. A failed local lookup closes the connection without a reply. |
| `WSAGetLastError` | Windows x64 | Read the Winsock error as soon as either call fails. | Each invalid socket call must return a nonzero error code. |

The [architecture](../../docs/architecture.md) requires an independent security review before production remote use.
