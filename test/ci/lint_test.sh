#!/usr/bin/env bash
# Lints the workflows, the caller templates and the shell scripts.
#   1. actionlint on .github/workflows plus each caller template, with the
#      library refs made local so actionlint checks the with: inputs,
#   2. shellcheck on scripts/*.sh and test/ci/*.sh.
# actionlint runs shellcheck on each run block when shellcheck is on PATH.

# shellcheck source=test/ci/lib.sh
. "$(dirname "$0")/lib.sh"

echo "lint"

ACTIONLINT="${ACTIONLINT:-actionlint}"
if ! command -v "$ACTIONLINT" >/dev/null 2>&1; then
	fail "actionlint is on PATH" "install it, or set ACTIONLINT to its path"
	finish "lint_test"
	exit 1
fi
if command -v shellcheck >/dev/null 2>&1; then
	pass "shellcheck is on PATH, so actionlint checks the run blocks"
else
	fail "shellcheck is on PATH" "without it, actionlint skips the run blocks"
fi

lint=$(mktemp_dir)
mkdir -p "$lint/.github/workflows"
cp -R "$REPO_ROOT/.github/actions" "$lint/.github/"
cp "$REPO_ROOT"/.github/workflows/*.yml "$lint/.github/workflows/"
for f in "$REPO_ROOT"/.github/ci-templates/*.yml; do
	sed 's#Kiriketsuki/kTemplate/\.github/workflows/\([A-Za-z0-9._-]*\)@KTEMPLATE_REF#./.github/workflows/\1#' \
		"$f" >"$lint/.github/workflows/template-$(basename "$f")"
done
assert_ok "actionlint passes on the workflows and the templates" \
	bash -c "cd '$lint' && git init --quiet && '$ACTIONLINT' -no-color"

if command -v shellcheck >/dev/null 2>&1; then
	assert_ok "shellcheck passes on the scripts and the tests" \
		bash -c "cd '$REPO_ROOT' && shellcheck -x scripts/*.sh test/ci/*.sh"
fi

finish "lint_test"
