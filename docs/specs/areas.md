# Spec areas

This file lists the planned behaviour specs for Raktar Code. Each area becomes one spec file with the name shown here. The file name follows the scheme in [README.md](README.md). All names follow [00-overview.md](00-overview.md).

This order lets Slice 1 start early. Slice 1 is one agent session with one provider, visible in the desktop app. Slice 2 adds a second machine and agent threads that drive the product through the tool endpoint. Areas 01 to 16 and 19 have a marked Slice 1 part. Areas 01, 02, 04, 05, 09, 10, 11, 14, 15, 18 and 22 have a marked Slice 2 part. Areas 17, 20, 21 and 23 to 25 come after Slice 2. Later areas at the end are out of scope for now.

## Reading the table

- Priority is `Slice 1`, `Slice 2`, `High`, `Medium`, `Low` or `Later`.
- Size is `S`, `M`, `L` or `XL`.
- The `Depends on` column lists area numbers.
- A Slice 1 or Slice 2 area says what the slice needs and what waits in its slice scope section.
- Shared contracts and read models live in base areas 01, 02 and 03.

## Area list

| No. | Future spec file | Area | Priority | Size | Depends on | Scope |
|:---|:---|:---|:---|:---|:---|:---|
| 01 | `01-environment-runtime.md` | Environment runtime | Slice 1 | L | None | Server start, state home lock, environment identity, migrations gate, environment card, environment profile, local server launch, readiness, restart and startup recovery. |
| 02 | `02-wire-protocol.md` | Wire protocol | Slice 1 | L | 01, 03 | HTTP and socket RPC, handshake, local access sessions, scopes, snapshot and update streams, cursors, replay, errors and limits. |
| 03 | `03-durable-state.md` | Durable state | Slice 1 | L | None | Event log, projections, repeat-safe command records, queued follow-up actions, migrations, search index, cleanup and space report. |
| 04 | `04-orchestration-core.md` | Orchestration core | Slice 1 | L | 03, 05, 07 | Thread, run, attempt and turn state, commands, queue, steer, stop, thread retirement, recovery and lineage. |
| 05 | `05-provider-engine.md` | Provider engine | Slice 1 | L | 03, 06, 15 | Configured providers, capabilities, workers, conversations, turns, requests, limits, short text tasks and closing provider workers after idle time. |
| 06 | `06-provider-onboarding.md` | Provider onboarding | Slice 1 | L | 01, 02, 03, 15 | Provider detection, install, sign-in, model list, health, registry agents and usage probes. |
| 07 | `07-projects-workspaces.md` | Projects and workspaces | Slice 1 | L | 03, 06, 19 | Projects, watched folders, repository grouping, workspace roots, worktrees, setup commands, clone, welcome gate, first run provider connect step, project history scan, import selection, welcome completion record and outside history import. |
| 08 | `08-desktop-shell-and-frame.md` | Desktop shell and frame | Slice 1 | XL | 01, 14, 15 | Desktop boot, windows, menus, OS integration, deep links, updates, routes, top bar, command palette, shortcuts and native bridge. It owns no local interface state. |
| 09 | `09-sidebar-and-threads.md` | Sidebar and threads | Slice 1 | L | 02, 04, 08, 13, 14 | Environment, project and thread list, row status, actions, search, groups, retired thread section, drafts, undo and notices. |
| 10 | `10-thread-creation-and-composer.md` | Thread creation and composer | Slice 1 | L | 04, 05, 06, 08, 09, 14, 15 | Draft lifecycle, provider and model chooser, permission and work style controls, composer input, send, queue, steer and banners. |
| 11 | `11-conversation-timeline.md` | Conversation timeline | Slice 1 | L | 04, 05, 08, 12, 14 | Thread header and details, activity items, tool rows, Markdown, streaming, follow, history pages, find and overview strip. |
| 12 | `12-requests-and-approvals.md` | Requests and approvals | Slice 1 | M | 04, 05, 08, 14 | Approval, input, secret and sign-in cards, answers, stale state, standing approvals and child requests. |
| 13 | `13-thread-operations-and-status.md` | Thread operations and status | Slice 1 | M | 04, 05, 08, 14 | Stop, queue edits, companion threads, subagents, thread action menu entries, links, title refresh, status, unread state and notices. Area 21 owns fork and switch briefing behavior. Area 18 owns environment moves. |
| 14 | `14-interface-state-and-sync.md` | Interface state and sync | Slice 1 | L | 02 | Local interface state, connection supervisor, subscriptions, reconnect, cache, version checks, client commands and all local UI state for windows, panels, drafts and navigation. |
| 15 | `15-settings-and-preferences.md` | Settings and preferences | Slice 1 | L | 02, 03, 14 | Settings screen, scopes, inheritance, pages, themes, typography, keyboard bindings, archive, version and legal views, experimental features and provider onboarding entry. Area 06 owns provider onboarding logic. |
| 16 | `16-work-panel-and-files.md` | Work panel and files | Slice 1 | XL | 07, 14, 19 | Work panel tabs, diff view rendering, file access, file tree, preview, editor, attachments, assets and document extraction. Area 19 computes repository changes and diff data. |
| 17 | `17-terminals-and-previews.md` | Terminals and previews | High | XL | 07, 15 | Host terminals, terminal drawer, preview processes, local server discovery and browser preview host. |
| 18 | `18-environments-and-access.md` | Environments and access | Slice 2 | XL | 01, 02, 14, 15 | Environment list, remote routes, exposure, access invitations, device approval, partner environment links, partner threads, environment moves, CLI and services. |
| 19 | `19-git-and-checkpoints.md` | Git and checkpoints | Slice 1 | L | 01, 03 | Git status, branch, commit, push, chained Git commands, hooks, repository change and diff computation, capturing, comparing and restoring checkpoints, and worktree sweep. |
| 20 | `20-pull-requests-and-issues.md` | Pull requests and issues | High | L | 04, 05, 07, 19 | Source host links, pull request and issue lists, detail, reviews, checks, guided code tours, linked local threads and host writes. |
| 21 | `21-conversation-context.md` | Conversation context | Medium | M | 04, 05, 07, 19 | Compaction, fork, provider switch, switch briefings, merge into parent, context move log and conversation rollback. |
| 22 | `22-tool-gateway-and-secrets.md` | Tool gateway and secrets | Slice 2 | L | 02, 04, 05, 12, 18 | Tool endpoint, outside tool clients, partner tools, agent tool config, secret store, secret asks and owner-only files. |
| 23 | `23-scheduling-and-workflows.md` | Scheduling and workflows | Medium | L | 04, 05, 15, 18 | Timed prompts, webhooks, attention queues, state change notices, workflows, phases, steps, hooks and run answers. State change notices reach outside tool clients only, through the tool endpoint by poll, stream or webhook. |
| 24 | `24-usage-accounting.md` | Usage accounting | Medium | M | 05, 06 | Token and cost accounting, custom pricing, quota feeds, quota refills, quota windows and the usage screen. |
| 25 | `25-observability-and-policy.md` | Observability and policy | Low | M | 01, 02, 05, 15, 18 | Logs, traces, metrics, resource use, diagnostics, administrator rules, background gating and sleep hold. |

