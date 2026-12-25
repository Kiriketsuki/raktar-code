#!/usr/bin/env bash
set -euo pipefail

run_x11_held_key_proof() {
    local app_bin="$1"
    local proof_display=':97'
    local fake_agent_bin="$PROGRAMS_DIR/raktar-fake-agent"
    local proof_bin="$PROGRAMS_DIR/examples/x11_held_key_proof"
    local proof_work="$WORK_ROOT/x11-held-key"
    local rc=0

    if [ ! -x "$fake_agent_bin" ]; then
        failure_add "X11 held-key proof: missing executable $fake_agent_bin."
        return 1
    fi
    if [ ! -x "$proof_bin" ]; then
        failure_add "X11 held-key proof: missing executable $proof_bin."
        return 1
    fi

    rm -rf "$proof_work"
    mkdir -p "$proof_work"
    X11_DISPLAY="$proof_display"

    Xvfb "$proof_display" -screen 0 1280x800x24 -ac +extension GLX +render -noreset \
        >"$LOG_DIR/x11-held-key-xvfb.log" 2>&1 &
    ACTIVE_XVFB_PID=$!
    if ! x11_wait_for_display; then
        failure_add "X11 held-key proof: Xvfb did not start."
        cleanup_all
        return 1
    fi

    (
        unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
        export DISPLAY="$proof_display"
        exec openbox --sm-disable
    ) >"$LOG_DIR/x11-held-key-openbox.log" 2>&1 &
    ACTIVE_WM_PID=$!
    if ! x11_wait_for_wm; then
        failure_add "X11 held-key proof: openbox did not register."
        cleanup_all
        return 1
    fi

    "$proof_bin" \
        --display "$proof_display" \
        --app-bin "$app_bin" \
        --server-bin "$REAL_SERVER_BIN" \
        --fake-agent-bin "$fake_agent_bin" \
        --out-dir "$OUT_DIR" \
        --work-dir "$proof_work" \
        --summary-file "$SUMMARY_PATH" \
        >"$LOG_DIR/x11-held-key-proof.log" 2>&1 || rc=$?

    cleanup_all
    if [ -d "$proof_work/xdg/raktar-code/logs" ]; then
        mkdir -p "$LOG_DIR/x11-held-key-server"
        cp -f "$proof_work/xdg/raktar-code/logs/"* "$LOG_DIR/x11-held-key-server/" 2>/dev/null || true
    fi
    if [ "$rc" -ne 0 ]; then
        failure_add "X11 held-key proof exited with code $rc."
        return 1
    fi
    return 0
}
