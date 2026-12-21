#!/usr/bin/env bash
# Runs the "Lint the PR title, body, commits and changed docs" step of
# reusable-ste-lint.yml from its real run block, with a stub for pr_lint.py.
# The test checks three things: each finding prints one ::error line with the
# place, the rule id and the text, the exit code follows the errors, and the
# PR text comes from the event file, not from the env.

# shellcheck source=test/ci/lib.sh
. "$(dirname "$0")/lib.sh"

echo "ste lint"

YML="$REPO_ROOT/.github/workflows/reusable-ste-lint.yml"
step=$(mktemp_dir)/step.sh
extract_run "$YML" "Lint the PR title, body, commits and changed docs" >"$step"
work=$(mktemp_dir)
mkdir -p "$work/.kilint/skills/writing/kilint/ci"
cp "$REPO_ROOT/test/helpers/pr_lint_stub.py" "$work/.kilint/skills/writing/kilint/ci/pr_lint.py"

# lint_step BODY [DOCS] prints the step output. The exit code of the step stays.
lint_step() {
	local event="$work/event.json" summary="$work/summary.md"
	jq -n --arg body "$1" '{pull_request: {title: "feat: x", body: $body}}' >"$event"
	: >"$summary"
	(cd "$work" && GITHUB_EVENT_PATH="$event" GITHUB_STEP_SUMMARY="$summary" \
		BASE_SHA=aaa HEAD_SHA=bbb STUB_DOCS="${2:-}" bash -e "$step") 2>&1
}

out=$(lint_step "I don't warn" 1) && code=0 || code=$?
assert_eq "an error finding fails the step" "1" "$code"
case "$out" in
*"::error title=STE lint::PR body line 3: WRD001 Do not use a contraction. -> do not"*) pass "a PR body error prints one ::error line with the place and the rule" ;;
*) fail "a PR body error prints one ::error line with the place and the rule" "$out" ;;
esac
case "$out" in
*"::error file=docs/a.md,line=7,col=2,title=STE lint::docs/a.md line 7: PUN002 No em-dash. 100%25 sure"*) pass "a file error names the file, and the text is escaped" ;;
*) fail "a file error names the file, and the text is escaped" "$out" ;;
esac
case "$out" in
*"::warning title=STE lint::commit abc1234 line 1: SEN001"*) pass "a warning prints as ::warning" ;;
*) fail "a warning prints as ::warning" "$out" ;;
esac
last=$(printf '%s\n' "$out" | tail -n 1)
case "$last" in
"::error title=STE lint::STE lint failed with 2 errors."*) pass "the last line counts the errors" ;;
*) fail "the last line counts the errors" "$last" ;;
esac
assert_eq "the step writes the job summary" "stub summary: 3 findings" "$(cat "$work/summary.md")"

out=$(lint_step "a clean body") && code=0 || code=$?
assert_eq "a clean PR passes the step" "0" "$code"
case "$out" in
*"::error"*) fail "a clean PR prints no ::error line" "$out" ;;
*) pass "a clean PR prints no ::error line" ;;
esac

# shellcheck disable=SC2016
if grep -q 'PR_BODY: \${{' "$YML"; then
	fail "the PR body stays out of the env block" "the workflow still passes PR_BODY through env"
else
	pass "the PR body stays out of the env block"
fi

finish "ste_lint_test"
