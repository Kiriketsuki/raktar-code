# CI/CD Guide for kTemplate

## Overview

kTemplate uses trunk-based development. Every PR merges into `main` with a squash merge. A person releases with a version tag on `main`. A new repo uses a semver tag `vX.Y.Z`. A repo that already had calendar versions keeps them with a calver tag `vYY.MAJOR.MINOR.PATCH` (see [Version scheme](#version-scheme)). In this repo, the workspace version in `Cargo.toml` matches the release tag, and the release PR sets it.

CI comes in modules. Each module is one thin caller in `.github/workflows/`. The caller calls a reusable workflow (`workflow_call`) in kTemplate. A module that is off has no file, so it starts no run and spends no runner minutes.

> **Status:** `.github/ci-templates/` is the one source of every caller. The `ktemplate` CLI renders the callers from `ktemplate.json`. `scripts/ci-modules.sh` stays for a repo with no manifest, and it writes the same bytes. `ktemplate branch` makes branches, and `scripts/issue-branch.sh` is gone. Where this guide and the [modular toggles spec](../docs/specs/todo/modular-toggles-spec.md) differ, the spec wins.

## Modules

| Module | Caller trigger | Reusable workflow | Default |
|---|---|---|---|
| `ci` | PR to `main`, push to `main` | `reusable-checks.yml` | on |
| `release` | Push of a tag `vX.Y.Z` or `vX.Y.Z-pre`, or a calver tag `vYY.MAJOR.MINOR.PATCH[suffix]` | `reusable-release.yml` | on |
| `ste-lint` | PR opened, edited or updated | `reusable-ste-lint.yml` | off |
| `docker` | Push of a release tag | `reusable-docker.yml` | off |
| `npm` | Push of a release tag | `reusable-npm.yml` | off |
| `visual-explainer` | Push to `main` that changes `docs/visual-explainer/**`, or a manual run | `reusable-visual-explainer.yml` | off |
| `issue-branch-handler` | The `start` label on an issue (legacy) | none, a full workflow | off |

kTemplate itself runs `ci`, `release` and `ste-lint`.

### What each module does

- `ci` runs one job. It checks the PR title against the Conventional Commits types. It checks the PR branch name, in warn mode by default. It runs `actionlint` on `.github/workflows/`. Then it runs the repo check command. The default command is `bash scripts/checks.sh all` when that file exists.
- `release` checks the tag form of the scheme and that `main` holds the tag commit. It writes the notes with `git-cliff` from `cliff.toml` and makes the GitHub Release. A semver tag with a `-pre` part makes a prerelease. A calver hotfix suffix makes a full release.
- `ste-lint` lints the PR title, the PR body, each commit message and each changed Markdown file with kilint. The caller pins kilint to a full commit SHA of `Kiriketsuki/agenKic-hub` (see [Move the kilint pin](#move-the-kilint-pin)). Each error prints as its own `::error` annotation with the file or the PR part, the rule id and the text. The last log line counts the errors.
- `docker` builds the image and pushes the tags `X.Y.Z`, `X.Y` and `latest` to `ghcr.io`. A prerelease gets only its own tag. A calver image gets `YY.MAJOR.MINOR.PATCH[suffix]`, `YY.MAJOR.MINOR` and `latest`.
- `npm` sets the package version from the tag at publish time and publishes to GitHub Packages. A prerelease goes to the `next` dist-tag. npm takes semver only, so a calver tag `vYY.MAJOR.MINOR.PATCH[suffix]` publishes as `MAJOR.MINOR.PATCH-20YY[.suffix]` on the `latest` dist-tag.
- `visual-explainer` builds the gallery index and mirrors `docs/` to the `visual-explainer` branch for GitHub Pages.
- `issue-branch-handler` is the old server-side branch handler. See [Legacy issue branch handler](#legacy-issue-branch-handler).

## Turn modules on and off

`scripts/ci-modules.sh` writes and removes the callers. The files in `.github/workflows/` are the only state.

```bash
scripts/ci-modules.sh list                 # show each module, on or off
scripts/ci-modules.sh enable docker npm    # add the callers
scripts/ci-modules.sh disable ste-lint     # remove the caller
scripts/ci-modules.sh check                # fail if a caller drifts from its template
```

The caller templates live in `.github/ci-templates/`. After you edit a template, run `enable` again. The script rewrites the caller.

### Set up a repo made from the template

A new repo copies all of kTemplate, which includes the reusable library. Run `init` once. It removes every caller and the library copy, then installs the modules you name.

```bash
scripts/ci-modules.sh init ci release --ref v1
```

Each caller then calls `Kiriketsuki/kTemplate/.github/workflows/reusable-*.yml@v1`. Without `--ref`, the callers pin `main`. Pin a release tag when kTemplate has one, so a kTemplate change cannot break your CI.

Each caller grants its own token permissions, because a reusable workflow cannot raise them. Each caller also holds the trigger filters, because `workflow_call` has none.

### Move the kilint pin

The `ste-lint` caller passes `kilint-ref` with a full commit SHA. A kilint change on `main` of agenKic-hub then cannot turn every repo red at once. The SHA sits in two places: the `with:` block of `.github/ci-templates/ste-lint.yml` and the `default` of `kilint-ref` in `.github/workflows/reusable-ste-lint.yml`. A test fails when the two differ or when one is not a 40-character SHA.

To move the pin:

1. Look up the new commit: `git ls-remote https://github.com/Kiriketsuki/agenKic-hub refs/heads/main`.
2. Check that `skills/writing/kilint/ci/pr_lint.py` at that commit still has `Finding`, `text_findings`, `changed_docs`, `findings_of`, `run_kilint` and `summary`. The reusable step imports these names.
3. Replace the SHA in both places. Copy the new caller to `.github/workflows/ste-lint.yml` with `scripts/ci-modules.sh enable ste-lint`.
4. Run `bash scripts/checks.sh all`, open a PR and let `ste-lint` run on it.
5. After the release, each repo takes the new pin when its `templateRef` moves to the new tag and `ktemplate sync` runs.

### Version the library

kTemplate releases the library with the same tag flow. Set the repo variable `MOVE_MAJOR_TAG` to `true` on kTemplate. Then each release moves the major tag, for example `v1`, to the new release. Callers that pin `@v1` get each compatible release. A breaking change to a reusable workflow input needs a new major version.

## Branches

```
main              <- protected, the only long-lived branch
visual-explainer  <- GitHub Pages, written by CI only
feature/{n}-...   <- one feature, one PR
bug/{n}-...       <- one bug fix, from main
hotfix/{n}-...    <- one urgent fix, from main
task/{n}-...      <- a parallel task inside a feature, only for a worktree
epic/{n}-...      <- an optional integration branch
```

The `release` branch is gone. Every branch starts from `main` unless you name another base.

### Branch name guard

A pushed branch name must match `<type>/<issue>-<slug>`. The type is a hierarchy level id, a commit type or a branch type of the owner's git hook, for example `bugfix`. A `t3/`, `claude/`, `codex/` or `copilot/` prefix is never valid. These names also pass: `main`, `gh-pages`, `visual-explainer`, `dependabot/*` and `release/*`.

Two layers check the name. Both warn by default and do not block.

| Layer | Where | Tag | Switch to enforce |
|:------|:------|:----|:------------------|
| CI | the "Check the branch name" step of `reusable-checks.yml`, on PRs | `branch-guard[ci]` | the `branch-guard: enforce` input |
| Hook | the `branchref` block of `.githooks/pre-push`, with `hierarchy` and `harness` on | `branch-guard[hook]` | `KTEMPLATE_BRANCH_GUARD=enforce` in the push env |

The tag in each warning shows which layer caught the name. The hook passes a tag push and a branch deletion.

## Make an issue branch

`ktemplate branch` makes the branch on your machine. The name is `<level-id>/<issue>-<slug>`, cut to 100 bytes. The slug drops the type prefix of the issue title, for example `[Task]:`. Apart from that prefix, the rule equals the sKiss `BranchName` function, so sKiss claims, T3 worktrees and the CLI agree on each name.

```bash
node scripts/ktemplate.mjs branch 42                                  # read the title and type with gh
node scripts/ktemplate.mjs branch 42 --type feature --title "Add X"  # no network call
node scripts/ktemplate.mjs branch 42 --worktree ../wt-42 --push       # a worktree, then push
node scripts/ktemplate.mjs branch 42 --print                          # print the name only
```

A repo made from kTemplate runs the same command as `npx github:Kiriketsuki/kTemplate#<tag> branch 42`.

| Option | Effect |
|---|---|
| `--title`, `--type` | Skip the `gh` call. The type is `epic`, `feature`, `task`, `bug` or `hotfix` |
| `--base REF` | The start point. Default: hierarchy spec R8, else `main` |
| `--worktree DIR` | Make a git worktree instead of a switch |
| `--fetch` | Fetch the base branch first |
| `--push` | Push the branch and set the upstream |
| `--dry-run` | Print the git commands and make nothing |

Without `--title` and `--type`, the command reads the issue with `gh`. It maps the labels to a level id through `hierarchy.json`, so a skin label such as `story` maps to `feature`. The new branch tracks no upstream until you push it. A second run switches to the branch that exists.

## Release

1. Merge the PRs for the release into `main`.
2. Check out `main` and pull.
3. Run `scripts/release-tag.sh v1.4.0 --push`.
4. Wait for the `Release` run. It makes the GitHub Release.

`scripts/release-tag.sh --auto --push` asks `git-cliff` for the next version from the Conventional Commits. The script needs `git-cliff` on PATH for `--auto`. It runs `git-cliff --offline`, so it makes no GitHub API call.

The script refuses a tag in these cases:

- The tag is not strict semver, such as `v1.2` or the old `v26.0.1.4`.
- The work tree has changes, or HEAD is not on `main`.
- HEAD differs from `origin/main`.
- The tag exists, or it is not greater than the latest semver tag.

The first semver tag of kTemplate is `v0.1.0`. A person or an `Owner:` thread pushes the tag. A tag that the workflow token pushes starts no other workflow. The `docker` and `npm` modules need that tag push.

### Milestones

When an open milestone title starts with the tag, for example `v0.3.0 Codex parity`, the release takes that title. The `release` run then closes the milestone. A prerelease leaves the milestone open.

### Version scheme

`release.scheme` in `ktemplate.json` sets the tag form. The rendered callers, the reusable workflows and the seeded `cliff.toml` follow it.

| Scheme | Tag | For |
|:-------|:----|:----|
| `semver` (default) | `vX.Y.Z[-pre]` | Every new repo |
| `calver` | `vYY.MAJOR.MINOR.PATCH[suffix]`, for example `v26.0.15.13` or `v26.0.15.13a` | A repo that already had calendar versions from the old `version-bump.yml` |

A calver repo keeps its version line. A new repo never gets calver. Both schemes drop the old version workflows:

- `version-bump.yml`, `version-validation.yml` and `manual-version-bump.yml`
- the `release` branch flow
- `scripts/version-package.mjs` and the `VERSION` file

`ktemplate release --dry-run` prints the next version for the scheme and the tag command. It pushes nothing.

```bash
npx --yes github:Kiriketsuki/kTemplate#<tag> release --dry-run
```

The command computes the version from the Conventional Commits since the baseline:

| Commit | semver | calver |
|:-------|:-------|:-------|
| `epic:`, `saga:`, `type!:` or a `BREAKING CHANGE:` footer | major (minor before 1.0.0) | `YY.MAJOR+1.0.0` |
| `feat:` | minor | `YY.MAJOR.MINOR+1.0` |
| `hotfix:` | patch | a suffix: `a`, `b`, ..., `z`, `aa` |
| any other type | patch | `YY.MAJOR.MINOR.PATCH+1` |

The highest bump of the range wins. In a new year, calver starts again at `YY.0.0.0`, as the old workflow did.

The baseline is the higher of two values: the latest tag of the scheme, and the last `VERSION` file that git holds. Most old repos have no tag, so the `VERSION` file in history carries the real version. The retrofit deletes `VERSION`, and git keeps the old value. When the `VERSION` value has no tag and no commit follows it, the next tag is that value.

`scripts/release-tag.sh` takes semver tags only. In a calver repo, push the tag that `release --dry-run` prints.

A calver repo needs `templateRef` `v0.1.0` or later, because older kTemplate refs have no `scheme` input.

Run the kTemplate tests with `bash scripts/checks.sh all`. For the node tests alone, run `node --test test/small/*.test.mjs test/medium/*.test.mjs`. Do not pass the bare `test/` folder, because Node 24 reads it as a module path.

## Migrate an older repo

On 2026-12-02 the user decided to retrofit all 15 repos on the old CI now. The per-repo map is in [docs/retrofit/](../docs/retrofit/README.md). It gives each repo its exact flags and files. This section gives the general steps.

### Before you start

1. Make sure that kTemplate has a release tag that holds the retrofit tooling. The examples below write `<tag>`.
2. Read the row of the repo in `docs/retrofit/`.
3. Check the open PRs of the repo. A merged retrofit changes the checks that run on them.
4. File the retrofit issue in the repo. The repo still runs its old branch handler, so wait for its branch, as the global branch rule says.

### Steps

1. Move the tests that CI runs today into the new layout. Pick one form for each test job:
   - A job that needs only the runner image goes into `ci.run`. The `checks` job runs the list in one runner and joins the items with `&&`.
   - Some jobs stay a repo workflow. These need a `services:` block, a matrix, `sudo apt-get`, a `uses:` setup step or `continue-on-error`. kTemplate now owns `ci.yml`, so rename the old file to `ci-<stack>.yml`, for example `ci-go.yml`. Keep the job ids, so the check names stay the same.
2. Delete the legacy files that the repo row lists. The full set is `VERSION`, `version-bump.yml`, `manual-version-bump.yml`, `version-validation.yml`, `release.yml`, `ste-lint.yml`, `docker-publish.yml`, `publish-npm.yml`, `deploy-docs.yml`, `scripts/version-package.mjs` and `cliff.toml`. Also delete the old `issue-branch-handler.yml` and `.github/actions/sanitize-branch-name/`. `init` writes the kTemplate copies of both, and a new `cliff.toml` with the `tag_pattern` of the scheme.
3. Commit the deletions. `release --dry-run` reads the old `VERSION` value from git history, so the version line survives.
4. Run `init` with `--dry-run` first. `--template-ref` is optional. Without it, `init` uses the tag `v<version>` of the package that runs. So `npx ...#<tag>` pins the manifest to `<tag>`. Pass `--template-ref` only to pin another tag. A calver repo passes `--set release.scheme=calver`. Every retrofit passes `--set steLint=ci` (spec P2) and `--set branching=legacy-action` (spec P7).

   ```bash
   npx --yes github:Kiriketsuki/kTemplate#<tag> init --preset standard --template-ref <tag> \
     --set steLint=ci --set branching=legacy-action --set release.scheme=calver \
     --set 'ci.run=["npm ci","npm test"]' --dry-run
   ```

5. Read the plan. Each line is `write`, `keep` or `refuse`. A `refuse` line names a path that still exists. Delete or rename that path. Run the dry run again. Do not pass `--force`, because it overwrites every refused owned file.
6. Run the same command without `--dry-run`. Then make the `start` label, which the kTemplate handler needs: `gh label create start --color fbca04 --description "Starts the issue branch handler"`.
7. Run the local checks:

   ```bash
   npx --yes github:Kiriketsuki/kTemplate#<tag> check --remote
   npx --yes github:Kiriketsuki/kTemplate#<tag> release --dry-run
   actionlint
   ```

   Plain `check` stays offline, so it prints `V9 templateRef not verified`. `check --remote` asks GitHub for the tag and clears that warning. Each `npx` call costs about 7 seconds, because `npx` fetches the package each time. Run each command once. Do not loop them.

   `release --dry-run` must name the old `VERSION` value as the baseline. Run `actionlint` with `shellcheck` on PATH, as the `checks` job does. Without it, `actionlint` skips the `run:` blocks and misses the findings that fail CI.
8. Change the required checks before the PR merges. A ruleset that requires a removed job, for example `validate-version`, blocks every PR. Require `checks / checks` instead. If the repo required its old STE check, require `ste-lint / ste-lint` too.
9. Open the PR. Its title must pass the new title check. The new `checks` and `ste-lint` jobs run on the PR itself. List the old outside state in the PR body: each old `release` branch, and the usaki `BUMP_TOKEN` secret. The retrofit keeps them, and nobody deletes them (spec P9).
   - Sometimes GitHub does not start Actions jobs in a private repo, because of billing. Then run `ktemplate check` and the test commands of the repo on a kifune boat sandbox. Put the output in the PR body. The owner merges on that evidence plus an independent review (spec P8).
   - Write the attribution line of the PR body without an emoji. `ste-lint` rejects an emoji, so a robot emoji in the line fails the check.
10. After the merge, run `release --dry-run` on `main`. The owner pushes the tag that it prints. Check that the `Release` run is green.

### What init does with each old workflow

| Path | Without `--force` | With `--force` |
|:-----|:------------------|:---------------|
| `.github/workflows/ci.yml` | refuses: the path exists and the ledger does not list it | overwrites it with the kTemplate caller |
| `.github/workflows/release.yml` | refuses | overwrites it |
| `cliff.toml` | refuses when it differs from the seed | keeps the repo file and adopts it |
| `.github/workflows/ste-lint.yml` | refuses with `steLint=ci`, ignores it with `steLint=off` | overwrites it |
| `.github/workflows/issue-branch-handler.yml` and the sanitize action | refuses with `branching: legacy-action`, ignores them with `local` | overwrites them |
| `hierarchy.json` in the v0 sKiss shape | converts it (D8) | converts it |
| Every other workflow | ignores it | ignores it |

`init` never deletes a file that it does not own. So the legacy files stay until step 2 deletes them.

With `--preset standard`, `steLint=ci` and the harness off, `init` installs no `.githooks/pre-push` hook. This is by design. The hook exists only while a harness block or `steLint=local` is on (spec Z2). The `branchref` guard joins the hook only when the harness is on. A repo in this form gets its branch name check and its STE lint in CI only.

### Branching

The 15 retrofitted repos use `branching: legacy-action` (spec P7). This value renders the maintained kTemplate handler from `.github/ci-templates/issue-branch-handler.yml`. It is not one of the old copies in the 15 repos. The kTemplate handler starts when an issue gets the `start` label. The old copies started on a type label alone, so the label flow changes. See [Legacy issue branch handler](#legacy-issue-branch-handler).

A new repo keeps the `standard` value `local`. There `ktemplate branch <issue> --push` makes the issue branch on the machine, and no server handler runs.

The old calendar version workflows and the old copies of the branch handler get no fixes after 2027-03-01. The kTemplate handler stays maintained.

## PR titles

The `ci` module checks each PR title. The form is `<type>[(scope)]: <description>`. The types come from the `commitTypes` list in `hierarchy.json`. Without that file, the types are `feat`, `fix`, `refactor`, `docs`, `test`, `chore`, `perf`, `ci`, `hotfix`, `release`, `epic` and `saga`. The list has no `task` type.

An edit to the PR title starts the check again. An edit to the PR body only starts no runner.

## Legacy issue branch handler

The `issue-branch-handler` module makes the branch and a draft PR on the server when someone adds the `start` label. It is off by default, because `ktemplate branch` makes the branch in under 2 seconds and spends no runner minutes. Turn it on with `scripts/ci-modules.sh enable issue-branch-handler`.

The handler reads the parent issue link once and does not wait for it. Link the parent issue before you add `start`. The handler then picks the base in this order:

1. A `Branch off: <branch>` line in the issue body, when that branch exists on `origin`.
2. The `BRANCH_BASE` repo variable. When it is `main`, every branch starts from `main`.
3. The parent issue branch, for `feature` and `task`.
4. `main`.

The handler accepts the `Branch off` value in two forms. The inline form is `Branch off: <branch>` on its own line. The Issue Forms form is the `### Branch off` heading with the value on the next line. The handler reads `main`, `master`, `none`, `n/a`, `-` and `_No response_` as no override.

Set the base variable with this command:

```bash
gh variable set BRANCH_BASE --body main
```

## Labels

| Label | Color | Purpose |
|---|---|---|
| `epic` | `#3e4b9e` | A large work unit |
| `feature` | `#a2eeef` | A feature, the PR unit |
| `task` | `#0075ca` | A task inside a feature |
| `bug` | `#d73a4a` | A bug fix |
| `hotfix` | `#b60205` | An urgent fix |
| `start` | `#fbca04` | Starts the legacy handler for an issue |

The legacy handler also adds a PR label: `epic`, `addition`, `implementation`, `fix` or `hotfix`.

## Branch protection for main

- Require a PR before a merge, with one approval.
- Dismiss stale reviews.
- Require the status check `checks / checks`.
- Require linear history.
- Block force pushes and deletions.

The payloads in `scripts/rulesets/` hold the planned rulesets for kTemplate. The `main` ruleset requires `checks / checks` with no up-to-date rule, and it blocks deletion and force-push. The `v*` tag ruleset blocks deletion and update. The admin role can bypass both. The owner applies them by hand, as `scripts/rulesets/README.md` shows.

The `ci` callers also run on `merge_group`. There the job skips the PR title and branch steps and runs the check command only. GitHub refused a `merge_queue` ruleset rule for this personal repo (spec experiment E12), so this trigger waits for a repo that can use a queue.

## GitHub Pages

The `visual-explainer` module publishes `docs/visual-explainer/` to the `visual-explainer` branch.

1. The build step walks the subdirectories of `docs/visual-explainer/` and writes `docs/index.html`. The page groups the HTML files by subdirectory.
2. The deploy step mirrors `docs/` to the root of the `visual-explainer` branch and pushes it.

The gallery lists only `.html` files in subdirectories. Use these directories:

- `docs/visual-explainer/diagrams/`
- `docs/visual-explainer/slides/`
- `docs/visual-explainer/reviews/`
- `docs/visual-explainer/recaps/`
- `docs/visual-explainer/plans/`

To turn on GitHub Pages:

1. Open **Settings > Pages**.
2. Set **Source** to **Deploy from a branch**.
3. Set **Branch** to `visual-explainer` and the folder to `/`.
4. Push a change to `docs/visual-explainer/**` on `main`, or start the workflow by hand. The first run makes the branch.

## Checks for this repo

`bash scripts/checks.sh all` runs the tests in `test/ci/` and the node tests of the `ktemplate` CLI in `test/small/` and `test/medium/`. The `ci` module runs the same command. `test/small/branch.test.mjs` holds the branch name parity cases.

| Test | What it checks |
|---|---|
| `ci_modules_test.sh` | Each module mix adds only its callers, and `actionlint` passes on each mix |
| `flows_test.sh` | A feature PR, a bug PR and a tag release on scratch repos, and the helper time |
| `lint_test.sh` | `actionlint` on the workflows and templates, and `shellcheck` on the scripts |

The tests need `bash`, `git`, `node`, `jq`, `actionlint` and `shellcheck`. The `git-cliff` checks run only when `git-cliff` is on PATH. The runner image has no `git-cliff`, so CI skips them.

A repo made from the template has no library after `init`. There, `test/ci/run.sh` skips the library tests.
