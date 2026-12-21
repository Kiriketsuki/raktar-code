---
id: modular-toggles
status: draft
level: L2
repos: [Kiriketsuki/kTemplate]
issue: 18
parent: null
brief: null
related: [docs/specs/todo/hierarchy-skins-spec.md]
updated: 2026-12-01
---

# Feature: Modular toggles and presets

## Overview

**User Story**: As the owner of the personal repos, I want each kTemplate capability to be a module that I turn on or off in one file. Then a repo carries only the CI, hooks and files that it uses, and an older repo catches up with one command.

**Problem**: kTemplate copies every capability into every repo. Each repo then pays for all of it.

- Two publish workflows start a `detect` job on each `v*` tag push, even with no Dockerfile or `package.json` (`.github/workflows/docker-publish.yml:12-43`, `.github/workflows/publish-npm.yml:12-43`).
- The version bot pushes commits to `main`. 5 of the 19 commits on `main` are `[skip ci]` bumps (`git log origin/main`, 2026-12-01).
- The branch handler waits up to 60 seconds for a sub-issue link (`.github/workflows/issue-branch-handler.yml:136-142`).
- The remote has no tag and no `release` branch, so the release flow has never made a release (`git ls-remote origin`, 2026-12-01).
- A repo has no way to say "no harness" or "no STE lint". A user deletes files by hand, and the next template update brings them back.

**Role of this spec**: Three sibling threads build to this contract.

