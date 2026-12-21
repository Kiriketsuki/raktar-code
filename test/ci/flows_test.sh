#!/usr/bin/env bash
# Runs the three flows on local scratch repos with a bare origin:
#   1. feature PR: ktemplate branch makes feature/<n>-*, the PR title check passes,
#   2. bug PR: ktemplate branch makes bug/<n>-* from main, the title check passes,
#   3. tag release: release-tag.sh pushes vX.Y.Z, and the "Check the tag" step
#      of the release workflow accepts it.
# The workflow steps run from their real run blocks, read out of the YAML.
# The test also times ktemplate branch, because the target is under 2 seconds.

# shellcheck source=test/ci/lib.sh
. "$(dirname "$0")/lib.sh"

echo "flows"

CLI="$REPO_ROOT/scripts/ktemplate.mjs"
TAGGER="$REPO_ROOT/scripts/release-tag.sh"
CHECKS_YML="$REPO_ROOT/.github/workflows/reusable-checks.yml"
RELEASE_YML="$REPO_ROOT/.github/workflows/reusable-release.yml"

TITLE_STEP=$(mktemp_dir)/title.sh
extract_run "$CHECKS_YML" "Check the PR title" >"$TITLE_STEP"
TAG_STEP=$(mktemp_dir)/tag.sh
extract_run "$RELEASE_YML" "Check the tag" >"$TAG_STEP"

title_check() {
	(cd "$1" && PR_TITLE="$2" TYPES_INPUT="" bash -e "$TITLE_STEP")
}

# now_ms prints the clock in milliseconds. date +%s%N is GNU only, so the
# function falls back to whole seconds.
now_ms() {
	local ns
	ns=$(date +%s%N 2>/dev/null)
	case "$ns" in
	*N | '') echo $(($(date +%s) * 1000)) ;;
	*) echo $((ns / 1000000)) ;;
	esac
}

scratch=$(mktemp_dir)
new_repo "$scratch"
work="$scratch/work"

# Flow 1: feature PR.
start=$(now_ms)
name=$(cd "$work" && node "$CLI" branch 41 --type feature --title "Add the release module")
elapsed=$(($(now_ms) - start))
assert_eq "feature: ktemplate branch names the branch" "feature/41-add-the-release-module" "$name"
assert_eq "feature: HEAD is on the branch" "$name" "$(git -C "$work" symbolic-ref --short HEAD)"
assert_eq "feature: the branch starts at origin/main" "$(git -C "$work" rev-parse origin/main)" "$(git -C "$work" rev-parse HEAD)"
assert_eq "feature: the branch tracks nothing" "" "$(git -C "$work" config "branch.$name.merge" || true)"
if [ "$elapsed" -lt 2000 ]; then
	pass "feature: the offline branch command takes ${elapsed} ms (< 2000)"
else
	fail "feature: the offline branch command takes ${elapsed} ms (< 2000)"
fi
echo "       timing: offline branch command ${elapsed} ms"
assert_ok "feature: 'feat: Add the release module' passes the title check" title_check "$work" "feat: Add the release module"
assert_ok "feature: a scoped title passes" title_check "$work" "feat(release): Add the release module"
assert_fails "feature: 'feature: x' fails the title check" title_check "$work" "feature: Add the release module"
assert_ok "feature: 'epic: x' passes, because the owner allows epic and saga" title_check "$work" "epic: Big thing"
assert_ok "feature: 'saga: x' passes" title_check "$work" "saga: Long arc"
assert_fails "feature: 'task: x' fails the title check" title_check "$work" "task: Small thing"
assert_fails "feature: a title with no description fails" title_check "$work" "feat: "

(cd "$work" && node "$CLI" branch 41 --type feature --title "Add the release module" >/dev/null 2>&1)
assert_eq "feature: a second run reuses the branch" "$name" "$(git -C "$work" symbolic-ref --short HEAD)"

git -C "$work" switch --quiet main
wt="$scratch/wt-42"
name=$(cd "$work" && node "$CLI" branch 42 --type task --title "Parallel task" --worktree "$wt")
assert_eq "task: ktemplate branch makes a worktree" "$name" "$(git -C "$wt" symbolic-ref --short HEAD)"

