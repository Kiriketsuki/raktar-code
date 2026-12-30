#!/usr/bin/env bash
set -euo pipefail

source packaging/linux-package-ldd.sh
source .github/scripts/check-linux-clang.sh

expect_failure() {
    local reason=$1 report status=0
    shift
    report=$("$@" 2>&1) || status=$?
    if [[ $status != 1 || $report != *"$reason"* ]]; then
        printf 'Expected "%s" with status 1. Got %s: %.300s\n' "$reason" "$status" "$report" >&2
        exit 1
    fi
    printf 'PASS: %s (status 1)\n' "$reason"
}

# A reader that stops at the first match leaves more than a pipe buffer unread.
padding() {
    printf '%262144s\n' ''
}

ldd() {
    printf '%s' "${ldd_stderr-}" >&2
    case "$1" in
        --version) printf 'ldd (Ubuntu GLIBC 2.35-0ubuntu3) %s\n' "${runtime-2.35}" ;;
        missing) printf 'libmissing.so.1 => not found\n' ;;
        stderr) printf 'libmissing.so.1 => not found\n' >&2 ;;
        failed) printf 'libc.so.6 => /lib/libc.so.6\n'; return 7 ;;
        empty) return 0 ;;
        clean) printf 'libc.so.6 => /lib/libc.so.6\n' ;;
        *) printf '%s => /lib/%s\n' "$1" "$1" ;;
    esac
    padding
    return "${ldd_status-0}"
}

ldd_check_binaries ldd clean > /dev/null
printf 'PASS: clean dependencies with 262144 trailing bytes\n'
expect_failure 'No binaries to check' ldd_check_binaries ldd
expect_failure 'Missing dependency for missing' ldd_check_binaries ldd clean missing clean
expect_failure 'libmissing.so.1 => not found' ldd_check_binaries ldd stderr
expect_failure 'ldd failed for failed' ldd_check_binaries ldd failed
expect_failure 'Empty ldd output' ldd_check_binaries ldd empty
ldd_stderr='ldd: error: cannot inspect binary' \
    expect_failure 'ldd: error: cannot inspect binary' ldd_check_binaries ldd empty
ldd_stderr='ldd: warning: partial result' \
    expect_failure 'ldd: warning: partial result' ldd_check_binaries ldd clean
ldd_stderr=$'\n' expect_failure 'ldd failed for clean' ldd_check_binaries ldd clean
for lib in libcrypto.so.3 libssl.so ssl.so.3 crypto.so.3 libAWS-LC.so.1 libraktar_aws_crypto.so SSL-3.dll; do
    expect_failure "Shared crypto dependency for $lib" ldd_check_binaries ldd "$lib"
done
ldd_check_binaries ldd mylibcrypto.so.3 libssl.software > /dev/null
printf 'PASS: similar names outside the shared library pattern\n'

line=$(ldd_check_version 2.35)
[[ $line == 'ldd (Ubuntu GLIBC 2.35-0ubuntu3) 2.35' ]]
printf 'PASS: %s with 262144 trailing bytes\n' "$line"
runtime=2.36 expect_failure 'Expected glibc 2.35' ldd_check_version 2.35
runtime=2.350 expect_failure 'Expected glibc 2.35' ldd_check_version 2.35
runtime='' expect_failure 'Expected glibc 2.35' ldd_check_version 2.35
ldd_status=7 expect_failure 'Cannot read the ldd version' ldd_check_version 2.35
ldd_stderr='ldd: warning: version unavailable' \
    expect_failure 'ldd: warning: version unavailable' ldd_check_version 2.35

fake_readelf() {
    printf 'GLIBC_%s GLIBC_2.35 GLIBC_2.9\n' "${requirement-2.35}"
    padding
    printf '%s' "${readelf_stderr-}" >&2
    return "${readelf_status-0}"
}

fake_server_links() {
    local lib=${server_lib-libc.so.6}
    printf '%s => /lib/%s\n' "$lib" "$lib"
    padding
}

export -f fake_readelf fake_server_links padding
elf=(bash packaging/check-linux-elf.sh --readelf fake_readelf --ldd fake_server_links "$0")
"${elf[@]}" > /dev/null
printf 'PASS: complete ELF check at the GLIBC 2.35 ceiling\n'
server_lib=libssl.so.3 expect_failure "Shared crypto dependency for $0" "${elf[@]}"
readelf_stderr='readelf: error: incomplete version information' \
    expect_failure 'readelf: error: incomplete version information' "${elf[@]}"
requirement=2.36 expect_failure 'requires GLIBC_2.36, above GLIBC_2.35' "${elf[@]}"
requirement=2.35.1 expect_failure 'requires GLIBC_2.35.1, above GLIBC_2.35' "${elf[@]}"
requirement=2.35bad expect_failure 'Invalid GLIBC requirement' "${elf[@]}"
readelf_status=7 expect_failure 'Cannot determine the GLIBC requirement' "${elf[@]}"

clang() {
    if [[ $1 == -dumpversion ]]; then
        printf '%s\n' "${dump-16.0.0}"
        return "${dump_status-0}"
    fi
    printf 'Ubuntu clang version 16.0.0\n'
    padding
    return "${clang_status-0}"
}

line=$(check_linux_clang)
[[ $line == 'Ubuntu clang version 16.0.0' ]]
printf 'PASS: %s with 262144 trailing bytes\n' "$line"
dump=15.0.0 expect_failure 'Blood needs Clang 16 or later' check_linux_clang
dump=16.bad expect_failure 'Invalid Clang version' check_linux_clang
dump='' expect_failure 'Invalid Clang version' check_linux_clang
dump_status=7 expect_failure 'Cannot read the Clang version' check_linux_clang
clang_status=7 expect_failure 'Cannot read the Clang banner' check_linux_clang
