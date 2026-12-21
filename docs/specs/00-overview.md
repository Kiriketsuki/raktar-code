# Raktar Code behaviour overview

This document gives the shared view of Raktar Code. It names the actors, terms, subsystems, data flows, stored data and outside interfaces. Each spec area in [areas.md](areas.md) builds on these names.

The specs follow the behaviour of the baseline. The specs are language neutral. No spec names a type, crate or library.

## Purpose

Raktar Code is a control plane for coding agents with a native desktop app. One person starts, directs and reviews many agent sessions across providers. One server per environment owns the state, the agent processes and the side effects. Clients read state over a shared wire protocol and send commands back.

## Scope

In scope for this folder:

- The server logic for one environment.
- The desktop app and its native shell.
- Project and workspace management, thread work, checkpoints, source control and tool access.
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
- Environment profile. The live environment record that carries identity, version, settings, provider reports, keyboard bindings and capabilities.
- Source host. A code hosting or issue service that a project links to.
- Agent. The running provider worker that works on a turn.
- Provider. An outside agent runtime that runs model turns and calls tools.
- Configured provider. One configured install, account or endpoint under a provider.
- Provider protocol driver. The server part that speaks one provider protocol and turns its events into activity items and requests.
- Outside system. A provider CLI or SDK, Git, a hosting service, the OS or a tunnel service.

## Terms

- Environment. One server process with one state home and a stable identity across restarts.
- Environment card. The document a client reads over HTTP with display name, platform, machine kind, protocol version, capabilities and always-on hint.
- Environment profile. The live record of identity, version, settings, provider reports, keyboard bindings and capabilities.
- Project. A named group of threads with a home folder and watched folders.
- Thread. One conversation with its workspace, provider selection, settings and status.
- Draft. A thread that lives only in the client until the first send.
- Workspace. The folder where a thread runs. It is a project root or a worktree.
- Worktree. A Git working tree created for a thread from a base ref.
- Run. One user message and the provider work that it triggers.
- Attempt. One try of a run. Each attempt holds one or more provider turns.
- Turn. One provider turn in a provider conversation. A turn can use tools and raise requests.
- Conversation step. One unit of progress inside a provider turn. It covers messages, tool calls and plans.
- Provider worker. One running agent process or client connection for a configured provider.
- Provider conversation. The provider native conversation bound to a thread.
- Model. One model choice offered by a configured provider.
- Model list. The models one configured provider offers. It merges bundled data, a remote cache and workspace overrides.
- Provider onboarding. Detect, install, sign in and list models for configured providers.
- Provider report. A record of the install state, sign-in state, model list, usage limits and maintenance actions of one configured provider.
- Quota refill. A provider allowance that a person can use to restart a limited quota window.
- Activity item. One visible entry in a thread timeline. It covers messages, reasoning, plans, tool calls, file changes, commands and requests.
- Request. An approval, input, secret or sign-in ask from an agent that waits for a person or client.
- Timeline. The ordered view of activity items in a thread.
- Composer. The message and attachment input area of a thread.
- Catalog. The list of projects, threads, archived threads, unread counts and pins for one environment.
- Catalog stream. The state stream of the catalog with a snapshot and ordered updates.
- Thread update channel. The state stream of one thread with a snapshot and ordered updates.
- Connection pass. A short lived pass that opens the socket channel.
- Command. A client request that changes state in the server. A command id makes retries safe.
- Event. One committed state change in the event log.
- Projection. A read model built from events for one client view.
- Follow-up action. Work the server runs after a state change commits.
- Checkpoint. A saved workspace point and conversation point for a thread or repository.
- Compaction. Shortening a conversation history so a thread stays within a provider context limit.
- Fork. A new thread created from a point in another thread with selected context and lineage.
- Lineage. The recorded parent links of a thread from a fork, subagent or workflow start.
- Switch briefing. The context record and summary that a provider switch delivers to a new provider conversation.
- Context move log. The record of context moves between threads, such as a fork, provider switch or merge into parent.
- Merge into parent. A context move that returns a child thread into its parent thread.
- Partner environment link. A link between two environments that lets one call the tool endpoint of the other.
- Partner thread. A thread read from a partner environment through a partner environment link.
- Access invitation. A limited grant that lets a client or environment connect and open a session.
- Link source. The stamp that records which link, delegation or workflow started a thread and fences cross-thread changes.
- Standing approval. A saved person decision that approves later requests of the same kind.
- Permission mode. How freely an agent may act on the host. The modes are ask first, accept edits without asking, allow routine actions and unrestricted.
- Work style. Normal work or plan only work.
- Work panel. The resizable pane beside the timeline. It holds tabs for diffs, files, terminals, previews and other views.
- Parked prompt. A saved prompt draft that a person can restore later.
- Settings. Values that control the server, environment, project or client. Settings have scopes.
- Attention item. An item that waits for an attention owner or a person.
- Attention owner. A person or agent that resolves attention items for a group of threads.
- Milestone. A notable state change event derived from authoritative state and kept in memory only.
- Timed prompt. A prompt that a schedule or a webhook runs.
- Environment move. A thread moved to a partner environment with a Git bundle and scratch data.
- Guided code tour. An ordered walkthrough of a pull request diff produced for review.
- Workflow. A named sequence of steps with phases, agent steps and hooks.
- Tool. An action exposed to an agent through an outside tool protocol or an internal capability.