# Flow 2: bug PR, with labels read from a hierarchy.json skin map.
git -C "$work" switch --quiet main
cat >"$work/hierarchy.json" <<'EOF'
{"levels": {"feature": {"label": "story"}}, "kinds": {"bug": {"label": "bug"}}, "commitTypes": ["feat", "fix", "docs"]}
EOF
name=$(cd "$work" && node "$CLI" branch 43 --type bug --title "Fix the tag check")
assert_eq "bug: ktemplate branch names the branch" "bug/43-fix-the-tag-check" "$name"
assert_eq "bug: the branch starts at origin/main" "$(git -C "$work" rev-parse origin/main)" "$(git -C "$work" rev-parse HEAD)"
assert_ok "bug: 'fix: Fix the tag check' passes" title_check "$work" "fix: Fix the tag check"
assert_fails "bug: hierarchy.json commitTypes drop chore" title_check "$work" "chore: Tidy"
# The skin map comes from hierarchy.json, so the label story maps to feature.
got=$(cd "$work" && node -e 'import(require("url").pathToFileURL(process.argv[1]).href).then((b) => console.log(b.levelOf(["story", "help wanted"], b.labelMap(process.cwd()))))' "$REPO_ROOT/scripts/lib/branch.mjs")
assert_eq "skin: the label story maps to feature" "feature" "$got"
rm -f "$work/hierarchy.json"
git -C "$work" switch --quiet main

# Flow 3: tag release.
assert_fails "release: a non-semver tag fails" bash -c "cd '$work' && bash '$TAGGER' v1.2"
assert_fails "release: a calendar tag fails" bash -c "cd '$work' && bash '$TAGGER' v26.0.1.4"
git -C "$work" switch --quiet "bug/43-fix-the-tag-check"
assert_fails "release: a tag off main fails" bash -c "cd '$work' && bash '$TAGGER' v0.1.0"
git -C "$work" switch --quiet main
echo dirty >"$work/dirty.txt"
assert_fails "release: a dirty tree fails" bash -c "cd '$work' && bash '$TAGGER' v0.1.0"
rm -f "$work/dirty.txt"
assert_ok "release: v0.1.0 is made and pushed" bash -c "cd '$work' && bash '$TAGGER' v0.1.0 --push"
assert_ok "release: origin holds v0.1.0" git -C "$scratch/origin.git" rev-parse --verify --quiet refs/tags/v0.1.0
assert_fails "release: a second v0.1.0 fails" bash -c "cd '$work' && bash '$TAGGER' v0.1.0"
assert_fails "release: a lower tag fails" bash -c "cd '$work' && bash '$TAGGER' v0.0.9"
(cd "$work" && echo next >>README.md && git commit --quiet -am "feat: next" && git push --quiet origin main)
assert_ok "release: a prerelease of the next version passes" bash -c "cd '$work' && bash '$TAGGER' v0.2.0-rc.1"
assert_ok "release: the release beats its prerelease" bash -c "cd '$work' && bash '$TAGGER' v0.2.0"

# The workflow step on the tag that the script pushed.
tag_step() {
	local out
	out=$(mktemp_dir)/out
	(cd "$1" && GITHUB_REF_NAME="$2" TAG_INPUT="" MAIN_BRANCH=main GITHUB_OUTPUT="$out" bash -e "$TAG_STEP") >/dev/null 2>&1 || return 1
	cat "$out"
}
clone="$scratch/clone"
git clone --quiet "$scratch/origin.git" "$clone"
out=$(tag_step "$clone" v0.1.0) || out="step failed"
assert_eq "release step: v0.1.0 passes and is not a prerelease" \
	"tag=v0.1.0|major=v0|prerelease=false" "$(printf '%s' "$out" | tr '\n' '|' | sed 's/|$//')"
(cd "$clone" && git config user.name t && git config user.email t@example.invalid &&
	git switch --quiet -c side && git commit --quiet --allow-empty -m "feat: side" &&
	git tag -a v9.9.9 -m side && git switch --quiet main)
assert_fails "release step: a tag off main fails" tag_step "$clone" v9.9.9
assert_fails "release step: a non-semver tag fails" tag_step "$clone" v1.2

