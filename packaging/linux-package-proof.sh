#!/usr/bin/env bash
set -euo pipefail

script=$(dirname -- "${BASH_SOURCE[0]}")/linux_package_proof.py
for python in python3 python; do
    if command -v "$python" >/dev/null; then
        exec "$python" -E -s -B "$script" "$@"
    fi
done
prefix=proof_error
if [[ ${1-} == verify-package ]]; then
    prefix=verify_error
fi
printf '%s=The Linux proof requires Python 3.10 or later.\n' "$prefix" >&2
exit 1
