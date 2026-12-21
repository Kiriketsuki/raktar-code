#!/usr/bin/env bash
# Runs every CI test file in test/ci/ and fails when one fails.
# The tests need bash, git, node and jq. lint_test.sh also needs actionlint and
# the shellcheck tool. Set ACTIONLINT to the actionlint path when it is not on PATH.

set -uo pipefail

dir=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$dir/../.." && pwd)
status=0

# A repo made from the template calls the library in kTemplate and has no copy
# after scripts/ci-modules.sh init. The tests of the library then skip, and the
# tests of the scripts that the repo keeps still run.
library_tests=" ci_modules_test flows_test lint_test publish_test ste_lint_test "
has_library=1
[ -f "$root/.github/workflows/reusable-checks.yml" ] || has_library=0

for t in "$dir"/*_test.sh; do
	name=$(basename "$t" .sh)
	case "$library_tests" in
	*" $name "*)
		if [ "$has_library" -eq 0 ]; then
			echo "$name: skipped, because this repo has no reusable library"
			echo
			continue
		fi
		;;
	esac
	if ! bash "$t"; then
		status=1
	fi
	echo
done
if [ "$status" -eq 0 ]; then
	echo "test/ci: all files passed"
else
	echo "test/ci: a file failed" >&2
fi
exit "$status"
