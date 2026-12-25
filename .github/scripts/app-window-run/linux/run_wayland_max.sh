#!/usr/bin/env bash
set -euo pipefail

# Centered 960x660 window on 1280x800 output: x=160, y=70, right=1120.
# Maximize button is the middle 46 px slot on the right: center x=1051, y=88.
WL_MAX_CENTER_X=160
WL_MAX_CENTER_Y=70
WL_MAX_NORMAL_BTN_X=1051
WL_MAX_NORMAL_BTN_Y=88
WL_MAX_NORMAL_BAR_X=640
WL_MAX_NORMAL_BAR_Y=88
WL_MAX_FULL_BTN_X=1211
WL_MAX_FULL_BTN_Y=18
WL_MAX_FULL_BAR_X=640
WL_MAX_FULL_BAR_Y=18

wl_max_run() {
    local wl_runtime="$1" wl_sock="$2"
    shift 2
    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$wl_sock"
        "$@"
    )
}

wl_max_log_cmd() {
    local wl_runtime="$1" wl_sock="$2" log_file="$3"
    shift 3
    local rc=0
    {
        printf '=== cmd: %s ===\n' "$*"
        wl_max_run "$wl_runtime" "$wl_sock" "$@" || rc=$?
        printf 'exit=%s\n' "$rc"
    } >> "$log_file" 2>&1
    return "$rc"
}

wl_max_move_to() {
    local wl_runtime="$1" wl_sock="$2" x="$3" y="$4" log_file="$5"
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl pointer move -5000 -5000 || true
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl pointer move "$x" "$y" || true
}

wl_max_click_at() {
    local wl_runtime="$1" wl_sock="$2" x="$3" y="$4" log_file="$5"
    wl_max_move_to "$wl_runtime" "$wl_sock" "$x" "$y" "$log_file"
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl pointer click || true
}

wl_max_double_click_at() {
    local wl_runtime="$1" wl_sock="$2" x="$3" y="$4" log_file="$5"
    wl_max_move_to "$wl_runtime" "$wl_sock" "$x" "$y" "$log_file"
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl pointer click || true
    sleep 0.08
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl pointer click || true
}

wl_max_wait_for_compositor() {
    local wl_runtime="$1" wm_pid="$2"
    local tries=0 sock=''
    while [ "$tries" -lt 60 ]; do
        if ! kill -0 "$wm_pid" 2>/dev/null; then
            return 2
        fi
        sock="$(wayland_find_socket "$wl_runtime" || true)"
        if [ -n "$sock" ] && wl_max_run "$wl_runtime" "$sock" wlr-randr >/dev/null 2>&1; then
            WAYLAND_MAX_SOCK="$sock"
            return 0
        fi
        sleep "$POLL_INTERVAL"
        tries=$((tries + 1))
    done
    return 1
}

