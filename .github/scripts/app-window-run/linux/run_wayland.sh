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

wayland_window_rect() {
    local ipc_sock="$1"
    local app_pid="$2"
    local rect=''
    rect="$(SWAYSOCK="$ipc_sock" swaymsg -t get_tree 2>/dev/null | jq -r --argjson pid "$app_pid" --arg title "$EXPECTED_TITLE" '
        .. | objects | select((.pid? == $pid or .name? == $title) and (.type? == "con" or .type? == "floating_con"))
        | "\(.rect.x) \(.rect.y) \(.rect.width) \(.rect.height)"
    ' | head -n 1 || true)"
    if [ -n "$rect" ]; then
        printf '%s' "$rect"
    else
        printf '0 0 1280 800'
    fi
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
    local out_file="$2"
    local log_file="$3"
    (
        unset DISPLAY
        export XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"
        grim "$out_file"
    ) >"$log_file" 2>&1 || true
}

wayland_click_start_without_agent() {
    local app_pid="$1"
    local wl_runtime="$2"
    local rect='' wx=0 wy=0 ww=1280 wh=800 btn='' bx=640 by=321

    rect="$(wayland_window_rect "$WAYLAND_SWAY_SOCK" "$app_pid")"
    read -r wx wy ww wh <<< "$rect"
    btn="$(find_welcome_button_center "$OUT_DIR/wayland-welcome.png" "$wx" "$wy" "$ww" "$wh")"
    read -r bx by <<< "$btn"
    {
        printf 'window_rect=%s %s %s %s\n' "$wx" "$wy" "$ww" "$wh"
        printf 'click_target=%s %s\n' "$bx" "$by"
        printf '=== swaymsg seat cursor click ===\n'
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor set $bx $by" 2>&1 || true
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor press button1" 2>&1 || true
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor release button1" 2>&1 || true
    } > "$LOG_DIR/wayland-click.log" 2>&1

    sleep "$HOME_SETTLE_SECONDS"
    wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-grim-home.log"
    if check_picture_pixels "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-home-stats.txt" \
        && check_picture_changed "$OUT_DIR/wayland-welcome.png" "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-home-diff.txt"; then
        summary_add "- Wayland pointer click via swaymsg at ($bx, $by) opened home view ($(head -n 1 "$LOG_DIR/wayland-home-diff.txt"))."
        return 0
    fi

    {
        printf '=== pointer click did not change view, trying wtype Return ===\n'
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "[pid=$app_pid] focus" 2>&1 || true
        (
            unset DISPLAY
            export XDG_RUNTIME_DIR="$wl_runtime"
            export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"
            wtype -s 600 -k Return -s 300
        ) 2>&1 || true
    } >> "$LOG_DIR/wayland-click.log" 2>&1

    sleep "$HOME_SETTLE_SECONDS"
    wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-grim-home.log"
    if check_picture_pixels "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-home-stats.txt" \
        && check_picture_changed "$OUT_DIR/wayland-welcome.png" "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-home-diff.txt"; then
        summary_add "- Wayland keyboard Return via wtype opened home view ($(head -n 1 "$LOG_DIR/wayland-home-diff.txt"))."
        return 0
    fi

    summary_add "- Wayland click and Return did not change view ($(head -n 1 "$LOG_DIR/wayland-home-diff.txt" 2>/dev/null || printf 'no diff'))."
    failure_add 'Wayland: press on Start without an agent did not open the home view.'
    return 1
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
    wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-welcome.png" "$LOG_DIR/wayland-grim.log"
    if check_picture_pixels "$OUT_DIR/wayland-welcome.png" "$LOG_DIR/wayland-picture-stats.txt"; then
        summary_add "- Wayland welcome picture check passed ($(head -n 1 "$LOG_DIR/wayland-picture-stats.txt"))."
    else
        summary_add "- Wayland welcome picture check failed ($(head -n 1 "$LOG_DIR/wayland-picture-stats.txt"))."
        failure_add 'Wayland: welcome picture is missing or of one colour only.'
        ok=1
    fi
    wayland_click_start_without_agent "$app_pid" "$wl_runtime" || ok=1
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
    wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-welcome.png" "$LOG_DIR/wayland-grim.log"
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