## Slice 1 scope

Slice 1 needs these parts. Each part stays narrow. All other behavior in the area waits.

- `01-environment-runtime.md`: needs one local server per state home, startup secret, readiness report, port scan and early crash restart. Waits for remote and WSL servers, updates, exposure modes, launcher and deep links.
- `02-wire-protocol.md`: needs a local desktop session, connection pass, local scopes, catalog and thread update channel streams, cursor resume and basic error tags. Waits for access invitations, device approval, proof tokens, OAuth for outside clients and remote routes.
- `03-durable-state.md`: needs event log, projections, repeat-safe command records and queued follow-up actions for projects, threads, runs, activity items and requests. Waits for full text search, cleanup tasks and space reports.
- `04-orchestration-core.md`: needs create thread, send message, one run and one attempt, stop, basic queue or steer and retire the thread on turn end. Waits for fork, subagents, companion threads, automatic retirement rules, queue reorder and complex follow-up actions.
- `05-provider-engine.md`: needs one configured provider, one protocol driver, capability report, one provider worker, one provider conversation, one turn, streamed activity and request answers. Waits for more providers, subagents, tool injection, checkpoints, short text tasks and closing provider workers after idle time.
- `06-provider-onboarding.md`: needs detect one local ACP agent, model list and ready check. Waits for install flows, sign-in methods, registry search, managed homes and usage probes.
- `07-projects-workspaces.md`: needs one local project folder, create project from folder, root workspace path and path checks. It also needs a simple provider ready check in the welcome gate. Waits for worktrees, setup commands, clone, approved host commands, full import, history scan, import selection, welcome completion record and outside history import.
- `08-desktop-shell-and-frame.md`: needs main window, one thread route, top bar with project and thread title and sidebar show and hide. It also needs basic send, new thread and stop shortcuts. Waits for popouts, full menus, OS notices, deep links, launcher, updates, custom interface, native bridge, command palette and keybinding editor.
- `09-sidebar-and-threads.md`: needs one environment, one project, thread list with title, status and latest activity, new thread action, basic rename and delete. Waits for multi environment badges, grouping, search, groups, retired thread section, snooze, archive, undo, tool buttons and notices.
- `10-thread-creation-and-composer.md`: needs local draft, one project, one configured provider and model chooser. It also needs basic permission mode, plain text entry, send, stop, queue while running and first send promotion. Waits for attachments, context chips, mention and slash menus, rich text, parked prompt, multi model send, images, plan mode UI and full banners.
- `11-conversation-timeline.md`: needs thread header with title and a timeline of user and assistant messages and tool activity. It also needs streaming text, auto follow at bottom and one history page load. Waits for rich Markdown extras, citations, overview strip, find, command output panels, rewind, plan cards, context cards and child approvals.
- `12-requests-and-approvals.md`: needs approval card for commands and file edits with approve and decline and a pending wait state. It also needs a request row in the timeline and a stale notice when a run stops. Waits for user input questions, secret asks, sign-in cards, standing approvals, approval before hook commands run, feedback, child requests and expiry cleanup.
- `13-thread-operations-and-status.md`: needs stop and emergency stop and basic queue edit and remove. It also needs thread status values idle, queued, preparing, starting, running, completed, interrupted, failed and cancelled. It also needs the separate pending request mark and in app unread state. Waits for the fork action entry, companion threads, subagents, switch briefing action entries, environment move action entries and pull request and issue links. It also waits for model change mid thread, title refresh, OS notices, sounds and badge counts.
- `14-interface-state-and-sync.md`: needs one local environment connection, catalog and thread update channel subscriptions and snapshot plus update cursor. It also needs reconnect from last cursor and saved local interface state for sidebar and drafts. Waits for multiple routes, offline pause, version checks, shared cache, all other subscriptions and sync between windows.
- `15-settings-and-preferences.md`: needs settings screen with provider onboarding entry, basic preferences and look settings and light, dark and system theme. It also needs send and new thread shortcut overrides and device settings save. Waits for project and shared scopes, all other pages, appearance editor, custom themes, conflict UI, archive, maintenance, sharing, experimental features and legal views.
- `16-work-panel-and-files.md`: needs panel toggle, read-only file preview from a path reference and rendering of a read-only one-file diff. Area 19 computes the change and diff data. Waits for thread and turn diff views, checkpoint comparison views, review comments, file edit, file search, annotations, uploads, documents, extraction and extra formats.
- `19-git-and-checkpoints.md`: needs repository state and computation of change and diff data for one read-only file. It supplies that data for area 16 to render. Waits for branch, commit, push, chained Git commands, hooks, capturing, comparing and restoring checkpoints, worktree sweep and generated text for Git commands.

