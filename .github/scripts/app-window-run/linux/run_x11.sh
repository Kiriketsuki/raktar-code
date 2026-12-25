#!/usr/bin/env bash
set -euo pipefail

x11_find_window_id() {
    local app_pid="$1"
    local line=''
    if command -v wmctrl >/dev/null 2>&1; then
        line="$(DISPLAY="$X11_DISPLAY" wmctrl -l -p -G 2>/dev/null | awk -v pid="$app_pid" -v title="$EXPECTED_TITLE" '$3 == pid || index($0, title) > 0 { print $1; exit }' || true)"
        if [ -n "$line" ]; then
            printf '%s' "$line"
            return 0
        fi
    fi
    if command -v xdotool >/dev/null 2>&1; then
        line="$(DISPLAY="$X11_DISPLAY" xdotool search --onlyvisible --pid "$app_pid" 2>/dev/null | head -n 1 || true)"
        if [ -n "$line" ]; then
            printf '0x%x' "$line"
            return 0
        fi
    fi
    return 1
}

x11_wait_for_display() {
    local tries=0
    while [ "$tries" -lt 40 ]; do
        if DISPLAY="$X11_DISPLAY" xdpyinfo >/dev/null 2>&1; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

x11_wait_for_wm() {
    local tries=0
    while [ "$tries" -lt 40 ]; do
        if DISPLAY="$X11_DISPLAY" xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id # 0x'; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

x11_capture_windows() {
    {
        printf '=== wmctrl -l -p -G ===\n'
        DISPLAY="$X11_DISPLAY" wmctrl -l -p -G 2>&1 || true
        printf '=== xwininfo -root -tree ===\n'
        DISPLAY="$X11_DISPLAY" xwininfo -root -tree 2>&1 || true
    } > "$LOG_DIR/x11-windows.txt"
}

x11_wait_for_window() {
    local app_pid="$1"
    local elapsed=0
    local steps=$((WINDOW_WAIT_SECONDS * 4))
    local win_id=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        win_id="$(x11_find_window_id "$app_pid" || true)"
        if [ -n "$win_id" ]; then
            printf '%s' "$win_id"
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_close_window() {
    local win_id="$1"
    local app_pid="$2"
    DISPLAY="$X11_DISPLAY" wmctrl -i -c "$win_id" >/dev/null 2>&1 || true
    if wait_for_process_exit "$app_pid" 5; then
        return 0
    fi
    if command -v xdotool >/dev/null 2>&1; then
        DISPLAY="$X11_DISPLAY" xdotool windowclose "$win_id" >/dev/null 2>&1 || true
    fi
    wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"
}

x11_check_opened_window() {
    local win_id="$1"
    local app_pid="$2"
    local x11_data="$3"
    local app_rc=0
    local ok=0

    summary_add "- Window opened on X11: id=$win_id"
    sleep "$SETTLE_SECONDS"
    if wait_for_server_ready "$x11_data" "$SERVER_READY_EXTRA_SECONDS"; then
        summary_add '- Local server reported ready in X11 run.'
    else
        summary_add '- Local server did not report ready in X11 run.'
        failure_add 'X11: local server did not report ready.'
        ok=1
    fi
    x11_capture_windows
    DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-screen.png" >"$LOG_DIR/x11-scrot.log" 2>&1 || true
    if check_picture_pixels "$OUT_DIR/x11-screen.png" "$LOG_DIR/x11-picture-stats.txt"; then
        summary_add "- X11 picture check passed ($(head -n 1 "$LOG_DIR/x11-picture-stats.txt"))."
    else
        summary_add "- X11 picture check failed ($(head -n 1 "$LOG_DIR/x11-picture-stats.txt"))."
        failure_add 'X11: picture is missing or of one colour only.'
        ok=1
    fi
    if x11_close_window "$win_id" "$app_pid"; then
        wait "$app_pid" || app_rc=$?
        summary_add "- X11 app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "X11: app exited with code $app_rc after close."
            ok=1
        fi
    else
        summary_add '- X11 app did not close cleanly within the limit.'
        failure_add 'X11: app did not exit cleanly on window close.'
        kill -TERM "$app_pid" 2>/dev/null || true
        sleep 1
        kill -KILL "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
        ok=1
    fi
    return "$ok"
}

x11_handle_missing_window() {
    local wait_rc="$1"
    local app_pid="$2"
    local app_rc=0

    x11_capture_windows
    DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-screen.png" >"$LOG_DIR/x11-scrot.log" 2>&1 || true
    if [ "$wait_rc" -eq 2 ]; then
        wait "$app_pid" || app_rc=$?
        summary_add "- X11 app exited before opening a window (code $app_rc)."
        failure_add "X11: app exited with code $app_rc before opening a window."
    else
        summary_add "- X11 window did not appear within $WINDOW_WAIT_SECONDS seconds."
        failure_add "X11: no window appeared within $WINDOW_WAIT_SECONDS seconds."
        kill -TERM "$app_pid" 2>/dev/null || true
        sleep 1
        kill -KILL "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
    fi
}

run_x11_session() {
    local app_bin="$1"
    local x11_data="$WORK_ROOT/x11-data"
    local xvfb_pid='' wm_pid='' app_pid='' win_id='' leftover=''
    local wait_rc=0 ok=0

    X11_DISPLAY=':99'
    mkdir -p "$x11_data"
    summary_add '## X11 run'

    Xvfb "$X11_DISPLAY" -screen 0 1280x800x24 -ac +extension GLX +render -noreset >"$LOG_DIR/x11-xvfb.log" 2>&1 &
    xvfb_pid=$!
    if ! x11_wait_for_display; then
        summary_add '- Xvfb did not become ready.'
        failure_add 'X11: Xvfb did not start.'
        kill "$xvfb_pid" 2>/dev/null || true
        return 1
    fi

    ( unset WAYLAND_DISPLAY; export DISPLAY="$X11_DISPLAY"; exec openbox --sm-disable ) >"$LOG_DIR/x11-openbox.log" 2>&1 &
    wm_pid=$!
    x11_wait_for_wm || summary_add '- openbox did not register as window manager in time.'

    ( unset WAYLAND_DISPLAY; export DISPLAY="$X11_DISPLAY"; collect_gpu_info 'x11' )
    ( unset WAYLAND_DISPLAY; export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$x11_data" XDG_SESSION_TYPE='x11'; exec "$app_bin" ) \
        >"$LOG_DIR/x11-app-stdout.log" 2>"$LOG_DIR/x11-app-stderr.log" &
    app_pid=$!

    win_id="$(x11_wait_for_window "$app_pid")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_id" ]; then
        x11_check_opened_window "$win_id" "$app_pid" "$x11_data" || ok=1
    else
        x11_handle_missing_window "$wait_rc" "$app_pid"
        ok=1
    fi

    sleep 1
    leftover="$(find_leftover_server_pids "$x11_data")"
    if [ -n "$leftover" ]; then
        summary_add "- X11 leftover raktar-server pids: $leftover"
        failure_add "X11: raktar-server stayed alive after close ($leftover)."
        kill_leftover_servers "$x11_data"
        ok=1
    fi

    copy_server_logs 'x11' "$x11_data"
    kill "$wm_pid" "$xvfb_pid" 2>/dev/null || true
    wait "$wm_pid" "$xvfb_pid" 2>/dev/null || true
    return "$ok"
}
