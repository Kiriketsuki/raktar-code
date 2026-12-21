# Raktar Code behaviour overview

This document gives the shared view of Raktar Code. It names the actors, terms, subsystems, data flows, stored data and outside interfaces. Each spec area in [areas.md](areas.md) builds on these names.

The specs follow the behaviour of the baseline. The specs are language neutral. The desktop app uses Rust with GPUI today, and the logic moves to another language later. No spec names a type, crate or library of the baseline.

## Purpose

Raktar Code is a control plane for coding agents with a native desktop app. One person starts, directs and reviews many agent sessions across providers. One server per environment owns the state, the agent processes and the side effects. Clients read state over a shared wire protocol and send commands back.

## Scope

In scope for this folder:

- The server logic for one environment.
- The desktop app and its native shell.
- Project and workspace management, thread work, checkpoints, source control and agent tools.
- Local and remote use of a self-hosted environment.

Out of scope for now:

- The mobile app.
- The hosted relay service.
- Browser-only hosted access.

[areas.md](areas.md) lists these as later areas.

## Actors

- Person. A user at the desktop app or another client.
- Client. A program that speaks the wire protocol. The desktop app is the first client.
- Desktop app. The native app that shows environments, projects, threads and panels.
- Desktop shell. The native layer that owns windows, menus, OS calls and local server launch.
- Server. One logic process for one environment.
- Server config. The environment record that carries identity, version, settings, provider snapshots, keybindings and capabilities.
- Source host. A code hosting or issue service that a project links to.
- Agent. The running provider process that works on a turn.
- Provider. An outside agent runtime that runs model turns and calls tools.
- Provider instance. One configured install, account or endpoint under a provider.
- Provider adapter. The server part that speaks one provider protocol and turns its events into activity items and requests.
- Outside system. A provider CLI or SDK, Git, a hosting service, the OS or a tunnel service.

## Terms

- Environment. One server process with one state home and a stable identity across restarts.
- Project. A named group of threads with a home folder and tracked folders.
- Thread. One conversation with its workspace, provider selection, settings and status.
- Draft. A thread that lives only in the client until the first send.
- Workspace. The folder where a thread runs. It is a project root or a worktree.
- Worktree. A Git working tree created for a thread from a base ref.
- Run. One user message and the provider work that it triggers.
- Attempt. One try of a run. Each attempt holds one provider turn.
- Turn. One provider turn in a provider conversation. A turn can call tools and raise requests.
- Provider session. One running provider process or client connection.
- Provider conversation. The provider native conversation bound to a thread.
- Model. One model choice offered by a provider instance.
- Activity item. One visible entry in a thread timeline. It covers messages, reasoning, plans, tool calls, file changes, commands and requests.
- Request. An approval, input, secret or sign-in ask from an agent that waits for a person or client.
- Timeline. The ordered view of activity items in a thread.
- Composer. The message and attachment input area of a thread.
- Catalog. The list of projects, threads, unread counts and pins for one environment.
- Catalog stream. The state stream of the catalog with a snapshot and ordered updates.
- Thread stream. The state stream of one thread with a snapshot and ordered updates.
- Command. A client request that changes state in the server. A command id makes retries safe.
- Event. One committed state change in the event log.
- Projection. A read model built from events for one client view.
- Checkpoint. A saved workspace point and conversation point for a thread or repository.
- Permission mode. How freely an agent may act on the host. The modes include supervised, auto accept edits, auto and full access.
- Interaction mode. Normal work or plan only work.
- Side panel. The resizable pane beside the timeline. It holds tabs for diffs, files, terminals, previews and other views.
- Settings. Values that control the server, environment, project or client. Settings have scopes.
- Attention item. An item that waits for a coordinator or a person.
- Scheduled task. A prompt that a schedule or a webhook runs.
- Workflow. A named sequence of steps with phases, agent steps and hooks.
- Tool. An action exposed to an agent through an outside tool protocol or an internal capability.

## Subsystems

Each subsystem maps to one spec area. [areas.md](areas.md) gives scope, priority, dependencies and size.

