# State fixture from main at 98e89cee

This folder holds a server state fixture made with commit `98e89cee`.

## Contents

- `environment-identity`: environment identity written by the `98e89cee` server.
- `state.sql`: SQL dump of `state.db` at schema version 5.
  It holds one saved display name, one project, one thread with four messages, and local agent settings.
  The workspace path uses the placeholder `__RAKTAR_FIXTURE_WORKSPACE__` for portability across hosts.
- `sensitive-values/`: one sensitive value record written by the `98e89cee` server for `SAMPLE_AGENT_SECRET`.

## How to make this fixture again

1. Check out commit `98e89cee` in a separate detached worktree.
2. Build `raktar-server` and `raktar-fake-agent` with `cargo build -p raktar-server -p raktar-fake-agent --locked`.
3. Put the built `raktar-fake-agent` folder on `PATH` and start `raktar-server` on an empty state folder.
4. Open a session with `POST /v1/session/start` using the startup token.
5. Save display name `"Sample 98e89cee Environment"` through `server-settings-save`.
6. Save local agent settings through `local-agent-settings-update` with executable `raktar-fake-agent`, plain variable `SAMPLE_MODE`, and sensitive variable `SAMPLE_AGENT_SECRET`.
7. Run `check-request`, create project `project-fixture-98e8`, create thread `thread-fixture-98e8`, and send two messages.
8. Wait until both fake agent turns finish in the thread history.
9. Stop the server cleanly by writing `{"request":"stop"}` to stdin.
10. Checkpoint WAL, dump `state.db` to `state.sql`, and replace the local workspace path with `__RAKTAR_FIXTURE_WORKSPACE__`.
11. Copy `environment-identity`, `state.sql`, and `sensitive-values/` here, and inspect each file for private data.
