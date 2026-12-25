#!/usr/bin/env bash
set -euo pipefail

# Thin shell glue that starts X11/Wayland displays and runs the Rust linux_walk program.

run_x11_walk_session() {
    local app_bin="$1"
    local walk_display=':96'
    local rc=0

    X11_DISPLAY="$walk_display"
    Xvfb "$walk_display" -screen 0 1280x800x24 -ac +extension GLX +render -noreset \
        >"$LOG_DIR/x11-walk-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        failure_add 'X11 walk: Xvfb did not start.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$walk_display"; exec openbox --sm-disable ) \
        >"$LOG_DIR/x11-walk-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        failure_add 'X11 walk: openbox did not register.'
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" walk \
        --backend x11 \
        --display "$walk_display" \
        --app-bin "$app_bin" \
        --server-bin "$SERVER_BIN" \
        --fake-agent-bin "$FAKE_AGENT_BIN" \
        --out-dir "$OUT_DIR" \
        --work-dir "$WORK_ROOT" \
        --summary-file "$SUMMARY_PATH" \
        --failures-file "$FAILURES_PATH" || rc=$?

    cleanup_all
    return "$rc"
}

run_wayland_walk_session() {
    local app_bin="$1"
    local wl_runtime="$WORK_ROOT/wayland-walk-runtime"
    local sway_conf="$WORK_ROOT/sway-walk.conf"
    local comp_rc=0 rc=0

    WAYLAND_SOCKET_NAME=''
    WAYLAND_SWAY_SOCK=''
    mkdir -p "$wl_runtime"
    chmod 700 "$wl_runtime"
    printf 'output HEADLESS-1 resolution 1280x800\ndefault_border none\nfor_window [app_id="raktar-code"] floating enable\n' > "$sway_conf"

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec sway -c "$sway_conf" -d
    ) >"$LOG_DIR/wayland-walk-sway.log" 2>&1 &
    ACTIVE_SWAY_PID=$!

    wayland_wait_for_compositor "$wl_runtime" "$ACTIVE_SWAY_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        failure_add "Wayland walk: headless sway did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" walk \
        --backend wayland \
        --wayland-display "$WAYLAND_SOCKET_NAME" \
        --sway-sock "$WAYLAND_SWAY_SOCK" \
        --runtime-dir "$wl_runtime" \
        --app-bin "$app_bin" \
        --server-bin "$SERVER_BIN" \
        --fake-agent-bin "$FAKE_AGENT_BIN" \
        --out-dir "$OUT_DIR" \
        --work-dir "$WORK_ROOT" \
        --summary-file "$SUMMARY_PATH" \
        --failures-file "$FAILURES_PATH" || rc=$?

    cleanup_all
    return "$rc"
}

run_x11_scale_case() {
    local app_bin="$1"
    local pct="$2"
    local dpi="$3"
    local scale_display=':95'
    local rc=0

    X11_DISPLAY="$scale_display"
    Xvfb "$scale_display" -screen 0 2560x1600x24 -ac +extension GLX +render -noreset \
        >"$LOG_DIR/x11-scale-${pct}-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        failure_add "X11 scale ${pct}%: Xvfb did not start."
        cleanup_all
        return 1
    fi

    printf 'Xft.dpi: %s\n' "$dpi" | DISPLAY="$scale_display" xrdb -merge \
        >"$LOG_DIR/x11-scale-${pct}-xrdb.log" 2>&1 || true

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$scale_display"; exec openbox --sm-disable ) \
        >"$LOG_DIR/x11-scale-${pct}-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        failure_add "X11 scale ${pct}%: openbox did not register."
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" scale \
        --backend x11 \
        --display "$scale_display" \
        --scale-percent "$pct" \
        --app-bin "$app_bin" \
        --server-bin "$SERVER_BIN" \
        --out-dir "$OUT_DIR" \
        --work-dir "$WORK_ROOT" \
        --summary-file "$SUMMARY_PATH" \
        --failures-file "$FAILURES_PATH" || rc=$?

    cleanup_all
    return "$rc"
}

run_wayland_scale_case() {
    local app_bin="$1"
    local pct="$2"
    local factor="$3"
    local wl_runtime="$WORK_ROOT/wayland-scale-${pct}-runtime"
    local sway_conf="$WORK_ROOT/sway-scale-${pct}.conf"
    local comp_rc=0 rc=0

    WAYLAND_SOCKET_NAME=''
    WAYLAND_SWAY_SOCK=''
    mkdir -p "$wl_runtime"
    chmod 700 "$wl_runtime"
    printf 'output HEADLESS-1 resolution 2560x1600 scale %s\ndefault_border none\nfor_window [app_id="raktar-code"] floating enable\n' "$factor" > "$sway_conf"

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec sway -c "$sway_conf" -d
    ) >"$LOG_DIR/wayland-scale-${pct}-sway.log" 2>&1 &
    ACTIVE_SWAY_PID=$!

    wayland_wait_for_compositor "$wl_runtime" "$ACTIVE_SWAY_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        failure_add "Wayland scale ${pct}%: headless sway did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" scale \
        --backend wayland \
        --wayland-display "$WAYLAND_SOCKET_NAME" \
        --sway-sock "$WAYLAND_SWAY_SOCK" \
        --runtime-dir "$wl_runtime" \
        --scale-percent "$pct" \
        --app-bin "$app_bin" \
        --server-bin "$SERVER_BIN" \
        --out-dir "$OUT_DIR" \
        --work-dir "$WORK_ROOT" \
        --summary-file "$SUMMARY_PATH" \
        --failures-file "$FAILURES_PATH" || rc=$?

    cleanup_all
    return "$rc"
}

run_linux_scale_sessions() {
    local app_bin="$1"
    local ok=0

    summary_add '## HiDPI scale runs (125, 150 and 200 percent)'
    run_x11_scale_case "$app_bin" 125 120 || ok=1
    run_x11_scale_case "$app_bin" 150 144 || ok=1
    run_x11_scale_case "$app_bin" 200 192 || ok=1
    run_wayland_scale_case "$app_bin" 125 1.25 || ok=1
    run_wayland_scale_case "$app_bin" 150 1.5 || ok=1
    run_wayland_scale_case "$app_bin" 200 2 || ok=1
    return "$ok"
}
