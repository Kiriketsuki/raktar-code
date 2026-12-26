#!/usr/bin/env bash

# The proof containers have ldd but no build tools.
ldd_check_version() {
    local expected=$1 output line
    if ! output=$(LC_ALL=C ldd --version); then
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
    local shared='(libcrypto|libssl|aws[-_]?lc|raktar_aws_)[^[:space:]]*\.so'
    shift
    for bin in "$@"; do
        if ! links=$(LC_ALL=C "$cmd" "$bin" 2>&1); then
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
