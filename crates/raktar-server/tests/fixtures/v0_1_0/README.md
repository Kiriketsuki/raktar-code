# State fixture from v0.1.0

This folder holds a server state fixture made with tag `v0.1.0` (`d5c8a29c`).

## Scope of v0.1.0

Tag `v0.1.0` only implemented environment identity, schema version 3, and `environment.set_display_name`.
Projects, threads, messages, and local agent settings did not exist in `v0.1.0`.
The `main_98e89cee` fixture covers those later records.

## Contents

- `environment-identity`: environment identity written by the `v0.1.0` server.
- `state.sql`: SQL dump of `state.db` at schema version 3 with one saved display name.

## How to make this fixture again

1. Check out tag `v0.1.0` in a separate detached worktree.
2. Build `raktar-server` in that worktree with `cargo build -p raktar-server --locked`.
3. Start that `raktar-server` binary with a fresh empty state folder on a loopback port.
4. Open a session with `POST /v1/session/start` using the startup token.
5. Call `POST /v1/commands` with `environment.set_display_name` and `"Sample v0.1.0 Environment"`.
6. Stop the server cleanly by writing `{"request":"stop"}` to stdin.
7. Checkpoint WAL and dump `state.db` to SQL text as `state.sql`.
8. Copy `environment-identity` and `state.sql` here, and inspect both files for private data.
