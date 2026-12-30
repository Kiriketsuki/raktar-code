#!/usr/bin/env bash
set -euo pipefail

script_dir=$(dirname "${BASH_SOURCE[0]}")
source "$script_dir/linux-package-ldd.sh"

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
    local bin=$1 info versions name highest
    [[ $bin != -* ]] || bin="./$bin"
    [[ -f $bin && -r $bin ]] || fail "Cannot read $bin."
    if ! info=$(linux_tool_stdout "$readelf" --version-info --wide "$bin"); then
        fail "Cannot determine the GLIBC requirement for $bin."
    fi
    # Check whole names so a malformed requirement cannot pass as its numeric prefix.
    if ! versions=$(grep -oE 'GLIBC_[^()[:space:]]*' <<< "$info" | sort -uV); then
        fail "Missing GLIBC requirement for $bin."
    fi
    while IFS= read -r name; do
        [[ $name =~ ^$version$ ]] || fail "Invalid GLIBC requirement for $bin: $name."
    done <<< "$versions"
    highest=${versions##*$'\n'}
    if ! sort -VC <<< "$highest"$'\n'"$max_glibc"; then
        fail "$bin requires $highest, above $max_glibc."
    fi
    ldd_check_binaries "$ldd" "$bin" || exit 1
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
