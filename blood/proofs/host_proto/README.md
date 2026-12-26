# Blood 0.0.23 host and protocol tests

Run this command from the repository root on Windows or Linux.
Install Blood 0.0.23, Clang, Git and PowerShell 7.2 or later first.
Windows also needs the MSVC libraries and the Windows SDK.

```sh
pwsh -NoProfile -File blood/proofs/host_proto/run.ps1
```

The runner fetches the locked packages, checks the sources, runs the linter and builds the test peer.
It runs all tests with the native engine and disables cached verdicts.
It checks the execution count for each group and requires at least 37 passes on each host.
Two tests per host replace the two tests for the other operating system.
Each run uses a new temporary directory for the peer, Git repositories and process signals.

| Group | Tests per host | Checks |
| --- | ---: | --- |
| `std/sys` | 6 | Pipes, deadlines, exit status and process trees |
| `pkg/git` | 4 | Discovery, references, status, patches and a linked worktree |
| `pkg/jsonrpc` | 4 | Typed IDs, messages, errors and malformed input |
| `pkg/mcp` with `pkg/mcp.stdio` | 2 | Initialization, tool list, typed call and errors |
| `pkg/mcp` with `pkg/http` | 2 | Stateless discovery and a tool call over loopback TCP |
| `pkg/md` | 3 | Blocks, inline styles and table cells |
| `pkg/diff` | 4 | Rows, hunks, empty files and final newlines |
| `std/json` | 4 | Derived codecs, unknown fields, errors and Unicode |
| `std/crypto` and `std.sys.Random` | 3 | SHA-256, HMAC-SHA256 and operating system randomness |
| `std/uuid` | 1 | Version 4, variant, format and parse |
| `pkg/jwt` | 3 | Algorithm support, thumbprint and compact DPoP proof |
| `pkg/tls` | 1 | P-256 key generation, signature and verification |

## Process exit and pipes

[Area 05](../../../docs/specs/05-provider-engine.md) B146 to B151 require a bounded wait after exit.
The peer reads a prompt, streams updates, requests approval and checks the answer.
It writes a diagnostic to stderr and two final JSON-RPC lines to stdout just before exit.
The parent calls `try_wait` before it reads the final lines.
A second peer exits with code 7 and leaves one incomplete line after two complete lines.

Use `read_stdout_within` with the time left from a single five-second deadline.
The held pipe test releases a descendant after the parent observes the exit.
The descendant waits two seconds, writes a complete update and one extra byte, then keeps stdout open.
The reader delivers the update and ignores the incomplete line.
The test requires a timeout after five seconds and allows less than one second for scheduling.
It reports the measured time in nanoseconds.

The abort test checks that both process IDs disappear.
On Linux the group also accepts SIGTERM after its leader exits.
On Windows the default job ends the descendant when the parent observes the exit.
The held pipe test disables group ownership on Windows to keep the descendant alive.

**Windows limit.** The test does not force Windows to refuse job assignment.
With group ownership, [the spawn code](https://github.com/anomalyco/blood/blob/f3fc22cb0beab5bef698feaf274a7d472deb61af/std/sys/win_process/spawn.blood) returns an error if assignment fails.
B148 to B150 need a separate fallback that starts the process without a job.
B96 also needs a way to stop the whole tree in that case.

**Exit status.** The payload of `std.sys.Exit.Code` is still `u8`.
B119 and B204 need a separate source for the full Windows exit code.

| Process exit | Windows | Linux |
| ---: | --- | --- |
| 7 | Code 7 | Code 7 |
| 255 | Code 255 | Code 255 |
| 256 | Code 1 | Code 0 |
| 300 | Code 44 | Code 44 |
| -1073741510 | Signal 2 | Windows only |
| SIGTERM | Linux only | Signal 15 |

## Repository and text data

The [Git library](https://github.com/anomalyco/blood/tree/v0.0.23/pkg/git) reads local repositories.
The tests use system Git to initialize, stage, commit and add a linked worktree.
They compare HEAD with `git rev-parse`.
The linked worktree has its own index and shares references with the original repository.
The status tests distinguish modified, staged, untracked and ignored files.
The diff tests read the index blob and compare it with the file on disk.

For Area 11, `md.parse_events` supplies typed blocks and inline runs with borrowed text.
A widget can copy the runs it needs to keep beyond the callback.
Use `split_table_row` and `parse_cell` together to preserve escaped pipes in text and code.
The tests check the input to a renderer and do not draw a window.
For Areas 16 and 19, `diff.patch_rows` gives line numbers and row kinds.
The tests also apply the patches to reconstruct the changed files.

## Protocols

The JSON-RPC tests distinguish integer, string and null IDs from notifications.
The pipe test also exercises these codecs in two processes.
The stdio MCP runner reads short chunks and negotiates `2025-06-18`.
It distinguishes parsing errors, invalid arguments and a tool failure in a successful response.

[Area 22](../../../docs/specs/22-tool-gateway-and-secrets.md) needs an HTTP adapter around `mcp.Session`.
The test supplies one with `http.Conn` and a local TCP listener.
It sends `2026-07-28` headers and body metadata to `/mcp`.
Discovery also advertises `2025-11-25`, outside the two versions in B3.
The application must filter versions and handle access checks, HTTP errors, session headers and session removal.

## Wire data and DPoP

Derived JSON decoders ignore unknown fields in the envelope and its payload.
They reject invalid UTF-8 and combine a valid UTF-16 surrogate pair.
They replace lone surrogates with U+FFFD by default.
Use `std.json.Doc.parse_with` with `.Reject` for strict input.

The HMAC test uses an RFC 4231 vector, `ct_eq_fixed` and `hmac_sha256_verify`.
It checks changed data, a changed tag and a short tag.
It does not measure timing.
The random and UUID tests use `std.sys.Random.Live`.

[Area 02](../../../docs/specs/02-wire-protocol.md) B212 to B214 need ES256 and a public JWK thumbprint.
The built-in JWT algorithm parser rejects ES256.
The test generates a valid scalar with operating system randomness and derives the public point with `pkg/tls`.
It converts between DER and the 64-byte JOSE signature format.
It verifies a compact proof with `jwt.verify_with` and checks the signed public key against the expected thumbprint.
A separate test checks the RFC 7638 field order and SHA-256 digest against a known result.

The [TLS authors](https://github.com/anomalyco/blood/tree/v0.0.23/pkg/tls) report no audit and warn against production use.
These tests establish package capabilities only.
Session policy, replay protection and persistence under B215 to B221 remain application work.
