#!/usr/bin/env bash
# Checks scripts/ci-modules.sh in a scratch consumer repo:
#   1. a module that is off adds no file to .github/workflows,
#   2. init removes the reusable library copy that the template carries,
#   3. each consumer caller pins Kiriketsuki/kTemplate at the given ref,
#   4. actionlint passes on every module mix, with the refs made local,
#   5. check finds a caller that drifts from its template.

# shellcheck source=test/ci/lib.sh
. "$(dirname "$0")/lib.sh"

echo "ci modules"

ALL="ci release ste-lint docker npm visual-explainer issue-branch-handler"
ACTIONLINT="${ACTIONLINT:-actionlint}"

# consumer DIR copies the template files a new repo gets into DIR.
consumer() {
	local dir="$1"
	git init --quiet -b main "$dir"
	git -C "$dir" remote add origin "https://github.com/example/consumer.git"
	mkdir -p "$dir/.github" "$dir/scripts"
	cp -R "$REPO_ROOT/.github/workflows" "$REPO_ROOT/.github/ci-templates" \
		"$REPO_ROOT/.github/actions" "$dir/.github/"
	cp "$REPO_ROOT/scripts/ci-modules.sh" "$dir/scripts/"
}

workflow_list() {
	(cd "$1/.github/workflows" 2>/dev/null && find . -maxdepth 1 -name '*.yml' | sed 's#^\./##' | sort | tr '\n' ' ')
}

expected_list() {
	local m out=""
	for m in "$@"; do out="$out$m.yml"$'\n'; done
	printf '%s' "$out" | sed '/^$/d' | sort | tr '\n' ' '
}

# lint_local DIR lints the consumer callers with the refs turned into ./ paths
# and the library beside them. actionlint does not read a remote reusable
# workflow, so only this form checks the with: inputs against the library.
lint_local() {
	local dir="$1" lint
	lint=$(mktemp_dir)
	mkdir -p "$lint/.github/workflows"
	cp "$REPO_ROOT"/.github/workflows/reusable-*.yml "$lint/.github/workflows/"
	cp -R "$REPO_ROOT/.github/actions" "$lint/.github/"
	local f
	for f in "$dir"/.github/workflows/*.yml; do
		[ -e "$f" ] || continue
		sed 's#Kiriketsuki/kTemplate/\.github/workflows/\([A-Za-z0-9._-]*\)@[A-Za-z0-9._/-]*#./.github/workflows/\1#' \
			"$f" >"$lint/.github/workflows/$(basename "$f")"
	done
	(cd "$lint" && git init --quiet && "$ACTIONLINT" -no-color)
}

run_mix() {
	local label="$1"
	shift
	local dir
	dir=$(mktemp_dir)/repo
	consumer "$dir"
	(cd "$dir" && bash scripts/ci-modules.sh init --ref v1 "$@" >/dev/null)
	local want=("$@")
	[ $# -gt 0 ] || want=(ci release)
	assert_eq "$label: workflows hold only the enabled callers" \
		"$(expected_list "${want[@]}")" "$(workflow_list "$dir")"
	assert_ok "$label: actionlint passes" lint_local "$dir"
	if grep -l 'uses: \./\.github/workflows' "$dir"/.github/workflows/*.yml >/dev/null 2>&1; then
		fail "$label: no consumer caller uses a ./ library path"
	else
		pass "$label: no consumer caller uses a ./ library path"
	fi
}

run_mix "default init"
for m in $ALL; do
	run_mix "only $m" "$m"
done
# shellcheck disable=SC2086
run_mix "all modules" $ALL

dir=$(mktemp_dir)/repo
consumer "$dir"
(cd "$dir" && bash scripts/ci-modules.sh init --ref v1 ci docker >/dev/null)
assert_eq "a consumer caller pins the ref" \
	"uses: Kiriketsuki/kTemplate/.github/workflows/reusable-checks.yml@v1" \
	"$(grep -o 'uses: .*' "$dir/.github/workflows/ci.yml")"
assert_ok "check passes on fresh callers" bash -c "cd '$dir' && bash scripts/ci-modules.sh check"
echo "# drift" >>"$dir/.github/workflows/docker.yml"
assert_fails "check finds a drifted caller" bash -c "cd '$dir' && bash scripts/ci-modules.sh check"
(cd "$dir" && bash scripts/ci-modules.sh disable docker >/dev/null)
assert_eq "disable removes the caller" "$(expected_list ci)" "$(workflow_list "$dir")"
assert_fails "enable refuses an unknown module" bash -c "cd '$dir' && bash scripts/ci-modules.sh enable harness"
assert_fails "init refuses a bad ref" bash -c "cd '$dir' && bash scripts/ci-modules.sh init --ref 'v1;rm' ci"

# A full template copy: every tracked file, as GitHub copies it. After init,
# its own check command must pass, so the default ci module stays green.
full=$(mktemp_dir)/full
mkdir -p "$full"
(cd "$REPO_ROOT" && git ls-files -z --cached --others --exclude-standard | tar --null -T - -cf -) | tar -xf - -C "$full"
git -C "$full" init --quiet -b main
git -C "$full" remote add origin "https://github.com/example/consumer.git"
(cd "$full" && bash scripts/ci-modules.sh init --ref v1 >/dev/null)
assert_eq "full copy: init leaves only ci and release" "$(expected_list ci release)" "$(workflow_list "$full")"
assert_ok "full copy: scripts/checks.sh all passes after init" bash -c "cd '$full' && bash scripts/checks.sh all"

assert_ok "kTemplate callers match their templates" bash -c "cd '$REPO_ROOT' && bash scripts/ci-modules.sh check --self"

finish "ci_modules_test"