## Subsystems

Each subsystem maps to one spec area. [areas.md](areas.md) gives scope, priority, dependencies and size.

| Order | Subsystem | Spec area | Main duty |
|:---|:---|:---|:---|
| 01 | Environment runtime | `01-environment-runtime.md` | Start one server, own the state home and launch local servers from the desktop app. |
| 02 | Wire protocol | `02-wire-protocol.md` | Serve HTTP and socket calls, streams, local access sessions, scopes and typed errors. |
| 03 | Durable state | `03-durable-state.md` | Keep the event log, projections, repeat-safe command records, queued follow-up actions and search index. |
| 04 | Orchestration core | `04-orchestration-core.md` | Decide thread, run, attempt and turn state as commands and events. |
| 05 | Provider engine | `05-provider-engine.md` | Drive configured providers, workers, conversations, turns and requests and produce short text helpers. |
| 06 | Provider onboarding | `06-provider-onboarding.md` | Detect, install, sign in, probe and list models for configured providers. |
| 07 | Projects and workspaces | `07-projects-workspaces.md` | Own project folders, tracked repositories, workspaces, worktrees, import and the welcome gate. |
| 08 | Desktop shell and frame | `08-desktop-shell-and-frame.md` | Own windows, menus, routes, top bar, shortcuts, updates and OS links. |
| 09 | Sidebar and threads | `09-sidebar-and-threads.md` | List environments, projects and threads with status, actions and search. |
| 10 | Thread creation and composer | `10-thread-creation-and-composer.md` | Manage drafts, provider and model choice, modes and message input. |
| 11 | Conversation timeline | `11-conversation-timeline.md` | Show thread header, activity items, streaming output and history pages. |
| 12 | Requests and approvals | `12-requests-and-approvals.md` | Show request cards and send answers for approvals, input, secrets and sign-in. |
| 13 | Thread operations and status | `13-thread-operations-and-status.md` | Own thread action entries, stop, queue, companion threads, subagents, status, unread state and notices. |
| 14 | Interface state and sync | `14-interface-state-and-sync.md` | Keep local interface state, connection routes, subscriptions and reconnect. |
| 15 | Settings and preferences | `15-settings-and-preferences.md` | Own settings scopes, pages, themes, typography, keyboard bindings and version views. |
| 16 | Work panel and files | `16-work-panel-and-files.md` | Show work panel tabs, diffs, file trees, file preview, editing and attachments. |
| 17 | Terminals and previews | `17-terminals-and-previews.md` | Run host terminals, preview processes, local servers and browser rendering. |
| 18 | Environments and access | `18-environments-and-access.md` | Manage environment lists, remote routes, access invitations, device approval, partner environment links, environment moves and the CLI. |
| 19 | Git and checkpoints | `19-git-and-checkpoints.md` | Report repository state, run Git steps, compute changes and diffs, capture, compare and restore checkpoints. |
| 20 | Pull requests and issues | `20-pull-requests-and-issues.md` | Connect source hosts, show pull requests and issues and send review actions. |
| 21 | Conversation context | `21-conversation-context.md` | Compact, fork, switch provider, deliver switch briefings, log context moves and roll back conversations. |
| 22 | Tool gateway and secrets | `22-tool-gateway-and-secrets.md` | Expose tools to agents and outside clients and keep secret values out of transcripts. |
| 23 | Scheduling and workflows | `23-scheduling-and-workflows.md` | Run timed prompts, webhooks, attention queues, milestone events and workflows. |
| 24 | Usage accounting | `24-usage-accounting.md` | Sum token use, cost and quota windows and show the usage screen. |
| 25 | Observability and policy | `25-observability-and-policy.md` | Expose logs, traces, diagnostics, telemetry, administrator rules and background gating. |

## Main data flows

### Flow 1: Desktop connects and loads state