| Order | Subsystem | Spec area | Main duty |
|:---|:---|:---|:---|
| 01 | Environment runtime | `01-environment-runtime.md` | Start one server, own the state home and launch local servers from the desktop app. |
| 02 | Wire protocol | `02-wire-protocol.md` | Serve HTTP and socket calls, streams, sessions, scopes and typed errors. |
| 03 | Durable state | `03-durable-state.md` | Keep the event log, projections, receipts, outbox and search index. |
| 04 | Orchestration core | `04-orchestration-core.md` | Decide thread, run, attempt and turn state as commands and events. |
| 05 | Provider runtime | `05-provider-runtime.md` | Drive provider instances, sessions, conversations, turns and requests. |
| 06 | Provider setup | `06-provider-setup.md` | Detect, install, sign in, probe and list models for provider instances. |
| 07 | Projects and workspaces | `07-projects-workspaces.md` | Own project folders, tracked repositories, workspaces, worktrees and import. |
| 08 | Desktop shell and frame | `08-desktop-shell-and-frame.md` | Own windows, menus, routes, top bar, shortcuts, updates and OS links. |
| 09 | Sidebar and threads | `09-sidebar-and-threads.md` | List environments, projects and threads with status, actions and search. |
| 10 | Thread creation and composer | `10-thread-creation-and-composer.md` | Manage drafts, provider and model choice, modes and message input. |
| 11 | Conversation timeline | `11-conversation-timeline.md` | Show thread header, activity items, streaming output and history pages. |
| 12 | Requests and approvals | `12-requests-and-approvals.md` | Show request cards and send answers for approvals, input, secrets and sign-in. |
| 13 | Thread operations and status | `13-thread-operations-and-status.md` | Run stop, queue, fork, side chats, subagents, handoff, unread state and notices. |
| 14 | Client state and sync | `14-client-state-and-sync.md` | Keep local client state, connection routes, subscriptions and reconnect. |
| 15 | Settings and preferences | `15-settings-and-preferences.md` | Own settings scopes, pages, themes, typography, keyboard bindings and about views. |
| 16 | Workspace panel and files | `16-workspace-panel-and-files.md` | Show panel tabs, diffs, file trees, file preview, editing and attachments. |
| 17 | Terminals and previews | `17-terminals-and-previews.md` | Run host terminals, preview sessions, local servers and browser rendering. |
| 18 | Environments and access | `18-environments-and-access.md` | Manage environment lists, remote routes, pairing, sessions, scopes, links and the CLI. |
| 19 | Git and checkpoints | `19-git-and-checkpoints.md` | Report repository state, run Git actions and capture, compare and restore checkpoints. |
| 20 | Pull requests and issues | `20-pull-requests-and-issues.md` | Connect source hosts, show pull requests and issues and send review actions. |
| 21 | Conversation context | `21-conversation-context.md` | Compact, hand off, fork, switch provider and transfer context. |
| 22 | Agent tools and secrets | `22-agent-tools-and-secrets.md` | Expose tools to agents and outside clients and keep secret values out of transcripts. |
| 23 | Scheduling and workflows | `23-scheduling-and-workflows.md` | Run scheduled tasks, webhooks, attention queues and workflows. |
| 24 | Usage and generation | `24-usage-and-generation.md` | Sum token use, cost and limits and produce small text helpers. |
| 25 | Observability and policy | `25-observability-and-policy.md` | Expose logs, traces, diagnostics, telemetry, managed policy and background gating. |

## Main data flows

### Flow 1: Desktop connects and loads state

1. The desktop app starts a local server or connects to a configured environment.
2. The server owns its state home, runs migrations, reads settings and opens its listener.
3. The client authenticates and gets a short lived socket ticket.
4. The client opens the socket channel and declares its capabilities.
5. The client subscribes to server config and the catalog stream.
6. The server sends a catalog snapshot with a cursor, then ordered updates.
7. The client subscribes to one thread stream when a thread opens.
8. Reconnect resumes from the last cursor or falls back to a fresh snapshot.

### Flow 2: Person creates a thread and sends a message

