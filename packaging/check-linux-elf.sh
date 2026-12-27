#!/usr/bin/env bash
set -euo pipefail

max_glibc=GLIBC_2.35
readelf=readelf
ldd=ldd
binaries=()
version='GLIBC_[0-9]+(\.[0-9]+)+'

usage() {
    printf '%s\n' 'Use check-linux-elf.sh [--max-glibc GLIBC_X.Y] [--readelf cmd] [--ldd cmd] <binary> ...' >&2
    exit 2
}

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

check_binary() {
    local bin=$1 highest links
    [[ $bin != -* ]] || bin="./$bin"
    [[ -f $bin && -r $bin ]] || fail "Cannot read $bin."
    if ! highest=$("$readelf" --version-info --wide "$bin" |
        grep -oE "$version" | sort -uV | tail -n 1); then
        fail "Cannot determine the GLIBC requirement for $bin."
    fi
    [[ -n $highest ]] || fail "Missing GLIBC requirement for $bin."
    if ! printf '%s\n' "$highest" "$max_glibc" | sort -VC; then
        fail "$bin requires $highest, above $max_glibc."
    fi
    if ! links=$("$ldd" "$bin" 2>&1); then
        fail "ldd failed for $bin. $links"
    fi
    [[ ! $links =~ not[[:space:]]+found ]] || fail "Missing dependency for $bin. $links"
    printf '%s requires %s. All dependencies resolved.\n' "$bin" "$highest"
}

while (( $# )); do
    case $1 in
        --max-glibc|--readelf|--ldd)
            [[ $# -ge 2 && -n $2 ]] || usage
            case $1 in
                --max-glibc) max_glibc=$2 ;;
                --readelf) readelf=$2 ;;
                --ldd) ldd=$2 ;;
            esac
            shift 2 ;;
        --) shift; binaries+=("$@"); break ;;
        -*) usage ;;
        *) binaries+=("$1"); shift ;;
    esac
done
[[ $max_glibc =~ ^$version$ && ${#binaries[@]} -gt 0 ]] || usage
export LC_ALL=C
for binary in "${binaries[@]}"; do
    check_binary "$binary"
done
