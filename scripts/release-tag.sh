#!/usr/bin/env bash
# Makes a semver release tag on main. The release module then builds the
# GitHub Release from the tag push. A person runs this script, because a tag
# that the workflow token pushes starts no other workflow.
#
# Usage:
#   scripts/release-tag.sh vX.Y.Z[-pre] [--push] [--remote NAME] [--branch NAME]
#   scripts/release-tag.sh --auto [--push]
#
# The script checks that:
#   1. the tag is strict semver,
#   2. the work tree is clean and HEAD is on the main branch,
#   3. HEAD equals the main branch on the remote,
#   4. the tag is new and is greater than the latest semver tag.
#
# --auto asks git-cliff for the next version from the Conventional Commits.
# Without --push, the script makes the tag and prints the push command.

set -euo pipefail

readonly SEMVER_RE='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$'

die() {
	echo "release-tag: $*" >&2
	exit 2
}

is_semver() {
	printf '%s\n' "$1" | grep -Eq "$SEMVER_RE"
}

# semver_gt reports whether $1 is greater than $2. A release beats its own
# prereleases. Two prereleases of one core compare by sort -V, which is
# enough for rc.N and beta.N style labels.
semver_gt() {
	local a="${1#v}" b="${2#v}" ca cb
	ca="${a%%-*}"
	cb="${b%%-*}"
	if [ "$ca" != "$cb" ]; then
		[ "$(printf '%s\n%s\n' "$ca" "$cb" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)" = "$ca" ]
		return
	fi
	case "$a/$b" in
	*-*/*-*) [ "$a" != "$b" ] && [ "$(printf '%s\n%s\n' "$a" "$b" | sort -V | tail -n 1)" = "$a" ] ;;
	*-*/*) return 1 ;;
	*/*-*) return 0 ;;
	*) return 1 ;;
	esac
}

latest_semver_tag() {
	local tag best=""
	while IFS= read -r tag; do
		is_semver "$tag" || continue
		if [ -z "$best" ] || semver_gt "$tag" "$best"; then
			best="$tag"
		fi
	done < <(git tag --list 'v*')
	printf '%s\n' "$best"
}

main() {
	local tag="" auto=0 push=0 remote=origin branch=main
	while [ $# -gt 0 ]; do
		case "$1" in
		--auto) auto=1; shift ;;
		--push) push=1; shift ;;
		--remote) remote="${2-}"; shift 2 ;;
		--branch) branch="${2-}"; shift 2 ;;
		-h | --help) sed -n '2,/^$/{s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
		-*) die "unknown option $1." ;;
		*) [ -z "$tag" ] || die "give one tag."; tag="$1"; shift ;;
		esac
	done

	if [ "$auto" -eq 1 ]; then
		[ -z "$tag" ] || die "give a tag or --auto, not both."
		command -v git-cliff >/dev/null 2>&1 || die "--auto needs git-cliff on PATH. Pass the tag instead."
		# --offline skips the GitHub API. The version needs only the commits.
		tag=$(git-cliff --offline --bumped-version 2>/dev/null) || die "git-cliff could not compute the next version."
	fi
	[ -n "$tag" ] || die "give a tag such as v1.2.0, or --auto."
	is_semver "$tag" || die "the tag '$tag' is not semver. Use vMAJOR.MINOR.PATCH, for example v1.2.0 or v1.2.0-rc.1."

	[ -z "$(git status --porcelain)" ] || die "the work tree has changes. Commit or remove them first."
	local current
	current=$(git symbolic-ref --quiet --short HEAD || true)
	[ "$current" = "$branch" ] || die "HEAD is on '${current:-a detached commit}'. Switch to $branch first."

	git fetch --quiet --tags "$remote" "$branch" || die "git could not fetch $branch from $remote."
	local head remote_head
	head=$(git rev-parse HEAD)
	remote_head=$(git rev-parse "refs/remotes/$remote/$branch")
	[ "$head" = "$remote_head" ] || die "HEAD $head is not $remote/$branch $remote_head. Pull or push first."

	if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null; then
		die "the tag $tag exists."
	fi
	local latest
	latest=$(latest_semver_tag)
	if [ -n "$latest" ] && ! semver_gt "$tag" "$latest"; then
		die "the tag $tag is not greater than the latest tag $latest."
	fi

	git tag -a "$tag" -m "Release $tag"
	echo "release-tag: made $tag at ${head:0:12}${latest:+ (previous: $latest)}."
	if [ "$push" -eq 1 ]; then
		git push --quiet "$remote" "refs/tags/$tag"
		echo "release-tag: pushed $tag. The release module now builds the release."
	else
		echo "release-tag: push it with: git push $remote refs/tags/$tag"
	fi
}

main "$@"