# The calver scheme of a retrofitted repo (issue #27).
calver_step() {
	local out
	out=$(mktemp_dir)/out
	(cd "$1" && GITHUB_REF_NAME="$2" TAG_INPUT="" MAIN_BRANCH=main SCHEME=calver GITHUB_OUTPUT="$out" bash -e "$TAG_STEP") >/dev/null 2>&1 || return 1
	cat "$out"
}
(cd "$clone" && git tag -a v26.0.15.13 -m calver && git tag -a v26.0.15.13a -m hotfix)
out=$(calver_step "$clone" v26.0.15.13a) || out="step failed"
assert_eq "release step: a calver hotfix tag passes and is not a prerelease" \
	"tag=v26.0.15.13a|major=v26|prerelease=false" "$(printf '%s' "$out" | tr '\n' '|' | sed 's/|$//')"
assert_fails "release step: a semver tag fails the calver scheme" calver_step "$clone" v0.1.0

# Branch name step (issue #24). The step and isValidRemoteRef must give the same
# verdict on every fixture name. The step runs in enforce mode, so its exit code
# is the verdict. The scratch dir has no hierarchy.json, like kTemplate itself.
BRANCH_STEP=$(mktemp_dir)/branch.sh
extract_run "$CHECKS_YML" "Check the branch name" >"$BRANCH_STEP"
bare=$(mktemp_dir)

branch_step() {
	(cd "$bare" && HEAD_REF="$1" TYPES_INPUT="" GUARD_MODE="$2" bash -e "$BRANCH_STEP")
}

names=$(cat "$REPO_ROOT/test/fixtures/refs/historical.txt" "$REPO_ROOT/test/fixtures/refs/provider.txt")
js=$(printf '%s\n' "$names" | node --input-type=module -e "
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
const b = await import(pathToFileURL(process.argv[1] + '/scripts/lib/branch.mjs').href)
const lines = readFileSync(0, 'utf8').split('\n').filter(Boolean)
console.log(lines.map((n) => (b.isValidRemoteRef(n) ? 'pass' : 'flag')).join(' '))
" "$REPO_ROOT")
sh=""
while IFS= read -r n; do
	if branch_step "$n" enforce >/dev/null 2>&1; then sh="$sh pass"; else sh="$sh flag"; fi
done <<EOF_NAMES
$names
EOF_NAMES
assert_eq "branch step: the CI step and isValidRemoteRef agree on every fixture name" "$js" "${sh# }"

out=$(branch_step t3/guard-probe warn)
case "$out" in
*'::warning::branch-guard[ci] t3/guard-probe: "t3/" is a provider prefix'*) pass "branch step: warn mode warns with the ci tag and exits 0" ;;
*) fail "branch step: warn mode warns with the ci tag and exits 0" "$out" ;;
esac
assert_fails "branch step: enforce mode fails a provider branch" branch_step t3/guard-probe enforce
assert_ok "branch step: an issue branch passes in enforce mode" branch_step task/24-add-the-guard enforce
assert_fails "branch step: an unknown mode fails" branch_step task/24-add-the-guard strict
printf '%s\n' '{"levels":{"story":{}},"kinds":{},"commitTypes":[]}' >"$bare/hierarchy.json"
assert_ok "branch step: a level id of hierarchy.json is a type" branch_step story/3-x enforce
rm "$bare/hierarchy.json"

# git-cliff reads the real cliff.toml. The runner image has no git-cliff, so
# these checks run only where git-cliff is on PATH.
if command -v git-cliff >/dev/null 2>&1; then
	cliff=$(mktemp_dir)
	new_repo "$cliff"
	cw="$cliff/work"
	cp "$REPO_ROOT/cliff.toml" "$cw/cliff.toml"
	(cd "$cw" && git add cliff.toml && git commit --quiet -m "chore: add cliff" &&
		git tag -a v26.0.1.4 -m "old calendar tag" && git push --quiet origin main)
	assert_eq "git-cliff: the first version skips the calendar tag" "v0.1.0" \
		"$(cd "$cw" && git-cliff --offline --bumped-version 2>/dev/null)"
	assert_ok "git-cliff: --auto tags v0.1.0" bash -c "cd '$cw' && bash '$TAGGER' --auto --push"
	(cd "$cw" && echo a >>README.md && git commit --quiet -am "feat(release): add the notes" &&
		echo b >>README.md && git commit --quiet -am "fix: tidy the tag check" && git push --quiet origin main)
	assert_eq "git-cliff: a feat after v0.1.0 bumps to v0.2.0" "v0.2.0" \
		"$(cd "$cw" && git-cliff --offline --bumped-version 2>/dev/null)"
	(cd "$cw" && bash "$TAGGER" v0.2.0 >/dev/null)
	notes=$(cd "$cw" && git-cliff --offline --latest --strip header 2>/dev/null)
	case "$notes" in
	*"### Features"*"**release**: Add the notes"*"### Bug Fixes"*"Tidy the tag check"*)
		pass "git-cliff: the notes group the feat and the fix" ;;
	*) fail "git-cliff: the notes group the feat and the fix" "$notes" ;;
	esac
