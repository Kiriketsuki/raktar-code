#!/usr/bin/env bash
# Shared helpers for the CI tests. Each test file sources this file.

set -euo pipefail

REPO_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
export REPO_ROOT
FAILS=0
PASSES=0

pass() {
	PASSES=$((PASSES + 1))
	printf '  ok   %s\n' "$1"
}

fail() {
	FAILS=$((FAILS + 1))
	printf '  FAIL %s\n' "$1" >&2
	[ $# -lt 2 ] || printf '       %s\n' "$2" >&2
}

# assert_eq NAME WANT GOT
assert_eq() {
	if [ "$2" = "$3" ]; then pass "$1"; else fail "$1" "want [$2] got [$3]"; fi
}

# assert_ok NAME CMD... passes when the command exits 0.
assert_ok() {
	local name="$1" out
	shift
	if out=$("$@" 2>&1); then pass "$name"; else fail "$name" "$out"; fi
}

# assert_fails NAME CMD... passes when the command exits non-zero.
assert_fails() {
	local name="$1" out
	shift
	if out=$("$@" 2>&1); then fail "$name" "the command passed: $out"; else pass "$name"; fi
}

# TMP_ROOT holds every temp dir of one test file. The parent shell makes it,
# so the EXIT trap removes it even when mktemp_dir runs in a subshell.
TMP_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/ktemplate-ci.XXXXXX")
trap 'rm -rf "$TMP_ROOT"' EXIT

# mktemp_dir makes a temp dir under TMP_ROOT.
mktemp_dir() {
	mktemp -d "$TMP_ROOT/d.XXXXXX"
}

# new_repo DIR makes a repo with one commit on main and a bare origin.
new_repo() {
	local dir="$1"
	git init --quiet --bare -b main "$dir/origin.git"
	git init --quiet -b main "$dir/work"
	(
		cd "$dir/work"
		git config user.name "ci test"
		git config user.email "ci@example.invalid"
		git config commit.gpgsign false
		git config tag.gpgsign false
		git remote add origin "$dir/origin.git"
		echo seed >README.md
		git add README.md
		git commit --quiet -m "chore: seed"
		git push --quiet -u origin main
	)
}

# extract_run FILE STEP prints the run block of the step named STEP, with the
# block indent removed. It reads plain block scalars (run: |) only.
extract_run() {
	awk -v step="$2" '
		function indent(s) { match(s, /^ */); return RLENGTH }
		!found && $0 ~ "- name: " step "$" { found = 1; next }
		found && !inrun && $0 ~ /^ *run: \|/ { inrun = 1; base = -1; next }
		found && !inrun && $0 ~ /^ *- name: / { exit }
		inrun {
			if ($0 ~ /^[ \t]*$/) { print ""; next }
			if (base < 0) base = indent($0)
			if (indent($0) < base) exit
			print substr($0, base + 1)
		}
	' "$1"
}

# finish prints the totals and sets the exit status.
finish() {
	printf '%s: %d passed, %d failed\n' "$1" "$PASSES" "$FAILS"
	[ "$FAILS" -eq 0 ]
}
