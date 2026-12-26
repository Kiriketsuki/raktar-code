#!/usr/bin/env bash

clang_major() {
    local version
    if ! version=$(clang -dumpversion); then
        printf 'Cannot read the Clang version.\n' >&2
        return 1
    fi
    if [[ ! $version =~ ^[1-9][0-9]*(\.[0-9]+)*$ ]]; then
        printf 'Invalid Clang version: %s\n' "$version" >&2
        return 1
    fi
    printf '%s\n' "${version%%.*}"
}

check_linux_clang() {
    local major banner swift toolchain
    major=$(clang_major) || return 1
    # The Swift toolchain includes a recent Clang on Ubuntu 22.04.
    if [[ ${1:-} == --allow-swift ]] && [ "$major" -lt 16 ]; then
        swift=$(command -v swiftc) || return 1
        swift=$(readlink -f "$swift") || return 1
        toolchain=${swift%/*}
        export PATH="$toolchain:$PATH"
        printf '%s\n' "$toolchain" >> "$GITHUB_PATH" || return 1
        major=$(clang_major) || return 1
    fi
    if ! [ "$major" -ge 16 ]; then
        printf 'Blood needs Clang 16 or later.\n' >&2
        return 1
    fi
    if ! banner=$(clang --version) || [[ -z $banner ]]; then
        printf 'Cannot read the Clang banner.\n' >&2
        return 1
    fi
    printf '%s\n' "${banner%%$'\n'*}"
}
