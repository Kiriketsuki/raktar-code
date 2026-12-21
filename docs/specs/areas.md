# Spec areas

This file lists the planned behaviour specs for Raktar Code. Each area becomes one spec file with the name shown here. The file name follows the scheme in [README.md](README.md). All names follow [00-overview.md](00-overview.md).

This order lets Slice 1 start early. Slice 1 is one agent session with one provider, visible in the desktop app. Areas 01 to 16 have a marked Slice 1 part. Areas 17 to 25 come after the slice. Later areas at the end are out of scope for now.

## Reading the table

- Priority is `Slice 1`, `High`, `Medium`, `Low` or `Later`.
- Size is `S`, `M`, `L` or `XL`.
- The `Depends on` column lists area numbers.
- A Slice 1 area says what the slice needs and what waits in the next section.

## Area list

| No. | Future spec file | Area | Priority | Size | Depends on | Scope |
|:---|:---|:---|:---|:---|:---|:---|
| 01 | `01-environment-runtime.md` | Environment runtime | Slice 1 | L | None | Server start, state home lock, environment identity, migrations gate, descriptor, local server launch, readiness, restart and startup recovery. |
| 02 | `02-wire-protocol.md` | Wire protocol | Slice 1 | L | 01, 03 | HTTP and socket RPC, handshake, session, scopes, snapshot and update streams, cursors, replay, errors and limits. |
| 03 | `03-durable-state.md` | Durable state | Slice 1 | L | None | Event log, projections, command receipts, outbox, migrations, search index, cleanup and space report. |
| 04 | `04-orchestration-core.md` | Orchestration core | Slice 1 | L | 03, 05, 07 | Thread, run, attempt and turn state, commands, queue, steer, stop, settlement, recovery and lineage. |
| 05 | `05-provider-runtime.md` | Provider runtime | Slice 1 | L | 03, 06, 15 | Provider instances, capabilities, sessions, conversations, turns, requests, limits and idle release. |
| 06 | `06-provider-setup.md` | Provider setup | Slice 1 | L | 01, 05, 15 | Provider detection, install, sign-in, model catalog, health, registry agents and usage probes. |
| 07 | `07-projects-workspaces.md` | Projects and workspaces | Slice 1 | L | 03, 19 | Projects, tracked folders, repository identity, workspace roots, worktrees, setup scripts, clone and import. |
| 08 | `08-desktop-shell-and-frame.md` | Desktop shell and frame | Slice 1 | XL | 01, 09, 10, 14, 15 | Desktop boot, windows, menus, OS integration, deep links, updates, routes, top bar, command palette, shortcuts and native bridge. |
| 09 | `09-sidebar-and-threads.md` | Sidebar and threads | Slice 1 | L | 02, 04, 13, 14 | Environment, project and thread list, row status, actions, search, groups, shelves, drafts, undo and notices. |
| 10 | `10-thread-creation-and-composer.md` | Thread creation and composer | Slice 1 | L | 04, 05, 06, 09, 14, 15 | Draft lifecycle, provider and model picker, permission and interaction modes, composer input, send, queue, steer and banners. |
| 11 | `11-conversation-timeline.md` | Conversation timeline | Slice 1 | L | 04, 05, 12, 14 | Thread header and details, activity items, tool rows, Markdown, streaming, follow, history pages, find and minimap. |
| 12 | `12-requests-and-approvals.md` | Requests and approvals | Slice 1 | M | 04, 05, 14 | Approval, input, secret and sign-in cards, answers, stale state, always allow and child requests. |
| 13 | `13-thread-operations-and-status.md` | Thread operations and status | Slice 1 | M | 04, 05, 08, 14 | Stop, queue edits, fork, side chats, subagents, handoff, links, title refresh, status, unread state and notices. |
| 14 | `14-client-state-and-sync.md` | Client state and sync | Slice 1 | L | 02, 08, 09, 11, 15 | Local client state, connection supervisor, subscriptions, reconnect, cache and version checks, client commands. |
| 15 | `15-settings-and-preferences.md` | Settings and preferences | Slice 1 | L | 01, 02, 06, 14 | Settings screen, scopes, inheritance, pages, themes, typography, keybindings, archive, about and labs. |
| 16 | `16-workspace-panel-and-files.md` | Workspace panel and files | Slice 1 | XL | 07, 14, 19 | Side panel tabs, diff view, file access, file tree, preview, editor, attachments, assets and document extraction. |
| 17 | `17-terminals-and-previews.md` | Terminals and previews | High | XL | 07, 15 | Host terminals, terminal drawer, preview sessions, local server discovery and browser preview host. |
| 18 | `18-environments-and-access.md` | Environments and access | High | XL | 01, 02, 14, 15 | Environment list, remote routes, exposure, pairing, sessions, scopes, device approval, peer links, CLI and services. |
| 19 | `19-git-and-checkpoints.md` | Git and checkpoints | High | L | 03, 04, 07 | Git status, branch, commit, push, stacked actions, hooks, checkpoint capture, compare, restore and worktree cleanup. |
| 20 | `20-pull-requests-and-issues.md` | Pull requests and issues | High | L | 04, 07, 19, 24 | Source host links, pull request and issue lists, detail, reviews, checks, guides, linked threads and host writes. |
| 21 | `21-conversation-context.md` | Conversation context | Medium | M | 04, 05, 07, 19, 24 | Compaction, handoff, fork, provider switch, merge back, context transfer and conversation rollback. |
| 22 | `22-agent-tools-and-secrets.md` | Agent tools and secrets | Medium | L | 02, 04, 05, 12, 18 | Tool endpoint, outside tool clients, peer tools, agent tool config, secret store, secret requests and owner-only files. |
| 23 | `23-scheduling-and-workflows.md` | Scheduling and workflows | Medium | L | 04, 05, 15, 18 | Scheduled tasks, webhooks, attention queues, widgets, workflows, phases, steps, hooks and run answers. |
| 24 | `24-usage-and-generation.md` | Usage and generation | Medium | M | 05, 06, 20 | Token and cost accounting, price overrides, usage limits, reset credits, text helpers and usage screen. |
| 25 | `25-observability-and-policy.md` | Observability and policy | Low | M | 01, 02, 05, 15, 18 | Logs, traces, metrics, resource use, diagnostics, managed policy, background gating and keep awake. |

