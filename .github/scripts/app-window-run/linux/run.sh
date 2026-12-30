#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=../../../../packaging/linux-package-ldd.sh
source "$SCRIPT_DIR/../../../../packaging/linux-package-ldd.sh"
# shellcheck source=common.sh
source "$SCRIPT_DIR/common.sh"
# shellcheck source=run_x11.sh
source "$SCRIPT_DIR/run_x11.sh"
# shellcheck source=run_x11_csd.sh
source "$SCRIPT_DIR/run_x11_csd.sh"
# shellcheck source=run_wayland.sh
source "$SCRIPT_DIR/run_wayland.sh"
# shellcheck source=run_wayland_max.sh
source "$SCRIPT_DIR/run_wayland_max.sh"
# shellcheck source=run_walk.sh
source "$SCRIPT_DIR/run_walk.sh"
# shellcheck source=run_fatal_startup.sh
source "$SCRIPT_DIR/run_fatal_startup.sh"
# shellcheck source=run_x11_held_key.sh
source "$SCRIPT_DIR/run_x11_held_key.sh"
# shellcheck source=run_quiet_wait.sh
source "$SCRIPT_DIR/run_quiet_wait.sh"

PROGRAMS_DIR="${APP_WINDOW_RUN_PROGRAMS_DIR:-}"
if [ -z "$PROGRAMS_DIR" ]; then
    printf 'APP_WINDOW_RUN_PROGRAMS_DIR is required.\n' >&2
    exit 1
fi

APP_BIN="$PROGRAMS_DIR/raktar"
SERVER_BIN="$PROGRAMS_DIR/raktar-server"
FAKE_AGENT_BIN="$PROGRAMS_DIR/raktar-fake-agent"
CHECK_VIEWS_BIN="$PROGRAMS_DIR/examples/window_picture_check"
LINUX_WALK_BIN="$PROGRAMS_DIR/examples/linux_walk"
if [ ! -x "$APP_BIN" ]; then
    printf 'Missing executable: %s\n' "$APP_BIN" >&2
    exit 1
fi
if [ ! -x "$SERVER_BIN" ]; then
    printf 'Missing executable: %s\n' "$SERVER_BIN" >&2
    exit 1
fi
if [ ! -x "$FAKE_AGENT_BIN" ]; then
    printf 'Missing executable: %s\n' "$FAKE_AGENT_BIN" >&2
    exit 1
fi
if [ ! -x "$CHECK_VIEWS_BIN" ]; then
    printf 'Missing executable: %s\n' "$CHECK_VIEWS_BIN" >&2
    exit 1
fi
if [ ! -x "$LINUX_WALK_BIN" ]; then
    printf 'Missing executable: %s\n' "$LINUX_WALK_BIN" >&2
    exit 1
fi
REAL_PROGRAMS_DIR="$(readlink -f "$PROGRAMS_DIR")"
REAL_APP_BIN="$(readlink -f "$APP_BIN")"
REAL_SERVER_BIN="$(readlink -f "$SERVER_BIN")"
REAL_FAKE_AGENT_BIN="$(readlink -f "$FAKE_AGENT_BIN")"

OUT_DIR="${APP_WINDOW_RUN_OUT_DIR:-${RUNNER_TEMP:-/tmp}/app-window-run-linux/artifact}"
WORK_ROOT="${RUNNER_TEMP:-/tmp}/app-window-run-linux/work"
LOG_DIR="$OUT_DIR/logs"
SUMMARY_PATH="$OUT_DIR/summary.md"
FAILURES_PATH="$WORK_ROOT/failures.txt"

rm -rf "$OUT_DIR" "$WORK_ROOT"
mkdir -p "$OUT_DIR" "$LOG_DIR" "$WORK_ROOT"
: > "$SUMMARY_PATH"
: > "$FAILURES_PATH"

trap cleanup_all EXIT INT TERM

summary_add '# App window run on Linux'
summary_add ''
summary_add "- Branch: ${GITHUB_REF_NAME:-local}"
summary_add "- Head SHA: ${GITHUB_SHA:-local}"
summary_add ''

collect_system_info "$APP_BIN"

x11_rc=0
if ! run_x11_session "$APP_BIN"; then
    x11_rc=1
fi
summary_add ''

x11_csd_rc=0
if ! run_x11_csd_session "$APP_BIN"; then
    x11_csd_rc=1
fi
summary_add ''

wayland_rc=0
if ! run_wayland_session "$APP_BIN"; then
    wayland_rc=1
fi
summary_add ''

x11_walk_rc=0
if ! run_x11_walk_session "$APP_BIN"; then
    x11_walk_rc=1
fi
summary_add ''

wayland_walk_rc=0
if ! run_wayland_walk_session "$APP_BIN"; then
    wayland_walk_rc=1
fi
summary_add ''

sway_second_start_rc=0
if ! run_sway_second_start_session "$APP_BIN"; then
    sway_second_start_rc=1
fi
summary_add ''

scale_rc=0
if ! run_linux_scale_sessions "$APP_BIN"; then
    scale_rc=1
fi
summary_add ''

fatal_rc=0
if ! run_fatal_startup_session "$APP_BIN"; then
    fatal_rc=1
fi
summary_add ''

x11_held_key_rc=0
if ! run_x11_held_key_proof "$APP_BIN"; then
    x11_held_key_rc=1
fi
summary_add ''

quiet_rc=0
if [ "${APP_WINDOW_RUN_QUIET_WAIT:-false}" = 'true' ]; then
    if ! run_quiet_wait_session "$APP_BIN"; then
        quiet_rc=1
    fi
else
    summary_add '- Quiet connection wait (305s): skipped (quiet_wait=false).'
fi
summary_add ''

token_leak_rc=0
if ! "$LINUX_WALK_BIN" check-token-leak \
    --token-dir "$WORK_ROOT/captured-tokens" \
    --scan-dir "$OUT_DIR" \
    --work-dir "$WORK_ROOT" \
    --summary-file "$SUMMARY_PATH" \
    --failures-file "$FAILURES_PATH"; then
    token_leak_rc=1
fi
rm -rf "$WORK_ROOT/captured-tokens"
summary_add ''

secret_rc=0
if ! scan_logs_for_secrets; then
    secret_rc=1
fi

summary_add '## Result'
if [ -s "$FAILURES_PATH" ]; then
    summary_add '- Overall: RED'
    while IFS= read -r line; do
        summary_add "- Failure: $line"
    done < "$FAILURES_PATH"
else
    summary_add '- Overall: GREEN'
fi

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    cat "$SUMMARY_PATH" >> "$GITHUB_STEP_SUMMARY"
fi

cat "$SUMMARY_PATH"

if [ "$x11_rc" -ne 0 ] || [ "$x11_csd_rc" -ne 0 ] || [ "$wayland_rc" -ne 0 ] || [ "$x11_walk_rc" -ne 0 ] || [ "$wayland_walk_rc" -ne 0 ] || [ "$sway_second_start_rc" -ne 0 ] || [ "$scale_rc" -ne 0 ] || [ "$fatal_rc" -ne 0 ] || [ "$x11_held_key_rc" -ne 0 ] || [ "$quiet_rc" -ne 0 ] || [ "$token_leak_rc" -ne 0 ] || [ "$secret_rc" -ne 0 ] || [ -s "$FAILURES_PATH" ]; then
    exit 1
fi
