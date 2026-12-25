#!/usr/bin/env bash
set -euo pipefail

x11_read_prop() {
    local wid="$1"
    local prop="$2"
    DISPLAY="$X11_DISPLAY" xprop -id "$wid" "$prop" 2>/dev/null || true
}

x11_window_matches() {
    local wid="$1"
    local app_pid="$2"
    local pid_line='' title_line='' class_line='' pid_val='' title_val='' class_val=''

    pid_line="$(x11_read_prop "$wid" _NET_WM_PID)"
    pid_val="$(printf '%s\n' "$pid_line" | sed -n 's/^_NET_WM_PID(CARDINAL) = \([0-9][0-9]*\).*/\1/p')"
    if [ "$pid_val" != "$app_pid" ]; then
        return 1
    fi

    title_line="$(x11_read_prop "$wid" _NET_WM_NAME)"
    title_val="$(printf '%s\n' "$title_line" | sed -n 's/^_NET_WM_NAME(UTF8_STRING) = "\(.*\)"$/\1/p')"
    if [ -z "$title_val" ]; then
        title_line="$(x11_read_prop "$wid" WM_NAME)"
        title_val="$(printf '%s\n' "$title_line" | sed -n 's/^WM_NAME(STRING) = "\(.*\)"$/\1/p')"
    fi
    if [ "$title_val" != "$EXPECTED_TITLE" ]; then
        return 1
    fi

    class_line="$(x11_read_prop "$wid" WM_CLASS)"
    class_val="$(printf '%s\n' "$class_line" | sed -n 's/^WM_CLASS(STRING) = "\([^"]*\)".*/\1/p')"
    if [ "$class_val" != "$EXPECTED_CLASS" ]; then
        return 1
    fi
    return 0
}

x11_find_window_id() {
    local app_pid="$1"
    local dec_id='' hex_id=''
    while IFS= read -r dec_id; do
        [ -n "$dec_id" ] || continue
        hex_id="$(printf '0x%x' "$dec_id")"
        if x11_window_matches "$hex_id" "$app_pid"; then
            printf '%s' "$hex_id"
            return 0
        fi
    done < <(DISPLAY="$X11_DISPLAY" xdotool search --onlyvisible --pid "$app_pid" 2>/dev/null || true)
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
    local win_id="${1:-}"
    {
        printf '=== xprop -root _NET_CLIENT_LIST _NET_SUPPORTED ===\n'
        DISPLAY="$X11_DISPLAY" xprop -root _NET_CLIENT_LIST _NET_SUPPORTED 2>&1 || true
        if [ -n "$win_id" ]; then
            printf '=== xprop -id %s ===\n' "$win_id"
            DISPLAY="$X11_DISPLAY" xprop -id "$win_id" 2>&1 || true
        fi
        printf '=== xwininfo -root -tree ===\n'
        DISPLAY="$X11_DISPLAY" xwininfo -root -tree 2>&1 || true
    } > "$LOG_DIR/x11-windows.txt"
}

x11_window_geometry() {
    local win_id="$1"
    DISPLAY="$X11_DISPLAY" xwininfo -id "$win_id" 2>/dev/null | awk '
        /Absolute upper-left X:/ { x=$4 }
        /Absolute upper-left Y:/ { y=$4 }
        /Width:/ { w=$2 }
        /Height:/ { h=$2 }
        END {
            if (x == "" || y == "" || w == "" || h == "") { exit 1 }
            print x, y, w, h
        }
    '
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

x11_wait_for_welcome_view() {
    local wx="$1" wy="$2" ww="$3" wh="$4" app_pid="$5"
    local elapsed=0 steps=$((WELCOME_VIEW_WAIT_SECONDS * 2))
    local btn=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-welcome.png" >"$LOG_DIR/x11-scrot.log" 2>&1 || true
        if btn="$(python3 "$CHECK_VIEWS_PY" welcome "$OUT_DIR/x11-welcome.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/x11-welcome-stats.txt")"; then
            printf '%s' "$btn"
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_click_and_wait_home() {
    local win_id="$1" bx="$2" by="$3" wx="$4" wy="$5" ww="$6" wh="$7" app_pid="$8"
    local elapsed=0 steps=$((HOME_VIEW_WAIT_SECONDS * 2))
    {
        printf 'window_geom=%s %s %s %s\n' "$wx" "$wy" "$ww" "$wh"
        printf 'click_target=%s %s\n' "$bx" "$by"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$bx" "$by" click 1 2>&1
    } > "$LOG_DIR/x11-click.log" 2>&1

    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-home.png" >"$LOG_DIR/x11-scrot-home.log" 2>&1 || true
        if python3 "$CHECK_VIEWS_PY" home "$OUT_DIR/x11-welcome.png" "$OUT_DIR/x11-home.png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-home-stats.txt" 2>&1; then
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_verify_and_close() {
    local win_id="$1" app_pid="$2" x11_data="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 btn='' bx=0 by=0 app_rc=0 ok=0

    summary_add "- Window opened on X11: id=$win_id title='$EXPECTED_TITLE' class='$EXPECTED_CLASS'"
    if ! geom="$(x11_window_geometry "$win_id")"; then
        failure_add 'X11: could not read window geometry via xwininfo.'
        return 1
    fi
    read -r wx wy ww wh <<< "$geom"
    if ! python3 "$CHECK_VIEWS_PY" window-size "$ww" "$wh" >"$LOG_DIR/x11-size-check.txt" 2>&1; then
        summary_add "- X11 window size rejected ($(head -n 1 "$LOG_DIR/x11-size-check.txt"))."
        failure_add "X11: window size ${ww}x${wh} looks like an error dialog or undersized window."
        return 1
    fi

    if wait_for_server_ready "$x11_data" "$SERVER_READY_WAIT_SECONDS"; then
        summary_add '- Local server reported ready in X11 run.'
    else
        summary_add '- Local server did not report ready in X11 run.'
        failure_add 'X11: local server did not report ready.'
        ok=1
    fi

    if btn="$(x11_wait_for_welcome_view "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
        read -r bx by <<< "$btn"
        summary_add "- X11 welcome view ready ($(head -n 1 "$LOG_DIR/x11-welcome-stats.txt"))."
    else
        summary_add "- X11 welcome view did not appear ($(head -n 1 "$LOG_DIR/x11-welcome-stats.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11: welcome view with two buttons did not appear.'
        ok=1
    fi

    x11_capture_windows "$win_id"
    if [ "$ok" -eq 0 ]; then
        if x11_click_and_wait_home "$win_id" "$bx" "$by" "$wx" "$wy" "$ww" "$wh" "$app_pid"; then
            summary_add "- X11 click at ($bx, $by) opened home view ($(head -n 1 "$LOG_DIR/x11-home-stats.txt"))."
            verify_cross_view_rejection 'X11' "$OUT_DIR/x11-welcome.png" "$OUT_DIR/x11-home.png" "$wx" "$wy" "$ww" "$wh" || ok=1
        else
            summary_add "- X11 home view check failed ($(head -n 1 "$LOG_DIR/x11-home-stats.txt" 2>/dev/null || printf 'no stats'))."
            failure_add 'X11: click on Start without an agent did not open the home view.'
            ok=1
        fi
    fi

    {
        printf '=== xdotool Alt+F4 ===\n'
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Alt+F4 2>&1 || true
    } > "$LOG_DIR/x11-close.log" 2>&1
    if ! wait_for_process_exit "$app_pid" 5; then
        local close_x=$((wx + ww - 23))
        local close_y=$((wy + 18))
        {
            printf '=== click close button at (%s, %s) ===\n' "$close_x" "$close_y"
            DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$close_x" "$close_y" click 1 2>&1 || true
        } >> "$LOG_DIR/x11-close.log" 2>&1
    fi
    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        ACTIVE_APP_PID=''
        summary_add "- X11 app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "X11: app exited with code $app_rc after close."
            ok=1
        fi
    else
        summary_add '- X11 app did not close cleanly within the limit.'
        failure_add 'X11: app did not exit cleanly on window close.'
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        ok=1
    fi
    return "$ok"
}

run_x11_session() {
    local app_bin="$1"
    local x11_data="$WORK_ROOT/x11-data"
    local win_id='' leftover='' wait_rc=0 ok=0 app_rc=0

    X11_DISPLAY=':99'
    mkdir -p "$x11_data"
    summary_add '## X11 run'

    Xvfb "$X11_DISPLAY" -screen 0 1280x800x24 -ac +extension GLX +render -noreset >"$LOG_DIR/x11-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        summary_add '- Xvfb did not become ready.'
        failure_add 'X11: Xvfb did not start.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY; export DISPLAY="$X11_DISPLAY"; exec openbox --sm-disable ) >"$LOG_DIR/x11-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        summary_add '- openbox did not register as window manager in time.'
        failure_add 'X11: openbox did not register as window manager.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY; export DISPLAY="$X11_DISPLAY"; collect_gpu_info 'x11' )
    ( unset WAYLAND_DISPLAY; export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$x11_data" XDG_SESSION_TYPE='x11'; exec setsid "$app_bin" ) \
        >"$LOG_DIR/x11-app-stdout.log" 2>"$LOG_DIR/x11-app-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_id="$(x11_wait_for_window "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_id" ]; then
        if ! x11_verify_and_close "$win_id" "$ACTIVE_APP_PID" "$x11_data"; then
            ok=1
        fi
    else
        x11_capture_windows ''
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-welcome.png" >"$LOG_DIR/x11-scrot.log" 2>&1 || true
        if [ "$wait_rc" -eq 2 ]; then
            wait "$ACTIVE_APP_PID" || app_rc=$?
            ACTIVE_APP_PID=''
            summary_add "- X11 app exited before opening a window (code $app_rc)."
            failure_add "X11: app exited with code $app_rc before opening a window."
        else
            summary_add "- X11 window did not appear within $WINDOW_WAIT_SECONDS seconds."
            failure_add "X11: no window appeared within $WINDOW_WAIT_SECONDS seconds."
            terminate_pid_bounded "$ACTIVE_APP_PID" 3
            ACTIVE_APP_PID=''
        fi
        ok=1
    fi

    local server_wait=0
    while [ "$server_wait" -lt 20 ]; do
        leftover="$(find_leftover_server_pids "$ACTIVE_APP_SID" "$REAL_SERVER_BIN")"
        [ -z "$leftover" ] && break
        sleep "$POLL_INTERVAL"
        server_wait=$((server_wait + 1))
    done
    if [ -n "$leftover" ]; then
        summary_add "- X11 leftover raktar-server pids: $leftover"
        failure_add "X11: raktar-server stayed alive after close ($leftover)."
        terminate_leftover_servers "$ACTIVE_APP_SID" "$REAL_SERVER_BIN"
        ok=1
    fi

    if ! check_app_logs_clean 'X11' "$x11_data" "$LOG_DIR/x11-app-stdout.log" "$LOG_DIR/x11-app-stderr.log"; then
        ok=1
    fi
    copy_server_logs 'x11' "$x11_data"
    cleanup_all
    return "$ok"
}
