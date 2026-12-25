#!/usr/bin/env bash
set -euo pipefail

wayland_find_socket() {
    local runtime_dir="$1"
    local candidate=''
    for candidate in "$runtime_dir"/wayland-*; do
        if [ -S "$candidate" ]; then
            basename "$candidate"
            return 0
        fi
    done
    return 1
}

wayland_find_sway_sock() {
    local runtime_dir="$1"
    local candidate=''
    for candidate in "$runtime_dir"/sway-ipc.*.sock; do
        if [ -S "$candidate" ]; then
            printf '%s' "$candidate"
            return 0
        fi
    done
    return 1
}

wayland_wait_for_compositor() {
    local runtime_dir="$1"
    local sway_pid="$2"
    local tries=0
    local wl_sock='' ipc_sock=''
    while [ "$tries" -lt 60 ]; do
        if ! kill -0 "$sway_pid" 2>/dev/null; then
            return 2
        fi
        wl_sock="$(wayland_find_socket "$runtime_dir" || true)"
        ipc_sock="$(wayland_find_sway_sock "$runtime_dir" || true)"
        if [ -n "$wl_sock" ] && [ -n "$ipc_sock" ]; then
            if SWAYSOCK="$ipc_sock" swaymsg -t get_outputs >/dev/null 2>&1; then
                WAYLAND_SOCKET_NAME="$wl_sock"
                WAYLAND_SWAY_SOCK="$ipc_sock"
                return 0
            fi
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

wayland_find_window_node() {
    local ipc_sock="$1"
    local app_pid="$2"
    SWAYSOCK="$ipc_sock" swaymsg -t get_tree 2>/dev/null | jq -r --argjson pid "$app_pid" --arg title "$EXPECTED_TITLE" '
        .. | objects | select((.pid? == $pid or .name? == $title) and (.type? == "con" or .type? == "floating_con"))
        | "\(.id) \(.name // "")"
    ' | head -n 1 || true
}

wayland_wait_for_window() {
    local ipc_sock="$1"
    local app_pid="$2"
    local elapsed=0
    local steps=$((WINDOW_WAIT_SECONDS * 4))
    local found=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        found="$(wayland_find_window_node "$ipc_sock" "$app_pid")"
        if [ -n "$found" ]; then
            printf '%s' "$found"
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

wayland_capture_windows() {
    local ipc_sock="$1"
    {
        printf '=== swaymsg -t get_outputs ===\n'
        SWAYSOCK="$ipc_sock" swaymsg -t get_outputs 2>&1 || true
        printf '=== swaymsg -t get_tree ===\n'
        SWAYSOCK="$ipc_sock" swaymsg -t get_tree 2>&1 || true
    } > "$LOG_DIR/wayland-windows.txt"
}

wayland_take_screenshot() {
    local wl_runtime="$1"
    (
        unset DISPLAY
        export XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"
        grim "$OUT_DIR/wayland-screen.png"
    ) >"$LOG_DIR/wayland-grim.log" 2>&1 || true
}

wayland_check_opened_window() {
    local win_info="$1"
    local app_pid="$2"
    local wl_data="$3"
    local wl_runtime="$4"
    local app_rc=0 ok=0

    summary_add "- Window opened on Wayland: $win_info"
    sleep "$SETTLE_SECONDS"
    if wait_for_server_ready "$wl_data" "$SERVER_READY_EXTRA_SECONDS"; then
        summary_add '- Local server reported ready in Wayland run.'
    else
        summary_add '- Local server did not report ready in Wayland run.'
        failure_add 'Wayland: local server did not report ready.'
        ok=1
    fi
    wayland_capture_windows "$WAYLAND_SWAY_SOCK"
    wayland_take_screenshot "$wl_runtime"
    if check_picture_pixels "$OUT_DIR/wayland-screen.png" "$LOG_DIR/wayland-picture-stats.txt"; then
        summary_add "- Wayland picture check passed ($(head -n 1 "$LOG_DIR/wayland-picture-stats.txt"))."
    else
        summary_add "- Wayland picture check failed ($(head -n 1 "$LOG_DIR/wayland-picture-stats.txt"))."
        failure_add 'Wayland: picture is missing or of one colour only.'
        ok=1
    fi
    SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "[pid=$app_pid] kill" >/dev/null 2>&1 || true
    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        summary_add "- Wayland app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "Wayland: app exited with code $app_rc after close."
            ok=1
        fi
    else
        summary_add '- Wayland app did not close cleanly within the limit.'
        failure_add 'Wayland: app did not exit cleanly on window close.'
        kill -TERM "$app_pid" 2>/dev/null || true
        sleep 1
        kill -KILL "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
        ok=1
    fi
    return "$ok"
}

wayland_handle_missing_window() {
    local wait_rc="$1"
    local app_pid="$2"
    local wl_runtime="$3"
    local app_rc=0

    wayland_capture_windows "$WAYLAND_SWAY_SOCK"
    wayland_take_screenshot "$wl_runtime"
    if [ "$wait_rc" -eq 2 ]; then
        wait "$app_pid" || app_rc=$?
        summary_add "- Wayland app exited before opening a window (code $app_rc)."
        failure_add "Wayland: app exited with code $app_rc before opening a window."
    else
        summary_add "- Wayland window did not appear within $WINDOW_WAIT_SECONDS seconds."
        failure_add "Wayland: no window appeared within $WINDOW_WAIT_SECONDS seconds."
        kill -TERM "$app_pid" 2>/dev/null || true
        sleep 1
        kill -KILL "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
    fi
}

run_wayland_session() {
    local app_bin="$1"
    local wl_data="$WORK_ROOT/wayland-data"
    local wl_runtime="$WORK_ROOT/wayland-runtime"
    local sway_conf="$WORK_ROOT/sway.conf"
    local sway_pid='' app_pid='' win_info='' leftover=''
    local comp_rc=0 wait_rc=0 ok=0

    WAYLAND_SOCKET_NAME=''
    WAYLAND_SWAY_SOCK=''
    mkdir -p "$wl_data" "$wl_runtime"
    chmod 700 "$wl_runtime"
    printf 'output HEADLESS-1 resolution 1280x800\ndefault_border none\n' > "$sway_conf"
    summary_add '## Wayland run'

    (
        unset DISPLAY
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec sway -c "$sway_conf" -d
    ) >"$LOG_DIR/wayland-sway.log" 2>&1 &
    sway_pid=$!

    wayland_wait_for_compositor "$wl_runtime" "$sway_pid" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        summary_add "- Headless sway compositor did not become ready (rc=$comp_rc)."
        failure_add "Wayland: headless sway compositor did not start (rc=$comp_rc)."
        kill "$sway_pid" 2>/dev/null || true
        wait "$sway_pid" 2>/dev/null || true
        return 1
    fi
    summary_add "- Headless sway started on WAYLAND_DISPLAY=$WAYLAND_SOCKET_NAME."

    ( unset DISPLAY; export XDG_RUNTIME_DIR="$wl_runtime" WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"; collect_gpu_info 'wayland' )
    (
        unset DISPLAY WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER
        export XDG_DATA_HOME="$wl_data" XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME" XDG_SESSION_TYPE='wayland'
        exec "$app_bin"
    ) >"$LOG_DIR/wayland-app-stdout.log" 2>"$LOG_DIR/wayland-app-stderr.log" &
    app_pid=$!

    win_info="$(wayland_wait_for_window "$WAYLAND_SWAY_SOCK" "$app_pid")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_info" ]; then
        wayland_check_opened_window "$win_info" "$app_pid" "$wl_data" "$wl_runtime" || ok=1
    else
        wayland_handle_missing_window "$wait_rc" "$app_pid" "$wl_runtime"
        ok=1
    fi

    sleep 1
    leftover="$(find_leftover_server_pids "$wl_data")"
    if [ -n "$leftover" ]; then
        summary_add "- Wayland leftover raktar-server pids: $leftover"
        failure_add "Wayland: raktar-server stayed alive after close ($leftover)."
        kill_leftover_servers "$wl_data"
        ok=1
    fi

    copy_server_logs 'wayland' "$wl_data"
    SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg exit >/dev/null 2>&1 || true
    wait_for_process_exit "$sway_pid" 5 || kill "$sway_pid" 2>/dev/null || true
    wait "$sway_pid" 2>/dev/null || true
    return "$ok"
}
