#!/usr/bin/env bash
set -euo pipefail

# Thin shell glue that starts Xvfb and openbox and runs the Rust linux_walk quiet-wait proof.

run_quiet_wait_session() {
    local app_bin="$1"
    local quiet_display=':94'
    local rc=0

    X11_DISPLAY="$quiet_display"
    Xvfb "$quiet_display" -screen 0 1280x800x24 -ac +extension GLX +render -noreset \
        >"$LOG_DIR/x11-quiet-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        failure_add 'Linux quiet wait: Xvfb did not start.'
        cleanup_all
        return 1
    fi

    ( unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS; export DISPLAY="$quiet_display"; exec openbox --sm-disable ) \
        >"$LOG_DIR/x11-quiet-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        failure_add 'Linux quiet wait: openbox did not register.'
        cleanup_all
        return 1
    fi

    "$LINUX_WALK_BIN" quiet-wait \
        --backend x11 \
        --display "$quiet_display" \
        --app-bin "$app_bin" \
        --server-bin "$SERVER_BIN" \
        --fake-agent-bin "$FAKE_AGENT_BIN" \
        --check-views-bin "$CHECK_VIEWS_BIN" \
        --out-dir "$OUT_DIR" \
        --work-dir "$WORK_ROOT" \
        --summary-file "$SUMMARY_PATH" \
        --failures-file "$FAILURES_PATH" || rc=$?

    cleanup_all
    return "$rc"
}
