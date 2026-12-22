# Raktar Code behaviour overview

This document gives the shared view of Raktar Code for [areas.md](areas.md). It names the actors, terms, subsystems, data kinds, main flows and outside interfaces.

The specs follow the baseline. Specs are language neutral and name no baseline type, crate or library.

## Purpose

Raktar Code is a control plane for coding agents with a native desktop app. One person starts, directs and reviews many agent sessions across providers. One server per environment owns state, agent processes and side effects. Clients read state over a wire protocol and send commands back.

## Scope

In scope for this folder:

- The server logic for one environment.
- The desktop app and its native shell.
- Projects, workspaces, threads, checkpoints, source control and tool access.
- Local and remote use of a self-hosted environment.

Out of scope for now:

- The mobile app.
- The hosted relay service.
- Browser-only hosted access.

[areas.md](areas.md) lists these as later areas.

## Actors

- Person. A user at the desktop app or another client.
- Client. A program that speaks the wire protocol. The desktop app is first.
- Desktop app. The native app for environments, projects, threads and panels.
- Desktop shell. The native layer for windows, menus, OS calls and local launch.
- Server. One logic process for one environment.
- Agent. The running provider worker on a turn.
- Provider. An outside agent runtime that runs turns and calls tools.
- Configured provider. One configured install, account or endpoint.
- Provider protocol driver. The server part that speaks one provider protocol.
- Capability report. Declared features and limits of one provider protocol driver.
- Outside tool client. A client that calls the tool endpoint instead of the wire protocol.
- Source host. A code hosting or issue service linked to a project.
- Outside system. A provider CLI, Git, a hosting service, the OS or a tunnel.

## Terms

