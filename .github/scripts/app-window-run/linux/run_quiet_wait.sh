#!/usr/bin/env bash
set -euo pipefail

QUIET_WAIT_SECONDS=305
QUIET_WAIT_SAMPLE_SECONDS=5

quiet_x11_wait_for_welcome() {
    local png_path="$1" stats_path="$2" wx="$3" wy="$4" ww="$5" wh="$6" app_pid="$7"
    local elapsed=0 steps=$((WELCOME_VIEW_WAIT_SECONDS * 2))
    local btn=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$png_path" >"$LOG_DIR/x11-quiet-scrot.log" 2>&1 || true
        if btn="$("$CHECK_VIEWS_BIN" welcome "$png_path" "$wx" "$wy" "$ww" "$wh" 2>"$stats_path")"; then
            printf '%s' "$btn"
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

quiet_x11_click_home() {
    local win_id="$1" bx="$2" by="$3" before_png="$4" home_png="$5" wx="$6" wy="$7" ww="$8" wh="$9" app_pid="${10}"
    local elapsed=0 steps=$((HOME_VIEW_WAIT_SECONDS * 2))
    DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" >/dev/null 2>&1 || true
    DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$bx" "$by" click 1 >/dev/null 2>&1 || true
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$home_png" >"$LOG_DIR/x11-quiet-scrot-home.log" 2>&1 || true
        if "$CHECK_VIEWS_BIN" home "$before_png" "$home_png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-quiet-home-stats.txt" 2>&1; then
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

find_quiet_server_pid() {
    local app_sid="$1"
    local tries=0 pids='' count=0
    while [ "$tries" -lt 40 ]; do
        pids="$(find_leftover_server_pids "$app_sid" "$REAL_SERVER_BIN")"
        count="$(printf '%s\n' "$pids" | awk 'NF { n += NF } END { print n + 0 }')"
        if [ "$count" -eq 1 ]; then
            printf '%s' "$pids"
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

run_quiet_wait_checks() {
    local win_id="$1" app_pid="$2" quiet_data="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 btn='' bx=0 by=0 server_pid='' verdict='' ok=0 app_rc=0

    if ! geom="$(x11_window_geometry "$win_id")"; then
        failure_add 'Linux quiet wait: could not read window geometry.'
        return 1
    fi
    read -r wx wy ww wh <<< "$geom"

    if ! wait_for_server_ready "$quiet_data" "$SERVER_READY_WAIT_SECONDS"; then
        summary_add '- Linux quiet wait: local server did not report ready.'
        failure_add 'Linux quiet wait: local server did not report ready.'
        return 1
    fi

    if ! btn="$(quiet_x11_wait_for_welcome "$OUT_DIR/x11-quiet-before.png" "$LOG_DIR/x11-quiet-before-stats.txt" "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
        summary_add '- Linux quiet wait: welcome view did not appear before the wait.'
        failure_add 'Linux quiet wait: welcome view did not appear before the wait.'
        return 1
    fi
    read -r bx by <<< "$btn"
    summary_add "- Linux quiet wait before: welcome view ready ($(head -n 1 "$LOG_DIR/x11-quiet-before-stats.txt"))."

    if ! server_pid="$(find_quiet_server_pid "$ACTIVE_APP_SID")"; then
        summary_add '- Linux quiet wait: could not find single local server pid.'
        failure_add 'Linux quiet wait: could not find single local server pid.'
        return 1
    fi

    if verdict="$("$CHECK_VIEWS_BIN" quiet-wait \
        --app-pid "$app_pid" \
        --server-pid "$server_pid" \
        --wait-seconds "$QUIET_WAIT_SECONDS" \
        --sample-seconds "$QUIET_WAIT_SAMPLE_SECONDS" \
        --log-dir "$quiet_data/raktar-code/logs" \
        --report-file "$LOG_DIR/linux-quiet-wait-trace.txt" 2>&1)"; then
        summary_add "- Linux quiet wait result: $verdict."
    else
        summary_add "- Linux quiet wait result: FAIL ($verdict)."
        failure_add "Linux quiet wait: quiet-wait check failed ($verdict)."
        ok=1
    fi

    if ! kill -0 "$app_pid" 2>/dev/null; then
        failure_add 'Linux quiet wait: app exited during the quiet wait.'
        return 1
    fi

    if btn="$(quiet_x11_wait_for_welcome "$OUT_DIR/x11-quiet-after.png" "$LOG_DIR/x11-quiet-after-stats.txt" "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
        read -r bx by <<< "$btn"
        summary_add "- Linux quiet wait after: welcome view intact ($(head -n 1 "$LOG_DIR/x11-quiet-after-stats.txt"))."
    else
        summary_add '- Linux quiet wait after: welcome view check failed after the wait.'
        failure_add 'Linux quiet wait: welcome view changed or broke after the wait.'
        ok=1
    fi

    if quiet_x11_click_home "$win_id" "$bx" "$by" "$OUT_DIR/x11-quiet-after.png" "$OUT_DIR/x11-quiet-home.png" "$wx" "$wy" "$ww" "$wh" "$app_pid"; then
        summary_add "- Linux quiet wait post-wait action: opened home view ($(head -n 1 "$LOG_DIR/x11-quiet-home-stats.txt"))."
    else
        summary_add '- Linux quiet wait post-wait action: could not open home view.'
        failure_add 'Linux quiet wait: could not open home view after the quiet wait.'
        ok=1
    fi

    DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" >/dev/null 2>&1 || true
    DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Alt+F4 >/dev/null 2>&1 || true
    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        ACTIVE_APP_PID=''
        summary_add "- Linux quiet wait app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "Linux quiet wait: app exited with code $app_rc."
            ok=1
        fi
    else
        failure_add 'Linux quiet wait: app did not exit cleanly on window close.'
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        ok=1
    fi
    return "$ok"
}

run_quiet_wait_session() {
    local app_bin="$1"
    local quiet_data="$WORK_ROOT/quiet-wait-data"
    local win_id='' leftover='' wait_rc=0 ok=0

    X11_DISPLAY=':94'
    mkdir -p "$quiet_data"
    summary_add '## Quiet connection wait (02 B168 to B170, 14 B3, B139 to B141)'

    Xvfb "$X11_DISPLAY" -screen 0 1280x800x24 -ac +extension GLX +render -noreset >"$LOG_DIR/x11-quiet-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        failure_add 'Linux quiet wait: Xvfb did not start.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY"; exec openbox --sm-disable ) >"$LOG_DIR/x11-quiet-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        failure_add 'Linux quiet wait: openbox did not register.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$quiet_data" XDG_SESSION_TYPE='x11'; exec setsid "$app_bin" ) \
        >"$LOG_DIR/x11-quiet-app-stdout.log" 2>"$LOG_DIR/x11-quiet-app-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_id="$(x11_wait_for_window "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_id" ]; then
        if ! run_quiet_wait_checks "$win_id" "$ACTIVE_APP_PID" "$quiet_data"; then
            ok=1
        fi
    else
        failure_add 'Linux quiet wait: window did not appear.'
        terminate_pid_bounded "$ACTIVE_APP_PID" 3
        ACTIVE_APP_PID=''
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
        failure_add "Linux quiet wait: raktar-server stayed alive after close ($leftover)."
        terminate_leftover_servers "$ACTIVE_APP_SID" "$REAL_SERVER_BIN"
        ok=1
    fi

    if ! check_app_logs_clean 'Linux quiet wait' "$quiet_data" "$LOG_DIR/x11-quiet-app-stdout.log" "$LOG_DIR/x11-quiet-app-stderr.log"; then
        ok=1
    fi
    copy_server_logs 'quiet-wait' "$quiet_data"
    cleanup_all
    return "$ok"
}