- `Build: ci` builds the workflows.
- `Build: harness` builds the CLI, the schema and the checks.
- `Research: baseline` runs the experiments in [Pending experiments](#pending-experiments).

The owner thread of all three is `Owner: kTemplate`.

A build thread that needs to change a contract here proposes the change to `Owner: kTemplate` first.

**Out of Scope**:

- The edits to `.github/workflows/` and `scripts/`. The build threads make them.
- The sKiss, kifune, KIMemory and T3 code. Those tools read the manifest. Each changes in its own repo.
- Work repos. They stay on their own conventions (brief D16).
- A GitHub App. The workflows keep the workflow token.

---

## Success Condition

> This feature is complete when a scratch repo goes through `init --preset agentic`, then `toggle harness off`, then `toggle harness on`. After each step, `ktemplate check` exits 0, a second `sync` prints `no changes`, and the repo holds no file, job or hook line of a disabled module.

---

## Terms

| Term | Meaning |
|:-----|:--------|
| Module | One capability that a repo turns on or off, for example `release` or `harness.sim` |
| Toggle | The value of one module in the manifest: `true`, `false`, an enum value, or an object |
| Preset | A named set of toggle values. `init` copies it into the manifest |
| Manifest | `ktemplate.json` at the repo root. It holds every toggle value |
| Ledger | `.ktemplate/lock.json`. It records each file that the CLI wrote, its module and its hash |
| Owned file | A file that the CLI renders on each `sync`. A user does not edit it |
| Seeded file | A file that the CLI writes once. After that, the user owns its content |
| Marked block | A region inside a shared file, between `ktemplate:<module>` start and end markers |
| Outside state | State that a module needs outside the tree: labels, repo variables, branches, Pages, secrets, `git config` |
| Dead step | A workflow, job or step that starts and then skips because of a toggle or a missing file |
| Adapter | A tool outside the repo that reads the manifest: CoS, a T3 `Owner:` thread, sKiss, kifune, KIMemory |
| CoS | The top coordinator thread. Each `Owner:` thread sits under it |
| `Owner:` thread | The T3 thread that owns the decisions for one repo |
| sKiss claim | A lease that one agent holds on one work item. A claim on a feature makes a branch |
| kifune | The tool that runs heavy work on a throwaway remote sandbox |
| KIMemory | A private, shared memory store for agents. The `sim` CLI reads and writes it |
| Fitness function | A check with a non-zero exit code that enforces one rule of the repo |
| TIA | Test impact analysis. It picks the tests that a diff can affect |

---

## Decisions

This section keeps four kinds of decision apart. Only the first two hold engineering facts. The third is a reversible design call. The fourth belongs to the owner.

### Settled by evidence

| ID | Decision | Evidence |
|:---|:---------|:---------|
| S1 | Ban the `detect` job pattern. A module that is off renders no workflow and no job | `.github/workflows/docker-publish.yml:12-43` starts a job on every `v*` tag push to learn that the job has nothing to do |
| S2 | Remove the version bot and the `VERSION` file. A `v*` tag on `main` is the only version source | 5 of 19 `main` commits are bot bumps. Parallel worktrees then rebase on each bump |
| S3 | A new repo uses semver. A repo that already has calendar versions keeps them with `release.scheme: calver` (P3). A milestone names a release | brief D7. tutki made the same move in its PR #4. User decision, 2026-12-02 |
| S4 | The canonical level ids are the nine ids of the hierarchy spec | brief D2 and D15, hierarchy spec R1 |
| S5 | The sKiss `hierarchy.json` is an earlier shape of the same data. kTemplate owns the canonical file | The sKiss file says "kTemplate will own this file later" (`Kiriketsuki/skiss` `hierarchy.json`) |
| S6 | A KIMemory event names a repo by its git top-level name only. The data lives in a separate private repo | `Kiriketsuki/agenKic-hub` `tools/sim/README.md`, branch `feature/63-feature-add-the-sim-cli-and-hook-for-a-shared-kimemory-store` |
| S7 | A deny-pattern scan of the tree and the history catches text that must not reach a public repo | Prior art: `Kiriketsuki/agenKic-hub` `tools/check-internal-text.sh` |
| S8 | STE lint in CI fetches kilint from `Kiriketsuki/agenKic-hub` at run time | `.github/workflows/ste-lint.yml:23-28` |

### Pending experiments

`Research: baseline` owns E1 to E3. `Build: harness` owns E4 to E10. The build thread of issue #24 owns E11 to E14. Each result goes into [Implementation Notes](#implementation-notes) with its raw numbers. Until a result lands, the decision it settles stays provisional.

| ID | Question | Method | Pass | Settles |
|:---|:---------|:-------|:-----|:--------|
| E1 | Is a local branch start faster than the handler? | p50 and p95 time from "start" to a pushed branch, 20 runs each, on a scratch repo | Local p95 under 2 s, and handler p95 above 10 s | D3 default `local` |
| E2 | How many runner seconds does each merged PR cost? | `gh run list --json` over the last 90 days on kTemplate, skiss, kifune and tutki | A number per repo, and the share of skipped and `detect` runs | S1, D5 |
| E3 | Does a caller in another repo run a reusable workflow at a tag ref? | A scratch repo calls `reusable-checks.yml@v0.0.1` with `secrets: inherit` | Green run, and the release caller can write a release | D2 |
| E4 | Does a 60-line `AGENTS.md` hold task compliance? | The same 10 tasks with a 60-line map and with a 200-line file | Equal or better pass rate with the 60-line map | `harness.agentsMd` cap |
| E5 | Does TIA miss failures? | Replay 50 merged PRs of one child repo. Compare TIA picks with a full run | Miss rate under 2 % | `testSizes.medium.select` |
| E6 | Do the small tests of a child repo fit 10 s? | Per-test timing from `go test -json` or `vitest --reporter=json` | 95 % of repos fit, or the budget changes | `testSizes.small.budgetSeconds` |
| E7 | Do the fitness checks catch the five fault types? | Red-team fixtures: a change-detector mock test, a weaker verifier, an over-budget small test, a bad `hierarchy.json`, a leaked path | 5 of 5 caught, 0 false positives on a clean control PR | `harness.fitness`, `harness.immutableVerifier` |
| E8 | Does one `pre-push` hook run the same on Windows Git Bash and on Linux? | Run the rendered hook on both | Same exit codes for the same fixtures | Z2 |
| E9 | Is `sync` idempotent? | A property test: random toggle sequences on all three presets, then `sync` twice | The second `sync` writes nothing in every case | Z3 |
| E10 | Does a hook run the CLI with no network? | Run `sync` once online, then the `pre-push` hook with the network off, on Windows and Linux | The hook passes from the npm cache | D4 distribution |
| E11 | How often does a provider-prefixed branch name reach a remote, and does one pattern split good names from bad? | Collect every remote branch name of kTemplate, skiss, kifune, tutki, agenKic-hub and obKidian from `git ls-remote`, PR head refs and repo events. Count `t3/`, `claude/`, `codex/` and `copilot/` names per repo for 90 days. Back-test `isValidRemoteRef` on the list | The pattern flags 100 % of provider-prefixed names and passes 100 % of `<type>/<n>-<slug>` names. With the allowlist, 5 % or fewer of the other names fail | The guard pattern and its allowlist |
| E12 | Does a personal repo accept a `merge_queue` ruleset rule? | Create one ruleset with enforcement `disabled` and a `merge_queue` rule on kTemplate. Record the response, then delete the ruleset | GitHub answers with 201 or names the refusal. After the delete, `rulesets` lists none of ours | Merge-queue eligibility |
| E13 | Does the `pre-push` guard catch a provider-prefixed push? | A scratch repo with a bare remote. Real `git push` of `HEAD:t3/x`, `HEAD:task/1-x`, a tag and a deletion, in warn and enforce mode, also with another hook block first | Warn mode exits 0 with a `hook` warning. Enforce mode exits non-zero for `t3/x` only. The other three pushes exit 0 | The hook layer |
| E14 | Does the CI step warn on a real provider-prefixed PR? | Push `t3/guard-probe`, open a draft PR, read the run log, then close the PR and delete the branch | The run is green and shows one `ci` warning for the branch. The issue-branch PR shows no branch warning | The CI layer |

### Design decisions

| ID | Decision | Reason |
|:---|:---------|:-------|
| D1 | The manifest stores every toggle value, not a preset plus a diff. The `preset` field only records where the values came from | An adapter reads one file with no preset logic. A preset change in kTemplate never changes a repo silently |
| D2 | Shared CI logic lives in kTemplate as `workflow_call` workflows. A repo holds thin rendered callers, pinned to `templateRef` | One fix reaches every repo through a ref bump. The callers stay small enough to diff by eye |
| D3 | `branching` defaults to `local`. The issue branch handler becomes the `legacy-action` value | A branch starts where the agent works: a sKiss claim or a T3 worktree. CI starts nothing |
| D4 | The CLI is one file, `ktemplate.mjs`, with the hierarchy commands as the `hierarchy` group. A repo runs it from kTemplate at `templateRef`, with no copy in the repo. E10 settles the offline hook path | One CLI and no vendored copy to drift |
| D5 | No toggle reaches a workflow `if:`. The CLI decides at render time | This makes S1 testable. `check` can prove that no rendered workflow reads a toggle |
| D6 | The ledger records each written file and its hash. The CLI removes only what the ledger lists | A user file never disappears because its path matches a template path |
| D7 | Disable leaves outside state in place and prints the exact command that removes it. `--prune-remote` runs those commands | Deleted labels, branches and releases cannot come back. The owner or the `Owner:` thread decides (P4) |
| D8 | The canonical `hierarchy.json` uses the `levels` shape of hierarchy spec R1. The sKiss `skins` shape is version 0. `init` converts it | One shape for every reader. The conversion adds the missing `repo` level |
| D9 | `entropySweep`, `sim` and the adapters write no file in the repo. They read the manifest | Zero files means zero leftovers when they turn off |
| D10 | Private deny terms never enter the repo. The hygiene check reads them from outside | A public deny list of private terms is itself a leak |

### Preference decisions

These are product calls. The owner settled each one on 2026-12-01.

| ID | Question | Decision |
|:---|:---------|:---------|
| P1 | Which preset does a new personal repo get? | `standard`. A repo gets `agentic` only by explicit choice |
| P2 | Does `standard` turn on `steLint`, and where? | `off` for a new repo. A public user has no kilint install. A personal repo can set `local` or `ci`. User decision, 2026-12-02: the 15 retrofitted repos keep STE lint on. Their retrofit runs `init --preset standard --set steLint=ci`, so CI keeps the check that `ste-lint.yml` runs today |
| P3 | Which older repos migrate, and by when? | Replaced by a user decision, 2026-12-02. All 15 repos on the old CI migrate now: `init --preset standard` plus the modules that each repo uses. A repo with calendar versions keeps them (`release.scheme: calver`). Semver is the default for new repos only. The procedure is in the CI/CD guide, section "Migrate an older repo". The per-repo map is in `docs/retrofit/`. The calendar version workflows and the old copies of the branch handler get no fixes after 2027-03-01. The kTemplate `legacy-action` handler stays maintained (P7) |
| P4 | What may an `Owner:` thread do without the owner? | Merge a green PR that has an independent review. Push a release tag. Run `--prune-remote`. It never turns `harness.fitness` off in kTemplate |
| P5 | Which tag starts semver for kTemplate itself? | `v0.1.0` |
| P7 | Which `branching` value do the 15 retrofitted repos use? | User decision, 2026-12-02: `legacy-action`. Each retrofit passes `--set branching=legacy-action`. The value renders the maintained kTemplate handler, which starts on the `start` label. It replaces the old copies, which start on a type label alone. `standard` keeps `local` for new repos |
| P8 | How does a retrofit PR in a private repo pass when Actions do not start there? | User decision, 2026-12-02: the retrofit child runs `ktemplate check` and the test commands of the repo on a kifune boat sandbox. It puts the output in the PR body. The owner merges on that evidence plus an independent review |
| P9 | What happens to the outside state of the old flow? | User decision, 2026-12-02: the retrofit keeps the old `release` branches and the usaki `BUMP_TOKEN` secret. Each retrofit PR lists them in its body. Nobody deletes them |
| P6 | Does the owner rewrite the public git history to drop the old leaks? | Yes. The rewrite drops the employer name and the home path that commit `7018bc3` added. The repo has 0 forks and 0 stars. The rewrite runs after the build and research threads finish, and before any PR opens (T12) |

---

### Owner decisions on 2026-12-01

`Owner: kTemplate` took these decisions after the harness build. They change the contract below, and the sections below already apply them.

| ID | Decision | Effect |
|:---|:---------|:-------|
| O1 | `ktemplate branch` makes prefix-free names | The slug drops the type prefix of the issue title, for example `[Task]:`. The level id still leads the name |
| O2 | The owner retires `scripts/issue-branch.sh` | `ktemplate branch` is the only local branch tool |
| O3 | V9 is a warning, unless the user passes `--remote` | A check with no network does not fail on the tag lookup |
| O4 | The `Verifier-Change:` commit trailer works only in the local hook | CI ignores the trailer and still needs `approveLabel` |
| O5 | `ktemplate.json` and the ledger are verifier files | A diff that changes them and a `code` path at once fails the verifier check |
| O6 | Ledger drift replaces a `harness.json` size manifest | F2 covers the job. The repo holds no `harness.json` |
| O7 | The history rewrite is done | `main` is `2dd6192`. The old `main` was `df861fd` |

## Manifest

`ktemplate.json` lives at the repo root. `schemas/ktemplate.schema.json` in kTemplate describes it. The `$schema` URL pins the same ref as `templateRef`.

### Example: the agentic preset

```json
{
  "$schema": "https://raw.githubusercontent.com/Kiriketsuki/kTemplate/v0.1.0/schemas/ktemplate.schema.json",
  "v": 1,
  "preset": "agentic",
  "templateRef": "v0.1.0",
  "modules": {
    "ci": { "enabled": true, "run": ["npm ci", "npm test"], "runsOn": "ubuntu-latest" },
    "release": { "enabled": true, "scheme": "semver" },
    "branching": "local",
    "hierarchy": { "enabled": true, "skin": "legacy" },
    "harness": {
      "enabled": true,
      "agentsMd": { "enabled": true, "maxLines": 60 },
      "fitness": { "enabled": true, "maxFileLines": 800, "requireDenyList": false },
      "immutableVerifier": {
        "enabled": true,
        "code": ["src/**", "scripts/**"],
        "verifier": ["test/fixtures/**", "**/*.golden", "fitness/**"],
        "approveLabel": "verifier-change-ok"
      },
      "testSizes": {
        "enabled": true,
        "small": { "enabled": true, "cmd": "npm run test:small", "budgetSeconds": 10 },
        "medium": { "enabled": true, "cmd": "npm run test:medium", "select": "tia" },
        "large": { "enabled": true, "cmd": "npm run test:large" }
      },
      "sim": true,
      "entropySweep": { "enabled": true, "staleDays": 7 },
      "adapters": { "cos": true, "t3Owner": true, "skiss": true, "kifune": true, "kimemory": true }
    },
    "steLint": "ci",
    "docs": false,
    "publish": { "docker": false, "npm": false }
  },
  "keep": { "files": [], "remote": [] }
}
```

### Top-level fields

| Field | Type | Rule |
|:------|:-----|:-----|
| `$schema` | string | Optional. Editors use it |
| `v` | integer | Required. Always `1` for this spec |
| `preset` | `minimal`, `standard` or `agentic` | Required. Only `init` writes it. `toggle` never changes it. `check` compares the toggles with it and prints `diverged` lines |
| `templateRef` | string | Required. A kTemplate tag. Callers, the schema URL and the CLI use this ref |
| `modules` | object | Required. Every module key is present after `init` |
| `keep` | object | Optional. `keep.files` lists seeded files that the user keeps after their module turns off. `keep.remote` lists outside state that the user keeps, for example `label:epic`, `branch:visual-explainer`, `variable:BRANCH_BASE` or `pages` |

The manifest holds no secret, no machine path, no user name and no email. The repo name is not stored. Adapters read it from git.

### Toggle forms

| Form | Meaning |
|:-----|:--------|
| `false` | Off. The module renders nothing |
| `true` | On, with the default settings of the module |
| An enum string | On, in that mode. `off` means the same as `false` |
| An object | On or off by its `enabled` key, with these settings. Off keeps the settings for later |

**Canonical form**: The CLI writes the manifest with 2-space indent and keys in schema order. Every module with settings uses the object form and carries `enabled`. `publish` and `harness.adapters` are groups of bool toggles, not toggles. A hand-written `true` or `false` for an object module becomes the object form on the next write. `true` takes the default settings of the module. For `harness`, the defaults are the `agentic` values.

**On and off**: `toggle <module> off` writes `"enabled": false` for an object module, `false` for a bool and `off` for an enum. `toggle <module> on` writes `"enabled": true`, `true`, or the enum value of the named preset. When the preset has the enum off, `on` takes the module default: `local` for `steLint` and `branching`. So `off` then `on` gives the same manifest bytes. `harness` off and on flips only `harness.enabled`. The sub-toggles keep their values.

---

## Modules

### Registry

| Module | Values | Repo files | Outside state | Requires |
|:-------|:-------|:-----------|:--------------|:---------|
| `ci` | `false`, object | owned `.github/workflows/ci.yml` | none | none |
| `release` | bool or object with `scheme`: `semver` (default) or `calver` | owned `.github/workflows/release.yml`, seeded `cliff.toml` | tags and releases | none |
| `branching` | `local`, `legacy-action`, `off` | `legacy-action`: owned `.github/workflows/issue-branch-handler.yml`, owned `.github/actions/sanitize-branch-name/action.yml` | `legacy-action`: `start` label, `BRANCH_BASE` variable | none |
| `hierarchy` | object | owned `hierarchy.json`, owned `.github/ISSUE_TEMPLATE/*.yml`, owned `.github/PULL_REQUEST_TEMPLATE.md` | type labels | none |
| `harness` | `false`, object | see [Harness](#harness) | see [Harness](#harness) | none |
| `steLint` | `off`, `local`, `ci` | `local`: block in `.githooks/pre-push`. `ci`: owned `.github/workflows/ste-lint.yml` | `local`: `core.hooksPath` | `ci` needs `ci` |
| `docs` | bool | owned `.github/workflows/visual-explainer.yml` | `visual-explainer` branch, Pages setting | none |
| `publish.docker` | bool | owned `.github/workflows/docker.yml` | ghcr.io images | `release`, a `Dockerfile` |
| `publish.npm` | bool | owned `.github/workflows/npm.yml` | npm versions in GitHub Packages | `release`, a `package.json` |

**Callers**: `.github/ci-templates/<name>.yml` is the one source of every caller. `ktemplate sync` renders each caller from it. A caller pins `Kiriketsuki/kTemplate` at `templateRef`, and kTemplate itself calls its own library by `./` path. `scripts/ci-modules.sh` stays as the path for a repo with no manifest. Both tools write the same bytes, and `test/medium/callers.test.mjs` proves it.

The core set is the same in every repo: `ktemplate.json` and `.ktemplate/lock.json`. The ledger also lists `.githooks/pre-push` under `core` while one or more hook blocks are on. No module owns the core set.

### ci

- `ci.yml` runs on `pull_request` to `main` and on `push` to `main`. A PR body edit starts no job, and the concurrency group holds the event action, so that edit never cancels a real run.
- The CLI renders one job per enabled check. Each job calls a reusable workflow in kTemplate at `templateRef`. Today only `checks` exists. The other jobs wait for their reusable workflows.

| Job | Rendered when | Reusable workflow |
|:----|:--------------|:------------------|
| `checks` | always, while `ci` is on | `reusable-checks.yml`: the PR title check, actionlint, then the `command` input. `ci.run` fills that input. With no `ci.run`, the job runs `scripts/checks.sh all` |
| `fitness` | `harness.fitness` is on | `reusable-fitness.yml`. Not built yet |
| `verifier` | `harness.immutableVerifier` is on | `reusable-verifier.yml`. Not built yet |
| `medium` | `harness.testSizes.medium` is on | `reusable-tests.yml` with `size: medium`. Not built yet |

### release

- The owner or the `Owner:` thread pushes a tag on a commit that `main` holds (P4). `release.yml` runs on that tag push only.
- `release.scheme` sets the tag form. `semver` takes `vX.Y.Z[-pre]`. `calver` takes `vYY.MAJOR.MINOR.PATCH[suffix]`, the form of the old `version-bump.yml`. The rendered `release.yml`, `docker.yml` and `npm.yml` callers carry the tag filters of the scheme and pass `scheme` to their reusable workflows. The seeded `cliff.toml` carries the `tag_pattern` of the scheme.
- The reusable release workflow checks the tag form and that `main` holds the commit. Then it runs git-cliff for the notes and creates the GitHub release. A calver suffix is a full release, not a prerelease, and a calver release never moves a major tag.
- `ktemplate release --dry-run` prints the next version and the tag command. It pushes nothing. It computes the version itself, because git-cliff cannot bump a four-part version. The baseline is the higher of the latest tag of the scheme and the last `VERSION` file in git history. So a retrofitted repo continues its version line after the retrofit removes `VERSION`. `epic`, `saga`, `type!:` and a `BREAKING CHANGE:` footer bump major. `feat` bumps minor. `hotfix` adds a calver suffix (`a`, `b`, ..., `aa`). Any other Conventional type bumps patch. In a new year, calver starts at `YY.0.0.0`. `KTEMPLATE_TODAY` sets the date for tests.
- An npm version must be semver. The npm module maps a calver tag `vYY.MAJOR.MINOR.PATCH[suffix]` to `MAJOR.MINOR.PATCH-20YY[.suffix]`, the mapping of the old calver repos. The docker module tags a calver image `YY.MAJOR.MINOR.PATCH[suffix]`, `YY.MAJOR.MINOR` and `latest`.
- Sometimes an open GitHub Milestone has the tag as its title. With `hierarchy` on, the release then takes the milestone name and closes the milestone (hierarchy spec R11).

### branching

- `local`: the repo holds no branch file. sKiss, T3 and `ktemplate branch <issue>` make the branch. The name is `<level-id>/<n>-<slug>`. The slug drops the type prefix of the issue title (O1). The base follows hierarchy spec R8: a valid `Branch off:` value, then the nearest ancestor issue with a branch, then `main`.
- `legacy-action`: the CLI renders today's handler and its action. A repo that has not migrated keeps working.
- `off`: no branch tool. A person names branches by hand.

### hierarchy

- `hierarchy.json` follows hierarchy spec R1. The manifest key `hierarchy.skin` picks `legacy` or `industry`, and it wins. `sync` renders `hierarchy.json` from that skin in the kTemplate catalog. A hand edit of `hierarchy.json` shows as `modified` drift.
- The CLI renders the issue templates and the PR template from the skin.
- `ktemplate hierarchy labels` writes the type labels. It needs `gh` and runs only on request or with `sync --remote`.

### steLint

- `local`: a marked block in `.githooks/pre-push` runs kilint on the changed Markdown files and on the commit messages of the push.
- `ci`: the `ste-lint.yml` caller, which calls `reusable-ste-lint.yml`.
- When kilint is missing, the hook exits 1 and prints how to get it. It never skips in silence.

### docs and publish

- `docs` renders the `visual-explainer.yml` caller. It stays off in every preset.
- `publish.docker` and `publish.npm` run on the push of a semver tag. A release that `GITHUB_TOKEN` makes starts no other workflow, so a `release: published` trigger never fires. They hold no `detect` job. `check` fails when `publish.docker` is on and the repo has no `Dockerfile`. The same rule holds for npm and `package.json`.

### Harness

`harness` is the master switch. `harness: false` turns off every harness module and every adapter. The sub-toggles keep their values only in the object form with `"enabled": false`.

| Sub-toggle | Values | Repo files | Outside state | Requires |
|:-----------|:-------|:-----------|:--------------|:---------|
| `agentsMd` | `false`, object | seeded `AGENTS.md`, seeded `CLAUDE.md` | none | none |
| `fitness` | `false`, object | block in `.githooks/pre-push`, `fitness` job | none | none |
| `immutableVerifier` | `false`, object | block in `.githooks/pre-push`, `verifier` job | approve label | none |
| `testSizes` | `false`, object of `small`, `medium`, `large` | `small`: block in `.githooks/pre-push`. `medium`: `medium` job | none | `large` needs `adapters.kifune` |
| `sim` | bool | none | KIMemory events tagged with the repo name | `adapters.kimemory` |
| `entropySweep` | `false`, object | none | a weekly schedule on the `Owner:` thread | `adapters.t3Owner` |
| `adapters` | object of bools | none | see [Adapters](#adapters) | none |

**agentsMd**: `AGENTS.md` is a map of at most `maxLines` lines. It holds only the commands and rules that a model cannot guess, plus links to deeper docs. Each enabled module adds one marked block of at most 5 lines. `CLAUDE.md` holds one line, `@AGENTS.md`. The fitness check fails when the map passes the cap or holds a dead link.

**fitness**: Local, deterministic checks with no network. Each check has an id, one rule and an exit code.

| Check | Rule |
|:------|:-----|
| F1 | `ktemplate.json` matches the schema and the rules in [Validation](#validation) |
| F2 | The ledger matches the tree. See [Drift states](#drift-states). F2 replaces a separate size manifest (O6) |
| F3 | `AGENTS.md` fits `agentsMd.maxLines` and every relative link resolves |
| F4 | No tracked text file passes `fitness.maxFileLines` |
| F5 | The hygiene rules in [Public-repo hygiene](#public-repo-hygiene) hold |
| F6 | `hierarchy.json` passes hierarchy spec R3, when `hierarchy` is on |
| F7 | `actionlint` passes on `.github/workflows/`, when `actionlint` is on the path |

**immutableVerifier**: A verifier is a file that decides whether code is correct: a fixture, a golden file, a fitness rule. A diff that changes a `code` path and a `verifier` path at once fails the check. The pre-push block fails the push, unless a commit of the push carries a `Verifier-Change:` trailer (O4). `ktemplate.json` and `.ktemplate/lock.json` always count as verifier files (O5). In CI, the `verifier` job passes only when a person adds `approveLabel` to the PR. The job checks the label event and refuses a label that a bot or the PR author added.

**testSizes**: Each size is a budget, not a folder.

| Size | Bound | Where it runs |
|:-----|:------|:--------------|
| `small` | No network, no disk outside a temp folder, under `budgetSeconds` for the whole set | The `pre-push` block. Over budget fails the push |
| `medium` | Localhost only | The `medium` job in CI. With `select: "tia"`, the CLI writes the changed paths to the file in `KTEMPLATE_CHANGED_FILE`. The `cmd` picks the tests |
| `large` | Full system | `ktemplate test large` starts a kifune sandbox. It never runs on a GitHub runner |

**sim**: The agent cites the KIMemory problems that match its task before an edit, records a prediction, and lets a different agent record the outcome. The `sim` CLI lives in `Kiriketsuki/agenKic-hub`. The repo holds no `sim` file and no KIMemory data. With `agentsMd` on, the map gets a block that names the three steps.

**entropySweep**: `ktemplate sweep` prints a checklist with facts from the repo. The `Owner:` thread runs it each week from its own schedule. The checklist:

- [ ] Merged branches that still exist on the remote
- [ ] Worktrees whose branch has merged
- [ ] Open PRs with no activity for `staleDays` days
- [ ] `ktemplate check` drift
- [ ] Live sKiss claims older than one lease, when `adapters.skiss` is on
- [ ] Epics whose children sit in two or more milestones, when `hierarchy` is on
- [ ] Specs in `docs/specs/todo/` whose tasks are all done

### Adapters

An adapter reads `ktemplate.json` from the default branch. It writes nothing into the repo. An adapter that is off, or a repo with `harness` off, means the tool leaves the repo alone. Then sKiss makes no branch, so a person or `ktemplate branch` does. The `Owner:` thread runs no sweep, and it merges only on an explicit go from the owner. `minimal` works this way.

| Adapter | Reads | Does |
|:--------|:------|:-----|
| `cos` | `preset`, `harness.adapters` | Routes work for the repo to its `Owner:` thread |
| `t3Owner` | every module | Applies the limits of P4 to merges, release tags and `--prune-remote`. Runs the entropy sweep |
| `skiss` | `branching`, `hierarchy` | Makes the branch on a feature claim, with the canonical level id |
| `kifune` | `harness.testSizes.large` | Runs the large tests and other heavy jobs on a sandbox |
| `kimemory` | `harness.sim` | Tags each event with the repo name. Refuses events for a repo with `sim` off |

---

## Presets

| Module | `minimal` | `standard` | `agentic` |
|:-------|:----------|:-----------|:----------|
| `ci` | on | on | on |
| `release` | `true` | `true` | `true` |
| `branching` | `local` | `local` | `local` |
| `hierarchy` | off | on, `legacy` skin | on, `legacy` skin |
| `harness` | `false` | `false` | every sub-toggle and adapter on |
| `steLint` | `off` | `off` (P2) | `ci` |
| `docs` | `false` | `false` | `false` |
| `publish.docker`, `publish.npm` | `false` | `false` | `false` |

A preset is a starting point. `init --disable` and `--enable` change it before the first write. `toggle` changes it later.

---

## Validation

`ktemplate check` and every writing command run these rules first. A broken `error` rule stops the command with exit code 2 and one line per rule. A `warn` rule prints one line and does not stop.

| ID | Severity | Rule |
|:---|:---------|:-----|
| V1 | error | The manifest matches the schema |
| V2 | error | `steLint: "ci"` needs `ci` on |
| V3 | error | `publish.docker` and `publish.npm` need `release` on |
| V4 | error | `harness.sim` needs `harness.adapters.kimemory` |
| V5 | error | `harness.testSizes.large` needs `harness.adapters.kifune` |
| V6 | error | `harness.entropySweep` needs `harness.adapters.t3Owner` |
| V7 | warn | `harness.testSizes.medium` and the `fitness` and `verifier` jobs need `ci` on. With `ci` off, they run only in the hook or by hand |
| V8 | warn | With `harness` off, a sub-toggle that is on has no effect |
| V9 | warn | `templateRef` is a tag that exists in kTemplate. With `--remote`, V9 is an error (O3) |

---

## Zero-residue rules

Each rule is a check in `ktemplate check`. A failure exits 1 and names the path.

| ID | Rule | Check |
|:---|:-----|:------|
| Z1 | No dead steps | No rendered workflow holds a `detect` job, a `hashFiles` gate or an `if:` that reads a toggle. Each rendered job maps to a module that is on. |
| Z2 | No broken hooks | `.githooks/pre-push` exists only when one or more hook blocks are on. Each block calls only files of enabled modules or a named outside tool. `core.hooksPath` is `.githooks` when the hook exists. When the hook goes away, `sync` unsets `core.hooksPath`. It does so only while the value still points at `.githooks`. |
| Z3 | No leftover files | Each file in the ledger belongs to a module that is on, or sits in `keep.files`. Each marked block belongs to a module that is on. |
| Z4 | Outside state is visible | A disabled module can leave outside state behind. `sync` prints each piece, with the command that removes it. `check --remote` lists the same items and exits 1 while any remain outside `keep.remote`. |

### File classes

| Class | Written by | On disable |
|:------|:-----------|:-----------|
| Owned | Each `sync` | Removed. If the hash differs from the ledger, `sync` refuses without `--force` |
| Seeded | The first `sync` only | Removed when the seed hash still matches. Otherwise `sync` refuses until the user passes `--force` or adds the path to `keep.files` |
| Marked block | Each `sync` | The block is cut out. The file goes away when it was a ledger file and holds nothing else |

**Seeded files with blocks**: The first `sync` writes `AGENTS.md` as a seeded file. Other modules then add marked blocks to it. The seed hash covers the file with every marked block cut out. A block change therefore never counts as a user edit. `toggle harness.sim off` cuts the `sim` block, and a later `toggle harness off` still finds the seed hash.

**Markers**: Markdown uses `<!-- ktemplate:<module> start -->` and `<!-- ktemplate:<module> end -->`. Shell and YAML use `# ktemplate:<module> start` and `# ktemplate:<module> end`.

### Ledger

```json
{
  "v": 1,
  "templateRef": "v0.1.0",
  "modules": ["branching=legacy-action", "hierarchy", "release"],
  "files": {
    ".github/workflows/ci.yml": { "module": "ci", "class": "owned", "sha256": "..." },
    ".githooks/pre-push": { "module": "core", "class": "owned", "blocks": ["steLint", "harness.testSizes.small"] },
    "AGENTS.md": { "module": "harness.agentsMd", "class": "seeded", "seedSha256": "...", "blocks": ["harness.sim"] }
  }
}
```

The ledger `modules` list is not the list of enabled modules. It names each enabled module that can leave outside state behind: a tag, a label, a repo variable, a branch, a package or a schedule. The `OUTSIDE` table in `scripts/lib/modules.mjs` defines that set. `sync` compares the list with the manifest. For each module that left the list, it prints one `remote` line with the command that removes the outside state (D7, Z4). The modules `ci` and `steLint` write only files, so they never appear in `modules`. Their files appear in `files`, each under its own `module` value. A reader that needs the enabled modules reads `ktemplate.json`, not the ledger.

### Drift states

| State | Meaning | `check` exit |
|:------|:--------|:-------------|
| `missing` | The ledger lists an owned file that the tree lacks | 1 |
| `modified` | An owned file differs from its ledger hash | 1 |
| `orphan` | A ledger file or block belongs to a module that is off | 1 |
| `stale` | The ledger `templateRef` differs from the manifest | 1 |
| `conflict` | `sync` wants a path that exists and that the ledger does not list | 1 |
| `diverged` | A toggle differs from the named preset | 0, info line |

---

## CLI contract

**Run**: The CLI needs Node 20 or later and the Node standard library only. Commands with `--remote` also need `gh`.

| Where | How it gets the CLI |
|:------|:--------------------|
| A person or an agent | `npx --yes github:Kiriketsuki/kTemplate#<templateRef> <command>`. kTemplate ships a `package.json` with `"bin": { "ktemplate": "scripts/ktemplate.mjs" }` and no dependencies |
| A hook block | `npx --offline github:Kiriketsuki/kTemplate#<templateRef> <command>`. `sync` fills the npm cache first. With an empty cache, the hook exits 1 and prints the `sync` command. E10 confirms this |
| A reusable workflow | Each takes a `template-ref` input. The job checks out kTemplate at that ref and runs `node scripts/ktemplate.mjs <command>` |
| kTemplate itself | `node scripts/ktemplate.mjs <command>` |

| Command | Effect |
|:--------|:-------|
| `init --preset <name> [--enable <module>]... [--disable <module>]... [--set <path>=<value>]... [--template-ref <tag>] [--force] [--dry-run]` | Writes `ktemplate.json` from the preset with the changes, then runs `sync`. `--set` takes any value that `toggle` takes, for example `steLint=ci`, `release.scheme=calver` or `ci.run=["npm ci","npm test"]`. A repo with a v0 `hierarchy.json` gets the D8 conversion. An existing manifest stops `init` with exit 2 |
| `toggle <module> on\|off\|<value> [--force] [--dry-run]` | Sets one module as [Toggle forms](#toggle-forms) says, then runs `sync`. It never changes `preset` |
| `sync [--dry-run] [--force] [--remote] [--prune-remote]` | Makes the tree match the manifest. A second run prints `no changes` |
| `check [--remote] [--json]` | Writes nothing. Runs V1 to V9, F1 to F7 where on, and Z1 to Z4 |
| `branch <issue> [--worktree <path>]` | Makes the branch for an issue under `branching: local` |
| `release --dry-run` | Prints the baseline, the bump, the next version and the tag command for `release.scheme` |
| `test small\|medium\|large` | Runs one size with its budget and its runner |
| `sweep` | Prints the entropy checklist |
| `hierarchy check\|labels\|templates` | The hierarchy spec commands R3, R5 and R6 |
| `explain <module>` | Prints the files, outside state and rules of one module |

`<module>` is a dotted path from the manifest: `harness`, `harness.sim`, `publish.npm`, `hierarchy.skin`.

**Exit codes**: 0 clean or done, 1 drift or a failed check, 2 an invalid manifest or bad arguments, 3 a hygiene hit. A hygiene hit wins over drift, so an agent sees the leak first.

**Idempotence**: `sync` sorts its plan, writes each file whole, and compares hashes before a write. It never appends. `toggle x off` then `toggle x on` returns the tree to the same bytes, except seeded files that the user edited and kept.

**Output**: One line per action: `write`, `remove`, `cut-block`, `keep`, `remote`. `--json` prints the same plan as an array.

---

## Public-repo hygiene

kTemplate and every repo it makes can be public. The rules below hold for kTemplate always, and for any repo with `harness.fitness` on.

| ID | Rule | Pattern class |
|:---|:-----|:--------------|
| H1 | No home or machine path | A drive letter with `Users`, `/home/<name>/`, `/Users/<name>/` |
| H2 | No KIMemory record | The KIMemory id form `<host>.<E\|F\|P\|A>-<16 Crockford chars>`, and JSONL lines with an `op` of `fact.`, `problem.` or `attempt.` |
| H3 | No private term | Terms from outside the repo. See below |
| H4 | No secret | Common token prefixes and private key headers |
| H5 | No personal email | Any email except a `noreply` address or an address on a reserved test domain (RFC 2606 and RFC 6761) |

**Private terms**: The CLI reads them from `$KTEMPLATE_DENY_FILE` on a machine and from the `KTEMPLATE_DENY` Actions secret in CI. The repo holds the code of H3, never its terms. Employer names and internal project names belong in that list. A hit prints the rule id and `path:line`, never the term.

**No list**: With `fitness.requireDenyList: true`, a missing list fails H3 with exit 3. kTemplate sets it to `true`, so its own check fails closed. A PR from a fork gets no secrets, so its `fitness` job fails H3. The owner then runs `ktemplate check` on a machine with the list before the merge. Other repos default to `false`, and a missing list prints a warning.

**Scan scope**: `check` scans the tracked files. The `fitness` job also scans the PR commits, their messages and the PR text. `check --history` scans every commit on `HEAD`, like the prior art in S7.

**Exemptions**: `.ktemplate/hygiene-allow.txt` lists a path and a rule id per line, with a reason. kTemplate allows only its own test fixtures there.

**State of kTemplate on 2026-12-01**: The tree held the employer name in `docs/brief.md` and `docs/specs/todo/hierarchy-skins-spec.md`, and a home path in the spec. T12 rewrote the history on 2026-12-01 to drop them (P6, O7). `main` is now `2dd6192`.

---

## Reconciliation with the hierarchy spec

| Item | Fate here |
|:-----|:----------|
| R1 to R4, R12 | Kept. The files stay where the hierarchy spec puts them |
| R3, R5, R6 | Kept, as `ktemplate hierarchy check`, `labels` and `templates`. `scripts/hierarchy.mjs` is not built |
| R6 `--check` | Also part of Z3, through the ledger |
| R7, R8 | Under `branching: legacy-action`, the handler keeps them. Under `local`, `ktemplate branch` and sKiss apply the same rules |
| R9 | Kept for `legacy-action` |
| R10 | `legacy-action` keeps the milestone copy. Under `local`, the entropy sweep reports split epics |
| R11 | Moves to the `release` module |
| R13 | Moves to task T9 here |
| R14 | Becomes `ktemplate init` with the D8 conversion |
| R15 | Kept |
| Open Question 1 | Closed by S2 and S3 once the owner approves this spec |
| T8 | Replaced by T3 here |

**Shape (D8)**: The sKiss file maps each skin to eight names and leaves out `repo`. The canonical file uses the `levels` object of hierarchy spec R1 and holds one active skin. The conversion takes the names of the chosen skin, adds `repo` as `Repository`, and adds `store`, `label`, `branch` and `parents` from the canonical defaults. The skin catalog stays in kTemplate under `skins/`.

---

## Fate of today's kTemplate files

| Path | Module | Fate |
|:-----|:-------|:-----|
| `VERSION`, `scripts/version-package.mjs` | none | Removed (S2) |
| `version-bump.yml`, `manual-version-bump.yml`, `version-validation.yml` | none | Removed (S2) |
| `release.yml` | `release` | Replaced by the tag caller |
| `issue-branch-handler.yml`, `sanitize-branch-name` | `branching` | Rendered under `legacy-action` only. Off in kTemplate |
| `scripts/issue-branch.sh` | none | Removed. `ktemplate branch` replaces it (O2) |
| `docker-publish.yml`, `publish-npm.yml` | `publish` | Replaced by the `docker.yml` and `npm.yml` callers, with no `detect` job |
| `ste-lint.yml` | `steLint` | Rendered as a caller when `steLint` is `ci` |
| `deploy-docs.yml` | `docs` | Replaced by the `visual-explainer.yml` caller |
| `.github/ISSUE_TEMPLATE/`, `PULL_REQUEST_TEMPLATE.md` | `hierarchy` | Rendered from the skin |
| `cliff.toml` | `release` | Seeded |
| `.github/CI-CD-Guide.md` | none | Rewritten for modules (T9) |

The remote has no `release` branch today, so no branch cleanup remains. kTemplate runs its own manifest with the `agentic` preset and `docs` on.

---

## Acceptance Scenarios

```gherkin
Feature: Modular toggles and presets
  As the owner of the personal repos
  I want each capability to be a module that I turn on or off
  So that a repo carries only what it uses

  Background:
    Given an empty scratch repo
    And the CLI runs from kTemplate at the tag in "templateRef"

  Rule: A preset writes only its own modules

    Scenario Outline: Each preset passes its own check
      When the user runs "ktemplate init --preset <preset>"
      Then "ktemplate check" exits 0
      And the repo holds no file of a module that "<preset>" turns off
      And a second "ktemplate sync" prints "no changes"

      Examples:
        | preset   |
        | minimal  |
        | standard |
        | agentic  |

  Rule: Harness turns off as one unit

    Scenario: The harness master switch removes every harness file
      Given the repo was made with "ktemplate init --preset agentic"
      When the user runs "ktemplate toggle harness off"
      Then the repo has no "AGENTS.md" and no "CLAUDE.md"
      And "ci.yml" has no "fitness", "verifier" or "medium" job
      And ".githooks/pre-push" holds no harness block
      And "ktemplate check" exits 0

    Scenario: An edited seeded file stops the toggle
      Given "AGENTS.md" differs from its seed
      When the user runs "ktemplate toggle harness.agentsMd off"
      Then the command exits 1
      And the output names "AGENTS.md" and the "--force" and "keep.files" choices

    Scenario: Off and on again gives the same bytes
      Given the repo was made with "ktemplate init --preset agentic"
      When the user runs "ktemplate toggle harness off"
      And the user runs "ktemplate toggle harness on"
      Then "git status --porcelain" prints nothing

  Rule: No dead CI and no broken hooks

    Scenario: A repo with no publish module has no publish job
      Given the repo was made with "ktemplate init --preset minimal"
      Then no file under ".github/workflows/" names "detect" or "hashFiles"

    Scenario: The last hook block takes the hook with it
      Given "steLint" is "local" and no other hook block is on
      When the user runs "ktemplate toggle steLint off"
      Then ".githooks/pre-push" does not exist
      And "git config core.hooksPath" prints nothing

  Rule: Outside state needs an explicit prune

    Scenario: Disabling docs leaves the Pages branch and says so
      Given "docs" is on and the remote has a "visual-explainer" branch
      When the user runs "ktemplate toggle docs off"
      Then the output prints the command that deletes "visual-explainer"
      And the remote still has the "visual-explainer" branch

  Rule: Invalid manifests stop early

    Scenario: STE lint in CI with CI off
      Given "ci" is false
      When the user runs "ktemplate toggle steLint ci"
      Then the command exits 2
      And the output names rule "V2"

  Rule: Hygiene blocks leaks

    Scenario Outline: A leak fails the check
      Given a tracked file holds <leak>
      When the user runs "ktemplate check"
      Then the command exits 3
      And the output names rule "<rule>"

      Examples:
        | leak                              | rule |
        | a Windows home path               | H1   |
        | a KIMemory problem id             | H2   |
        | a term from the private deny file | H3   |
```

---

## Task Breakdown

| ID | Task | Thread | Dependencies | Status | Reqs | Boundary | Check |
|:---|:-----|:-------|:-------------|:-------|:-----|:---------|:------|
| T1 | Add `schemas/ktemplate.schema.json`, the three presets and V1 to V9 | Build: harness | None | pending | D1, Validation | `schemas/`, `scripts/`, `test/` | `node --test test/small/*.test.mjs test/medium/*.test.mjs` exits 0 on a fixture per V rule |
| T2 | Add `ktemplate.mjs` with `init`, `toggle`, `sync`, `check` and the ledger | Build: harness | T1 | pending | D4, D6, Z3 | `scripts/`, `test/` | E9 passes |
| T3 | Add the reusable workflows and the tag release | Build: ci | None | pending | D2, S1, S2, S3 | `.github/workflows/`, `cliff.toml` | E3 passes, and `actionlint` exits 0 |
| T4 | Add the caller renderer for `ci.yml` and the publish and docs callers | Build: harness | T2, T3 | pending | D5, Z1 | `scripts/`, `test/` | No rendered workflow matches `detect`, `hashFiles` or a toggle in `if:` |
| T5 | Add the hook renderer and `core.hooksPath` handling | Build: harness | T2 | pending | Z2 | `scripts/`, `test/` | E8 passes |
| T6 | Add F1 to F7, the hygiene rules and the verifier check | Build: harness | T2 | pending | Fitness, H1 to H5 | `scripts/`, `test/fixtures/` | E7 passes |
| T7 | Add `branch`, `release --dry-run`, `test`, `sweep` and `explain` | Build: harness | T2 | pending | D3, testSizes, entropySweep | `scripts/`, `test/` | E1 local p95 under 2 s |
| T8 | Fold the hierarchy commands in and add the D8 conversion | Build: harness | T2 | pending | D8, hierarchy spec R1 to R6, R14 | `scripts/`, `test/` | The sKiss v0 file converts and passes `hierarchy check` |
| T9 | Rewrite the CI-CD guide and the README for modules | Build: ci | T3, T4 | pending | Migration | `.github/CI-CD-Guide.md`, `README.md` | kilint reports no errors |
| T10 | Run E1, E2 and the baseline table | Research: baseline | None | pending | Pending experiments | none | The raw numbers sit in Implementation Notes |
| T11 | Move kTemplate onto its own manifest and remove the calendar version files | Build: ci | T2, T3, P5 | pending | Migration | repo root, `.github/` | `ktemplate check` exits 0 on kTemplate |
| T12 | Rewrite the public history to drop the leaks of commit `7018bc3`, then force-push `main` | Owner: kTemplate | The build and research threads finish. No PR is open | done 2026-12-01, `main` at `2dd6192` | P6, H1, H3 | git history | `ktemplate check --history` reports no hit, and a fresh clone holds neither leak |

---

## Exit Criteria

- [ ] Every acceptance scenario passes in a scratch repo, with the log kept.
- [ ] E1 to E9 have results in Implementation Notes, and the owner confirms or changes each provisional decision.
- [ ] `ktemplate check --history` on kTemplate reports no H1, H2, H4 or H5 hit after the T12 rewrite. H3 passes with the owner's deny file.
- [ ] A repo with no `ktemplate.json` keeps working with today's handler until it runs `init`.
- [ ] `kilint` from `Kiriketsuki/agenKic-hub` reports no errors on `docs/` and `.github/CI-CD-Guide.md`.

---

## Open Questions

| # | Question | Blocks | Resolved |
|:--|:---------|:-------|:---------|
| 1 | P1: default preset for a new personal repo | `init` default | [x] `standard` |
| 2 | P2: `steLint` value in `standard` | T1 | [x] `off` for new repos. The 15 retrofitted repos keep `ci` (2026-12-02) |
| 3 | P3: legacy cutoff | T9 | [x] Replaced 2026-12-02: retrofit all 15 now. Calendar repos keep calver. No legacy fixes after 2027-03-01 |
| 4 | P4: `Owner:` merge and tag limits | `t3Owner` adapter | [x] Merge, tag and prune. Never turn off fitness in kTemplate |
| 5 | P5: first semver tag of kTemplate | T11 | [x] `v0.1.0` |
| 6 | P6: history rewrite for the old leaks | Exit criteria | [x] Rewrite in T12 |
| 7 | This spec has no issue. The repo files an issue before the build threads open PRs | PR links | [x] Issue #18, branch `task/18-task-add-the-modular-toggles-and-presets-spec` |
| 8 | The launch message gives the local branch helper to `Build: ci`. T7 here gives `ktemplate branch` to `Build: harness`, because the CLI is one file under `scripts/`. `Owner: kTemplate` picks one | T7 | [x] `Build: harness` owns `ktemplate branch` in `scripts/ktemplate.mjs`. The owner later retired `scripts/issue-branch.sh` (O2) |
| 9 | The hook mode of the branch guard lives in the env var `KTEMPLATE_BRANCH_GUARD` today. A manifest key, for example `hierarchy.branchGuard`, would change the schema and the canonical form | Enforce mode per repo | [ ] Later. The owner chose the env var for issue #24 |

---

## Implementation Notes

Workers append what they learned here, one dated line per note, with the task ID or the experiment ID.

- 2026-12-01, T12: `Owner: kTemplate` rewrote the history. `main` moved from `df861fd` to `2dd6192`, and commit `7018bc3` no longer sits on `main`.
- 2026-12-01, E7: 7 of 7 bad PRs caught, 0 false positives on the clean control. Five bad fixtures are a weakened golden file, an STE failure, a bad `hierarchy.json`, an over-budget Small test and a leaked home path. Two more try to turn the verifier off, by hand and with `toggle`. Each runs through `check`, `test small` and a real `git push`. The change-detector mock fixture is not built.
- 2026-12-01, E8: the rendered hook gives the same exit codes on Windows Git Bash and on Linux for every E7 fixture. The Linux run used WSL Arch with Node 24.14.
- 2026-12-01, E9: 3 presets with 40 random toggles each. The second `sync` printed `no changes` every time, and `check` exited 0 after each accepted toggle.
- 2026-12-01, E10: only the fail-closed path is proven. With an empty npm cache and no network, the hook exits 1 and prints the `sync` command. The cache path waits for a `package.json` with `bin` and the first tag.
- 2026-12-01, E4, E5, E6: not measured. E4 needs 10 tasks on agent sessions. E5 needs 50 merged PRs of a child repo. E6 needs per-test timing from child repos.
- 2026-12-01, T6: `check` takes 0.4 s to 0.9 s on an agentic scratch repo. Local kilint and the CI script gave the same verdict and error count on 3 fixtures.
- 2026-12-01, T7: `ktemplate branch` read issues 16 and 12 in 1.5 s to 2.1 s with `--dry-run`. With `--title` and `--type`, it takes under 0.4 s with no network call.
- 2026-12-01, E11 labelling rule: a flag on a bot or deploy branch is a false positive. A provider prefix must fail. A human name with no issue number must fail too. A flag on either of these counts as a true positive. The order matters here. The first back-test flagged 14 of 18 other names and missed the threshold. Then the owner added `bugfix` and set this rule. The threshold stayed as preregistered.
- 2026-12-01, E11: 0 provider-prefixed names reached a remote in 90 days, across 230 names in 6 repos. The sources are `ls-remote` heads, PR head refs, repo events and workflow-run branches. GitHub keeps at most 300 repo events. So the event source reaches back 23 days for kTemplate, 12 for skiss and 0.3 for kifune. It reaches back 24 days for tutki and agenKic-hub, and 26 for obKidian. The other three sources have no such limit. The local kTemplate clone holds 3 `t3/` branches from the old launch flow. None of them reached the remote. So the guard prevents. It fixes no past leak.
- 2026-12-01, E11 back-test: the types now include the branch types of the owner's git hook, so `bugfix` is new. 221 of 221 conforming names pass, and `main` passes. Of the 8 other names, 4 pass on the allowlist: `dependabot/`, 2 `release/` version branches and `gh-pages`. 4 fail: 2 `chore/`, 1 `ci/` and 1 `feat/` name with no issue number. Under the labelling rule these are true positives, so 0 of 8 other names fail wrongly, and E11 passes. Read literally as "other names that fail", the rate is 4 of 8, and E11 fails the 5 % threshold. Across all 230 names, the guard flags 4 (1.7 %). All 11 labelled provider names fail, also with `t3/` and `claude/` in the allowlist. `renovate/` left the allowlist, because no repo uses it.
- 2026-12-01, E11 branch state at 14:20 UTC, from `collect.py --branches`:

| Metric | kTemplate | skiss | kifune | tutki | agenKic-hub | obKidian |
|:-------|:----------|:------|:-------|:------|:------------|:---------|
| Names, all sources | 13 | 129 | 21 | 14 | 55 | 3 |
| Provider names | 0 | 0 | 0 | 0 | 0 | 0 |
| Live branches other than `main` | 3 | 30 | 18 | 0 | 22 | 2 |
| Branch age p50, days | 0.0 | 12.1 | 0.1 | 23.1 | 0.2 | 281.5 |
| Branch age p95, days | 0.0 | 23.0 | 0.3 | 23.1 | 29.5 | 281.5 |
| Branches older than 7 days | 0 | 22 | 0 | 1 | 2 | 2 |

- 2026-12-01, E11 fixture: three source repos are private, so `test/fixtures/refs/historical.txt` masks each slug letter to `a`. A parity run gave the same verdict for all 235 raw and masked names.
- 2026-12-01, E12: three POST calls, and none made a ruleset. The full payload got HTTP 422 with `Invalid rule 'merge_queue': `, and the reason after the colon is empty. A payload with `merge_method: BOGUS` and a payload with no `grouping_strategy` both got HTTP 422 with `Invalid property /rules/0: data matches no possible input`. So the full payload passed the schema step, and GitHub refused the rule itself. This contrast is consistent with a repo that cannot use a merge queue. GitHub did not name the reason, so the preregistered pass holds only in part. The rulesets list was empty before and after.
- 2026-12-01, E13: in a scratch repo with a bare remote, a real `git push origin HEAD:t3/x` exits 0 in warn mode and prints a `branch-guard[hook]` warning. In enforce mode it exits 1. `HEAD:task/1-x` exits 0 in both modes. In `test/medium/hook.test.mjs`, a tag push and a deletion pass. An earlier hook block that reads all of stdin does not hide the refs from the guard. The same test fails when the hook head does not save stdin.
- 2026-12-01, E14: the draft PR #25 from `t3/guard-probe` ran green with one `branch-guard[ci]` warning annotation. The run is https://github.com/Kiriketsuki/kTemplate/actions/runs/46668437141. The PR is closed, and the branch is gone. The PR of issue #24 comes from its issue branch.
- 2026-12-01, merge queue trigger: turn on a queue when two or more agent PRs a day pass CI on an old `main`. Each such PR then breaks `main` after the merge. The repo also needs an owner that GitHub allows to use a queue (E12).

---

## References

- Hierarchy spec: `docs/specs/todo/hierarchy-skins-spec.md`
- Hierarchy brief: `docs/brief.md`
- sKiss terms: `Kiriketsuki/skiss` `docs/glossary.md`
- KIMemory and `sim`: `Kiriketsuki/agenKic-hub` `tools/sim/README.md`
- Hygiene prior art: `Kiriketsuki/agenKic-hub` `tools/check-internal-text.sh`
- Harness engineering: OpenAI, "Harness engineering", openai.com/index/harness-engineering
- Fitness functions: Thoughtworks Technology Radar, "Architectural fitness function"
- Context file size: Gloaguen et al., "Evaluating AGENTS.md", arXiv 2602.11988
- Reusable workflows: GitHub Docs, "Reuse workflows"
- Trunk-based development: trunkbaseddevelopment.com