1. The client sends a create command with project, provider instance, model, modes, title and workspace.
2. The server checks access, policy, settings and current state, then decides events.
3. One transaction commits events, projections, the command receipt and an outbox effect.
4. The catalog stream shows the new thread with its committed sequence.
5. The client sends a message command with text, attachments and queue or steer intent.
6. The server records a run and a user message as events.
7. An effect prepares the workspace and starts or reuses a provider session.
8. The provider adapter opens a provider conversation and starts a turn.
9. The client sees the thread update from the stream.

### Flow 3: Agent runs a turn and activity streams back

1. The adapter sends the prompt with model, modes, policy, attachments and tool config to the agent.
2. The agent streams protocol events to the adapter.
3. The adapter maps them to nodes, messages, activity items and requests.
4. The event sink commits the batch and updates projections in one transaction.
5. The thread stream pushes bounded changes to subscribed clients.
6. The catalog stream pushes thread status and latest message changes to all clients.
7. The client draws messages, activity items, plans and pending requests from the projection.
8. The run ends when the turn ends. It moves to completed or a failure state.
9. Ordered effects capture a checkpoint when enabled, refresh Git state and settle the thread.
10. A background effect may generate or refresh the thread title.

### Flow 4: Request and answer

1. The agent asks for permission, input, authentication or a tool sign-in.
2. The adapter records a pending request. The projection shows a request item and thread wait state.
3. The client shows a card for the request. The thread may wait.
4. The person answers through a command or the secret path.
5. The server commits the answer or status and an effect calls the adapter.
6. The adapter sends the decision to the agent and the turn continues.
7. The item and wait state resolve. Expired or cancelled requests clear their wait state.

### Flow 5: Queue, steer, stop and recovery

1. A message sent while a run is active becomes a queued run or a steer by intent and provider support.
2. A steer reaches the adapter while the turn runs. A queued run starts after the current run ends.
3. Queue commands edit, reorder, cancel, resume or promote queued runs.
4. Stop interrupts the turn and cancels eligible background and queued work.
5. The adapter settles open tools and subagents after Stop.
6. When an agent process dies, recovery marks lost runtime state and retires its effects.
7. When the server restarts, startup recovery reconciles runs, sessions and outbox claims.
8. A run that can resume continues on a new provider session. Other runs fail with a recorded reason.

### Flow 6: Checkpoint restore, fork, provider switch and handoff

1. The client asks for a checkpoint restore, a fork at a point or a provider switch.
2. Checkpoint restore first checks that the provider can roll back its conversation.
3. Restore rewinds tracked repositories to the checkpoint and asks the provider to roll back.
4. Fork records a new thread with lineage and copies selected context and provider state.
5. Provider switch starts a new provider conversation and creates a context handoff.
6. The handoff effect renders a summary or history block and injects it into the target provider when supported.
7. A thread moved to a linked environment packs a Git bundle and scratch data for the peer.
8. A departed thread becomes read only on the source and continues on the target.

### Flow 7: Git action, pull request and review

1. The client starts a stacked Git action or a direct Git action from a thread.
2. The server reads status and runs branch, commit, push and pull request steps in order.
3. Text generation supplies branch names, commit messages and pull request text when configured.
4. Progress events stream to the client. Hook approval blocks agent pushes until a person approves.
5. The source host provider creates or updates the pull request through its API.
6. Linked thread state updates when refresh events pull pull request state.
7. A person reads pull request detail, checks, diffs and threads through cached read services.
8. Review changes and comments go through the source host API with source control write scope.

### Flow 8: Outside agent or peer environment reaches this server

1. An outside tool client or peer agent registers and starts an OAuth flow on the server.
2. The person approves read-only access or a runtime mode ceiling.
3. The client gets a token bound to its key and opens the tool endpoint.
4. Tool calls carry caller identity, mode ceiling and optional link origin.
5. Tool handlers check static access level and thread access before they call a service.
6. Services create threads, send messages, manage worktrees, request secrets or schedule tasks.
7. Provider sessions in this server see their own per-session tool endpoint with a signed credential.
8. A peer handoff or delegation uses the same tool surface with link origin and idempotency scope.

### Flow 9: Provider setup and first run

