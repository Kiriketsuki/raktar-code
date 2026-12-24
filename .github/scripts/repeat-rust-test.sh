#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "Usage: repeat-rust-test.sh <crate> <test_target> <repeat_count>" >&2
  exit 1
fi

crate="$1"
test_target="$2"
repeat_count="$3"

if [[ ! "$crate" =~ ^[A-Za-z0-9_-]+$ ]]; then
  echo "Invalid crate name: $crate" >&2
  exit 1
fi

if [[ ! "$repeat_count" =~ ^[0-9]+$ ]] || [ "$repeat_count" -lt 1 ]; then
  echo "Invalid repeat count: $repeat_count" >&2
  exit 1
fi

target_name="$test_target"
filter=""
if [[ "$test_target" == *:* ]]; then
  target_name="${test_target%%:*}"
  filter="${test_target#*:}"
  if [ -z "$filter" ] || [[ ! "$filter" =~ ^[A-Za-z0-9_:-]+$ ]]; then
    echo "Invalid test filter: $filter" >&2
    exit 1
  fi
fi

if [[ ! "$target_name" =~ ^[A-Za-z0-9_-]+$ ]]; then
  echo "Invalid test target name: $target_name" >&2
  exit 1
fi

cargo_args=(test --no-run -p "$crate")
if [ "$target_name" = "lib" ]; then
  cargo_args+=(--lib)
else
  cargo_args+=(--test "$target_name")
fi
cargo_args+=(--message-format=json)

echo "Building once: cargo ${cargo_args[*]}"
json_out="$(cargo "${cargo_args[@]}")"

if [ "$target_name" = "lib" ]; then
  executable="$(printf '%s\n' "$json_out" | jq -r 'select(.reason == "compiler-artifact" and .profile.test == true and .executable != null and (.target.kind | index("lib") != null)) | .executable' | tail -n 1)"
else
  executable="$(printf '%s\n' "$json_out" | jq -r --arg target "$target_name" 'select(.reason == "compiler-artifact" and .profile.test == true and .executable != null and .target.name == $target) | .executable' | tail -n 1)"
fi

if [ -z "$executable" ] || [ ! -x "$executable" ]; then
  echo "Test executable not found for crate $crate target $target_name" >&2
  exit 1
fi

run_args=()
if [ -n "$filter" ]; then
  run_args+=("$filter")
fi

list_out="$("$executable" "${run_args[@]}" --list)"
matched="$(printf '%s\n' "$list_out" | grep -c ': test$' || true)"
if [ "$matched" -lt 1 ]; then
  echo "No tests matched target $test_target in crate $crate" >&2
  exit 1
fi
echo "Matched $matched test(s) in $executable"

for ((i = 1; i <= repeat_count; i++)); do
  echo "=== Run $i/$repeat_count ($crate $test_target) ==="
  "$executable" "${run_args[@]}"
done

echo "Passed $repeat_count/$repeat_count runs of $crate $test_target"