1. The desktop app starts a local server or connects to a configured environment.
2. The server owns its state home, runs migrations, reads settings and opens its listener.
3. The client authenticates and gets a short lived connection pass.
4. The client opens the socket channel and declares its capabilities.
5. The client subscribes to the environment profile and the catalog stream.
6. The server sends a catalog snapshot with a cursor, then ordered updates.
7. The client subscribes to one thread update channel when a thread is open.
8. Reconnect resumes from the last cursor or falls back to a fresh snapshot.

### Flow 2: Person creates a thread and sends a message

1. The client sends a create command with project, configured provider, model, work style, permission mode, title and workspace.
2. The server checks access, policy, settings and current state, then decides events.
3. One transaction commits events, projections, the repeat-safe command record and a follow-up action.
4. The catalog stream shows the new thread with its committed sequence.
5. The client sends a message command with text, attachments and queue or steer intent.
6. The server records a run and a user message as events.
7. A follow-up action prepares the workspace and starts or reuses a provider worker.
8. The provider protocol driver opens a provider conversation and starts a turn.
9. The client sees the thread update from the stream.

### Flow 3: Agent runs a turn and activity streams back

1. The driver sends the prompt with model, work style, permission mode, policy, attachments and tool config to the agent.
2. The agent streams protocol events to the driver.
3. The driver maps them to conversation steps, messages, activity items and requests.
4. The server commits the batch and updates projections in one transaction.
5. The thread update channel pushes bounded changes to subscribed clients.
6. The catalog stream pushes thread status and latest message changes to all clients.
7. The client shows messages, activity items, plans and pending requests from the projection.
8. The run ends when its provider work finishes. It moves to completed or a failure state.
9. Ordered follow-up actions capture a checkpoint when enabled, refresh Git state and settle the thread.
10. A background follow-up action may generate or refresh the thread title.

### Flow 4: Request and answer

1. The agent asks for permission, input, authentication or a tool sign-in.
2. The driver records a pending request. The projection shows a request item and thread wait state.
3. The client shows a card for the request. The thread may wait.
4. The person answers through a command or the secret path.
5. The server commits the answer or status and a follow-up action calls the driver.
6. The driver sends the decision to the agent and the turn continues.
7. The item and wait state resolve. Expired or cancelled requests clear their wait state.
8. A sessionless outside tool client may answer by calling the request tool with a reply id.

### Flow 5: Queue, steer, stop and recovery

1. A message sent while a run is active becomes a queued run or a steer by intent and provider support.
2. A steer reaches the driver while the turn runs. A queued run starts after the current run ends.
3. Queue commands edit, reorder, cancel, resume or move a queued run forward.
4. Stop interrupts the turn and cancels eligible background and queued work.
5. The provider worker may stay alive or detach after Stop. The driver settles open tools and subagents.
6. When a provider worker dies, recovery marks lost runtime state and retires its follow-up actions.
7. When the server restarts, startup recovery reconciles runs, provider workers and queued action claims.
8. A run that can resume continues on a new provider worker. Other runs fail with a recorded reason.

### Flow 6: Restore a checkpoint, fork, switch provider and switch briefing

1. The client asks to restore a checkpoint, fork at a point or switch provider.
2. Restore first checks that the provider can roll back its conversation.
3. Restore rewinds tracked repositories to the checkpoint and asks the provider to roll back.
4. Fork records a new thread with lineage and copies selected context and provider state.
5. Provider switch starts a new provider conversation and creates a switch briefing.
6. The switch briefing follow-up action renders a summary or history block and injects it into the target provider when supported.
7. An environment move packs a Git bundle and scratch data for the partner environment.
8. A departed thread becomes read only on the source and continues on the target.

### Flow 7: Git action, pull request and review

1. The client starts a chained Git command or a direct Git command from a thread.
2. The server reads status and runs branch, commit, push and pull request steps in order.
3. Text helpers supply branch names, commit messages and pull request text when configured.
4. Progress events stream to the client. Approval before hook commands run blocks agent pushes until a person approves.
5. The source host provider creates or updates the pull request through its API.
6. Partner thread state updates when refresh events pull pull request state.
7. A person reads pull request records, checks, diffs and threads through cached read views.
8. Review changes and comments go through the source host API with source control write scope.

### Flow 8: Outside agent or partner environment reaches this server

1. An outside tool client or partner agent registers and starts an OAuth flow on the server.
2. The person approves read-only access or a mode ceiling.
3. The client gets a token bound to its key and opens the tool endpoint.
4. Tool calls carry caller identity, mode ceiling and optional link source.
5. Tool handlers check static access level and access to the thread before they call a service.
6. Services create threads, send messages, manage worktrees, request secrets or schedule timed prompts.
7. Each provider worker in this server sees its own tool endpoint with a signed credential.
8. An environment move or delegation uses the same tool endpoint with link source and idempotency scope.

### Flow 9: Provider onboarding and first run

