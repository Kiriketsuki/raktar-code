#!/usr/bin/env bash
set -euo pipefail

# Checks shared library links and prints ldd version without early closed pipes.

ldd_first_line() {
    local text="$1"
    printf '%s\n' "${text%%$'\n'*}"
}

ldd_print_version() {
    local ldd_cmd="${LDD_CMD:-ldd}"
    local output=''
    if ! output="$("$ldd_cmd" --version)"; then
        printf 'Failed to read ldd version\n' >&2
        return 1
    fi
    ldd_first_line "$output"
}

ldd_check_binaries() {
    local ldd_cmd="${LDD_CMD:-ldd}"
    local output=''
    if [ "$#" -eq 0 ]; then
        printf 'No binaries passed to ldd_check_binaries\n' >&2
        return 1
    fi
    if ! output="$("$ldd_cmd" "$@")"; then
        if [ -n "$output" ]; then
            printf '%s\n' "$output" >&2
        fi
        printf 'ldd exited non-zero while checking shared libraries\n' >&2
        return 1
    fi
    if [[ "$output" == *'not found'* ]]; then
        grep -F 'not found' <<< "$output" >&2 || true
        printf 'Missing shared library after installing only the README runtime libraries\n' >&2
        return 1
    fi
    return 0
}
