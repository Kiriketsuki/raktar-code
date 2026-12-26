#!/usr/bin/env bash
set -euo pipefail

# Thin shell glue that starts X11/Wayland displays and runs the Rust linux_walk program.

write_labwc_config() {
    local cfg_dir="$1"
    local exec_cmd="${2:-}"
    mkdir -p "$cfg_dir"
    {
        cat <<'EOF'
<?xml version="1.0"?>
<labwc_config>
  <core>
    <decoration>client</decoration>
  </core>
  <placement>
    <policy>center</policy>
  </placement>
  <windowRules>
    <windowRule identifier="raktar-code" serverDecoration="no" />
  </windowRules>
EOF
        if [ -n "$exec_cmd" ]; then
            cat <<EOF
  <keyboard>
    <keybind key="C-A-F9">
      <action name="Execute">
        <command>${exec_cmd}</command>
      </action>
    </keybind>
  </keyboard>
EOF
        fi
        printf '</labwc_config>\n'
    } > "$cfg_dir/rc.xml"
}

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
    local wl_cfg="$WORK_ROOT/labwc-walk-config"
    local exec_cmd="$WORK_ROOT/wayland-walk/labwc-second-start.sh"
    local comp_rc=0 rc=0

    WAYLAND_MAX_SOCK=''
    mkdir -p "$wl_runtime"
    chmod 700 "$wl_runtime"
    write_labwc_config "$wl_cfg" "$exec_cmd"
    summary_add "- labwc version: $(labwc --version 2>&1 | head -n 1 || printf 'unknown')"

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec labwc -C "$wl_cfg" -d
    ) >"$LOG_DIR/wayland-walk-labwc.log" 2>&1 &
    ACTIVE_WM_PID=$!

    wl_max_wait_for_compositor "$wl_runtime" "$ACTIVE_WM_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        failure_add "Wayland walk: headless labwc did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi
    if ! wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr --output HEADLESS-1 --custom-mode 1280x800 >/dev/null 2>&1 \
        && ! wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr --output HEADLESS-1 --mode 1280x800 >/dev/null 2>&1; then
        failure_add 'Wayland walk: wlr-randr failed to set 1280x800 output.'
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" walk \
        --backend wayland \
        --wayland-display "$WAYLAND_MAX_SOCK" \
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

run_sway_second_start_trial_session() {
    local app_bin="$1"
    local wl_runtime="$WORK_ROOT/sway-trial-runtime"
    local sway_conf="$WORK_ROOT/sway-trial.conf"
    local comp_rc=0 rc=0

    WAYLAND_SOCKET_NAME=''
    WAYLAND_SWAY_SOCK=''
    mkdir -p "$wl_runtime"
    chmod 700 "$wl_runtime"
    printf 'output HEADLESS-1 resolution 1280x800\ndefault_border none\nfor_window [app_id="raktar-code"] floating enable\n' > "$sway_conf"
    summary_add "- sway version: $(sway --version 2>&1 | head -n 1 || printf 'unknown')"

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec sway -c "$sway_conf" -d
    ) >"$LOG_DIR/sway-trial-compositor.log" 2>&1 &
    ACTIVE_SWAY_PID=$!

    wayland_wait_for_compositor "$wl_runtime" "$ACTIVE_SWAY_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        failure_add "Sway second-start trial: headless sway did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" sway-second-start \
        --wayland-display "$WAYLAND_SOCKET_NAME" \
        --sway-sock "$WAYLAND_SWAY_SOCK" \
        --runtime-dir "$wl_runtime" \
        --app-bin "$app_bin" \
        --server-bin "$SERVER_BIN" \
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

    if ! printf 'Xft.dpi: %s\n' "$dpi" | DISPLAY="$scale_display" xrdb -merge \
        >"$LOG_DIR/x11-scale-${pct}-xrdb.log" 2>&1; then
        failure_add "X11 scale ${pct}%: xrdb -merge failed for Xft.dpi ${dpi}."
        cleanup_all
        return 1
    fi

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
    local wl_cfg="$WORK_ROOT/labwc-scale-${pct}-config"
    local comp_rc=0 rc=0

    WAYLAND_MAX_SOCK=''
    mkdir -p "$wl_runtime"
    chmod 700 "$wl_runtime"
    write_labwc_config "$wl_cfg"

    (
        unset DISPLAY DBUS_SESSION_BUS_ADDRESS
        export XDG_RUNTIME_DIR="$wl_runtime" XDG_SESSION_TYPE='wayland'
        export WLR_BACKENDS='headless' WLR_LIBINPUT_NO_DEVICES='1' WLR_RENDERER='pixman'
        exec labwc -C "$wl_cfg" -d
    ) >"$LOG_DIR/wayland-scale-${pct}-labwc.log" 2>&1 &
    ACTIVE_WM_PID=$!

    wl_max_wait_for_compositor "$wl_runtime" "$ACTIVE_WM_PID" || comp_rc=$?
    if [ "$comp_rc" -ne 0 ]; then
        failure_add "Wayland scale ${pct}%: headless labwc did not start (rc=$comp_rc)."
        cleanup_all
        return 1
    fi
    if ! wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr --output HEADLESS-1 --custom-mode 2560x1600 --scale "$factor" >/dev/null 2>&1 \
        && ! wl_max_run "$wl_runtime" "$WAYLAND_MAX_SOCK" wlr-randr --output HEADLESS-1 --mode 2560x1600 --scale "$factor" >/dev/null 2>&1; then
        failure_add "Wayland scale ${pct}%: wlr-randr failed to set 2560x1600 scale ${factor}."
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" scale \
        --backend wayland \
        --wayland-display "$WAYLAND_MAX_SOCK" \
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
