#!/usr/bin/env bash
set -euo pipefail

script=$(dirname -- "${BASH_SOURCE[0]}")/check_assets.py
for python in python3 python; do
    if command -v "$python" >/dev/null; then
        exec "$python" -I -B "$script" "$@"
    fi
done
printf '%s\n' 'The packaging checks require Python 3.11 or later.' >&2
exit 1
