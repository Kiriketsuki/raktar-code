#!/usr/bin/env bash
set -euo pipefail

EXPECTED_TITLE='Raktar Code'
# Matches texts::APP_ID for X11 WM_CLASS and Wayland app_id.
EXPECTED_CLASS='raktar-code'
WINDOW_WAIT_SECONDS=60
WELCOME_VIEW_WAIT_SECONDS=25
HOME_VIEW_WAIT_SECONDS=15
SERVER_READY_WAIT_SECONDS=20
CLOSE_WAIT_SECONDS=15
POLL_INTERVAL='0.25'
SECRET_PATTERN='[0-9a-fA-F]{64}'

ACTIVE_APP_PID=''
ACTIVE_APP_SID=''
ACTIVE_WM_PID=''
ACTIVE_XVFB_PID=''
ACTIVE_SWAY_PID=''
ACTIVE_SWAY_SOCK=''

summary_add() {
    printf '%s\n' "$1" >> "$SUMMARY_PATH"
}

failure_add() {
    printf '%s\n' "$1" >> "$FAILURES_PATH"
}

first_line_of_cmd() {
    local output=''
    if ! output="$("$@" 2>&1)"; then
        printf 'unknown'
        return 0
    fi
    if [ -z "$output" ]; then
        printf 'unknown'
        return 0
    fi
    printf '%s' "${output%%$'\n'*}"
}