## Slice 1 scope

Slice 1 needs these parts. Each part stays narrow. All other behavior in the area waits.

- `01-environment-runtime.md`: needs one local server per state home, bootstrap token, readiness report, port scan and early crash restart. Waits for remote and WSL servers, updates, exposure modes, launcher and deep links.
- `02-wire-protocol.md`: needs a local desktop session, socket ticket, local scopes, catalog and thread streams, cursor resume and basic error tags. Waits for pairing links, device approval, proof tokens, OAuth for outside clients and remote routes.
- `03-durable-state.md`: needs event log, projections, command receipts and outbox for projects, threads, runs, activity items and requests. Waits for full text search, cleanup tasks and space reports.
- `04-orchestration-core.md`: needs create thread, send message, one run and one attempt, stop, basic queue or steer and settle on turn end. Waits for fork, subagents, side chats, auto settle rules, queue reorder and complex effects.
- `05-provider-runtime.md`: needs one provider instance, one adapter, capability report, one provider session, one provider conversation, one turn, streamed activity and request answers. Waits for more providers, subagents, tool injection, checkpoints and idle release.
- `06-provider-setup.md`: needs detect one local ACP agent, model list and ready check. Waits for install flows, sign-in methods, registry search, managed homes and usage probes.
- `07-projects-workspaces.md`: needs one local project folder, create project from folder, root workspace path and path checks. Waits for worktrees, setup scripts, clone, layout approvals, import and welcome scan.
- `08-desktop-shell-and-frame.md`: needs main window, one thread route, top bar with project and thread title, sidebar toggle and basic send, new thread and stop shortcuts. Waits for popouts, full menus, OS notices, deep links, launcher, updates, custom frontend, native bridge, command palette and keybinding editor.
- `09-sidebar-and-threads.md`: needs one environment, one project, thread list with title, status and latest activity, new thread action, basic rename and delete. Waits for multi environment badges, grouping, search, groups, shelves, snooze, archive, undo, utilities and notices.
- `10-thread-creation-and-composer.md`: needs local draft, one project, one provider instance and model picker. It also needs basic permission mode, plain text entry, send, stop, queue while running and first send promotion. Waits for attachments, context chips, mention and slash menus, rich text, stash, multi model send, images, plan mode UI and full banners.
- `11-conversation-timeline.md`: needs thread header with title and status and a timeline of user and assistant messages and tool activity. It also needs streaming text, auto follow at bottom and one history page load. Waits for rich Markdown extras, citations, minimap, find, command output panels, rewind, plan, handoff and secret cards and child approvals.
- `12-requests-and-approvals.md`: needs approval card for commands and file edits with approve and decline and a pending wait state. It also needs a request row in the timeline and a stale notice when a run stops. Waits for user input questions, secret requests, sign-in cards, always allow, push hook approval, feedback, child requests and expiry cleanup.
- `13-thread-operations-and-status.md`: needs stop and force stop, basic queue edit and remove, status values running, waiting, completed, failed and stopped and in app unread state. Waits for fork, side chats, subagents, handoff, pull request and issue links, model change mid thread, title refresh, OS notices, sounds and badge counts.
- `14-client-state-and-sync.md`: needs one local environment connection, catalog and thread subscriptions and snapshot plus update cursor. It also needs reconnect from last cursor and saved local state for sidebar and drafts. Waits for multiple routes, offline pause, version checks, shared cache, all other subscriptions and multi tab sync.
- `15-settings-and-preferences.md`: needs settings screen with provider setup entry, general and appearance basics and light, dark and system theme. It also needs send and new thread shortcut overrides and client settings save. Waits for project and shared scopes, all other pages, theme editor, custom themes, conflict UI, archive, maintenance, sharing, labs and about updates.
- `16-workspace-panel-and-files.md`: needs panel toggle, read-only file preview from a path reference and read-only single file diff. Waits for full thread, turn and checkpoint diffs, review comments, file edit, file search, annotations, uploads, documents, extraction and extra formats.

