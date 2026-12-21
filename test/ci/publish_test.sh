#!/usr/bin/env bash
# Runs the tag steps of the npm and docker modules from their real run blocks:
#   1. the calver npm mapping (YY*100+MAJOR).MINOR.PATCH[-suffix], also across
#      a year rollover,
#   2. only the highest release tag of the scheme moves "latest".
# Issue #27, review of PR #28.

# shellcheck source=test/ci/lib.sh
. "$(dirname "$0")/lib.sh"

echo "publish"

NPM_YML="$REPO_ROOT/.github/workflows/reusable-npm.yml"
DOCKER_YML="$REPO_ROOT/.github/workflows/reusable-docker.yml"
NPM_STEP=$(mktemp_dir)/npm.sh
extract_run "$NPM_YML" "Set the version from the tag" >"$NPM_STEP"
DOCKER_STEP=$(mktemp_dir)/docker.sh
extract_run "$DOCKER_YML" "Derive the image name and tags" >"$DOCKER_STEP"

repo=$(mktemp_dir)/repo
mkdir -p "$repo"
(
	cd "$repo" || exit 1
	git init --quiet -b main
	git config user.name t
	git config user.email t@example.invalid
	git config tag.gpgsign false
	git config commit.gpgsign false
	printf '{"name":"@scratch/pkg","version":"0.0.0"}\n' >package.json
	git add package.json
	git commit --quiet -m "chore: seed"
	for t in v26.4.2.1 v26.4.2.1a v27.0.0.0 v1.2.3 v1.3.0 v1.4.0-rc.1; do
		git tag "$t"
	done
)

# npm_step SCHEME TAG prints "version dist_tag".
npm_step() {
	local out
	out=$(mktemp_dir)/out
	(cd "$repo" && GITHUB_REF_NAME="$2" TAG_INPUT="" SCHEME="$1" GITHUB_OUTPUT="$out" bash -e "$NPM_STEP") >/dev/null 2>&1 || return 1
	printf '%s %s' "$(sed -n 's/^version=//p' "$out")" "$(sed -n 's/^dist_tag=//p' "$out")"
}

# docker_step SCHEME TAG prints the image tags without the image name.
docker_step() {
	local out
	out=$(mktemp_dir)/out
	(cd "$repo" && GITHUB_REF_NAME="$2" TAG_INPUT="" SCHEME="$1" REPO=Owner/Repo GITHUB_OUTPUT="$out" bash -e "$DOCKER_STEP") >/dev/null 2>&1 || return 1
	sed -n 's/^tags=//p' "$out" | sed 's#ghcr.io/owner/repo:##g'
}

assert_eq "npm: v26.4.2.1 maps to 2604.2.1 and is not the highest tag" "2604.2.1 previous" "$(npm_step calver v26.4.2.1)"
assert_eq "npm: the hotfix v26.4.2.1a maps to 2604.2.1-a" "2604.2.1-a previous" "$(npm_step calver v26.4.2.1a)"
assert_eq "npm: the rollover tag v27.0.0.0 maps to 2700.0.0 and takes latest" "2700.0.0 latest" "$(npm_step calver v27.0.0.0)"
assert_fails "npm: a calver MAJOR of 100 fails" npm_step calver v27.100.0.0
assert_eq "npm: the highest semver tag takes latest" "1.3.0 latest" "$(npm_step semver v1.3.0)"
assert_eq "npm: an older semver tag goes to previous" "1.2.3 previous" "$(npm_step semver v1.2.3)"
assert_eq "npm: a semver prerelease goes to next" "1.4.0-rc.1 next" "$(npm_step semver v1.4.0-rc.1)"
assert_eq "npm: an empty scheme means semver" "1.3.0 latest" "$(npm_step "" v1.3.0)"

# The npm version must rise with the calver tag, also across the rollover.
low=$(npm_step calver v26.4.2.1 | cut -d' ' -f1)
high=$(npm_step calver v27.0.0.0 | cut -d' ' -f1)
assert_eq "npm: the version rises across the year rollover" "$high" "$(printf '%s\n%s\n' "$low" "$high" | sort -V | tail -n 1)"

assert_eq "docker: the highest calver tag gets latest" "27.0.0.0,27.0.0,latest" "$(docker_step calver v27.0.0.0)"
assert_eq "docker: a hotfix on an old line does not get latest" "26.4.2.1a,26.4.2" "$(docker_step calver v26.4.2.1a)"
assert_eq "docker: the highest semver tag gets latest" "1.3.0,1.3,latest" "$(docker_step semver v1.3.0)"
assert_eq "docker: an older semver tag does not get latest" "1.2.3,1.2" "$(docker_step semver v1.2.3)"
assert_eq "docker: a semver prerelease gets only its own tag" "1.4.0-rc.1" "$(docker_step semver v1.4.0-rc.1)"

finish publish_test