1. The person adds or selects a configured provider in device settings.
2. A settings write updates the server settings and wakes the onboarding check.
3. The onboarding check probes the executable, version and auth state without heavy side effects.
4. The person starts a sign-in or install action when needed and completes it in a browser or app.
5. The provider report updates and streams to clients through the environment profile.
6. Model lists merge bundled manifest data, remote cache and workspace overrides.
7. The first turn opens a provider worker with the resolved model, work style, permission mode, policy and attachments.

## Stored data

All durable state belongs to a thread, a project or an environment.

### Database records

- Conversation records hold projects, threads, catalog summaries, runs, attempts, turns, conversation steps, messages, plans, todo lists, activity items, visibility, counts and full bodies.
- Command records hold the event log with its sequence, command id, thread id, run id, step id and time. They also hold repeat-safe command records and queued follow-up actions with claims and cancellation.
- Workspace records hold project folders, watched repositories, workspaces, worktrees, setup command state and approved host commands. They also hold checkpoints, change spans between checkpoints, restore requests and repository change data.
- Provider records hold configured providers, provider workers, provider conversations, provider conversation metadata, request state, pending background work and per-thread token use.
- Access records hold local and remote sessions, access invitations, device approvals, revocation, partner environment links, partner client records and access codes.
- Attention records hold attention items for waits, decisions and person signals.
- Automation records hold timed prompts, schedules, webhook tokens, delivery records, dedupe keys, workflow state and run state.
- Source host records hold connected source hosts, project links, review progress and guided code tour state.
- Usage records hold usage scans, custom pricing, quota feeds, quota refills and cached summaries.
- Tool records hold tool endpoint grants, tool client records, tool context and per-call details.

### In-memory streams

- Milestone events live only in a bounded memory buffer.
- They derive from authoritative state such as runs, requests, pull request watches and workflows.
- They cover settled runs, input needs and resolutions, pull request watch alerts and workflow run changes.
- Attention queues, status views and outside event subscriptions consume milestone events.
- Clients read, follow and subscribe to milestone events.

### Files and outside stores

- The database and its write-ahead log in the state home.
- Settings, keyboard bindings, themes, the environment identity and runtime lock files.
- Attachments, browser artifacts, logs, traces and terminal logs.
- The workflows folder with user-authored definitions.
- The worktrees folder and the checkout cache folder.
- Owner-only secret files for access invitations, tokens, credentials for configured providers and secret asks.
- Provider native conversation files and credential homes owned by each provider.
- Git repository data, refs, hidden refs that hold checkpoints, worktrees and remotes in project repositories.

## Outside interfaces

| Interface | Use | Public docs |
|:---|:---|:---|
| Agent Client Protocol and registry | Provider agents over an open protocol | https://agentclientprotocol.com/ and https://agentclientprotocol.com/registry |
| Claude Agent SDK | One provider integration | https://code.claude.com/docs/en/agent-sdk/overview |
| Codex CLI app-server protocol | One provider integration over stdio JSON-RPC | https://github.com/openai/codex |
| Antigravity ACP server | One provider integration | https://antigravity.google/docs/ide/extensions/acp/ |
| OpenCode server SDK | One provider integration | https://opencode.ai/docs/sdk/ |
| Pi RPC mode | One provider integration | https://www.npmjs.com/package/@mariozechner/pi-coding-agent |
| Model Context Protocol | Tools, outside clients and partner agents | https://modelcontextprotocol.io/specification and https://modelcontextprotocol.io/docs |
| Git command line and repository format | Clones, worktrees, status, actions and checkpoints | https://git-scm.com/docs |
| GitHub GraphQL and REST APIs | Pull requests, reviews, checks and issues | https://docs.github.com/en/graphql and https://docs.github.com/en/rest |
| Chrome for Testing headless browser | HTML render and browser preview automation | https://googlechromelabs.github.io/chrome-for-testing/ |
| OpenTelemetry OTLP | Trace and metric export | https://opentelemetry.io/docs/specs/otlp/ |
| SSH | Remote environment launch and tunnels | https://www.openssh.com/manual.html |
| Cloudflare Tunnel | Public tunnel to an environment | https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/ |
| Tailscale | Remote environment access | https://tailscale.com/kb |
| OS interfaces | Filesystem, process spawn, pseudo-terminals, power and sleep inhibition, service managers and loopback networking | No single public page. Each operating system documents its own interfaces. |

A spec may name a public protocol of an outside tool that the product drives. It links the public docs of that tool.

## Open questions

Open choices for a spec area sit in that area spec. Slice choices that affect the whole product sit in [areas.md](areas.md). The first slice provider choice is `Q1` in [areas.md](areas.md).