## Slice 1 start order

Start with `01`, `03` and `02`. Then add `15`, `06`, `05`, `04`, `07` and `14`. Finish the slice with `08`, `09`, `10`, `11`, `12`, `13` and `16`. The order follows dependencies and keeps each early step runnable.

## Slice provider choice

Q1 for the Owner. Which provider does Slice 1 use?

Recommended default: the Agent Client Protocol (ACP) over standard input and output, with one local ACP agent. ACP is an open public protocol with public docs and a public agent registry. Links: https://agentclientprotocol.com/ and https://agentclientprotocol.com/registry.

Why this choice:

- ACP has public docs and a public protocol that both lanes may read.
- One adapter can serve many agents.
- A small local test agent can prove the slice with no vendor lock.
- The provider setup path stays small for the slice.

Other provider families from the baseline wait for the full `06-provider-setup.md` spec. [00-overview.md](00-overview.md) names these families and links their public docs.

Current default until the Owner decides: use ACP. Owner: Owner. Blocks: `05-provider-runtime.md` and `06-provider-setup.md` slice work.

## Later areas

These areas are out of scope for now. Each has one line only.

| No. | Future spec file | Area | Priority | Size | Depends on | Scope |
|:---|:---|:---|:---|:---|:---|:---|
| 26 | `26-mobile-app.md` | Mobile app | Later | XL | All | Compact client for threads, chat, terminals and notices. |
| 27 | `27-hosted-relay.md` | Hosted relay service | Later | XL | All | Hosted service that routes client traffic and webhooks across hosts. |
| 28 | `28-browser-only-access.md` | Browser-only hosted access | Later | XL | All | Browser client with pairing and web storage and no desktop shell. |
