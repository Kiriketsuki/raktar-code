#!/usr/bin/env bash
set -euo pipefail

X11_CSD_SIZE_TOLERANCE=2

x11_csd_wait_for_wm() {
    local tries=0
    local wm_check='' supported=''
    while [ "$tries" -lt 60 ]; do
        wm_check="$(DISPLAY="$X11_DISPLAY" xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null || true)"
        supported="$(DISPLAY="$X11_DISPLAY" xprop -root _NET_SUPPORTED 2>/dev/null || true)"
        if [[ "$wm_check" == *'window id # 0x'* ]] && [[ "$supported" == *'_GTK_FRAME_EXTENTS'* ]]; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

x11_csd_size_near() {
    local actual="$1" target="$2"
    local diff=$((actual - target))
    [ "$diff" -lt 0 ] && diff=$((-diff))
    [ "$diff" -le "$X11_CSD_SIZE_TOLERANCE" ]
}

x11_csd_wait_for_welcome() {
    local wx="$1" wy="$2" ww="$3" wh="$4" app_pid="$5"
    local elapsed=0 steps=$((WELCOME_VIEW_WAIT_SECONDS * 2)) btn=''
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-welcome.png" >"$LOG_DIR/x11-csd-scrot.log" 2>&1 || true
        if btn="$("$CHECK_VIEWS_BIN" welcome "$OUT_DIR/x11-csd-welcome.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/x11-csd-welcome-stats.txt")"; then
            printf '%s' "$btn"
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_csd_click_and_wait_home() {
    local win_id="$1" bx="$2" by="$3" wx="$4" wy="$5" ww="$6" wh="$7" app_pid="$8"
    local elapsed=0 steps=$((HOME_VIEW_WAIT_SECONDS * 2))
    {
        printf 'window_rect=%s %s %s %s\n' "$wx" "$wy" "$ww" "$wh"
        printf 'click_target=%s %s\n' "$bx" "$by"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$bx" "$by" click 1 2>&1
    } > "$LOG_DIR/x11-csd-click.log" 2>&1

    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-home.png" >"$LOG_DIR/x11-csd-scrot-home.log" 2>&1 || true
        if "$CHECK_VIEWS_BIN" home "$OUT_DIR/x11-csd-welcome.png" "$OUT_DIR/x11-csd-home.png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-csd-home-stats.txt" 2>&1; then
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_csd_double_click_bar() {
    local win_id="$1" dx="$2" dy="$3" log_file="$4"
    {
        printf 'double_click=(%s,%s)\n' "$dx" "$dy"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$dx" "$dy" click --repeat 2 --delay 80 1 2>&1
    } >> "$log_file" 2>&1
    sleep 0.8
}

x11_csd_check_resize_move_max() {
    local win_id="$1" wx="$2" wy="$3" ww="$4" wh="$5"
    local rx=0 ry=0 geom='' nx=0 ny=0 nw=0 nh=0 pts='' free_x=0 free_y=0 ctrl_x=0 ctrl_y=0 dx=0 dy=0 verdict='' ok=0

    : > "$LOG_DIR/x11-csd-actions.log"
    rx=$((wx + ww - 2))
    ry=$((wy + wh - 2))
    if ! x11_drag_pointer "$win_id" "$rx" "$ry" $((rx - 100)) $((ry - 80)) "$LOG_DIR/x11-csd-actions.log"; then
        failure_add 'X11 CSD: xdotool failed during corner resize drag.'
        return 1
    fi
    sleep 0.6
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r nx ny nw nh <<< "$geom"
        if [ "$nw" -lt "$ww" ] && [ "$nh" -lt "$wh" ] && [ "$nx" -eq "$wx" ] && [ "$ny" -eq "$wy" ]; then
            summary_add "- X11 CSD corner drag resized window from ${ww}x${wh} to ${nw}x${nh} with top-left fixed at (${nx},${ny})."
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
            summary_add "- X11 CSD corner drag failed (${wx},${wy} ${ww}x${wh} -> ${nx},${ny} ${nw}x${nh})."
            failure_add 'X11 CSD: lower-right corner drag did not shrink window while keeping top-left fixed.'
            ok=1
        fi
    else
        failure_add 'X11 CSD: could not read geometry after corner resize.'
        return 1
    fi

    if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/x11-csd-actions.log")"; then
        failure_add 'X11 CSD: could not compute top-bar drag points.'
        return 1
    fi
    read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
    if ! x11_drag_pointer "$win_id" "$free_x" "$free_y" $((free_x + dx)) $((free_y + dy)) "$LOG_DIR/x11-csd-actions.log"; then
        summary_add '- X11 CSD top-bar free drag pointer command failed.'
        failure_add 'X11 CSD: xdotool failed during top-bar free drag.'
        return 1
    fi
    sleep 0.8
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r nx ny nw nh <<< "$geom"
        if verdict="$("$CHECK_VIEWS_BIN" drag-verdict moved "$wx" "$wy" "$nx" "$ny" 2>&1)"; then
            summary_add "- X11 CSD top-bar drag moved window ($verdict)."
            wx="$nx"
            wy="$ny"
            ww="$nw"
            wh="$nh"
            if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/x11-csd-actions.log")"; then
                failure_add 'X11 CSD: could not compute control drag points.'
                return 1
            fi
            read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
            if ! x11_drag_pointer "$win_id" "$ctrl_x" "$ctrl_y" $((ctrl_x + dx)) $((ctrl_y + dy)) "$LOG_DIR/x11-csd-actions.log"; then
                summary_add '- X11 CSD top-bar control drag pointer command failed.'
                failure_add 'X11 CSD: xdotool failed during top-bar control drag.'
                return 1
            fi
            sleep 0.6
            if geom="$(x11_window_geometry "$win_id")"; then
                read -r nx ny nw nh <<< "$geom"
                if verdict="$("$CHECK_VIEWS_BIN" drag-verdict stayed "$wx" "$wy" "$nx" "$ny" 2>&1)"; then
                    summary_add "- X11 CSD top-bar control drag (08 B11, A5) kept window ($verdict)."
                else
                    summary_add "- X11 CSD top-bar control drag moved window ($verdict)."
                    failure_add 'X11 CSD: top-bar control drag moved the window.'
                    wx="$nx"
                    wy="$ny"
                    ww="$nw"
                    wh="$nh"
                    ok=1
                fi
            else
                failure_add 'X11 CSD: could not read geometry after top-bar control drag.'
                return 1
            fi
        else
            summary_add "- X11 CSD top-bar drag did not move window ($verdict)."
            failure_add 'X11 CSD: top-bar free-space drag did not move the window.'
            ok=1
        fi
    else
        failure_add 'X11 CSD: could not read geometry after top-bar move.'
        return 1
    fi

    X11_CSD_NORMAL_W="$ww"
    X11_CSD_NORMAL_H="$wh"
    if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/x11-csd-actions.log")"; then
        failure_add 'X11 CSD: could not compute double-click point.'
        return 1
    fi
    read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
    x11_csd_double_click_bar "$win_id" "$free_x" "$free_y" "$LOG_DIR/x11-csd-actions.log"
    if x11_window_is_maximized "$win_id"; then
        summary_add '- X11 CSD first top-bar double click maximized the window.'
        if geom="$(x11_window_geometry "$win_id")"; then
            read -r nx ny nw nh <<< "$geom"
            DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-csd-maximized.png" >"$LOG_DIR/x11-csd-scrot-max.log" 2>&1 || true
            if "$CHECK_VIEWS_BIN" bar-touches-edges "$OUT_DIR/x11-csd-maximized.png" "$nx" "$ny" "$nw" "$nh" >"$LOG_DIR/x11-csd-bar-edges.txt" 2>&1; then
                summary_add "- X11 CSD maximized bar touches outer edges ($(head -n 1 "$LOG_DIR/x11-csd-bar-edges.txt"))."
            else
                failure_add 'X11 CSD: maximized top bar did not touch outer window edges.'
                ok=1
            fi
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-csd-maximized.png" present "$nx" "$ny" "$nw" "$nh" >"$LOG_DIR/x11-csd-buttons-max.txt" 2>&1; then
                failure_add 'X11 CSD: top-bar buttons missing after maximize.'
                ok=1
            fi
        fi
        x11_csd_double_click_bar "$win_id" $((nx + nw / 2)) $((ny + 18)) "$LOG_DIR/x11-csd-actions.log"
        if x11_window_is_maximized "$win_id"; then
            summary_add '- X11 CSD second top-bar double click did not clear maximized state.'
            failure_add 'X11 CSD: second top-bar double click did not clear maximized state.'
            ok=1
        else
            summary_add '- X11 CSD second top-bar double click cleared maximized state.'
            if geom="$(x11_window_geometry "$win_id")"; then
                read -r wx wy ww wh <<< "$geom"
            fi
            x11_csd_double_click_bar "$win_id" $((wx + ww / 2)) $((wy + 18)) "$LOG_DIR/x11-csd-actions.log"
        fi
    else
        summary_add '- X11 CSD top-bar double click did not maximize the window.'
        failure_add 'X11 CSD: top-bar double click did not maximize the window.'
        ok=1
    fi
    return "$ok"
}

x11_csd_close_and_wait_server() {
    local win_id="$1" app_pid="$2" app_sid="$3" label="$4" use_outermost_corner="$5"
    local geom='' wx=0 wy=0 ww=0 wh=0 close_x=0 close_y=0 app_rc=0 ok=0 leftover='' server_wait=0

    if [ "$use_outermost_corner" = 'yes' ]; then
        if geom="$(x11_window_geometry "$win_id")"; then
            read -r wx wy ww wh <<< "$geom"
        fi
        close_x=$((wx + ww - 1))
        close_y="$wy"
        {
            printf '=== click outermost top-right corner at (%s, %s) ===\n' "$close_x" "$close_y"
            DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
            DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$close_x" "$close_y" click 1 2>&1 || true
        } > "$LOG_DIR/x11-csd-close.log" 2>&1
        if ! wait_for_process_exit "$app_pid" 8; then
            summary_add "- $label outermost top-right corner click did not close the window."
            failure_add "$label: clicking the outermost top-right corner did not close the maximized window."
            ok=1
            DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Alt+F4 >>"$LOG_DIR/x11-csd-close.log" 2>&1 || true
        else
            summary_add "- $label outermost top-right corner ($close_x,$close_y) closed the maximized window."
        fi
    else
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" >/dev/null 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Alt+F4 >/dev/null 2>&1 || true
    fi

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

x11_csd_verify_maximized_restart() {
    local app_bin="$1" csd_data="$2" expected_w="$3" expected_h="$4"
    local win_id='' wait_rc=0 geom='' wx=0 wy=0 ww=0 wh=0 ok=0

    (
        unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
        export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$csd_data" XDG_SESSION_TYPE='x11'
        exec setsid "$app_bin"
    ) >"$LOG_DIR/x11-csd-restart-stdout.log" 2>"$LOG_DIR/x11-csd-restart-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_id="$(x11_wait_for_window "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -ne 0 ] || [ -z "$win_id" ]; then
        failure_add 'X11 CSD restart: window did not reopen.'
        terminate_pid_bounded "$ACTIVE_APP_PID" 3
        ACTIVE_APP_PID=''
        return 1
    fi
    sleep 1.0
    if x11_window_is_maximized "$win_id"; then
        summary_add '- X11 CSD restart reopened maximized.'
    else
        summary_add '- X11 CSD restart did not reopen maximized.'
        failure_add 'X11 CSD restart: saved maximized state did not survive restart.'
        ok=1
    fi
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r wx wy ww wh <<< "$geom"
        x11_csd_double_click_bar "$win_id" $((wx + ww / 2)) $((wy + 18)) "$LOG_DIR/x11-csd-actions.log"
        if geom="$(x11_window_geometry "$win_id")"; then
            read -r wx wy ww wh <<< "$geom"
            if ! x11_window_is_maximized "$win_id" && x11_csd_size_near "$ww" "$expected_w" && x11_csd_size_near "$wh" "$expected_h"; then
                summary_add "- X11 CSD restart unmaximized back to saved normal size ${ww}x${wh}."
            else
                summary_add "- X11 CSD restart unmaximize size mismatch: got ${ww}x${wh}, expected ${expected_w}x${expected_h}."
                failure_add "X11 CSD restart: unmaximize did not restore pre-maximized size ${expected_w}x${expected_h} (got ${ww}x${wh})."
                ok=1
            fi
        else
            failure_add 'X11 CSD restart: could not read window geometry after unmaximize.'
            ok=1
        fi
    else
        failure_add 'X11 CSD restart: could not read window geometry after reopen.'
        ok=1
    fi
    x11_csd_close_and_wait_server "$win_id" "$ACTIVE_APP_PID" "$ACTIVE_APP_SID" 'X11 CSD restart' 'no' || ok=1
    check_app_logs_clean 'X11 CSD restart' "$csd_data" "$LOG_DIR/x11-csd-restart-stdout.log" "$LOG_DIR/x11-csd-restart-stderr.log" || ok=1
    return "$ok"
}

x11_csd_verify_and_close() {
    local win_id="$1" app_pid="$2" csd_data="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 btn='' bx=0 by=0 motif='' ok=0

    X11_CSD_NORMAL_W=0
    X11_CSD_NORMAL_H=0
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

    motif="$(x11_read_prop "$win_id" _MOTIF_WM_HINTS)"
    if [[ "$motif" =~ =[[:space:]]*(0x)?2,[[:space:]]*(0x)?0,[[:space:]]*(0x)?0 ]]; then
        summary_add "- X11 CSD _MOTIF_WM_HINTS disables server frame ($motif)."
    else
        summary_add "- X11 CSD _MOTIF_WM_HINTS unexpected ($motif)."
        failure_add 'X11 CSD: _MOTIF_WM_HINTS did not disable server decorations.'
        ok=1
    fi

    if btn="$(x11_csd_wait_for_welcome "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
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
        if x11_csd_click_and_wait_home "$win_id" "$bx" "$by" "$wx" "$wy" "$ww" "$wh" "$app_pid"; then
            summary_add "- X11 CSD click at ($bx, $by) opened home view ($(head -n 1 "$LOG_DIR/x11-csd-home-stats.txt"))."
            verify_cross_view_rejection 'X11 CSD' "$OUT_DIR/x11-csd-welcome.png" "$OUT_DIR/x11-csd-home.png" "$wx" "$wy" "$ww" "$wh" || ok=1
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-csd-home.png" present "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-csd-buttons-home.txt" 2>&1; then
                failure_add 'X11 CSD: top-bar window buttons missing on home view.'
                ok=1
            fi
            x11_csd_check_resize_move_max "$win_id" "$wx" "$wy" "$ww" "$wh" || ok=1
        else
            summary_add "- X11 CSD home view check failed ($(head -n 1 "$LOG_DIR/x11-csd-home-stats.txt" 2>/dev/null || printf 'no stats'))."
            failure_add 'X11 CSD: click on Start without an agent did not open the home view.'
            ok=1
        fi
    fi

    x11_csd_close_and_wait_server "$win_id" "$app_pid" "$ACTIVE_APP_SID" 'X11 CSD' 'yes' || ok=1
    return "$ok"
}

run_x11_csd_session() {
    local app_bin="$1"
    local csd_data="$WORK_ROOT/x11-csd-data"
    local wm_config="$WORK_ROOT/xfwm4-config"
    local win_id='' wait_rc=0 ok=0 app_rc=0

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

    if ! check_app_logs_clean 'X11 CSD' "$csd_data" "$LOG_DIR/x11-csd-app-stdout.log" "$LOG_DIR/x11-csd-app-stderr.log"; then
        ok=1
    fi
    if [ "$ok" -eq 0 ] && [ "$X11_CSD_NORMAL_W" -gt 0 ]; then
        local placement_file="$csd_data/raktar-code/window-placement.json"
        if [ -f "$placement_file" ]; then
            cp "$placement_file" "$LOG_DIR/x11-csd-window-placement.json"
        fi
        if "$CHECK_VIEWS_BIN" saved-placement "$placement_file" with-pos "$X11_CSD_NORMAL_W" "$X11_CSD_NORMAL_H" true "$X11_CSD_SIZE_TOLERANCE" >"$LOG_DIR/x11-csd-placement-check.txt" 2>&1; then
            summary_add "- X11 CSD saved placement verified ($(head -n 1 "$LOG_DIR/x11-csd-placement-check.txt"))."
            x11_csd_verify_maximized_restart "$app_bin" "$csd_data" "$X11_CSD_NORMAL_W" "$X11_CSD_NORMAL_H" || ok=1
        else
            summary_add "- X11 CSD saved placement check failed ($(head -n 1 "$LOG_DIR/x11-csd-placement-check.txt" 2>/dev/null || printf 'missing'))."
            failure_add 'X11 CSD: saved maximized placement did not preserve pre-maximized size.'
            ok=1
        fi
    fi

    copy_server_logs 'x11-csd' "$csd_data"
    cleanup_all
    return "$ok"
}
