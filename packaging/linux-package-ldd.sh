#!/usr/bin/env bash

# Command substitution strips trailing newlines. Check the file for any stderr byte.
# A subshell protects the cleanup trap in the window runner.
linux_tool_stdout() (
    local diagnostics status=0
    diagnostics=$(mktemp) || exit 1
    trap 'rm -f -- "$diagnostics" || exit 1' EXIT
    LC_ALL=C "$@" 2>"$diagnostics" || status=$?
    if [[ -s $diagnostics ]]; then
        cat -- "$diagnostics" >&2
        exit 1
    fi
    exit "$status"
)

# The proof containers have ldd but no build tools.
ldd_check_version() {
    local expected=$1 output line
    if ! output=$(linux_tool_stdout ldd --version); then
        printf 'Cannot read the ldd version.\n' >&2
        return 1
    fi
    line=${output%%$'\n'*}
    if [[ $line != "ldd (Ubuntu GLIBC "*") $expected" && $line != "ldd (GNU libc) $expected" ]]; then
        printf 'Expected glibc %s. Got %s.\n' "$expected" "$line" >&2
        return 1
    fi
    printf '%s\n' "$line"
}

ldd_check_binaries() {
    if (( $# < 2 )); then
        printf 'No binaries to check.\n' >&2
        return 1
    fi
    local cmd=$1 bin links
    # Match the library names and word boundaries in raktar_crypto/bootstrap.py.
    local shared='(^|[^[:alnum:]_])(lib)?(crypto|ssl|aws[-_]?lc|raktar_aws_)[^[:space:]]*\.(so|dll)([^[:alnum:]_]|$)'
    shift
    for bin in "$@"; do
        if ! links=$(linux_tool_stdout "$cmd" "$bin"); then
            printf 'ldd failed for %s.\n%s\n' "$bin" "$links" >&2
            return 1
        fi
        if [[ ! $links =~ [^[:space:]] ]]; then
            printf 'Empty ldd output for %s.\n' "$bin" >&2
            return 1
        fi
        if [[ $links =~ not[[:space:]]+found ]]; then
            printf 'Missing dependency for %s.\n%s\n' "$bin" "$links" >&2
            return 1
        fi
        if [[ ${links,,} =~ $shared ]]; then
            printf 'Shared crypto dependency for %s.\n%s\n' "$bin" "$links" >&2
            return 1
        fi
        printf '=== ldd %s ===\n%s\n' "$bin" "$links"
    done
}
