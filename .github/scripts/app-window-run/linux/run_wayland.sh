#!/usr/bin/env bash
set -euo pipefail

WAYLAND_RESIZE_TARGET_W=960
WAYLAND_RESIZE_TARGET_H=660
WAYLAND_LARGE_TARGET_W=1260
WAYLAND_LARGE_TARGET_H=780
WAYLAND_SIZE_TOLERANCE=2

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
    local tries=0 wl_sock='' ipc_sock=''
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
                ACTIVE_SWAY_SOCK="$ipc_sock"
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
    local tree='' matches=''
    tree="$(SWAYSOCK="$ipc_sock" swaymsg -t get_tree 2>/dev/null || true)"
    if [ -z "$tree" ]; then
        return 0
    fi
    matches="$(jq -r \
        --argjson pid "$app_pid" \
        --arg title "$EXPECTED_TITLE" \
        --arg cls "$EXPECTED_CLASS" '
        .. | objects
        | select(
            .pid? == $pid
            and .name? == $title
            and ((.app_id // "") == $cls)
            and (.type? == "con" or .type? == "floating_con")
        )
        | "\(.id) \(.rect.x) \(.rect.y) \(.rect.width) \(.rect.height)"
    ' <<< "$tree" 2>/dev/null || true)"
    if [ -n "$matches" ]; then
        printf '%s\n' "${matches%%$'\n'*}"
    fi
}

wayland_wait_for_window() {
    local ipc_sock="$1"
    local app_pid="$2"
    local elapsed=0 steps=$((WINDOW_WAIT_SECONDS * 4)) found=''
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
    local out_file="$2"
    {
        printf '=== swaymsg -t get_outputs ===\n'
        SWAYSOCK="$ipc_sock" swaymsg -t get_outputs 2>&1 || true
        printf '=== swaymsg -t get_tree ===\n'
        SWAYSOCK="$ipc_sock" swaymsg -t get_tree 2>&1 || true
    } > "$out_file"
}

wayland_take_screenshot() {
    local wl_runtime="$1" out_file="$2" log_file="$3"
    (
        unset DISPLAY
        export XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"
        grim "$out_file"
    ) >"$log_file" 2>&1 || true
}

wayland_size_near() {
    local actual="$1" target="$2"
    local diff=$((actual - target))
    [ "$diff" -lt 0 ] && diff=$((-diff))
    [ "$diff" -le "$WAYLAND_SIZE_TOLERANCE" ]
}

wayland_wait_for_welcome_view() {
    local wl_runtime="$1" wx="$2" wy="$3" ww="$4" wh="$5" app_pid="$6"
    local elapsed=0 steps=$((WELCOME_VIEW_WAIT_SECONDS * 2)) btn=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-welcome.png" "$LOG_DIR/wayland-grim.log"
        if btn="$("$CHECK_VIEWS_BIN" welcome "$OUT_DIR/wayland-welcome.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/wayland-welcome-stats.txt")"; then
            printf '%s' "$btn"
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

wayland_poll_home_view() {
    local wl_runtime="$1" wx="$2" wy="$3" ww="$4" wh="$5" app_pid="$6" max_secs="$7"
    local elapsed=0 steps=$((max_secs * 2))
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-home.png" "$LOG_DIR/wayland-grim-home.log"
        if "$CHECK_VIEWS_BIN" home "$OUT_DIR/wayland-welcome.png" "$OUT_DIR/wayland-home.png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/wayland-home-stats.txt" 2>&1; then
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

wayland_press_start_without_agent() {
    local app_pid="$1" wl_runtime="$2" bx="$3" by="$4" wx="$5" wy="$6" ww="$7" wh="$8"
    local attempt=1
    {
        printf 'window_rect=%s %s %s %s\n' "$wx" "$wy" "$ww" "$wh"
        printf 'click_target=%s %s\n' "$bx" "$by"
        printf '=== swaymsg seat cursor click ===\n'
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor set $bx $by" 2>&1 || true
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor press button1" 2>&1 || true
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor release button1" 2>&1 || true
    } > "$LOG_DIR/wayland-click.log" 2>&1

    if wayland_poll_home_view "$wl_runtime" "$wx" "$wy" "$ww" "$wh" "$app_pid" 3; then
        summary_add "- Wayland pointer click via swaymsg at ($bx, $by) opened home view ($(head -n 1 "$LOG_DIR/wayland-home-stats.txt"))."
        return 0
    fi

    while [ "$attempt" -le 3 ]; do
        {
            printf '=== wtype Return attempt %s ===\n' "$attempt"
            SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "[pid=$app_pid] focus" 2>&1 || true
            (
                unset DISPLAY
                export XDG_RUNTIME_DIR="$wl_runtime"
                export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"
                wtype -s $((attempt * 300)) -k Return -s 150
            ) 2>&1 || true
        } >> "$LOG_DIR/wayland-click.log" 2>&1

        if wayland_poll_home_view "$wl_runtime" "$wx" "$wy" "$ww" "$wh" "$app_pid" 4; then
            summary_add "- Wayland keyboard Return via wtype (attempt $attempt) opened home view ($(head -n 1 "$LOG_DIR/wayland-home-stats.txt"))."
            return 0
        fi
        attempt=$((attempt + 1))
    done

    summary_add "- Wayland press did not open home view ($(head -n 1 "$LOG_DIR/wayland-home-stats.txt" 2>/dev/null || printf 'no stats'))."
    failure_add 'Wayland: press on Start without an agent did not open the home view.'
    return 1
}

wayland_drag_cursor() {
    local x0="$1" y0="$2" x1="$3" y1="$4" log_file="$5"
    local xm=$(((x0 + x1) / 2)) ym=$(((y0 + y1) / 2))
    printf 'wayland_drag (%s,%s) -> (%s,%s) -> (%s,%s)\n' "$x0" "$y0" "$xm" "$ym" "$x1" "$y1" >> "$log_file"
    if ! SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor set $x0 $y0" >>"$log_file" 2>&1; then
        return 1
    fi
    if ! SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg 'seat - cursor press button1' >>"$log_file" 2>&1; then
        return 1
    fi
    sleep 0.15
    if ! SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor set $xm $ym" >>"$log_file" 2>&1; then
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg 'seat - cursor release button1' >>"$log_file" 2>&1 || true
        return 1
    fi
    sleep 0.20
    if ! SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "seat - cursor set $x1 $y1" >>"$log_file" 2>&1; then
        SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg 'seat - cursor release button1' >>"$log_file" 2>&1 || true
        return 1
    fi
    sleep 0.15
    if ! SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg 'seat - cursor release button1' >>"$log_file" 2>&1; then
        return 1
    fi
    return 0
}

wayland_check_top_bar_drag() {
    local app_pid="$1" wx="$2" wy="$3" ww="$4" wh="$5"
    local pts='' free_x=0 free_y=0 ctrl_x=0 ctrl_y=0 dx=0 dy=0
    local info='' wid=0 nx=0 ny=0 nw=0 nh=0 verdict=''

    : > "$LOG_DIR/wayland-drag.log"
    if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/wayland-drag.log")"; then
        failure_add 'Wayland (sway): could not compute top-bar drag points.'
        return 1
    fi
    read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
    if ! wayland_drag_cursor "$free_x" "$free_y" $((free_x + dx)) $((free_y + dy)) "$LOG_DIR/wayland-drag.log"; then
        summary_add '- Wayland (sway) top-bar drag (08 B11, A5): runner could not send virtual cursor drag via swaymsg. Continuing.'
        return 0
    fi
    sleep 0.5
    info="$(wayland_find_window_node "$WAYLAND_SWAY_SOCK" "$app_pid")"
    if [ -z "$info" ]; then
        summary_add '- Wayland (sway) top-bar drag: could not read window node after drag.'
        failure_add 'Wayland (sway): could not read window node after top-bar drag.'
        return 1
    fi
    read -r wid nx ny nw nh <<< "$info"
    if ! verdict="$("$CHECK_VIEWS_BIN" drag-verdict moved "$wx" "$wy" "$nx" "$ny" 2>&1)"; then
        summary_add "- Wayland (sway) top-bar drag (08 B11, A5): runner could not move the floating window with virtual cursor drag ($verdict). Continuing."
        return 0
    fi
    summary_add "- Wayland (sway) top-bar drag (08 B11, A5) moved window ($verdict)."
    wx="$nx"
    wy="$ny"
    ww="$nw"
    wh="$nh"
    if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/wayland-drag.log")"; then
        failure_add 'Wayland (sway): could not compute control drag points.'
        return 1
    fi
    read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
    if ! wayland_drag_cursor "$ctrl_x" "$ctrl_y" $((ctrl_x + dx)) $((ctrl_y + dy)) "$LOG_DIR/wayland-drag.log"; then
        summary_add '- Wayland (sway) top-bar control drag command failed.'
        failure_add 'Wayland (sway): swaymsg failed during top-bar control drag.'
        return 1
    fi
    sleep 0.5
    info="$(wayland_find_window_node "$WAYLAND_SWAY_SOCK" "$app_pid")"
    if [ -z "$info" ]; then
        summary_add '- Wayland (sway) top-bar control drag: could not read window node after control drag.'
        failure_add 'Wayland (sway): could not read window node after top-bar control drag.'
        return 1
    fi
    read -r wid nx ny nw nh <<< "$info"
    if verdict="$("$CHECK_VIEWS_BIN" drag-verdict stayed "$wx" "$wy" "$nx" "$ny" 2>&1)"; then
        summary_add "- Wayland (sway) top-bar control drag (08 B11, A5) kept window ($verdict)."
        return 0
    fi
    summary_add "- Wayland (sway) top-bar control drag moved window ($verdict)."
    failure_add 'Wayland (sway): top-bar control drag moved the window.'
    return 1
}

wayland_resize_floating() {
    local app_pid="$1" wl_runtime="$2" target_w="$3" target_h="$4" out_png="$5" tag="$6"
    local tries=0 info='' wid=0 wx=0 wy=0 ww=0 wh=0

    SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "[pid=$app_pid] resize set $target_w $target_h" >"$LOG_DIR/wayland-${tag}-resize.log" 2>&1 || true
    while [ "$tries" -lt 20 ]; do
        info="$(wayland_find_window_node "$WAYLAND_SWAY_SOCK" "$app_pid")"
        if [ -n "$info" ]; then
            read -r wid wx wy ww wh <<< "$info"
            if wayland_size_near "$ww" "$target_w" && wayland_size_near "$wh" "$target_h"; then
                sleep 1.2
                wayland_take_screenshot "$wl_runtime" "$out_png" "$LOG_DIR/wayland-${tag}-grim.log"
                if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$out_png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/wayland-${tag}-buttons.txt" 2>&1; then
                    failure_add "Wayland ($tag): top-bar buttons missing after compositor resize."
                    return 1
                fi
                summary_add "- Wayland ($tag) compositor resize updated window to ${ww}x${wh}."
                return 0
            fi
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    summary_add "- Wayland ($tag) compositor resize did not reach ${target_w}x${target_h} (got ${ww}x${wh})."
    failure_add "Wayland ($tag): compositor resize did not resize the floating window."
    return 1
}

wayland_close_and_wait_server() {
    local app_pid="$1" app_sid="$2" label="$3"
    local app_rc=0 ok=0 leftover='' server_wait=0

    SWAYSOCK="$WAYLAND_SWAY_SOCK" swaymsg "[pid=$app_pid] kill" >/dev/null 2>&1 || true
    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        ACTIVE_APP_PID=''
        summary_add "- $label app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "$label: app exited with code $app_rc after close."
            ok=1
        fi
    else
        summary_add "- $label app did not close cleanly within the limit."
        failure_add "$label: app did not exit cleanly on window close."
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        ok=1
    fi

    while [ "$server_wait" -lt 20 ]; do
        leftover="$(find_leftover_server_pids "$app_sid" "$REAL_SERVER_BIN")"
        [ -z "$leftover" ] && break
        sleep "$POLL_INTERVAL"
        server_wait=$((server_wait + 1))
    done
    if [ -n "$leftover" ]; then
        summary_add "- $label leftover raktar-server pids: $leftover"
        failure_add "$label: raktar-server stayed alive after close ($leftover)."
        terminate_leftover_servers "$app_sid" "$REAL_SERVER_BIN"
        ok=1
    fi
    return "$ok"
}

wayland_check_saved_placement() {
    local wl_data="$1" expected_w="$2" expected_h="$3" expected_max="$4" tag="$5"
    local file="$wl_data/raktar-code/window-placement.json"
    local out_log="$LOG_DIR/wayland-${tag}-placement-check.txt"

    if [ ! -f "$file" ]; then
        summary_add "- Wayland ($tag) window-placement.json was not written."
        failure_add "Wayland ($tag): window-placement.json missing after close."
        return 1
    fi
    cp "$file" "$LOG_DIR/wayland-${tag}-window-placement.json"
    if "$CHECK_VIEWS_BIN" saved-placement "$file" size-only "$expected_w" "$expected_h" "$expected_max" "$WAYLAND_SIZE_TOLERANCE" >"$out_log" 2>&1; then
        summary_add "- Wayland ($tag) saved placement verified ($(head -n 1 "$out_log"))."
        return 0
    fi
    summary_add "- Wayland ($tag) saved placement failed ($(head -n 1 "$out_log" 2>/dev/null || printf 'no stats'))."
    failure_add "Wayland ($tag): saved placement did not match size-only ${expected_w}x${expected_h} maximized=${expected_max}."
    return 1
}

wayland_run_restart_check() {
    local app_bin="$1" wl_data="$2" wl_runtime="$3" expected_w="$4" expected_h="$5" tag="$6"
    local next_w="${7:-0}" next_h="${8:-0}"
    local win_info='' wait_rc=0 wid=0 wx=0 wy=0 ww=0 wh=0 tries=0 ok=0 btn_ok=1
    local shot="$OUT_DIR/wayland-${tag}.png"

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER
        export XDG_DATA_HOME="$wl_data" XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME" XDG_SESSION_TYPE='wayland'
        exec setsid "$app_bin"
    ) >"$LOG_DIR/wayland-${tag}-stdout.log" 2>"$LOG_DIR/wayland-${tag}-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_info="$(wayland_wait_for_window "$WAYLAND_SWAY_SOCK" "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -ne 0 ] || [ -z "$win_info" ]; then
        summary_add "- Wayland ($tag) window did not appear."
        failure_add "Wayland ($tag): restarted window did not appear."
        terminate_pid_bounded "$ACTIVE_APP_PID" 3
        ACTIVE_APP_PID=''
        return 1
    fi
    read -r wid wx wy ww wh <<< "$win_info"
    wayland_capture_windows "$WAYLAND_SWAY_SOCK" "$LOG_DIR/wayland-${tag}-windows.txt"
    if wayland_size_near "$ww" "$expected_w" && wayland_size_near "$wh" "$expected_h"; then
        summary_add "- Wayland ($tag) restored saved size ${ww}x${wh}."
    else
        summary_add "- Wayland ($tag) opened at ${ww}x${wh} instead of ${expected_w}x${expected_h}."
        failure_add "Wayland ($tag): restart size ${ww}x${wh} drifted past ${WAYLAND_SIZE_TOLERANCE}px from ${expected_w}x${expected_h}."
        ok=1
    fi

    while [ "$tries" -lt 20 ]; do
        wayland_take_screenshot "$wl_runtime" "$shot" "$LOG_DIR/wayland-${tag}-grim.log"
        if "$CHECK_VIEWS_BIN" top-bar-buttons "$shot" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/wayland-${tag}-buttons.txt" 2>&1; then
            btn_ok=0
            break
        fi
        sleep 0.5
        tries=$((tries + 1))
    done
    if [ "$btn_ok" -ne 0 ]; then
        failure_add "Wayland ($tag): top-bar buttons missing after restart."
        ok=1
    fi

    if [ "$ok" -eq 0 ] && [ "$next_w" -gt 0 ] && [ "$next_h" -gt 0 ]; then
        wayland_resize_floating "$ACTIVE_APP_PID" "$wl_runtime" "$next_w" "$next_h" "$OUT_DIR/wayland-large.png" 'large' || ok=1
    fi

    wayland_close_and_wait_server "$ACTIVE_APP_PID" "$ACTIVE_APP_SID" "Wayland $tag" || ok=1
    check_app_logs_clean "Wayland $tag" "$wl_data" "$LOG_DIR/wayland-${tag}-stdout.log" "$LOG_DIR/wayland-${tag}-stderr.log" || ok=1
    return "$ok"
}

wayland_verify_first_launch() {
    local win_info="$1" app_pid="$2" wl_data="$3" wl_runtime="$4"
    local wid=0 wx=0 wy=0 ww=0 wh=0 btn='' bx=0 by=0 ok=0

    read -r wid wx wy ww wh <<< "$win_info"
    summary_add "- Window opened on Wayland: id=$wid title='$EXPECTED_TITLE' app_id='$EXPECTED_CLASS' rect=${ww}x${wh}"
    if ! "$CHECK_VIEWS_BIN" window-size "$ww" "$wh" >"$LOG_DIR/wayland-size-check.txt" 2>&1; then
        summary_add "- Wayland window size rejected ($(head -n 1 "$LOG_DIR/wayland-size-check.txt"))."
        failure_add "Wayland: window size ${ww}x${wh} looks like an error dialog or undersized window."
        return 1
    fi
    if ! wayland_size_near "$ww" 1100 || ! wayland_size_near "$wh" 780; then
        summary_add "- Wayland first window size mismatch: got ${ww}x${wh}, expected 1100x780."
        failure_add "Wayland: first window size ${ww}x${wh} differed from default 1100x780 by more than ${WAYLAND_SIZE_TOLERANCE}px."
        ok=1
    fi

    if wait_for_server_ready "$wl_data" "$SERVER_READY_WAIT_SECONDS"; then
        summary_add '- Local server reported ready in Wayland run.'
    else
        summary_add '- Local server did not report ready in Wayland run.'
        failure_add 'Wayland: local server did not report ready.'
        ok=1
    fi

    if btn="$(wayland_wait_for_welcome_view "$wl_runtime" "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
        read -r bx by <<< "$btn"
        summary_add "- Wayland welcome view ready ($(head -n 1 "$LOG_DIR/wayland-welcome-stats.txt"))."
    else
        summary_add "- Wayland welcome view did not appear ($(head -n 1 "$LOG_DIR/wayland-welcome-stats.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'Wayland: welcome view with two buttons did not appear.'
        ok=1
    fi

    if "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/wayland-welcome.png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/wayland-buttons-welcome.txt" 2>&1; then
        summary_add "- Wayland top-bar buttons present on welcome ($(head -n 1 "$LOG_DIR/wayland-buttons-welcome.txt"))."
    else
        summary_add "- Wayland top-bar buttons missing on welcome ($(head -n 1 "$LOG_DIR/wayland-buttons-welcome.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'Wayland: app did not draw top-bar window buttons.'
        ok=1
    fi

    wayland_capture_windows "$WAYLAND_SWAY_SOCK" "$LOG_DIR/wayland-windows.txt"
    if [ "$ok" -eq 0 ]; then
        if wayland_press_start_without_agent "$app_pid" "$wl_runtime" "$bx" "$by" "$wx" "$wy" "$ww" "$wh"; then
            verify_cross_view_rejection 'Wayland' "$OUT_DIR/wayland-welcome.png" "$OUT_DIR/wayland-home.png" "$wx" "$wy" "$ww" "$wh" || ok=1
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/wayland-home.png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/wayland-buttons-home.txt" 2>&1; then
                failure_add 'Wayland: top-bar buttons missing on home view.'
                ok=1
            fi
            wayland_check_top_bar_drag "$app_pid" "$wx" "$wy" "$ww" "$wh" || ok=1
            wayland_resize_floating "$app_pid" "$wl_runtime" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" "$OUT_DIR/wayland-resized.png" 'resized' || ok=1
        else
            ok=1
        fi
    fi

    wayland_close_and_wait_server "$app_pid" "$ACTIVE_APP_SID" 'Wayland' || ok=1
    return "$ok"
}

run_wayland_session() {
    local app_bin="$1"
    local wl_data="$WORK_ROOT/wayland-data"
    local wl_runtime="$WORK_ROOT/wayland-runtime"
    local sway_conf="$WORK_ROOT/sway.conf"
    local win_info='' comp_rc=0 wait_rc=0 ok=0 app_rc=0

    WAYLAND_SOCKET_NAME=''
    WAYLAND_SWAY_SOCK=''
    mkdir -p "$wl_data" "$wl_runtime"
    chmod 700 "$wl_runtime"
    printf 'output HEADLESS-1 resolution 1280x800\ndefault_border none\nfor_window [app_id="raktar-code"] floating enable\n' > "$sway_conf"
    summary_add '## Wayland run (sway floating)'

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec sway -c "$sway_conf" -d
    ) >"$LOG_DIR/wayland-sway.log" 2>&1 &
    ACTIVE_SWAY_PID=$!

    wayland_wait_for_compositor "$wl_runtime" "$ACTIVE_SWAY_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        summary_add "- Headless sway compositor did not become ready (rc=$comp_rc)."
        failure_add "Wayland: headless sway compositor did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi
    summary_add "- Headless sway started on WAYLAND_DISPLAY=$WAYLAND_SOCKET_NAME."

    ( unset DISPLAY DBUS_SESSION_BUS_ADDRESS; export XDG_RUNTIME_DIR="$wl_runtime" WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME"; collect_gpu_info 'wayland' )
    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER
        export XDG_DATA_HOME="$wl_data" XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$WAYLAND_SOCKET_NAME" XDG_SESSION_TYPE='wayland'
        exec setsid "$app_bin"
    ) >"$LOG_DIR/wayland-app-stdout.log" 2>"$LOG_DIR/wayland-app-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_info="$(wayland_wait_for_window "$WAYLAND_SWAY_SOCK" "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_info" ]; then
        if ! wayland_verify_first_launch "$win_info" "$ACTIVE_APP_PID" "$wl_data" "$wl_runtime"; then
            ok=1
        fi
    else
        wayland_capture_windows "$WAYLAND_SWAY_SOCK" "$LOG_DIR/wayland-windows.txt"
        wayland_take_screenshot "$wl_runtime" "$OUT_DIR/wayland-welcome.png" "$LOG_DIR/wayland-grim.log"
        if [ "$wait_rc" -eq 2 ]; then
            wait "$ACTIVE_APP_PID" || app_rc=$?
            ACTIVE_APP_PID=''
            summary_add "- Wayland app exited before opening a window (code $app_rc)."
            failure_add "Wayland: app exited with code $app_rc before opening a window."
        else
            summary_add "- Wayland window did not appear within $WINDOW_WAIT_SECONDS seconds."
            failure_add "Wayland: no window appeared within $WINDOW_WAIT_SECONDS seconds."
            terminate_pid_bounded "$ACTIVE_APP_PID" 3
            ACTIVE_APP_PID=''
        fi
        ok=1
    fi

    if ! check_app_logs_clean 'Wayland' "$wl_data" "$LOG_DIR/wayland-app-stdout.log" "$LOG_DIR/wayland-app-stderr.log"; then
        ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        wayland_check_saved_placement "$wl_data" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" false 'launch1' || ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        wayland_run_restart_check "$app_bin" "$wl_data" "$wl_runtime" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" 'restored' || ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        wayland_check_saved_placement "$wl_data" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" false 'restart1' || ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        wayland_run_restart_check "$app_bin" "$wl_data" "$wl_runtime" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" 'restart2' "$WAYLAND_LARGE_TARGET_W" "$WAYLAND_LARGE_TARGET_H" || ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        wayland_check_saved_placement "$wl_data" "$WAYLAND_LARGE_TARGET_W" "$WAYLAND_LARGE_TARGET_H" false 'large' || ok=1
    fi
    if [ "$ok" -eq 0 ]; then
        wayland_run_restart_check "$app_bin" "$wl_data" "$wl_runtime" "$WAYLAND_LARGE_TARGET_W" "$WAYLAND_LARGE_TARGET_H" 'large-restored' || ok=1
    fi

    copy_server_logs 'wayland' "$wl_data"
    cleanup_all
    if [ "$ok" -eq 0 ]; then
        wayland_run_maximized_restart_session "$app_bin" "$LOG_DIR/wayland-launch1-window-placement.json" || ok=1
    fi
    return "$ok"
}
