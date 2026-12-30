#!/usr/bin/env bash
set -euo pipefail

x11_read_prop() {
    local wid="$1" prop="$2" output
    output=$(DISPLAY="$X11_DISPLAY" xprop -id "$wid" "$prop" 2>/dev/null) || return 0
    printf '%s\n' "$output"
}

x11_root_has() {
    local output
    output=$(DISPLAY="$X11_DISPLAY" xprop -root "$1" 2>/dev/null) || return 1
    [[ $output == *"$2"* ]]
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

x11_visible_windows() {
    DISPLAY="$X11_DISPLAY" xdotool search --onlyvisible --pid "$1" 2>/dev/null
}

x11_find_window_id() {
    local app_pid="$1"
    local dec_id='' hex_id='' ids
    ids=$(x11_visible_windows "$app_pid") || return 1
    while IFS= read -r dec_id; do
        [ -n "$dec_id" ] || continue
        hex_id="$(printf '0x%x' "$dec_id")"
        if x11_window_matches "$hex_id" "$app_pid"; then
            printf '%s' "$hex_id"
            return 0
        fi
    done <<< "$ids"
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
        if x11_root_has _NET_SUPPORTING_WM_CHECK 'window id # 0x'; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

x11_capture_windows_to() {
    local win_id="${1:-}"
    local out_file="$2"
    {
        printf '=== xprop -root _NET_CLIENT_LIST _NET_SUPPORTED ===\n'
        DISPLAY="$X11_DISPLAY" xprop -root _NET_CLIENT_LIST _NET_SUPPORTED 2>&1 || true
        if [ -n "$win_id" ]; then
            printf '=== xprop -id %s ===\n' "$win_id"
            DISPLAY="$X11_DISPLAY" xprop -id "$win_id" 2>&1 || true
        fi
        printf '=== xwininfo -root -tree ===\n'
        DISPLAY="$X11_DISPLAY" xwininfo -root -tree 2>&1 || true
    } > "$out_file"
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

x11_drag_pointer() {
    local win_id="$1" x0="$2" y0="$3" x1="$4" y1="$5" log_file="$6"
    local step_x=0 step_y=0 xn="$x0" yn="$y0"
    local xm=$(((x0 + x1) / 2))
    local ym=$(((y0 + y1) / 2))
    local loc='' X='' Y='' SCREEN='' WINDOW=''
    if [ "$x1" -gt "$x0" ]; then
        step_x=4
    elif [ "$x1" -lt "$x0" ]; then
        step_x=-4
    fi
    if [ "$y1" -gt "$y0" ]; then
        step_y=4
    elif [ "$y1" -lt "$y0" ]; then
        step_y=-4
    fi
    xn=$((x0 + step_x))
    yn=$((y0 + step_y))
    printf 'drag (%s,%s) -> (%s,%s) -> (%s,%s) -> (%s,%s)\n' "$x0" "$y0" "$xn" "$yn" "$xm" "$ym" "$x1" "$y1" >> "$log_file"
    DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" >>"$log_file" 2>&1 || true
    if ! DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$x0" "$y0" mousedown 1 >>"$log_file" 2>&1; then
        return 1
    fi
    sleep 0.15
    if ! DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$xn" "$yn" >>"$log_file" 2>&1; then
        DISPLAY="$X11_DISPLAY" xdotool mouseup 1 >>"$log_file" 2>&1 || true
        return 1
    fi
    sleep 0.25
    if ! DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$xm" "$ym" >>"$log_file" 2>&1; then
        DISPLAY="$X11_DISPLAY" xdotool mouseup 1 >>"$log_file" 2>&1 || true
        return 1
    fi
    sleep 0.15
    if ! DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$x1" "$y1" >>"$log_file" 2>&1; then
        DISPLAY="$X11_DISPLAY" xdotool mouseup 1 >>"$log_file" 2>&1 || true
        return 1
    fi
    sleep 0.20
    if ! DISPLAY="$X11_DISPLAY" xdotool mouseup 1 >>"$log_file" 2>&1; then
        return 1
    fi
    if ! loc="$(DISPLAY="$X11_DISPLAY" xdotool getmouselocation --shell 2>>"$log_file")"; then
        return 1
    fi
    eval "$loc"
    printf 'end_pointer=(%s,%s) expected=(%s,%s)\n' "${X:-}" "${Y:-}" "$x1" "$y1" >> "$log_file"
    if [ -z "${X:-}" ] || [ -z "${Y:-}" ]; then
        return 1
    fi
    if ! "$CHECK_VIEWS_BIN" drag-verdict stayed "$x1" "$y1" "$X" "$Y" >>"$log_file" 2>&1; then
        return 1
    fi
    return 0
}

x11_window_is_maximized() {
    local win_id="$1"
    local state=''
    state="$(x11_read_prop "$win_id" _NET_WM_STATE)"
    [[ "$state" == *'_NET_WM_STATE_MAXIMIZED'* ]]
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
        if btn="$("$CHECK_VIEWS_BIN" welcome "$OUT_DIR/x11-welcome.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/x11-welcome-stats.txt")"; then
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
        if "$CHECK_VIEWS_BIN" home "$OUT_DIR/x11-welcome.png" "$OUT_DIR/x11-home.png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-home-stats.txt" 2>&1; then
            return 0
        fi
        sleep 0.5
        elapsed=$((elapsed + 1))
    done
    return 1
}

x11_check_move_and_maximize() {
    local win_id="$1" wx="$2" wy="$3" ww="$4" wh="$5"
    local pts='' free_x=0 free_y=0 ctrl_x=0 ctrl_y=0 dx=0 dy=0 geom='' nx=0 ny=0 nw=0 nh=0 verdict='' ok=0

    : > "$LOG_DIR/x11-move-max.log"
    if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/x11-move-max.log")"; then
        failure_add 'X11 openbox: could not compute top-bar drag points.'
        return 1
    fi
    read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
    if ! x11_drag_pointer "$win_id" "$free_x" "$free_y" $((free_x + dx)) $((free_y + dy)) "$LOG_DIR/x11-move-max.log"; then
        summary_add '- X11 openbox top-bar free drag pointer command failed.'
        failure_add 'X11 openbox: xdotool failed during top-bar free drag.'
        return 1
    fi
    sleep 0.5
    if geom="$(x11_window_geometry "$win_id")"; then
        read -r nx ny nw nh <<< "$geom"
        if verdict="$("$CHECK_VIEWS_BIN" drag-verdict moved "$wx" "$wy" "$nx" "$ny" 2>&1)"; then
            summary_add "- X11 openbox top-bar drag moved window ($verdict)."
            wx="$nx"
            wy="$ny"
            ww="$nw"
            wh="$nh"
            if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/x11-move-max.log")"; then
                failure_add 'X11 openbox: could not compute control drag points.'
                return 1
            fi
            read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
            if ! x11_drag_pointer "$win_id" "$ctrl_x" "$ctrl_y" $((ctrl_x + dx)) $((ctrl_y + dy)) "$LOG_DIR/x11-move-max.log"; then
                summary_add '- X11 openbox top-bar control drag pointer command failed.'
                failure_add 'X11 openbox: xdotool failed during top-bar control drag.'
                return 1
            fi
            sleep 0.5
            if geom="$(x11_window_geometry "$win_id")"; then
                read -r nx ny nw nh <<< "$geom"
                if verdict="$("$CHECK_VIEWS_BIN" drag-verdict stayed "$wx" "$wy" "$nx" "$ny" 2>&1)"; then
                    summary_add "- X11 openbox top-bar control drag (08 B11, A5) kept window ($verdict)."
                else
                    summary_add "- X11 openbox top-bar control drag moved window ($verdict)."
                    failure_add 'X11 openbox: top-bar control drag moved the window.'
                    wx="$nx"
                    wy="$ny"
                    ww="$nw"
                    wh="$nh"
                    ok=1
                fi
            else
                failure_add 'X11 openbox: could not read window geometry after control drag.'
                return 1
            fi
        else
            summary_add "- X11 openbox top-bar drag did not move window ($verdict)."
            failure_add 'X11 openbox: top-bar free-space drag did not move the window.'
            ok=1
        fi
    else
        failure_add 'X11 openbox: could not read window geometry after move.'
        return 1
    fi

    if ! pts="$("$CHECK_VIEWS_BIN" drag-points "$wx" "$wy" "$ww" "$wh" 96 2>>"$LOG_DIR/x11-move-max.log")"; then
        failure_add 'X11 openbox: could not compute top-bar double-click point.'
        return 1
    fi
    read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
    {
        printf 'double_click=(%s,%s)\n' "$free_x" "$free_y"
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$free_x" "$free_y" click --repeat 2 --delay 80 1 2>&1
    } >> "$LOG_DIR/x11-move-max.log" 2>&1
    sleep 0.8
    if x11_window_is_maximized "$win_id"; then
        summary_add '- X11 openbox top-bar double click maximized the window.'
        if geom="$(x11_window_geometry "$win_id")"; then
            read -r nx ny nw nh <<< "$geom"
            if pts="$("$CHECK_VIEWS_BIN" drag-points "$nx" "$ny" "$nw" "$nh" 96 2>>"$LOG_DIR/x11-move-max.log")"; then
                read -r free_x free_y ctrl_x ctrl_y dx dy <<< "$pts"
            fi
        fi
        printf 'second_double_click=(%s,%s)\n' "$free_x" "$free_y" >> "$LOG_DIR/x11-move-max.log"
        DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$free_x" "$free_y" click --repeat 2 --delay 80 1 >>"$LOG_DIR/x11-move-max.log" 2>&1 || true
        sleep 0.8
        if x11_window_is_maximized "$win_id"; then
            summary_add '- X11 openbox second double click did not clear maximized state.'
            failure_add 'X11 openbox: second top-bar double click did not clear maximized state.'
            ok=1
        else
            summary_add '- X11 openbox second top-bar double click cleared maximized state.'
        fi
    else
        summary_add '- X11 openbox top-bar double click did not maximize the window.'
        failure_add 'X11 openbox: top-bar double click did not maximize the window.'
        ok=1
    fi
    return "$ok"
}

x11_check_folder_dialog_failure() {
    local win_id="$1" x11_data="$2" app_pid="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 btn='' ax=0 ay=0 fx=0 fy=0 tries=0

    if ! geom="$(x11_window_geometry "$win_id")"; then
        failure_add 'X11 openbox: could not read geometry before folder dialog check.'
        return 1
    fi
    read -r wx wy ww wh <<< "$geom"
    DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-home-add.png" >"$LOG_DIR/x11-scrot-add.log" 2>&1 || true
    if ! btn="$("$CHECK_VIEWS_BIN" add-project-button "$OUT_DIR/x11-home-add.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/x11-add-btn.txt")"; then
        summary_add "- X11 openbox Add project button not found ($(head -n 1 "$LOG_DIR/x11-add-btn.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 openbox: could not locate Add project button on empty home.'
        return 1
    fi
    read -r ax ay <<< "$btn"
    DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" >/dev/null 2>&1 || true
    DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$ax" "$ay" click 1 >/dev/null 2>&1 || true

    tries=0
    btn=''
    while [ "$tries" -lt 20 ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 1
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-add-step.png" >"$LOG_DIR/x11-scrot-add.log" 2>&1 || true
        if btn="$("$CHECK_VIEWS_BIN" choose-folder-button "$OUT_DIR/x11-add-step.png" "$wx" "$wy" "$ww" "$wh" 2>"$LOG_DIR/x11-folder-btn.txt")"; then
            break
        fi
        sleep 0.4
        tries=$((tries + 1))
    done
    if [ -z "$btn" ]; then
        summary_add "- X11 openbox Choose folder button did not appear ($(head -n 1 "$LOG_DIR/x11-folder-btn.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 openbox: Add project dialog with Choose folder button did not open.'
        return 1
    fi
    read -r fx fy <<< "$btn"
    DISPLAY="$X11_DISPLAY" xdotool mousemove --sync "$fx" "$fy" click 1 >/dev/null 2>&1 || true

    tries=0
    local notice_ok=1
    while [ "$tries" -lt 20 ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 1
        fi
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-folder-notice.png" >"$LOG_DIR/x11-scrot-notice.log" 2>&1 || true
        if "$CHECK_VIEWS_BIN" notice-present "$OUT_DIR/x11-add-step.png" "$OUT_DIR/x11-folder-notice.png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-notice-stats.txt" 2>&1; then
            notice_ok=0
            break
        fi
        sleep 0.4
        tries=$((tries + 1))
    done
    if [ "$notice_ok" -ne 0 ]; then
        summary_add "- X11 openbox folder dialog failure notice did not appear ($(head -n 1 "$LOG_DIR/x11-notice-stats.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 openbox: unavailable folder dialog did not show an error notice.'
        return 1
    fi
    summary_add "- X11 openbox folder dialog notice shown ($(head -n 1 "$LOG_DIR/x11-notice-stats.txt"))."

    local log_files=()
    local f=''
    if [ -d "$x11_data/raktar-code/logs" ]; then
        for f in "$x11_data/raktar-code/logs"/server-log-*.log; do
            [ -f "$f" ] && log_files+=("$f")
        done
    fi
    if [ "${#log_files[@]}" -eq 0 ] || ! "$CHECK_VIEWS_BIN" log-has-marker 'event=folder_dialog_failed' "${log_files[@]}" >"$LOG_DIR/x11-folder-log-marker.txt" 2>&1; then
        summary_add '- X11 openbox folder dialog failure log event missing.'
        failure_add 'X11 openbox: unavailable folder dialog did not write event=folder_dialog_failed.'
        return 1
    fi
    summary_add "- X11 openbox folder dialog log event verified ($(head -n 1 "$LOG_DIR/x11-folder-log-marker.txt"))."
    DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Escape >/dev/null 2>&1 || true
    sleep 0.3
    return 0
}

x11_verify_and_close() {
    local win_id="$1" app_pid="$2" x11_data="$3"
    local geom='' wx=0 wy=0 ww=0 wh=0 btn='' bx=0 by=0 app_rc=0 ok=0
    local frame_line='' frame_top=0

    summary_add "- Window opened on X11 openbox: id=$win_id title='$EXPECTED_TITLE' class='$EXPECTED_CLASS'"
    if ! geom="$(x11_window_geometry "$win_id")"; then
        failure_add 'X11 openbox: could not read window geometry via xwininfo.'
        return 1
    fi
    read -r wx wy ww wh <<< "$geom"
    if ! "$CHECK_VIEWS_BIN" window-size "$ww" "$wh" >"$LOG_DIR/x11-size-check.txt" 2>&1; then
        summary_add "- X11 openbox window size rejected ($(head -n 1 "$LOG_DIR/x11-size-check.txt"))."
        failure_add "X11 openbox: window size ${ww}x${wh} looks like an error dialog or undersized window."
        return 1
    fi

    frame_line="$(x11_read_prop "$win_id" _NET_FRAME_EXTENTS)"
    frame_top='0'
    if [ -n "$frame_line" ]; then
        frame_top="$(printf '%s\n' "$frame_line" | awk -F'= ' '{ gsub(/,/, "", $2); split($2, a, " "); print a[3] }')"
    fi
    if [ "${frame_top:-0}" -gt 0 ]; then
        summary_add "- X11 openbox server frame extents confirmed ($frame_line)."
    else
        summary_add "- X11 openbox server frame extents missing ($frame_line)."
        failure_add 'X11 openbox: window manager frame extents top was not greater than zero.'
        ok=1
    fi

    if wait_for_server_ready "$x11_data" "$SERVER_READY_WAIT_SECONDS"; then
        summary_add '- Local server reported ready in X11 openbox run.'
    else
        summary_add '- Local server did not report ready in X11 openbox run.'
        failure_add 'X11 openbox: local server did not report ready.'
        ok=1
    fi

    if btn="$(x11_wait_for_welcome_view "$wx" "$wy" "$ww" "$wh" "$app_pid")"; then
        read -r bx by <<< "$btn"
        summary_add "- X11 openbox welcome view ready ($(head -n 1 "$LOG_DIR/x11-welcome-stats.txt"))."
    else
        summary_add "- X11 openbox welcome view did not appear ($(head -n 1 "$LOG_DIR/x11-welcome-stats.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 openbox: welcome view with two buttons did not appear.'
        ok=1
    fi

    if "$CHECK_VIEWS_BIN" no-black-border "$OUT_DIR/x11-welcome.png" "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-border-check.txt" 2>&1; then
        summary_add "- X11 openbox no-black-border check passed ($(head -n 1 "$LOG_DIR/x11-border-check.txt"))."
    else
        summary_add "- X11 openbox no-black-border check failed ($(head -n 1 "$LOG_DIR/x11-border-check.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 openbox: black border appeared around the window without a compositor.'
        ok=1
    fi

    if "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-welcome.png" absent "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-buttons-welcome.txt" 2>&1; then
        summary_add "- X11 openbox top-bar buttons absent on welcome ($(head -n 1 "$LOG_DIR/x11-buttons-welcome.txt"))."
    else
        summary_add "- X11 openbox top-bar buttons check failed on welcome ($(head -n 1 "$LOG_DIR/x11-buttons-welcome.txt" 2>/dev/null || printf 'no stats'))."
        failure_add 'X11 openbox: app drew duplicate top-bar window buttons under server decorations.'
        ok=1
    fi

    x11_capture_windows_to "$win_id" "$LOG_DIR/x11-windows.txt"
    if [ "$ok" -eq 0 ]; then
        if x11_click_and_wait_home "$win_id" "$bx" "$by" "$wx" "$wy" "$ww" "$wh" "$app_pid"; then
            summary_add "- X11 openbox click at ($bx, $by) opened home view ($(head -n 1 "$LOG_DIR/x11-home-stats.txt"))."
            verify_cross_view_rejection 'X11 openbox' "$OUT_DIR/x11-welcome.png" "$OUT_DIR/x11-home.png" "$wx" "$wy" "$ww" "$wh" || ok=1
            if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/x11-home.png" absent "$wx" "$wy" "$ww" "$wh" >"$LOG_DIR/x11-buttons-home.txt" 2>&1; then
                failure_add 'X11 openbox: app drew duplicate top-bar window buttons on home view.'
                ok=1
            fi
            x11_check_move_and_maximize "$win_id" "$wx" "$wy" "$ww" "$wh" || ok=1
            x11_check_folder_dialog_failure "$win_id" "$x11_data" "$app_pid" || ok=1
        else
            summary_add "- X11 openbox home view check failed ($(head -n 1 "$LOG_DIR/x11-home-stats.txt" 2>/dev/null || printf 'no stats'))."
            failure_add 'X11 openbox: click on Start without an agent did not open the home view.'
            ok=1
        fi
    fi

    {
        printf '=== xdotool Alt+F4 ===\n'
        DISPLAY="$X11_DISPLAY" xdotool windowactivate --sync "$win_id" 2>&1 || true
        DISPLAY="$X11_DISPLAY" xdotool key --clearmodifiers Alt+F4 2>&1 || true
    } > "$LOG_DIR/x11-close.log" 2>&1
    if wait_for_process_exit "$app_pid" "$CLOSE_WAIT_SECONDS"; then
        wait "$app_pid" || app_rc=$?
        ACTIVE_APP_PID=''
        summary_add "- X11 openbox app closed with exit code $app_rc."
        if [ "$app_rc" -ne 0 ]; then
            failure_add "X11 openbox: app exited with code $app_rc after close."
            ok=1
        fi
    else
        summary_add '- X11 openbox app did not close cleanly within the limit.'
        failure_add 'X11 openbox: app did not exit cleanly on window close.'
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
    summary_add '## X11 openbox run (server decorations)'

    Xvfb "$X11_DISPLAY" -screen 0 1280x800x24 -ac +extension GLX +render -noreset >"$LOG_DIR/x11-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        summary_add '- Xvfb did not become ready.'
        failure_add 'X11 openbox: Xvfb did not start.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY"; exec openbox --sm-disable ) >"$LOG_DIR/x11-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        summary_add '- openbox did not register as window manager in time.'
        failure_add 'X11 openbox: openbox did not register as window manager.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY"; collect_gpu_info 'x11' )
    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$X11_DISPLAY" XDG_DATA_HOME="$x11_data" XDG_SESSION_TYPE='x11'; exec setsid "$app_bin" ) \
        >"$LOG_DIR/x11-app-stdout.log" 2>"$LOG_DIR/x11-app-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"

    win_id="$(x11_wait_for_window "$ACTIVE_APP_PID")" || wait_rc=$?
    if [ "$wait_rc" -eq 0 ] && [ -n "$win_id" ]; then
        if ! x11_verify_and_close "$win_id" "$ACTIVE_APP_PID" "$x11_data"; then
            ok=1
        fi
    else
        x11_capture_windows_to '' "$LOG_DIR/x11-windows.txt"
        DISPLAY="$X11_DISPLAY" scrot -o "$OUT_DIR/x11-welcome.png" >"$LOG_DIR/x11-scrot.log" 2>&1 || true
        if [ "$wait_rc" -eq 2 ]; then
            wait "$ACTIVE_APP_PID" || app_rc=$?
            ACTIVE_APP_PID=''
            summary_add "- X11 openbox app exited before opening a window (code $app_rc)."
            failure_add "X11 openbox: app exited with code $app_rc before opening a window."
        else
            summary_add "- X11 openbox window did not appear within $WINDOW_WAIT_SECONDS seconds."
            failure_add "X11 openbox: no window appeared within $WINDOW_WAIT_SECONDS seconds."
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
        summary_add "- X11 openbox leftover raktar-server pids: $leftover"
        failure_add "X11 openbox: raktar-server stayed alive after close ($leftover)."
        terminate_leftover_servers "$ACTIVE_APP_SID" "$REAL_SERVER_BIN"
        ok=1
    fi

    if ! check_app_logs_clean 'X11 openbox' "$x11_data" "$LOG_DIR/x11-app-stdout.log" "$LOG_DIR/x11-app-stderr.log"; then
        ok=1
    fi
    copy_server_logs 'x11' "$x11_data"
    cleanup_all
    return "$ok"
}
