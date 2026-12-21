#!/usr/bin/env bash
# Installs and removes the CI modules of a repo. Each module is one thin caller
# in .github/workflows/ that calls a reusable workflow in Kiriketsuki/kTemplate.
# A module that is off has no file in .github/workflows/, so it starts no run
# and spends no runner minutes. The installed callers are the only state.
#
# Usage:
#   scripts/ci-modules.sh list
#   scripts/ci-modules.sh enable MODULE... [--ref REF] [--self]
#   scripts/ci-modules.sh disable MODULE...
#   scripts/ci-modules.sh init [MODULE...] [--ref REF]
#   scripts/ci-modules.sh check [--ref REF] [--self]
#
# Modules: ci, release, ste-lint, docker, npm, visual-explainer, and the legacy
# issue-branch-handler. init removes every caller and the reusable library
# copy that a repo made from the template holds, then installs the modules it
# names (default: ci release).
#
# --ref REF   The kTemplate ref that callers pin. Default: $KTEMPLATE_REF, else main.
# --self      Call the reusable workflows by ./ path. kTemplate itself uses it.
#             The default is --self when origin is Kiriketsuki/kTemplate.

set -euo pipefail

readonly MODULES="ci release ste-lint docker npm visual-explainer issue-branch-handler"
readonly UPSTREAM="Kiriketsuki/kTemplate"
readonly PLACEHOLDER="@KTEMPLATE_REF"

ROOT=$(git rev-parse --show-toplevel 2>/dev/null) || {
	echo "ci-modules: run this inside a git repo." >&2
	exit 2
}
TEMPLATES="${CI_TEMPLATES_DIR:-$ROOT/.github/ci-templates}"
WORKFLOWS="$ROOT/.github/workflows"

die() {
	echo "ci-modules: $*" >&2
	exit 2
}

is_module() {
	case " $MODULES " in *" $1 "*) return 0 ;; esac
	return 1
}

is_self() {
	local url
	url=$(git -C "$ROOT" remote get-url origin 2>/dev/null || true)
	case "$url" in
	*[:/]"$UPSTREAM" | *[:/]"$UPSTREAM".git) return 0 ;;
	esac
	return 1
}

# render prints the caller of one module. In self mode a caller uses the ./
# path. Otherwise it pins the upstream repo at REF.
render() {
	local module="$1" ref="$2" self="$3" src="$TEMPLATES/$1.yml"
	[ -f "$src" ] || die "no template for module $module at $src."
	if [ "$self" -eq 1 ]; then
		sed "s#${UPSTREAM}/\\.github/workflows/\\([A-Za-z0-9._-]*\\)${PLACEHOLDER}#./.github/workflows/\\1#" "$src"
	else
		sed "s#${PLACEHOLDER}#@${ref}#" "$src"
	fi
}

cmd_list() {
	local module state
	for module in $MODULES; do
		state=off
		[ -f "$WORKFLOWS/$module.yml" ] && state=on
		printf '%-18s %s\n' "$module" "$state"
	done
}

cmd_enable() {
	local ref="$1" self="$2"
	shift 2
	[ $# -gt 0 ] || die "name at least one module: $MODULES."
	mkdir -p "$WORKFLOWS"
	local module
	for module in "$@"; do
		is_module "$module" || die "unknown module $module. Modules: $MODULES."
		render "$module" "$ref" "$self" >"$WORKFLOWS/$module.yml"
		echo "enabled $module"
	done
}

cmd_disable() {
	[ $# -gt 0 ] || die "name at least one module: $MODULES."
	local module
	for module in "$@"; do
		is_module "$module" || die "unknown module $module. Modules: $MODULES."
		rm -f "$WORKFLOWS/$module.yml"
		echo "disabled $module"
	done
}

cmd_init() {
	local ref="$1" self="$2"
	shift 2
	local modules=("$@")
	[ ${#modules[@]} -gt 0 ] || modules=(ci release)
	local module
	for module in "${modules[@]}"; do
		is_module "$module" || die "unknown module $module. Modules: $MODULES."
	done
	for module in $MODULES; do
		rm -f "$WORKFLOWS/$module.yml"
	done
	# A repo made from the template calls the library in kTemplate, so its
	# own copy of the library is dead weight.
	if [ "$self" -eq 0 ]; then
		rm -f "$WORKFLOWS"/reusable-*.yml
	fi
	cmd_enable "$ref" "$self" "${modules[@]}"
}

# cmd_check fails when an installed caller differs from its template render.
cmd_check() {
	local ref="$1" self="$2" module bad=0
	local pinned
	for module in $MODULES; do
		[ -f "$WORKFLOWS/$module.yml" ] || continue
		# A caller keeps the ref it pins, so check compares it at that ref.
		pinned=$(sed -n "s#.*${UPSTREAM}/\.github/workflows/[A-Za-z0-9._-]*@\([A-Za-z0-9._/-]*\).*#\1#p" "$WORKFLOWS/$module.yml" | head -n 1)
		if ! render "$module" "${pinned:-$ref}" "$self" | cmp -s - "$WORKFLOWS/$module.yml"; then
			echo "ci-modules: $module.yml differs from .github/ci-templates/$module.yml. Run: scripts/ci-modules.sh enable $module" >&2
			bad=1
		fi
	done
	[ "$bad" -eq 0 ] && echo "ci-modules: every installed caller matches its template."
	return "$bad"
}

main() {
	[ $# -gt 0 ] || die "give a command: list, enable, disable, init or check."
	local cmd="$1"
	shift
	local ref="${KTEMPLATE_REF:-main}" self=0 args=()
	is_self && self=1
	while [ $# -gt 0 ]; do
		case "$1" in
		--ref) ref="${2-}"; shift 2 ;;
		--self) self=1; shift ;;
		--no-self) self=0; shift ;;
		-h | --help) sed -n '2,/^$/{s/^# \{0,1\}//;p;}' "$0"; exit 0 ;;
		-*) die "unknown option $1." ;;
		*) args+=("$1"); shift ;;
		esac
	done
	case "$ref" in
	'' | *[!A-Za-z0-9._/-]*) die "the ref '$ref' is not a valid git ref." ;;
	esac
	case "$cmd" in
	list) cmd_list ;;
	enable) cmd_enable "$ref" "$self" ${args[@]+"${args[@]}"} ;;
	disable) cmd_disable ${args[@]+"${args[@]}"} ;;
	init) cmd_init "$ref" "$self" ${args[@]+"${args[@]}"} ;;
	check) cmd_check "$ref" "$self" ;;
	-h | --help) sed -n '2,/^$/{s/^# \{0,1\}//;p;}' "$0" ;;
	*) die "unknown command $cmd." ;;
	esac
}

main "$@"