## Slice 1 start order

Start with `01` and `03`. Add `02`, `14` and `15` after them. Next add `06`, `05` and `19`. Add `07` and `04`. Next add `08`, `12` and `13`. Add `09`, `10` and `11`. Finish the slice with `16`. The order follows dependencies and keeps each early step runnable.

## Slice provider choice

The Owner answered Q1. Slice 1 uses the Agent Client Protocol (ACP) over standard input and output, with one local ACP agent. Links: https://agentclientprotocol.com/ and https://agentclientprotocol.com/registry.

Why this choice:

- ACP has public docs and a public protocol that both lanes may read.
- One driver can serve many agents.
- A small local test agent can prove the slice with no vendor lock.
- The provider onboarding path stays small for the slice.

Other provider families from the baseline wait for the full `06-provider-onboarding.md` spec. [00-overview.md](00-overview.md) names these families and links their public docs.

Status: answered

Owner lane: Owner

Affects: `05-provider-engine.md` and `06-provider-onboarding.md` slice work.

## Slice 2 scope

Slice 2 needs these parts. Each part stays narrow. All other behavior in the area waits.

- `01-environment-runtime.md`: needs the bind host rule for each exposure mode of area 18. Waits for tunnels, remote and WSL servers, updates, launcher and deep links.
- `02-wire-protocol.md`: needs access invitations, proof tokens, remote routes and the scopes they carry. It also needs the calls to list and revoke access sessions. Waits for device approval, OAuth for outside clients, other session methods, HTTP snapshots, conditional caching, compact payloads and deferred history windows.
- `03-durable-state.md`: needs the maker and the reason of a stop in the run record, and the sending thread of a queued message. Waits for the commands that release a queue on hold.
- `04-orchestration-core.md`: needs commands from a tool caller, their repeat safety and their permission and work style limits. Waits for fork, subagents, companion threads, automatic retirement rules, queue reorder, complex follow-up actions, retry, provider recovery, provider switch and automatic continuation after restart.
- `05-provider-engine.md`: needs tool injection into the provider worker session for the tool endpoint. It needs the injection over HTTP. It also needs a local helper process for an agent that takes a tool server over standard input and output only. Waits for user tool servers and the gateway to other tool servers. It also waits for the tool endpoint over the agent protocol connection itself, for an agent that advertises support for it. It also waits for more providers, subagents, checkpoints, short text tasks and closing provider workers after idle time.
- `07-projects-workspaces.md`: needs the welcome gate over several environments and the mark that it is done. It also needs the add step for a project on another environment, with a typed path. Waits for the list of sources and the list of folders with its call.
- `08-desktop-shell-and-frame.md`: needs the home route over several environments and the view for a thread of an unknown environment. Waits for each other part that the Slice 1 scope leaves out.
- `09-sidebar-and-threads.md`: needs the active threads of every connected environment in the list. It also needs an environment mark on a row. Waits for grouping, search, groups, retired thread section, snooze, archive, undo, tool buttons and notices.
- `10-thread-creation-and-composer.md`: needs the draft project picker over the projects of every connected environment, with the same environment mark. It also needs send and the model chooser to follow the environment of the draft. Waits for the environment choice for one project that several environments hold. It also waits for attachments, context chips, mention and slash menus, rich text, parked prompt, multi model send, images, plan mode UI and full banners.
- `11-conversation-timeline.md`: needs the row of a message from an agent thread. It shows the sender in place of the person, folds to one line and leads to the sending thread. Waits for rich Markdown extras, citations, overview strip, find, command output panels, rewind, plan cards, context cards and child approvals.
- `13-thread-operations-and-status.md`: needs the look of a stop by an agent and of a queued message of an agent. It also needs the controls in a session with few scopes. Waits for each other part that the Slice 1 scope leaves out.
- `14-interface-state-and-sync.md`: needs more than one environment connection, route choice and fallback over saved routes and the network addresses a server reports. It also needs the check that a route leads to the saved environment before the app uses it. It also needs a rule for a credential from HTTPS, loopback or the tailnet. No other route may send it over plain HTTP outside the tailnet. Waits for offline pause, version checks, shared cache, sync between windows, client commands and other subscriptions.
- `15-settings-and-preferences.md`: needs the settings page for environments and access. It covers the environment list, network exposure controls, access invitations, the access session list and revoke actions. It also needs the choice of the environment on the pages with settings of a server. Waits for tunnel and SSH settings, partner environment links and relay settings. It also waits for project and shared scopes, remaining pages, appearance editor, custom themes and conflict UI. It waits for typography, archive, maintenance, sharing, experimental features and legal views.
- `16-work-panel-and-files.md`: needs the files that a remote session can read and the check of a link to a network path. It also needs the view of a session with no right to read files. Waits for each other part that the Slice 1 scope leaves out.
- `18-environments-and-access.md`: needs an environment list saved on a client and remote routes over LAN and tailnet addresses. It also needs the network addresses a server reports, the exposure modes of the server, access invitations, access session list and revoke. Waits for device approval, HTTPS through the tailnet proxy, SSH launch, tunnels, hosted relay, partner environment links, partner threads, environment moves, CLI and services.
- `19-git-and-checkpoints.md`: needs the Git reads of a remote session inside the allowed workspace folders. Waits for each other part that the Slice 1 scope leaves out.
- `22-tool-gateway-and-secrets.md`: needs the tool endpoint for agent threads of this environment and its per-session credential. It also needs the access level of each tool and the permission limit on calls from a thread. It also needs the tools that list projects and the providers, models and modes a thread may use. It also needs the thread tools to list, read, create, send to, wait for and stop a thread. Waits for outside tool clients and their sign-in, partner tools, worktree, pull request, issue and timed prompt tools. It waits for delegated child tasks, emergency stop by a tool and a new worktree for a created thread. It waits for the gateway to other tool servers, the secret store, secret asks and owner-only files.

## Slice 2 start order

Start with `01`. Add `02`. Add `14`. Next add `15`. Next add `05` and `18`. Add `04` and `11`. Add `09`. Add `10`. Finish the slice with `22`. The order follows dependencies and keeps each early step runnable.

## Later areas

These areas are out of scope for now. Each has one line only.

| No. | Future spec file | Area | Priority | Size | Depends on | Scope |
|:---|:---|:---|:---|:---|:---|:---|
| 26 | `26-mobile-app.md` | Mobile app | Later | XL | 01 to 25 | Compact client for threads, chat, terminals and notices. |
| 27 | `27-hosted-relay.md` | Hosted relay service | Later | XL | 01 to 25 | Hosted service that routes client traffic and webhooks across hosts. |
| 28 | `28-browser-only-access.md` | Browser-only hosted access | Later | XL | 01 to 25 | Browser client with access invitations and web storage and no desktop shell. |

The later areas depend on every area from 01 to 25.