1. The person adds or selects a provider instance in client settings.
2. A settings write updates the server settings and wakes the provider registry.
3. The registry probes the executable, version and auth state without heavy side effects.
4. The person starts a sign-in or install action when needed and completes it in a browser or app.
5. The provider snapshot updates and streams to clients through server config.
6. Model catalogs merge bundled manifest data, remote cache and workspace overrides.
7. The first turn opens a provider session with the resolved model, modes, policy and attachments.

## Stored data

All durable state belongs to a thread, a project or an environment.

### Database records

- Event log records with a global sequence, command id, thread id, run id, node id and time.
- Command receipts keyed by command id for safe retries.
- Outbox effects, claims and cancelled effects.
- Projection records for projects, threads, catalog summaries, runs, attempts and nodes.
- Projection records for provider sessions, provider conversations, turns and native metadata.
- Projection records for requests, messages, plans and todo lists.
- Projection records for activity items, visibility, counts and full bodies.
- Projection records for checkpoint scopes, checkpoints and restore requests.
- Projection records for context handoffs and context transfers.
- Search rows for thread titles and message text.
- Access records for sessions, pairing links, device approvals, revocation and key bindings.
- Peer link records, peer client records and link pairing records.
- Attention items for waits, decisions and needs-person signals.
- Records for scheduled tasks, webhook tokens, delivery logs, dedupe keys and tasks.
- Records for issue tracker accounts and project bindings, pull request viewed files and review guides.
- Records for home widgets, layout approvals, tool app context and provider runtime bindings.
- Records for usage scans, price overrides, usage limit sources and cached summaries.
- Workflow definitions and run state where stored in the database.

### Files and outside stores

- The database and its write-ahead log in the state home.
- Settings, keybindings, themes, the environment identity and runtime lock files.
- Attachments, browser artifacts, logs, traces and terminal logs.
- The workflows folder with user-authored definitions.
- The worktrees folder and the checkout cache folder.
- Owner-only secret files for pairing, tokens, provider credentials and secret requests.
- Provider native session files and credential homes owned by each provider.
- Git objects, refs, checkpoint refs, worktrees and remotes in project repositories.

## Outside interfaces

| Interface | Use | Public docs |
|:---|:---|:---|
| Agent Client Protocol and registry | Provider agents over an open protocol | https://agentclientprotocol.com/ and https://agentclientprotocol.com/registry |
| Claude Agent SDK | One provider integration | https://code.claude.com/docs/en/agent-sdk/overview |
| Codex CLI app-server protocol | One provider integration over stdio JSON-RPC | https://github.com/openai/codex |
| Antigravity ACP server | One provider integration | https://antigravity.google/docs/ide/extensions/acp/ |
| OpenCode server SDK | One provider integration | https://opencode.ai/docs/sdk/ |
| Pi RPC mode | One provider integration | https://www.npmjs.com/package/@mariozechner/pi-coding-agent |
| Model Context Protocol | Tools, outside clients and peer agents | https://modelcontextprotocol.io/specification and https://modelcontextprotocol.io/docs |
| Git command line and repository format | Clones, worktrees, status, actions and checkpoints | https://git-scm.com/docs |
| GitHub GraphQL and REST APIs | Pull requests, reviews, checks and issues | https://docs.github.com/en/graphql and https://docs.github.com/en/rest |
| Chrome for Testing headless browser | HTML render and browser preview automation | https://googlechromelabs.github.io/chrome-for-testing/ |
| OpenTelemetry OTLP | Trace and metric export | https://opentelemetry.io/docs/specs/otlp/ |
| SSH | Remote environment launch and tunnels | https://www.openssh.com/manual.html |
| Tailscale | Remote environment access | https://tailscale.com/kb |
| Cloudflare Tunnel | Public tunnel to an environment | https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/ |
| OS interfaces | Filesystem, process spawn, pseudo-terminals, power and sleep inhibition, service managers and loopback networking | Platform documentation |

A spec may name a public protocol of an outside tool that the product drives. It links the public docs of that tool.

## Open questions

Open choices for a spec area sit in that area spec. Slice choices that affect the whole product sit in [areas.md](areas.md). The first slice provider choice is `Q1` in [areas.md](areas.md).