wait_for_process_exit() {
    local pid="$1"
    local max_seconds="$2"
    local elapsed=0
    local steps=$((max_seconds * 4))
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$pid" 2>/dev/null; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

terminate_pid_bounded() {
    local pid="${1:-}"
    local polite_seconds="${2:-5}"
    if [ -z "$pid" ]; then
        return 0
    fi
    if kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid" 2>/dev/null || true
        if ! wait_for_process_exit "$pid" "$polite_seconds"; then
            kill -KILL "$pid" 2>/dev/null || true
            wait_for_process_exit "$pid" 3 || true
        fi
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
        wait "$pid" 2>/dev/null || true
    fi
}

find_leftover_server_pids() {
    local app_sid="${1:-}"
    local real_server="${2:-}"
    local pids='' pid='' exe='' sid='' proc_dir=''
    for proc_dir in /proc/[0-9]*; do
        pid="${proc_dir#/proc/}"
        [ -r "$proc_dir/stat" ] || continue
        exe="$(readlink -f "$proc_dir/exe" 2>/dev/null || true)"
        if [ -n "$real_server" ] && [ "$exe" = "$real_server" ]; then
            pids="${pids} ${pid}"
            continue
        fi
        if [ -n "$app_sid" ]; then
            sid="$(awk -F') ' '{ split($NF, f, " "); print f[4] }' "$proc_dir/stat" 2>/dev/null || true)"
            if [ "$sid" = "$app_sid" ] && [ "$pid" != "$app_sid" ]; then
                pids="${pids} ${pid}"
            fi
        fi
    done
    printf '%s' "${pids# }"
}

terminate_leftover_servers() {
    local app_sid="${1:-}"
    local real_server="${2:-}"
    local pids='' pid=''
    pids="$(find_leftover_server_pids "$app_sid" "$real_server")"
    for pid in $pids; do
        terminate_pid_bounded "$pid" 3
    done
}

is_run_program_exe() {
    local exe="${1:-}"
    local programs_root="${REAL_PROGRAMS_DIR:-}"
    if [ -z "$exe" ] || [ -z "$programs_root" ]; then
        return 1
    fi
    case "$exe" in
        "$programs_root"/*) ;;
        *) return 1 ;;
    esac
    [ "$exe" = "${REAL_APP_BIN:-}" ] \
        || [ "$exe" = "${REAL_SERVER_BIN:-}" ] \
        || [ "$exe" = "${REAL_FAKE_AGENT_BIN:-}" ]
}

find_leftover_run_pids() {
    local app_sid="${1:-}"
    local pids='' pid='' exe='' sid='' state='' proc_dir=''
    for proc_dir in /proc/[0-9]*; do
        pid="${proc_dir#/proc/}"
        [ -r "$proc_dir/stat" ] || continue
        state="$(awk -F') ' '{ split($NF, f, " "); print f[1] }' "$proc_dir/stat" 2>/dev/null || true)"
        if [ "$state" = 'Z' ] || [ "$state" = 'X' ] || [ "$state" = 'x' ]; then
            continue
        fi
        exe="$(readlink -f "$proc_dir/exe" 2>/dev/null || true)"
        if is_run_program_exe "$exe"; then
            pids="${pids} ${pid}"
            continue
        fi
        if [ -n "$app_sid" ]; then
            sid="$(awk -F') ' '{ split($NF, f, " "); print f[4] }' "$proc_dir/stat" 2>/dev/null || true)"
            if [ "$sid" = "$app_sid" ] && [ "$pid" != "$app_sid" ]; then
                pids="${pids} ${pid}"
            fi
        fi
    done
    printf '%s' "${pids# }"
}

terminate_leftover_run_processes() {
    local app_sid="${1:-}"
    local pids='' pid=''
    pids="$(find_leftover_run_pids "$app_sid")"
    for pid in $pids; do
        terminate_pid_bounded "$pid" 3
    done
}

cleanup_all() {
    terminate_pid_bounded "$ACTIVE_APP_PID" 3
    terminate_leftover_run_processes "$ACTIVE_APP_SID"
    if [ -n "$ACTIVE_SWAY_SOCK" ] && [ -n "$ACTIVE_SWAY_PID" ]; then
        SWAYSOCK="$ACTIVE_SWAY_SOCK" swaymsg exit >/dev/null 2>&1 || true
    fi
    terminate_pid_bounded "$ACTIVE_SWAY_PID" 3
    terminate_pid_bounded "$ACTIVE_WM_PID" 3
    terminate_pid_bounded "$ACTIVE_XVFB_PID" 3
    ACTIVE_APP_PID=''
    ACTIVE_APP_SID=''
    ACTIVE_WM_PID=''
    ACTIVE_XVFB_PID=''
    ACTIVE_SWAY_PID=''
    ACTIVE_SWAY_SOCK=''
}

collect_system_info() {
    local app_bin="$1"
    {
        printf '=== ldd raktar ===\n'
        ldd "$app_bin" || true
    } > "$LOG_DIR/ldd.txt" 2>&1

    {
        printf '=== font requests ===\n'
        printf 'App UI font: chosen at start from installed families (fallback: GPUI .SystemUIFont)\n'
        printf 'App code font: chosen at start from installed families (fallback: theme.rs monospace)\n'
        printf '=== fc-match ===\n'
        printf 'IBM Plex Sans: '
        fc-match 'IBM Plex Sans' || true
        printf 'sans-serif: '
        fc-match 'sans-serif' || true
        printf 'monospace: '
        fc-match 'monospace' || true
        printf 'DejaVu Sans: '
        fc-match 'DejaVu Sans' || true
        printf 'CJK (:lang=zh): '
        fc-match ':lang=zh' || true
        printf 'emoji: '
        fc-match 'emoji' || true
        printf '=== installed families ===\n'
        fc-list : family | sort -u || true
    } > "$LOG_DIR/fonts.txt" 2>&1
}

collect_gpu_info() {
    local tag="$1"
    if command -v vulkaninfo >/dev/null 2>&1; then
        vulkaninfo --summary > "$LOG_DIR/${tag}-vulkaninfo.txt" 2>&1 || true
    else
        printf 'vulkaninfo not installed\n' > "$LOG_DIR/${tag}-vulkaninfo.txt"
    fi
    if command -v eglinfo >/dev/null 2>&1; then
        eglinfo > "$LOG_DIR/${tag}-eglinfo.txt" 2>&1 || true
    else
        printf 'eglinfo not installed\n' > "$LOG_DIR/${tag}-eglinfo.txt"
    fi
}

server_log_has_ready() {
    local data_dir="$1"
    local logs_dir="$data_dir/raktar-code/logs"
    if [ ! -d "$logs_dir" ]; then
        return 1
    fi
    grep -q -E '"event":"server_ready"|"message":"server is ready"' "$logs_dir"/server-log-*.log 2>/dev/null
}

wait_for_server_ready() {
    local data_dir="$1"
    local max_seconds="$2"
    local elapsed=0
    local steps=$((max_seconds * 4))
    while [ "$elapsed" -lt "$steps" ]; do
        if server_log_has_ready "$data_dir"; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

copy_server_logs() {
    local tag="$1"
    local data_dir="$2"
    local dest="$LOG_DIR/${tag}-server"
    mkdir -p "$dest"
    if [ -d "$data_dir/raktar-code/logs" ]; then
        cp -a "$data_dir/raktar-code/logs/." "$dest/" || true
    fi
}

check_app_logs_clean() {
    local tag="$1"
    local data_dir="$2"
    local stdout_log="$3"
    local stderr_log="$4"
    local out_log="$LOG_DIR/${tag}-log-check.txt"
    local files=("$stdout_log" "$stderr_log")
    local log_file=''
    if [ -d "$data_dir/raktar-code/logs" ]; then
        for log_file in "$data_dir/raktar-code/logs"/server-log-*.log; do
            if [ -f "$log_file" ]; then
                files+=("$log_file")
            fi
        done
    fi
    if ! "$CHECK_VIEWS_BIN" logs "${files[@]}" > "$out_log" 2>&1; then
        summary_add "- $tag log check failed ($(head -n 1 "$out_log"))."
        failure_add "$tag: app or server log contains an error window or panic."
        return 1
    fi
    return 0
}

verify_cross_view_rejection() {
    local tag="$1"
    local welcome_png="$2"
    local home_png="$3"
    local wx="$4" wy="$5" ww="$6" wh="$7"
    local ok=0
    if "$CHECK_VIEWS_BIN" home "$welcome_png" "$welcome_png" "$wx" "$wy" "$ww" "$wh" >/dev/null 2>&1; then
        failure_add "$tag: cross-check failed because welcome picture passed as home view."
        ok=1
    fi
    if "$CHECK_VIEWS_BIN" welcome "$home_png" "$wx" "$wy" "$ww" "$wh" >/dev/null 2>&1; then
        failure_add "$tag: cross-check failed because home picture passed as welcome view."
        ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        summary_add "- $tag cross-check passed (welcome fails as home, home fails as welcome)."
    fi
    return "$ok"
}

scan_logs_for_secrets() {
    local hits=''
    hits="$(grep -rnE "$SECRET_PATTERN" "$LOG_DIR" "$SUMMARY_PATH" 2>/dev/null | grep -v 'commit\|sha\|SHA' || true)"
    if [ -n "$hits" ]; then
        printf '%s\n' "$hits" > "$LOG_DIR/secret-scan-hits.txt"
        failure_add 'Secret scan found a 64-hex-character value in the run logs.'
        return 1
    fi
    return 0
}