else
	echo "       git-cliff is not on PATH. The git-cliff checks skip."
fi

# Issue branch handler (issue #29). The steps run from their real run blocks.
# The base step and the create step must match the exact ref, never a substring.
HANDLER_YML="$REPO_ROOT/.github/ci-templates/issue-branch-handler.yml"
BASE_HANDLER=$(mktemp_dir)/base.sh
extract_run "$HANDLER_YML" "Calculate base branch" >"$BASE_HANDLER"
CREATE_HANDLER=$(mktemp_dir)/create.sh
extract_run "$HANDLER_YML" "Create branch" >"$CREATE_HANDLER"

hdir=$(mktemp_dir)
new_repo "$hdir"
(cd "$hdir/work" && git checkout --quiet -b feature/12-add-x && git push --quiet origin feature/12-add-x && git checkout --quiet main)

# base_step OVERRIDE prints BASE_BRANCH and BASE_SOURCE from the GITHUB_ENV file.
base_step() {
	local envfile="$hdir/base.env"
	: >"$envfile"
	(cd "$hdir/work" && GITHUB_ENV="$envfile" BRANCH_OFF_OVERRIDE="$1" PARENT_EXISTS=false PARENT_BRANCH_NAME="" \
		CURRENT_PREFIX=task BRANCH_BASE="" bash -e "$BASE_HANDLER" >/dev/null 2>&1)
	tr '\n' ' ' <"$envfile"
}

assert_eq "handler: Branch off with the exact name is used" \
	"BASE_BRANCH=feature/12-add-x BASE_SOURCE=override " "$(base_step feature/12-add-x)"
assert_eq "handler: Branch off with a name prefix is not a match" \
	"BASE_OVERRIDE_MISSING=feat BASE_BRANCH=main BASE_SOURCE=default " "$(base_step feat)"
assert_eq "handler: Branch off with a name suffix is not a match" \
	"BASE_OVERRIDE_MISSING=12-add-x BASE_BRANCH=main BASE_SOURCE=default " "$(base_step 12-add-x)"
assert_eq "handler: a glob in Branch off is not a match" \
	"BASE_OVERRIDE_MISSING=feature/* BASE_BRANCH=main BASE_SOURCE=default " "$(base_step 'feature/*')"

# create_step NAME prints "exists" when the step skips, else "created".
create_step() {
	local envfile="$hdir/create.env" out
	: >"$envfile"
	out=$(cd "$hdir/work" && git checkout --quiet main && GITHUB_ENV="$envfile" BRANCH_NAME="$1" BASE_BRANCH=main bash -e "$CREATE_HANDLER" 2>&1) || out="step failed: $out"
	case "$out" in
	*"already exists"*) echo exists ;;
	*"step failed"*) echo "$out" ;;
	*) echo created ;;
	esac
}

assert_eq "handler: a longer remote branch does not block a new branch" "created" "$(create_step feature/12-add)"
assert_eq "handler: the exact remote branch skips the creation" "exists" "$(create_step feature/12-add-x)"

# The run blocks of the handler read context only through env: (issue #29).
# shellcheck disable=SC2016
if grep -q '\${{' "$BASE_HANDLER" "$CREATE_HANDLER"; then
	fail "handler: the run blocks hold no \${{ }} expression" "$(grep -n '\${{' "$BASE_HANDLER" "$CREATE_HANDLER")"
else
	pass "handler: the run blocks hold no \${{ }} expression"
fi

finish "flows_test"