- Environment. One server process and state home.
- Environment identity. Stable identifier across restarts.
- State home. Folder for one environment database and settings.
- State home lock. Exclusive lock that lets one server own a state home.
- Environment card. HTTP record of identity, platform and capabilities.
- Environment profile. Live record of identity, settings and capabilities.
- Exposure mode. Loopback mode or Network mode of a local server.
- Loopback mode. Exposure mode where the server listens on the loopback address only.
- Network mode. Exposure mode where the server also listens for other machines.
- Main window. The one application window that shows the sidebar and the open view.
- Top bar. The bar at the top of the main window with the project title, thread title and sidebar control.
- Sidebar. The left pane of the main window that holds the thread list.
- Startup secret. Random secret that the desktop shell passes to its local server at launch.
- Readiness report. Server signal that startup is complete and the environment card is ready.
- Project. Named thread group with a home folder.
- Thread. One conversation with workspace, provider and status.
- Thread route. The app route that names one environment id and one thread id.
- Draft. Client local thread before first send.
- Draft route. The app route that names one draft id.
- Workspace. Folder where a thread runs.
- Allowed workspace folder. A server start folder, a project workspace root, a tracked folder, a configured worktree folder or a thread worktree, or a folder inside one. Slice 1 uses the server start folder and project workspace roots. For a remote session, the server start folder does not count by itself.
- Worktree. Git working tree for a thread.
- Run. One user message and its work.
- Attempt. One try of a run.
- Turn. One provider turn in a conversation.
- Provider worker. One running agent process or connection.
- Provider conversation. Native provider conversation bound to a thread.
- Model. Model choice under a configured provider.
- Model list. Models offered by one configured provider.
- Provider onboarding. Detect, install, sign in and list models.
- Local ACP agent. One local provider executable that speaks the Agent Client Protocol over standard input and output.
- Provider record. Read-only record of one configured provider with its status, message, version, sign-in status and model list.
- Ready check. Check that finds the local agent executable, starts it and reads its identity, sign-in status and model list.
- Short text task. Short provider text for titles, summaries and Git text.
- Quota refill. Allowance that restarts a quota window.
- Quota window. Limit period for one provider.
- Activity item. Timeline entry for message, tool, change, command or request.
- Request. Approval, input, secret or sign-in ask waiting for answer.
- Timeline. Ordered activity items in a thread.
- Composer. Message and attachment input area.
- Snapshot. Full state of a stream at one cursor.
- Cursor. Event sequence number that marks the last state in a snapshot, update or reply.
- Catalog. Projects, threads, unread counts and pins.
- Catalog stream. Snapshots and ordered catalog updates.
- Thread update channel. Stream of one thread with snapshot and updates.
- Environment profile stream. Live stream of the environment profile, the server settings, the keyboard bindings and the provider records of one environment.
- Connection pass. Short lived pass that opens socket channel.
- Scope. Named permission for a group of operations.
- Access session. Authenticated client or environment session.
- Local desktop session. Access session that the desktop app opens to its local environment.
- Remote session. Access session that a client opens with an access invitation.
- Access invitation. Limited grant to connect and open session.
- Invitation code. One-time secret that a client redeems to open a remote session.
- Possession key. Key pair that a client makes and keeps on its device. A session binds to its public part.
- Proof token. Short signed token that proves that the client holds its possession key.
- Command. Client request that changes server state.
- Repeat-safe command record. Stored outcome of one command id for safe retry.
- Event. One committed state change in the event log.
- Event log. Ordered record of committed events for one environment.
- Replay boundary. Highest event sequence that cleanup may have removed. Sequences start at 1, so 0 means none removed.
- Projection. Read model built from events.
- Follow-up action. Work run after a state change.
- Queued follow-up action. Work stored for a worker to run after commit.
- Queue. User messages held for later runs.
- Steer. User message that reaches active turn.
- Checkpoint. Saved workspace and conversation point.
- Repository state. Local Git facts for one workspace folder.
- Changed file. One changed path with line counts in repository state.
- File change. One file in a file diff with its change kind and line counts.
- File diff. Computed patch and change data for one file.
- File preview. Read-only view of one file in a work panel tab.
- Retired thread. Thread moved out of active list after work ends.
- Last visit time. Timestamp of the latest recorded visit to a thread.
- Compaction. Shortening history to fit context limit.
- Fork. New thread from a point with context.
- Lineage. Parent links from fork, subagent or workflow.
- Companion thread. Side conversation started from a thread.
- Subagent. Child agent process started by a thread.
- Switch briefing. Summary delivered on a provider switch.
- Context move log. Record of context moves between threads.
- Merge into parent. Returning child context to parent thread.
- Partner environment. Environment reached by a partner link.
- Partner environment link. Link that lets one environment call another tool endpoint.
- Partner thread. Read-only thread read from a partner environment.
- Linked local thread. Local thread linked to pull request or issue.
- State change notice. Derived state change kept in memory.
- Standing approval. Saved decision that approves later requests of a kind.
- Permission mode. Ask first, accept edits, routine actions or unrestricted.
- Work style. Normal work or plan only.
- Work panel. Side pane for diffs, files and terminals.
- Work panel tab. One view inside the work panel.
- Path reference. A link in a message or activity item that names a file path and an optional line number.
- Parked prompt. Saved prompt draft for later restore.
- Settings. Values for server, environment, project or client.
- Local interface state. State kept on the client device.
- Device preference. Setting kept on one client device and applied there.
- Server setting. Setting kept on one environment server and shared by its clients.
- Appearance mode. Choice among System, Light and Dark.
- Primary modifier. Command on macOS and Control on other operating systems.
- White space. The characters that B42 of `15-settings-and-preferences.md` lists. Each rule that trims text or tests for blank text uses this set.
- Length limit. A limit in characters counts UTF-16 code units, unless the rule names another unit.
- Keyboard binding. Key chord assigned to one named action.
- Shortcut override. Saved keyboard binding that replaces a default binding.
- Connection supervisor. Client part that picks routes and retries.
- Remote connection. One connection from an app to an environment on another machine.
- Environment entry. One environment in the environment list of a client.
- Environment mark. The sign on a thread row or a project entry that shows its environment.
- Switched-on environment. The local environment, or an environment entry that the person has not switched off.
- Welcome gate. First-run check for provider onboarding and import.
- Welcome completion record. Saved record that ends first-run setup.
- Attention queue. Ordered list of items waiting for a person or agent.
- Timed prompt. Prompt run by a schedule or webhook.
- Environment move. Thread moved to a partner environment with Git data.
- Guided code tour. Ordered walkthrough of a pull request diff.
- Command palette. Searchable overlay for commands and navigation.
- Workflow. Named steps with phases, agents and hooks.
- Tool. Action exposed to an agent or outside client.
- Tool endpoint. Outside tool protocol surface on an environment.
- Tool access level. What a tool may do: read, or change.
- Session tool credential. The secret that lets one agent thread call the tool endpoint.
- Outside tool client. Client that calls the tool endpoint.
- Tool caller. An agent thread that calls a tool of the tool endpoint.
- Repeat id. The id that a tool caller can send with a call, so that a second try returns the first result.
- Permission limit. The widest permission mode and work style that a tool caller can give to a thread or act on.

## Subsystems

Each subsystem maps to one spec area. [areas.md](areas.md) gives scope, priority, dependencies and size.

