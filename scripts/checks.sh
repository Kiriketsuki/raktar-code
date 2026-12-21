#!/usr/bin/env bash
# Runs the kTemplate checks. A person, an agent and the CI module run the same
# command: bash scripts/checks.sh all. A repo made from the template replaces
# this file with its own checks.
#
# Modes:
#   all   the shell tests in test/ci/ and the node tests of the ktemplate CLI
#   ci    the shell tests in test/ci/ only
#   node  the node tests of the ktemplate CLI only

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

run_node() {
	if [ ! -d "$root/test/small" ]; then
		echo "checks: no test/small, so the node tests skip."
		return 0
	fi
	(cd "$root" && node --test test/small/*.test.mjs test/medium/*.test.mjs)
}

case "${1:-all}" in
all)
	status=0
	bash "$root/test/ci/run.sh" || status=1
	run_node || status=1
	exit "$status"
	;;
ci) bash "$root/test/ci/run.sh" ;;
node) run_node ;;
*)
	echo "checks: unknown mode ${1}. Use: all, ci or node" >&2
	exit 2
	;;
esac
