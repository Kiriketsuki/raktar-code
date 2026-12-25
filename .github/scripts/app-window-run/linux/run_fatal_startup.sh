#!/usr/bin/env bash
set -euo pipefail

x11_count_visible_windows() {
    local app_pid="$1"
    local count=0 dec_id=''
    while IFS= read -r dec_id; do
        [ -n "$dec_id" ] || continue
        count=$((count + 1))
    done < <(DISPLAY="$X11_DISPLAY" xdotool search --onlyvisible --pid "$app_pid" 2>/dev/null || true)
    printf '%s' "$count"
}

x11_wait_for_error_dialog() {
    local wx="$1" wy="$2" ww="$3" wh="$4" app_pid="$5"
    local elapsed=0 steps=$((HOME_VIEW_WAIT_SECONDS * 2)) btn=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-fatal-startup.png" >"$LOG_DIR/x11-fatal-scrot.log" 2>&1 || true
        if btn="$("$CHECK_VIEWS_BIN" error-dialog "$OUT_DIR/x11-fatal-startup.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/x11-fatal-startup-stats.txt")"; then
            printf '%s' "$btn"
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

fatal_startup_verify_logs() {
    local fatal_data="$1"
    local log_files=()
    local f='' ok=0
    if [ -d "$fatal_data/raktar-code/logs" ]; then
        for f in "$fatal_data/raktar-code/logs"/server-log-*.log; do
            [ -f "$f" ] && log_files+=("$f")
        done
    fi
    if [ "${#log_files[@]}" -eq 0 ]; then
        summary_add '- Fatal startup error (A2): no app log file was written.'
        failure_add 'Fatal startup error (A2): app log file missing.'
        return 1
    fi
    if "$CHECK_VIEWS_BIN" log-has-marker 'event=error_window' "${log_files[@]}" >"$LOG_DIR/x11-fatal-log-event.txt" 2>&1 \
        && "$CHECK_VIEWS_BIN" log-has-marker 'origin=startup' "${log_files[@]}" >"$LOG_DIR/x11-fatal-log-origin.txt" 2>&1; then
        summary_add "- Fatal startup error (A2) log verified ($(head -n 1 "$LOG_DIR/x11-fatal-log-event.txt"), $(head -n 1 "$LOG_DIR/x11-fatal-log-origin.txt"))."
    else
        summary_add '- Fatal startup error (A2) log markers missing.'
        failure_add 'Fatal startup error (A2): app log did not record event=error_window origin=startup.'
        ok=1
    fi
    if "$CHECK_VIEWS_BIN" log-has-marker 'panic location=' "${log_files[@]}" >/dev/null 2>&1 \
        || "$CHECK_VIEWS_BIN" log-has-marker 'panicked at' "${log_files[@]}" >/dev/null 2>&1; then
        summary_add '- Fatal startup error (A2) log contains a panic.'
        failure_add 'Fatal startup error (A2): app log contains a panic.'
        ok=1
    fi
    return "$ok"
}

fatal_startup_verify_and_quit() {
    local win_id="$1" app_pid="$2" fatal_data="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 win_count=0 btn='' qx=0 qy=0 leftover='' app_rc=0 ok=0

    summary_add "- Fatal startup error (08 B5, E3, A2) window opened: id=$win_id title='$EXPECTED_TITLE' class='$EXPECTED_CLASS'"
    win_count="$(x11_count_visible_windows "$app_pid")"
    if [ "$win_count" -ne 1 ]; then
        summary_add "- Fatal startup error (A2) visible window count=$win_count (expected 1)."
        failure_add "Fatal startup error (A2): expected 1 visible window, saw $win_count."
        ok=1
    else
        summary_add '- Fatal startup error (A2) visible window count is 1 (no main window opened).'
    fi

    if ! geom="$(x11_window_geometry "$win_id")"; then
        failure_add 'Fatal startup error (A2): could not read error window geometry via xwininfo.'
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        return 1
    fi
    read -r wx wy ww wh <<< "$geom"

    leftover="$(find_leftover_server_pids "$ACTIVE_APP_SID" "$REAL_SERVER_BIN")"
    if [ -n "$leftover" ]; then
        summary_add "- Fatal startup error (A2) unexpected raktar-server pids: $leftover"
        failure_add "Fatal startup error (A2): raktar-server started despite missing binary override ($leftover)."
        ok=1
    fi

    if btn="$(x11_wait_for_error_dialog "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
        read -r qx qy <<< "$btn"
        summary_add "- Fatal startup error (A2) dialog verified ($(head -n 1 "$LOG_DIR/x11-fatal-startup-stats.txt")), Quit at ($qx, $qy)."
    else
        summary_add "- Fatal startup error (A2) dialog check failed ($(head -n 1 "$LOG_DIR/x11-fatal-startup-stats.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'Fatal startup error (A2): error dialog picture or Quit button check failed.'
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        return 1
    fi

    x11_capture_windows_to "$win_id" "$LOG_DIR/x11-fatal-startup-windows.txt"
    {
        printf 'window_geom=%s %s %s %s\n' "$wx" "$wy" "$ww" "$wh"
        printf 'quit_click=%s %s\n' "$qx" "$qy"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$qx" "$qy" click 1 2>&1 || true
    } > "$LOG_DIR/x11-fatal-quit-click.log" 2>&1

    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        ACTIVE_APP_PID=''
        summary_add "- Fatal startup error (A2) Quit ended the app with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "Fatal startup error (A2): app exited with code $app_rc after clicking Quit."
            ok=1
        fi
    else
        summary_add '- Fatal startup error (A2) clicking Quit did not end the app within the limit.'
        failure_add 'Fatal startup error (A2): clicking Quit did not end the app.'
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        ok=1
    fi

    return "$ok"
}

run_fatal_startup_session() {
    local app_bin="$1"
    local fatal_data="$WORK_ROOT/fatal-startup-data"
    local missing_server="$WORK_ROOT/fatal-startup-missing/raktar-server"
    local win_id='' wait_rc=0 ok=0 app_rc=0 leftover=''

    X11_DISPLAY=':97'
    mkdir -p "$fatal_data"
    summary_add '## Fatal startup error run (08 B5, E3, A2)'

    Xvfb "$X11_DISPLAY" -screen 0 1280x800x24 -ac +extension GLX +render -noreset >"$LOG_DIR/x11-fatal-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        summary_add '- Fatal startup error (A2): Xvfb did not become ready.'
        failure_add 'Fatal startup error (A2): Xvfb did not start.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY"; exec openbox --sm-disable ) >"$LOG_DIR/x11-fatal-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        summary_add '- Fatal startup error (A2): openbox did not register as window manager.'
        failure_add 'Fatal startup error (A2): openbox did not register as window manager.'
        cleanup_all
        return 1
    fi

    (
        unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
        export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$fatal_data" XDG_SESSION_TYPE='x11'
        export RAKTAR_SERVER_BIN="$missing_server"
        exec setsid "$app_bin"
    ) >"$LOG_DIR/x11-fatal-app-stdout.log" 2>"$LOG_DIR/x11-fatal-app-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_id="$(x11_wait_for_window "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_id" ]; then
        if ! fatal_startup_verify_and_quit "$win_id" "$ACTIVE_APP_PID" "$fatal_data"; then
            ok=1
        fi
    else
        x11_capture_windows_to '' "$LOG_DIR/x11-fatal-startup-windows.txt"
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-fatal-startup.png" >"$LOG_DIR/x11-fatal-scrot.log" 2>&1 || true
        if [ "$wait_rc" -eq 2 ]; then
            wait "$ACTIVE_APP_PID" || app_rc=$?
            ACTIVE_APP_PID=''
            summary_add "- Fatal startup error (A2): app exited before opening the error window (code $app_rc)."
            failure_add "Fatal startup error (A2): app exited with code $app_rc before opening the error window."
        else
            summary_add "- Fatal startup error (A2): error window did not appear within $WINDOW_WAIT_SECONDS seconds."
            failure_add "Fatal startup error (A2): no error window appeared within $WINDOW_WAIT_SECONDS seconds."
            terminate_pid_bounded "$ACTIVE_APP_PID" 3
            ACTIVE_APP_PID=''
        fi
        ok=1
    fi

    leftover="$(find_leftover_server_pids "$ACTIVE_APP_SID" "$REAL_SERVER_BIN")"
    if [ -n "$leftover" ]; then
        summary_add "- Fatal startup error (A2) leftover raktar-server pids: $leftover"
        failure_add "Fatal startup error (A2): raktar-server stayed alive ($leftover)."
        terminate_leftover_servers "$ACTIVE_APP_SID" "$REAL_SERVER_BIN"
        ok=1
    fi

    fatal_startup_verify_logs "$fatal_data" || ok=1
    copy_server_logs 'fatal-startup' "$fatal_data"
    cleanup_all
    return "$ok"
}