| Order | Subsystem | Spec area | What it does | Who uses it |
|:---|:---|:---|:---|:---|
| 01 | Environment runtime | `01-environment-runtime.md` | Starts server, owns state home. | Desktop app |
| 02 | Wire protocol | `02-wire-protocol.md` | Serves calls, streams, sessions, scopes and errors. | Client |
| 03 | Durable state | `03-durable-state.md` | Keeps event log, projections and search. | Server |
| 04 | Orchestration core | `04-orchestration-core.md` | Decides thread, run, attempt and turn state. | Client, Agent |
| 05 | Provider engine | `05-provider-engine.md` | Drives providers, workers, turns and requests. | Orchestration core |
| 06 | Provider onboarding | `06-provider-onboarding.md` | Detects, installs, signs in and lists models. | Person, Desktop app |
| 07 | Projects and workspaces | `07-projects-workspaces.md` | Owns projects, workspaces, worktrees and import. | Person, Orchestration core |
| 08 | Desktop shell and frame | `08-desktop-shell-and-frame.md` | Owns windows, menus, routes and updates. | Desktop app |
| 09 | Sidebar and threads | `09-sidebar-and-threads.md` | Lists projects and threads with status and actions. | Desktop app |
| 10 | Thread creation and composer | `10-thread-creation-and-composer.md` | Manages drafts, provider choice and input. | Desktop app |
| 11 | Conversation timeline | `11-conversation-timeline.md` | Shows thread activity, streaming and history. | Desktop app |
| 12 | Requests and approvals | `12-requests-and-approvals.md` | Shows request cards and sends answers. | Person |
| 13 | Thread operations and status | `13-thread-operations-and-status.md` | Owns actions, stop, queue, subagents and notices. | Desktop app |
| 14 | Interface state and sync | `14-interface-state-and-sync.md` | Keeps local state, routes and reconnect. | Desktop app |
| 15 | Settings and preferences | `15-settings-and-preferences.md` | Owns settings, themes and keyboard bindings. | Person |
| 16 | Work panel and files | `16-work-panel-and-files.md` | Shows panel tabs, diffs, files and attachments. | Desktop app |
| 17 | Terminals and previews | `17-terminals-and-previews.md` | Runs terminals, previews and browser rendering. | Person |
| 18 | Environments and access | `18-environments-and-access.md` | Manages environments, routes, access, links and moves. | Person |
| 19 | Git and checkpoints | `19-git-and-checkpoints.md` | Runs Git steps and restores checkpoints. | Person |
| 20 | Pull requests and issues | `20-pull-requests-and-issues.md` | Connects hosts and manages pull requests, issues and linked local threads. | Person |
| 21 | Conversation context | `21-conversation-context.md` | Compacts, forks, switches provider and delivers briefings. | Person |
| 22 | Tool gateway and secrets | `22-tool-gateway-and-secrets.md` | Exposes tools and keeps secrets out of transcripts. | Agent, outside tool client, partner environment |
| 23 | Scheduling and workflows | `23-scheduling-and-workflows.md` | Runs timed prompts, webhooks, attention queues, notices and workflows. | Person, agent, outside system |
| 24 | Usage accounting | `24-usage-accounting.md` | Sums token use, cost and quota windows. | Person |
| 25 | Observability and policy | `25-observability-and-policy.md` | Exposes logs, traces, diagnostics, telemetry and policy. | Person |

## How the subsystems connect

Areas 01, 02 and 03 form the server base. Area 04 decides thread state and calls areas 03, 05 and 07. Desktop areas 08 to 16 use streams and commands from areas 02 and 04. Later areas 17 to 25 use the same commands, streams and tool endpoint. Area 18 connects environments, and area 22 exposes the tool endpoint to outside tool clients.

## Main flows

### Flow 1: Desktop connects and loads state

1. The desktop shell starts a local server or connects to an environment.
2. The client opens a session with a connection pass and subscribes to streams.
3. The server sends snapshots with a cursor and ordered updates.

### Flow 2: A thread runs a turn

1. The person sends a message from the composer.
2. Orchestration commits the thread, run and follow-up action.
3. The provider engine opens a turn, streams activity and requests, and the timeline updates.

### Flow 3: Git action and pull request

1. The person starts Git steps in a thread.
2. The server runs the steps, uses short text tasks and gates hook commands on approval.
3. The source host updates the pull request and linked local thread state returns to the desktop.

### Flow 4: Outside tool client calls the tool endpoint

1. The outside tool client or partner environment opens the tool endpoint with allowed access.
2. Tool calls carry caller identity and the maximum allowed permission mode.
3. A tool handler calls a domain area such as orchestration or scheduling.
4. Outside tool clients poll, stream or receive webhook deliveries of state change notices through the tool endpoint.

## Stored data

The product keeps these kinds of data. The table names the owning areas for each kind.

| Data kind | What it holds | Owning areas |
|:---|:---|:---|
| Environment state | Identity, settings, bindings, themes and local interface state. | 01, 14, 15 |
| Project and thread state | Projects, workspaces, threads, messages, activity, runs, requests and checkpoints. | 03, 04, 07, 11, 19 |
| Provider state | Providers, workers, conversations, models, token use and quota data. | 05, 06, 24 |
| Access and links | Access sessions, access invitations, device approvals, partner environment links and linked local threads. | 02, 18, 20 |
| Automation and attention | Timed prompts, webhooks, attention queues, workflows and run answers. | 23 |
| Source host state | Source host links, pull request and issue records, review progress and guided code tours. | 20 |
| Tools and secrets | Tool endpoint grants, tool client records and secret files. | 22 |
| File stores | Attachments, artifacts, logs, traces, terminal logs, provider files and Git data. | 05, 16, 17, 19, 25 |
| State change notices | Derived notices kept in memory only. | 23 |

State change notices stay in memory only. Outside tool clients poll, stream or receive webhook deliveries of state change notices through the tool endpoint.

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

Open choices sit in each area spec. Slice choices that affect the whole product sit in [areas.md](areas.md). The first slice provider choice is `Q1` in [areas.md](areas.md).
