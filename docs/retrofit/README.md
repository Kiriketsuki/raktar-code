# Retrofit map: 15 repos on the old kTemplate CI

Issue #27. Live state read on 2026-12-02. The general steps are in the [CI/CD guide](../../.github/CI-CD-Guide.md#migrate-an-older-repo), section "Migrate an older repo". This page gives each public repo its flags, its files and its risks. A child thread follows its row and the guide. It does not run `init` from the preset alone.

Seven of the 15 repos are private. This public page gives only counts and generic facts for them. The full map of every repo lives in the owner's private notes. A child thread that retrofits a private repo gets its row from the owner.

## Decisions that apply to every repo

- Each retrofit runs `init --preset standard`, plus the modules that the repo uses today.
- Each retrofit passes `--set steLint=ci`. The user decided on 2026-12-02 that the 15 repos keep STE lint in CI (spec P2).
- A calver repo passes `--set release.scheme=calver`. A semver repo keeps semver.
- `--template-ref <tag>` names a kTemplate tag that holds this tooling. kTemplate has no tag today (see [Open questions](#open-questions)).
- Each retrofit passes `--set branching=legacy-action` (spec P7). It renders the maintained kTemplate handler, which starts on the `start` label.
- PR titles may use `epic` and `saga` (owner decision, 2026-12-02). `task:` titles stay invalid, so a repo renames such PRs.
- When Actions do not start in a private repo, the child runs `ktemplate check --remote` and the test commands on a kifune boat sandbox. The output goes in the PR body (spec P8).
- The retrofit keeps the old `release` branches and the usaki `BUMP_TOKEN` secret. Each PR body lists them (spec P9).

The base command, with `<tag>` filled in:

```bash
npx --yes github:Kiriketsuki/kTemplate#<tag> init --preset standard --template-ref <tag> \
  --set steLint=ci --set branching=legacy-action --set release.scheme=calver
```

## Blockers found

1. **Actions often do not start in private repos.** On 2026-12-02, each job in two private repos ended at once. GitHub did not start the job, and its annotation named failed account payments or a spending limit that is too low. The same annotation showed on 2026-11-10 and 2026-11-28, and green runs came in between. So the block comes and goes. It can hit each of the 7 private repos. When no job starts, the child follows spec P8. It runs the checks on a kifune boat sandbox and puts the output in the PR body. The 8 public repos run.
2. **Some code reads `VERSION`.** The retrofit deletes `VERSION`. In 2 private repos, a build step reads it, so the build fails without a code change. Two public repos read it too:

   | Repo | Reader | Effect when `VERSION` is gone |
   |:-----|:-------|:------------------------------|
   | seeKi | `build.rs` reads `VERSION` into `SEEKI_VERSION` | The build fails |
   | seeKi | `deploy-sg.sh` reads `VERSION` and compares it to `Cargo.toml` | The deploy script fails |
   | agenKic-orKistrator | `godot/scripts/ui/title_screen.gd` | The title screen shows `dev` |

   Each such repo needs a code change in its retrofit PR. Read the version from `git describe --tags --abbrev=0` at build time, or from the package manifest. Do not keep `VERSION` as a file that nothing updates.
3. **actionlint fails on some kept workflows.** The `checks` job runs `actionlint` with shellcheck, and any finding fails the job. One public repo and 2 private repos have findings. Fix these lines in the retrofit PR:

   | Repo | Workflow | Finding |
   |:-----|:---------|:--------|
   | dots | `shell-lint.yml:36` | SC2086, an unquoted `$SCRIPTS` |

   The 2 private repos have 4 findings between them. The other 12 repos pass with shellcheck on.
4. **README version badges go stale.** agenKic-orKistrator, seeKi and one private repo have a `version-<x>-blue` badge that `version-bump.yml` rewrote. Remove the badge, or point it at the latest GitHub release.

## Summary: public repos

| Repo | Scheme | Baseline | First tag after the retrofit | Tests that CI runs today | Live publish or deploy | Open PRs | Wave |
|:-----|:-------|:---------|:-----------------------------|:-------------------------|:-----------------------|:---------|:-----|
| ralph-loop | calver | `VERSION` 26.0.0.1 | v26.0.0.2 | none | none | 0 | pilot A |
| chrysaki | calver | `VERSION` 26.0.2.5 | v26.0.2.6 | none | none | 0 | 1 |
| chrysaki-claude | calver | `VERSION` 26.3.12.6 | v26.3.12.7 | none | none | 2 | 1 |
| dots | calver | `VERSION` 26.3.4.1 | v26.3.5.0 | `shell-lint.yml` | none | 1 | 1 |
| usaki | calver | `VERSION` 26.0.0.3 | v26.0.1.0 | none | none | 1 | 1 |
| agenKic-orKistrator | calver | `VERSION` 26.4.0.2 | v26.4.0.3 | `ci.yml` (Redis service) | Pages from a `docs` branch that a person pushes | 11 | 3 |
| seeKi | calver | `VERSION` 26.8.1.1 | v26.8.1.2 | `ci.yml`, `e2e.yml` (manual) | `release.yml`, `deploy-docs.yml` (Pages) | 2 | 3 |
| agenKic-hub | calver | `VERSION` 26.0.15.13 | v26.0.15.14 | `ci.yml` (5 jobs), `stream-launcher.yml` | `docs.yml` (mkdocs Pages) | 5 | last |

## Summary: private repos

| Repo | Scheme | Kept test workflows | `VERSION` readers to fix | actionlint findings | Open PRs | Wave |
|:-----|:-------|:--------------------|:-------------------------|:--------------------|:---------|:-----|
| kinopy | semver | 1 | yes | 3 | 2 | pilot B |
| private-sKills | calver | 0 | no | 0 | 0 | 1 |
| spin-ring | calver | 1 | no | 0 | 2 | 2 |
| tetsudev | calver | 1, renamed | no | 1 | 1 | 2 |
| lekse | semver | 1, renamed | no | 0 | 2 | 2 |
| trKip-planner | calver | 5 | no | 0 | 5 | 2 |
| skiss | semver | 1, renamed | yes | 0 | 1 | last |

The "First tag" column is the output of `release --dry-run` in a local simulation. The simulation deleted the legacy files, ran `init` and committed the result in a copy of each clone. In all 15 copies, `init` and the full `check` exited 0. A later commit changes the tag. Run `release --dry-run` again after the merge.

## Version scheme facts

- Every calver repo bumps by the source branch prefix today: `epic/*` major, `feature/*` minor, `task/*` and `bug/*` patch, `hotfix/*` a suffix letter. chrysaki also takes `feat/*` as minor. After the retrofit, the bump comes from the Conventional Commit type of each squash commit.
- Most calver repos have no tag. `release --dry-run` takes the baseline from the last `VERSION` file in git history.
- Stale or odd tags do not count: dots `v26.03.0.0`, agenKic-orKistrator `v26.03.1.0` (zero-padded), chrysaki-claude `v2.1.0` (semver, from before calver) and seeKi `v26.5.1.0n260424gf676446`. The calver baseline skips them.
- Three private repos use semver already. They need no scheme flag.
- usaki, seeKi and 2 private repos have a `release` branch from the old flow. The retrofit keeps it, and the PR body lists it (spec P9).

## Legacy files: public repos

The calver set is the same in most repos: `VERSION`, `.github/workflows/version-bump.yml`, `manual-version-bump.yml`, `version-validation.yml`, `release.yml`, `ste-lint.yml`, `issue-branch-handler.yml` and `.github/actions/sanitize-branch-name/`. The table lists the differences.

| Repo | Delete in addition to the set | Not present | Keep |
|:-----|:------------------------------|:------------|:-----|
| ralph-loop | none | none | none |
| chrysaki | none | none | none |
| chrysaki-claude | none | none | none |
| dots | none | `release.yml` | `shell-lint.yml` |
| usaki | `docker-publish.yml`, `publish-npm.yml`, `deploy-docs.yml`, `scripts/version-package.mjs`, `cliff.toml` | none | none |
| agenKic-orKistrator | none | `cliff.toml` | `ci.yml` renamed to `ci-go.yml` |
| agenKic-hub | none | `cliff.toml` | `ci.yml` renamed to `ci-hub.yml`, `docs.yml`, `stream-launcher.yml` |
| seeKi | `docker-publish.yml`, `publish-npm.yml`, `scripts/version-package.mjs`, `cliff.toml` | none | `ci.yml` renamed to `ci-rust.yml`, `e2e.yml`, `deploy-docs.yml` |

`cliff.toml` goes in every repo that has one. Each copy differs from the kTemplate seed, so `init` refuses it. Each copy has `tag_pattern = "v[0-9].*"`. The new seed carries the `tag_pattern` of the scheme.

## Publish and deploy modules

| Workflow | Repos | State | Module |
|:---------|:------|:------|:-------|
| `docker-publish.yml` | usaki, seeKi and 4 private repos | DEAD. No successful run in any repo, and no repo has a root `Dockerfile` | `publish.docker` stays off |
| `publish-npm.yml` | usaki, seeKi and 3 private repos | DEAD. No run | `publish.npm` stays off |
| `deploy-docs.yml`, visual-explainer form | usaki and 6 private repos | DEAD. No Pages site | `docs` stays off |
| `deploy-docs.yml`, seeKi form | seeKi | LIVE. It pushes a `docs` branch, and Pages serves it | Keep the repo file. `docs` stays off, because the module writes a `visual-explainer` branch |
| `docs.yml` (mkdocs) | agenKic-hub | LIVE. Pages from `gh-pages`, last run 2026-12-01 | Keep the repo file |
| Pages from a hand-pushed `docs` branch | agenKic-orKistrator | LIVE, with no workflow | No change |
| `release.yml`, release-branch flow | seeKi | LIVE. Releases up to v26.8.0.0 | `release` with `calver` replaces it |
| `release.yml` | the other repos | DEAD, or one old prerelease | `release` replaces it |

One private repo has a live scheduled workflow. Its retrofit keeps it. No package listing was possible: the gh token lacks `read:packages`. The run history shows that no docker or npm workflow ever published.

## Tests: how the `checks` job reaches them

The `checks` job runs one command list on `ubuntu-latest`, with no `uses:` setup step. A job that needs more stays a repo workflow. When it sits at `ci.yml`, rename it, because kTemplate now owns `ci.yml`. Keep the job ids, so the check names stay the same.

| Repo | Tests today | Retrofit |
|:-----|:------------|:---------|
| ralph-loop, chrysaki, chrysaki-claude, usaki | none | `ci.run` stays empty. The `checks` job runs the PR title check, the branch check and `actionlint`. chrysaki has `npm run check` and chrysaki-claude has `npm run check-palette`, which CI never ran. Add them later, not in the retrofit |
| dots | `shell-lint.yml`: `bash -n` and `shellcheck` on 4 scripts | Keep `shell-lint.yml`. Fix its actionlint finding |
| agenKic-orKistrator | `ci.yml` job `test`: Redis service, `setup-protoc`, `make generate`, `go vet`, `make test`, `make test-integration` | Rename to `ci-go.yml`. It needs a `services:` block |
| agenKic-hub | `ci.yml`: 5 jobs with Python 3.12 and Node 24, inline Python heredocs. `stream-launcher.yml`: a Python matrix on a path filter | Rename `ci.yml` to `ci-hub.yml`. Keep `stream-launcher.yml` |
| seeKi | `ci.yml`: `check`, `test`, `format` with the Rust toolchain. `e2e.yml`: manual, with a service and Playwright | Rename `ci.yml` to `ci-rust.yml`. Keep `e2e.yml` |

Six of the 7 private repos run tests in CI today. Each keeps its test workflows, and 3 of them rename a `ci.yml`. One private repo has a check script that the `checks` job runs by default, so its retrofit removes the duplicate run.

## Required checks

| Repo | Rule | Action before the retrofit PR merges |
|:-----|:-----|:-------------------------------------|
| usaki | Ruleset `require-pr-main-release` requires `validate-version` on `main` and `release` | Replace `validate-version` with `checks / checks`. Add `ste-lint / ste-lint` if wanted. Without this change, every PR waits on a check that never reports |
| The other 7 public repos | No ruleset and no branch protection | None. Consider `checks / checks` after the retrofit |
| The 7 private repos | The free plan has no rulesets for a private repo. The API answers 403 or 404 | None possible |

## Branching and the issue branch handler

Each repo runs the old `issue-branch-handler.yml`, and it ran green in the last weeks. It makes the branch when an issue gets a type label. None of the 15 repos has the `start` label or the `BRANCH_BASE` variable.

The user chose `branching: legacy-action` on 2026-12-02 (spec P7). The retrofit deletes the old handler copy. `init` then writes the maintained kTemplate handler and its sanitize action. The child makes the `start` label. After the retrofit, a person adds `start` to an issue to get its branch, as well as the type label. A simulation on a copy of ralph-loop rendered both files, and `check` and `actionlint` passed.

## PR title check

The `checks` job reads the PR title types from `hierarchy.json`. The skins list `feat`, `fix`, `refactor`, `docs`, `test`, `chore`, `perf`, `ci`, `hotfix`, `release`, `epic` and `saga`. The owner added `epic` and `saga` on 2026-12-02. `task` stays invalid.

- agenKic-orKistrator and seeKi merge `epic:` titles. These pass.
- One private repo uses `task:` titles. It renames each such PR before its next push.

## Per-repo notes: public repos

### ralph-loop

Calver. Only the legacy set exists. No tests, no publish, no PRs. The cleanest calver case, so it is pilot A.

### chrysaki

Calver. `package.json` says `26.0.1`, `VERSION` says `26.0.2.5`. Nothing publishes the package, so leave the field. Its handler copy is the newer variant with the "Branch off" line.

### chrysaki-claude

Calver. Stray tag `v2.1.0`. 2 open PRs. Its dependency comes from a GitHub URL, so a later `npm ci` in CI needs read access to that repo.

### dots

Calver. No `release.yml`. Releases up to `Release 26.03.0.0` exist from before. Keep `shell-lint.yml` and fix its actionlint finding. The tree holds two submodules. The `checks` job checks out without submodules, which is enough.

### usaki

Calver. Its `version-bump.yml` has failed on each run since 2026-10-26 with a 403 on push. The retrofit removes that failure. Change the ruleset first (see Required checks). The retrofit keeps the `BUMP_TOKEN` secret and the `release` branch, and its PR body lists them (spec P9).

### agenKic-orKistrator

Calver. Rename `ci.yml` to `ci-go.yml`. 11 open draft PRs. The title screen falls back to `dev` without `VERSION`. Read the version from the tag at build time if the label matters.

### seeKi

Calver, with a live release flow. Fix `build.rs` and `deploy-sg.sh` first. Keep `deploy-docs.yml` and `e2e.yml`. Rename `ci.yml` to `ci-rust.yml`. The first calver tag of the new flow continues from `VERSION` 26.8.1.1, above the last release v26.8.0.0.

### agenKic-hub

Calver, active work: 5 open PRs. Its `ste-lint.yml` runs kilint from its own tree. The other 14 repos fetch kilint from this repo. The new `ste-lint` module fetches kilint from `main` of this repo, so a PR that changes kilint lints with the old kilint. Keep `docs.yml` and `stream-launcher.yml`.

## Pilot order

1. **ralph-loop** (pilot A). Public, calver, legacy set only. It proves the calver path, `steLint=ci` and the first calver tag with the least risk.
2. **kinopy** (pilot B). The owner's first choice. It proves the semver path, a kept test workflow and a `VERSION` reader fix. It is private, so it waits for billing.
3. Wave 1: private-sKills, chrysaki, chrysaki-claude, dots, usaki. Small repos. usaki proves the ruleset change.
4. Wave 2: spin-ring, tetsudev, lekse, trKip-planner. Each keeps or renames test workflows. All four are private.
5. Wave 3: agenKic-orKistrator, seeKi. Renamed test workflows, live Pages, the live seeKi release flow and the seeKi `VERSION` readers.
6. Last: skiss, then agenKic-hub. Both have active work. skiss is the only D8 case, and the D8 conversion passed in the simulation.

The owner proposed kinopy first and skiss second. The kinopy repo is semver and has `VERSION` readers. So it tests neither calver nor a plain retrofit, and ralph-loop goes first. The skiss repo moves to the end, because it has active work. The simulation already covered its D8 conversion.

## Open questions

1. **kTemplate tag.** `templateRef` must be a tag of the form `vX.Y.Z`. The owner cuts `v0.1.0` after this PR merges.
2. **Billing.** Resolved on 2026-12-02 (spec P8): boat sandbox evidence in the PR body, then an independent review.
3. **Branching.** Resolved on 2026-12-02 (spec P7): `legacy-action`.
4. **PR title types.** Resolved on 2026-12-02: `epic` and `saga` are valid. Each repo renames its `task:` titles.
5. **Old outside state.** Resolved on 2026-12-02 (spec P9): keep them, and list them in each PR body.
