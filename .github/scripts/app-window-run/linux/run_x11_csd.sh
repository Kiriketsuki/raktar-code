#!/usr/bin/env bash
set -euo pipefail

x11_csd_wait_for_wm() {
    local tries=0
    while [ "$tries" -lt 60 ]; do
        if DISPLAY="$X11_DISPLAY" xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id # 0x' \
            && DISPLAY="$X11_DISPLAY" xprop -root _NET_SUPPORTED 2>/dev/null | grep -q '_GTK_FRAME_EXTENTS'; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

x11_csd_wait_for_gtk_extents() {
    local win_id="$1"
    local tries=0 line='' vals='' il=0 ir=0 it=0 ib=0
    while [ "$tries" -lt 60 ]; do
        line="$(x11_read_prop "$win_id" _GTK_FRAME_EXTENTS)"
        if printf '%s\n' "$line" | grep -q '_GTK_FRAME_EXTENTS(CARDINAL) = '; then
            vals="$(printf '%s\n' "$line" | awk -F'= ' '{ gsub(/,/, "", $2); print $2 }')"
            read -r il ir it ib <<< "$vals"
            if [ "${il:-0}" -gt 0 ] && [ "${ir:-0}" -gt 0 ] && [ "${it:-0}" -gt 0 ] && [ "${ib:-0}" -gt 0 ]; then
                printf '%s %s %s %s' "$il" "$ir" "$it" "$ib"
                return 0
            fi
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

x11_csd_wait_for_welcome() {
    local cx="$1" cy="$2" cw="$3" ch="$4" app_pid="$5"
    local elapsed=0 steps=$((WELCOME_VIEW_WAIT_SECONDS * 2)) btn=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-welcome.png" >"$LOG_DIR/x11-csd-scrot.log" 2>&1 || true
        if btn="$("$CHECK_VIEWS_BIN" welcome "$OUT_DIR/x11-csd-welcome.png" "$cx" "$cy" "$cw" "$ch" 2>"$LOG_DIR/x11-csd-welcome-stats.txt")"; then
            printf '%s' "$btn"
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_csd_click_and_wait_home() {
    local win_id="$1" bx="$2" by="$3" cx="$4" cy="$5" cw="$6" ch="$7" app_pid="$8"
    local elapsed=0 steps=$((HOME_VIEW_WAIT_SECONDS * 2))
    {
        printf 'content_rect=%s %s %s %s\n' "$cx" "$cy" "$cw" "$ch"
        printf 'click_target=%s %s\n' "$bx" "$by"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$bx" "$by" click 1 2>&1
    } > "$LOG_DIR/x11-csd-click.log" 2>&1

    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-home.png" >"$LOG_DIR/x11-csd-scrot-home.log" 2>&1 || true
        if "$CHECK_VIEWS_BIN" home "$OUT_DIR/x11-csd-welcome.png" "$OUT_DIR/x11-csd-home.png" "$cx" "$cy" "$cw" "$ch" >"$LOG_DIR/x11-csd-home-stats.txt" 2>&1; then
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_csd_check_resize_move_max() {
    local win_id="$1" wx="$2" wy="$3" ww="$4" wh="$5" il="$6" ir="$7" it="$8" ib="$9"
    local rx=0 ry=0 geom='' nx=0 ny=0 nw=0 nh=0 cx=0 cy=0 cw=0 ch=0 drag_x=0 drag_y=0 ok=0

    : > "$LOG_DIR/x11-csd-actions.log"
    rx=$((wx + ww - 4))
    ry=$((wy + wh - 4))
    x11_drag_pointer "$win_id" "$rx" "$ry" $((rx - 100)) $((ry - 80)) "$LOG_DIR/x11-csd-actions.log"
    sleep 0.6
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r nx ny nw nh <<< "$geom"
        if [ "$nw" -lt "$ww" ] && [ "$nh" -lt "$wh" ]; then
            summary_add "- X11 CSD corner drag resized window from ${ww}x${wh} to ${nw}x${nh}."
            wx="$nx"
            wy="$ny"
            ww="$nw"
            wh="$nh"
            DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-resized.png" >"$LOG_DIR/x11-csd-scrot-resized.log" 2>&1 || true
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-csd-resized.png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-csd-buttons-resized.txt" 2>&1; then
                failure_add 'X11 CSD: top-bar buttons missing after corner resize.'
                ok=1
            fi
        else
            summary_add "- X11 CSD corner drag did not shrink window (${ww}x${wh} -> ${nw}x${nh})."
            failure_add 'X11 CSD: lower-right corner drag did not resize the window.'
            ok=1
        fi
    else
        failure_add 'X11 CSD: could not read geometry after corner resize.'
        return 1
    fi

    cx=$((wx + il + 1))
    cy=$((wy + it + 1))
    cw=$((ww - il - ir - 2))
    drag_x=$((cx + cw / 2))
    drag_y=$((cy + 18))
    x11_drag_pointer "$win_id" "$drag_x" "$drag_y" $((drag_x + 40)) $((drag_y + 25)) "$LOG_DIR/x11-csd-actions.log"
    sleep 0.6
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r nx ny nw nh <<< "$geom"
        if [ "$nx" -ne "$wx" ] || [ "$ny" -ne "$wy" ]; then
            summary_add "- X11 CSD top-bar drag moved window from ($wx,$wy) to ($nx,$ny)."
            wx="$nx"
            wy="$ny"
            ww="$nw"
            wh="$nh"
        else
            summary_add "- X11 CSD top-bar drag did not move window from ($wx,$wy)."
            failure_add 'X11 CSD: top-bar free-space drag did not move the window.'
            ok=1
        fi
    else
        failure_add 'X11 CSD: could not read geometry after top-bar move.'
        return 1
    fi

    cx=$((wx + il + 1))
    cy=$((wy + it + 1))
    cw=$((ww - il - ir - 2))
    drag_x=$((cx + cw / 2))
    drag_y=$((cy + 18))
    {
        printf 'double_click=(%s,%s)\n' "$drag_x" "$drag_y"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$drag_x" "$drag_y" click --repeat 2 --delay 80 1 2>&1
    } >> "$LOG_DIR/x11-csd-actions.log" 2>&1
    sleep 0.8
    if x11_window_is_maximized "$win_id"; then
        summary_add '- X11 CSD top-bar double click maximized the window.'
        if geom="$(x11_window_geometry "$win_id")"; then
            read -r nx ny nw nh <<< "$geom"
            DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-maximized.png" >"$LOG_DIR/x11-csd-scrot-max.log" 2>&1 || true
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-csd-maximized.png" present "$nx" "$ny" "$nw" "$nh" >"$LOG_DIR/x11-csd-buttons-max.txt" 2>&1; then
                failure_add 'X11 CSD: top-bar buttons missing after maximize.'
                ok=1
            fi
        fi
    else
        summary_add '- X11 CSD top-bar double click did not maximize the window.'
        failure_add 'X11 CSD: top-bar double click did not maximize the window.'
        ok=1
    fi
    return "$ok"
}

x11_csd_verify_and_close() {
    local win_id="$1" app_pid="$2" csd_data="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 extents='' il=8 ir=8 it=8 ib=8
    local cx=0 cy=0 cw=0 ch=0 btn='' bx=0 by=0 motif='' app_rc=0 ok=0

    summary_add "- Window opened on X11 CSD (xfwm4): id=$win_id title='$EXPECTED_TITLE' class='$EXPECTED_CLASS'"
    if ! geom="$(x11_window_geometry "$win_id")"; then
        failure_add 'X11 CSD: could not read window geometry via xwininfo.'
        return 1
    fi
    read -r wx wy ww wh <<< "$geom"
    if ! "$CHECK_VIEWS_BIN" window-size "$ww" "$wh" >"$LOG_DIR/x11-csd-size-check.txt" 2>&1; then
        summary_add "- X11 CSD window size rejected ($(head -n 1 "$LOG_DIR/x11-csd-size-check.txt"))."
        failure_add "X11 CSD: window size ${ww}x${wh} looks like an error dialog or undersized window."
        return 1
    fi

    if wait_for_server_ready "$csd_data" "$SERVER_READY_WAIT_SECONDS"; then
        summary_add '- Local server reported ready in X11 CSD run.'
    else
        summary_add '- Local server did not report ready in X11 CSD run.'
        failure_add 'X11 CSD: local server did not report ready.'
        ok=1
    fi

    if extents="$(x11_csd_wait_for_gtk_extents "$win_id")"; then
        read -r il ir it ib <<< "$extents"
        summary_add "- X11 CSD _GTK_FRAME_EXTENTS confirmed ($il, $ir, $it, $ib)."
    else
        summary_add '- X11 CSD _GTK_FRAME_EXTENTS was not set.'
        failure_add 'X11 CSD: window did not set non-zero _GTK_FRAME_EXTENTS for client decorations.'
        ok=1
    fi

    motif="$(x11_read_prop "$win_id" _MOTIF_WM_HINTS)"
    if printf '%s\n' "$motif" | grep -Eq '=\s*(0x)?2,\s*(0x)?0,\s*(0x)?0'; then
        summary_add "- X11 CSD _MOTIF_WM_HINTS disables server frame ($motif)."
    else
        summary_add "- X11 CSD _MOTIF_WM_HINTS unexpected ($motif)."
        failure_add 'X11 CSD: _MOTIF_WM_HINTS did not disable server decorations.'
        ok=1
    fi

    cx=$((wx + il + 1))
    cy=$((wy + it + 1))
    cw=$((ww - il - ir - 2))
    ch=$((wh - it - ib - 2))
    if btn="$(x11_csd_wait_for_welcome "$cx" "$cy" "$cw" "$ch" "$app_pid")"; then
        read -r bx by <<< "$btn"
        summary_add "- X11 CSD welcome view ready ($(head -n 1 "$LOG_DIR/x11-csd-welcome-stats.txt"))."
    else
        summary_add "- X11 CSD welcome view did not appear ($(head -n 1 "$LOG_DIR/x11-csd-welcome-stats.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 CSD: welcome view with two buttons did not appear.'
        ok=1
    fi

    if "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-csd-welcome.png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-csd-buttons-welcome.txt" 2>&1; then
        summary_add "- X11 CSD top-bar buttons present on welcome ($(head -n 1 "$LOG_DIR/x11-csd-buttons-welcome.txt"))."
    else
        summary_add "- X11 CSD top-bar buttons missing on welcome ($(head -n 1 "$LOG_DIR/x11-csd-buttons-welcome.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 CSD: top-bar window buttons did not appear under client decorations.'
        ok=1
    fi

    x11_capture_windows_to "$win_id" "$LOG_DIR/x11-csd-windows.txt"
    if [ "$ok" -eq 0 ]; then
        if x11_csd_click_and_wait_home "$win_id" "$bx" "$by" "$cx" "$cy" "$cw" "$ch" "$app_pid"; then
            summary_add "- X11 CSD click at ($bx, $by) opened home view ($(head -n 1 "$LOG_DIR/x11-csd-home-stats.txt"))."
            verify_cross_view_rejection 'X11 CSD' "$OUT_DIR/x11-csd-welcome.png" "$OUT_DIR/x11-csd-home.png" "$cx" "$cy" "$cw" "$ch" || ok=1
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-csd-home.png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-csd-buttons-home.txt" 2>&1; then
                failure_add 'X11 CSD: top-bar window buttons missing on home view.'
                ok=1
            fi
            x11_csd_check_resize_move_max "$win_id" "$wx" "$wy" "$ww" "$wh" "$il" "$ir" "$it" "$ib" || ok=1
        else
            summary_add "- X11 CSD home view check failed ($(head -n 1 "$LOG_DIR/x11-csd-home-stats.txt" 2>/dev/null || printf 'no stats'))."
            failure_add 'X11 CSD: click on Start without an agent did not open the home view.'
            ok=1
        fi
    fi

    local close_x=0 close_y=0
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r wx wy ww wh <<< "$geom"
    fi
    close_x=$((wx + ww - 23))
    close_y=$((wy + 18))
    {
        printf '=== click close button at (%s, %s) ===\n' "$close_x" "$close_y"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$close_x" "$close_y" click 1 2>&1 || true
    } > "$LOG_DIR/x11-csd-close.log" 2>&1
    if ! wait_for_process_exit "$app_pid" 8; then
        summary_add '- X11 CSD top-right close button click did not close the window.'
        failure_add 'X11 CSD: clicking the top-right close button did not close the window.'
        ok=1
        DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Alt+F4 >>"$LOG_DIR/x11-csd-close.log" 2>&1 || true
    else
        summary_add '- X11 CSD top-right close button closed the window cleanly.'
    fi

    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        ACTIVE_APP_PID=''
        summary_add "- X11 CSD app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "X11 CSD: app exited with code $app_rc after close."
            ok=1
        fi
    else
        summary_add '- X11 CSD app did not close cleanly within the limit.'
        failure_add 'X11 CSD: app did not exit cleanly on window close.'
        terminate_pid_bounded "$app_pid" 3
        ACTIVE_APP_PID=''
        ok=1
    fi
    return "$ok"
}

run_x11_csd_session() {
    local app_bin="$1"
    local csd_data="$WORK_ROOT/x11-csd-data"
    local wm_config="$WORK_ROOT/xfwm4-config"
    local win_id='' leftover='' wait_rc=0 ok=0 app_rc=0

    X11_DISPLAY=':98'
    mkdir -p "$csd_data" "$wm_config"
    summary_add '## X11 CSD run (xfwm4 compositor)'

    Xvfb "$X11_DISPLAY" -screen 0 1280x800x24 -ac +extension GLX +extension Composite +render -noreset >"$LOG_DIR/x11-csd-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        summary_add '- Xvfb did not become ready for X11 CSD run.'
        failure_add 'X11 CSD: Xvfb did not start.'
        cleanup_all
        return 1
    fi

    (
        unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
        export DISPLAY="$X11_DISPLAY" XDG_CONFIG_HOME="$wm_config"
        exec xfwm4 --compositor=on
    ) >"$LOG_DIR/x11-csd-xfwm4.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_csd_wait_for_wm; then
        x11_capture_windows_to '' "$LOG_DIR/x11-csd-windows.txt"
        summary_add '- xfwm4 with compositor and _GTK_FRAME_EXTENTS did not become ready.'
        failure_add 'X11 CSD: xfwm4 did not advertise _GTK_FRAME_EXTENTS.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY"; collect_gpu_info 'x11-csd' )
    (
        unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
        export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$csd_data" XDG_SESSION_TYPE='x11'
        exec setsid "$app_bin"
    ) >"$LOG_DIR/x11-csd-app-stdout.log" 2>"$LOG_DIR/x11-csd-app-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_id="$(x11_wait_for_window "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_id" ]; then
        if ! x11_csd_verify_and_close "$win_id" "$ACTIVE_APP_PID" "$csd_data"; then
            ok=1
        fi
    else
        x11_capture_windows_to '' "$LOG_DIR/x11-csd-windows.txt"
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-welcome.png" >"$LOG_DIR/x11-csd-scrot.log" 2>&1 || true
        if [ "$wait_rc" -eq 2 ]; then
            wait "$ACTIVE_APP_PID" || app_rc=$?
            ACTIVE_APP_PID=''
            summary_add "- X11 CSD app exited before opening a window (code $app_rc)."
            failure_add "X11 CSD: app exited with code $app_rc before opening a window."
        else
            summary_add "- X11 CSD window did not appear within $WINDOW_WAIT_SECONDS seconds."
            failure_add "X11 CSD: no window appeared within $WINDOW_WAIT_SECONDS seconds."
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
        summary_add "- X11 CSD leftover raktar-server pids: $leftover"
        failure_add "X11 CSD: raktar-server stayed alive after close ($leftover)."
        terminate_leftover_servers "$ACTIVE_APP_SID" "$REAL_SERVER_BIN"
        ok=1
    fi

    if ! check_app_logs_clean 'X11 CSD' "$csd_data" "$LOG_DIR/x11-csd-app-stdout.log" "$LOG_DIR/x11-csd-app-stderr.log"; then
        ok=1
    fi
    copy_server_logs 'x11-csd' "$csd_data"
    cleanup_all
    return "$ok"
}
