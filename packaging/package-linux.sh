#!/usr/bin/env bash
set -euo pipefail

here=$(dirname -- "${BASH_SOURCE[0]}")
args=("$@")
tag=()
while (( $# >= 2 )); do
    if [[ $1 == --tag ]]; then
        tag=("$1" "$2")
    fi
    shift 2
done
"$BASH" "$here/check-assets.sh" "${tag[@]}"

for python in python3 python; do
    if command -v "$python" >/dev/null; then
        exec "$python" -E -s -B "$here/package_archive.py" linux "${args[@]}"
    fi
done
printf '%s\n' 'The package command requires Python 3.11 or later.' >&2
exit 1