wl_max_wait_toplevel() {
    local wl_runtime="$1" wl_sock="$2" app_pid="$3" max_secs="$4"
    shift 4
    local elapsed=0 steps=$((max_secs * 4))
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$app_pid" 2>/dev/null; then
            return 2
        fi
        if wl_max_run "$wl_runtime" "$wl_sock" wlrctl toplevel find "$@" >/dev/null 2>&1; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

wl_max_close_and_wait() {
    local wl_runtime="$1" wl_sock="$2" app_pid="$3" app_sid="$4" label="$5" log_file="$6"
    local app_rc=0 ok=0 leftover='' server_wait=0

    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel close "app_id:$EXPECTED_CLASS" || true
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

wl_max_launch_app() {
    local app_bin="$1" wl_data="$2" wl_runtime="$3" wl_sock="$4" tag="$5"
    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER
        export XDG_DATA_HOME="$wl_data" XDG_RUNTIME_DIR="$wl_runtime"
        export WAYLAND_DISPLAY="$wl_sock" XDG_SESSION_TYPE='wayland'
        exec setsid "$app_bin"
    ) >"$LOG_DIR/wayland-${tag}-stdout.log" 2>"$LOG_DIR/wayland-${tag}-stderr.log" &
    ACTIVE_APP_PID=$!
    ACTIVE_APP_SID="$ACTIVE_APP_PID"
}

wl_max_check_maximized_shot() {
    local wl_runtime="$1" wl_sock="$2" shot="$3" tag="$4"
    local ok=0
    wl_max_run "$wl_runtime" "$wl_sock" grim "$shot" >"$LOG_DIR/wayland-${tag}-grim.log" 2>&1 || true
    if "$CHECK_VIEWS_BIN" bar-touches-edges "$shot" 0 0 1280 800 >"$LOG_DIR/wayland-${tag}-bar-edges.txt" 2>&1; then
        summary_add "- Wayland ($tag) maximized bar touches outer edges ($(head -n 1 "$LOG_DIR/wayland-${tag}-bar-edges.txt"))."
    else
        failure_add "Wayland ($tag): maximized top bar did not touch outer edges."
        ok=1
    fi
    if ! "$CHECK_VIEWS_BIN" top-bar-buttons "$shot" present 0 0 1280 800 >"$LOG_DIR/wayland-${tag}-buttons.txt" 2>&1; then
        failure_add "Wayland ($tag): top-bar buttons missing while maximized."
        ok=1
    fi
    return "$ok"
}

wl_max_step_maximize_and_close() {
    local app_bin="$1" wl_data="$2" wl_runtime="$3" wl_sock="$4"
    local log_file="$LOG_DIR/wayland-max-first-wlrctl.log"
    local ok=0 maxed=1

    : > "$log_file"
    wl_max_launch_app "$app_bin" "$wl_data" "$wl_runtime" "$wl_sock" 'max-first'
    if ! wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" "$WINDOW_WAIT_SECONDS" "app_id:$EXPECTED_CLASS"; then
        wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel list || true
        failure_add 'Wayland (labwc launch1): window did not appear.'
        terminate_pid_bounded "$ACTIVE_APP_PID" 3
        ACTIVE_APP_PID=''
        return 1
    fi
    wait_for_server_ready "$wl_data" "$SERVER_READY_WAIT_SECONDS" || true
    sleep 1.0
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel list || true
    wl_max_run "$wl_runtime" "$wl_sock" grim "$OUT_DIR/wayland-max-before.png" >"$LOG_DIR/wayland-max-before-grim.log" 2>&1 || true
    "$CHECK_VIEWS_BIN" top-bar-buttons "$OUT_DIR/wayland-max-before.png" present \
        "$WL_MAX_CENTER_X" "$WL_MAX_CENTER_Y" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" \
        >"$LOG_DIR/wayland-max-before-buttons.txt" 2>&1 || true

    # Click our own maximize button first; if needed, double-click the top bar.
    wl_max_click_at "$wl_runtime" "$wl_sock" "$WL_MAX_NORMAL_BTN_X" "$WL_MAX_NORMAL_BTN_Y" "$log_file"
    if wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" 4 "app_id:$EXPECTED_CLASS" 'state:maximized'; then
        maxed=0
        summary_add '- Wayland (labwc) top-bar maximize button click maximized the window.'
    else
        wl_max_double_click_at "$wl_runtime" "$wl_sock" "$WL_MAX_NORMAL_BAR_X" "$WL_MAX_NORMAL_BAR_Y" "$log_file"
        if wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" 4 "app_id:$EXPECTED_CLASS" 'state:maximized'; then
            maxed=0
            summary_add '- Wayland (labwc) top-bar double click maximized the window.'
        fi
    fi

    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel list || true
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel find "app_id:$EXPECTED_CLASS" 'state:maximized' || true
    if [ "$maxed" -eq 0 ]; then
        sleep 1.2
        wl_max_check_maximized_shot "$wl_runtime" "$wl_sock" "$OUT_DIR/wayland-max-first.png" 'max-first' || ok=1
    else
        wl_max_run "$wl_runtime" "$wl_sock" grim "$OUT_DIR/wayland-max-first.png" >"$LOG_DIR/wayland-max-first-grim.log" 2>&1 || true
        failure_add 'Wayland (labwc): window did not enter maximized state after clicking maximize button or double clicking top bar.'
        ok=1
    fi
    wl_max_close_and_wait "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" "$ACTIVE_APP_SID" 'Wayland max-first' "$log_file" || ok=1
    check_app_logs_clean 'Wayland max-first' "$wl_data" "$LOG_DIR/wayland-max-first-stdout.log" "$LOG_DIR/wayland-max-first-stderr.log" || ok=1
    if [ "$ok" -eq 0 ]; then
        wayland_check_saved_placement "$wl_data" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" true 'max-first' || ok=1
    fi
    return "$ok"
}

wl_max_step_reopen_and_restore() {
    local app_bin="$1" wl_data="$2" wl_runtime="$3" wl_sock="$4"
    local log_file="$LOG_DIR/wayland-max-reopened-wlrctl.log"
    local ok=0 restored=1

    : > "$log_file"
    wl_max_launch_app "$app_bin" "$wl_data" "$wl_runtime" "$wl_sock" 'max-reopened'
    if ! wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" "$WINDOW_WAIT_SECONDS" "app_id:$EXPECTED_CLASS"; then
        wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel list || true
        failure_add 'Wayland (labwc restart): window did not reopen.'
        terminate_pid_bounded "$ACTIVE_APP_PID" 3
        ACTIVE_APP_PID=''
        return 1
    fi
    wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel list || true
    if wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" 10 "app_id:$EXPECTED_CLASS" 'state:maximized'; then
        summary_add '- Wayland (labwc) restart reopened maximized.'
        sleep 1.2
        wl_max_check_maximized_shot "$wl_runtime" "$wl_sock" "$OUT_DIR/wayland-max-reopened.png" 'max-reopened' || ok=1
        # Restore via our own maximize button first; if needed, double-click the top bar.
        wl_max_click_at "$wl_runtime" "$wl_sock" "$WL_MAX_FULL_BTN_X" "$WL_MAX_FULL_BTN_Y" "$log_file"
        if wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" 4 "app_id:$EXPECTED_CLASS" 'state:unmaximized'; then
            restored=0
            summary_add '- Wayland (labwc) restart maximize button click restored the window.'
        else
            wl_max_double_click_at "$wl_runtime" "$wl_sock" "$WL_MAX_FULL_BAR_X" "$WL_MAX_FULL_BAR_Y" "$log_file"
            if wl_max_wait_toplevel "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" 4 "app_id:$EXPECTED_CLASS" 'state:unmaximized'; then
                restored=0
                summary_add '- Wayland (labwc) restart top-bar double click restored the window.'
            fi
        fi
        wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel list || true
        if [ "$restored" -eq 0 ]; then
            sleep 1.2
            wl_max_run "$wl_runtime" "$wl_sock" grim "$OUT_DIR/wayland-max-restored.png" >"$LOG_DIR/wayland-max-restored-grim.log" 2>&1 || true
        else
            wl_max_run "$wl_runtime" "$wl_sock" grim "$OUT_DIR/wayland-max-restored.png" >"$LOG_DIR/wayland-max-restored-grim.log" 2>&1 || true
            failure_add 'Wayland (labwc restart): window did not leave maximized state on restore.'
            ok=1
        fi
    else
        wl_max_log_cmd "$wl_runtime" "$wl_sock" "$log_file" wlrctl toplevel find "app_id:$EXPECTED_CLASS" 'state:maximized' || true
        wl_max_run "$wl_runtime" "$wl_sock" grim "$OUT_DIR/wayland-max-reopened.png" >"$LOG_DIR/wayland-max-reopened-grim.log" 2>&1 || true
        summary_add '- Wayland (labwc) restart did not reopen maximized.'
        failure_add 'Wayland (labwc restart): saved maximized state did not survive restart.'
        ok=1
    fi
    wl_max_close_and_wait "$wl_runtime" "$wl_sock" "$ACTIVE_APP_PID" "$ACTIVE_APP_SID" 'Wayland max-reopened' "$log_file" || ok=1
    check_app_logs_clean 'Wayland max-reopened' "$wl_data" "$LOG_DIR/wayland-max-reopened-stdout.log" "$LOG_DIR/wayland-max-reopened-stderr.log" || ok=1
    if [ "$ok" -eq 0 ]; then
        wayland_check_saved_placement "$wl_data" "$WAYLAND_RESIZE_TARGET_W" "$WAYLAND_RESIZE_TARGET_H" false 'max-restored' || ok=1
    fi
    return "$ok"
}

wayland_run_maximized_restart_session() {
    local app_bin="$1" seed_placement="$2"
    local wl_data="$WORK_ROOT/wayland-max-data"
    local wl_runtime="$WORK_ROOT/wayland-max-runtime"
    local wl_cfg="$WORK_ROOT/labwc-config"
    local comp_rc=0 ok=0

    WAYLAND_MAX_SOCK=''
    mkdir -p "$wl_data/raktar-code" "$wl_runtime" "$wl_cfg"
    chmod 700 "$wl_runtime"
    if [ ! -f "$seed_placement" ]; then
        failure_add 'Wayland (labwc): missing saved 960x660 placement from floating run.'
        return 1
    fi
    cp "$seed_placement" "$wl_data/raktar-code/window-placement.json"
    cat > "$wl_cfg/rc.xml" <<'EOF'
<?xml version="1.0"?>
<labwc_config>
  <core>
    <decoration>client</decoration>
  </core>
  <placement>
    <policy>center</policy>
  </placement>
  <keyboard>
    <keybind key="A-F10">
      <action name="ToggleMaximize" direction="both" />
    </keybind>
  </keyboard>
  <windowRules>
    <windowRule identifier="raktar-code" serverDecoration="no" />
  </windowRules>
</labwc_config>
EOF
    summary_add '## Wayland maximized restart run (labwc stacking)'

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec labwc -C "$wl_cfg" -d
    ) >"$LOG_DIR/wayland-labwc.log" 2>&1 &
    ACTIVE_WM_PID=$!

    wl_max_wait_for_compositor "$wl_runtime" "$ACTIVE_WM_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        summary_add "- Headless labwc did not become ready (rc=$comp_rc)."
        failure_add "Wayland (labwc): headless compositor did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi
    wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr --output HEADLESS-1 --custom-mode 1280x800 >/dev/null 2>&1 \
        || wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr --output HEADLESS-1 --mode 1280x800 >/dev/null 2>&1 \
        || true
    wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr >"$LOG_DIR/wayland-max-outputs.txt" 2>&1 || true
    summary_add "- Headless labwc started on WAYLAND_DISPLAY=$WAYLAND_MAX_SOCK."

    wl_max_step_maximize_and_close "$app_bin" "$wl_data" "$wl_runtime" "$WAYLAND_MAX_SOCK" || ok=1
    if [ "$ok" -eq 0 ]; then
        wl_max_step_reopen_and_restore "$app_bin" "$wl_data" "$wl_runtime" "$WAYLAND_MAX_SOCK" || ok=1
    fi

    copy_server_logs 'wayland-max' "$wl_data"
    cleanup_all
    return "$ok"
}
