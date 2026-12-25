#!/usr/bin/env bash
set -euo pipefail

EXPECTED_TITLE='Raktar Code'
WINDOW_WAIT_SECONDS=60
SETTLE_SECONDS=5
HOME_SETTLE_SECONDS=3
SERVER_READY_EXTRA_SECONDS=10
CLOSE_WAIT_SECONDS=15
POLL_INTERVAL='0.25'
SECRET_PATTERN='[0-9a-fA-F]{64}'

summary_add() {
    printf '%s\n' "$1" >> "$SUMMARY_PATH"
}

failure_add() {
    printf '%s\n' "$1" >> "$FAILURES_PATH"
}

collect_system_info() {
    local app_bin="$1"
    {
        printf '=== ldd raktar ===\n'
        ldd "$app_bin" || true
    } > "$LOG_DIR/ldd.txt" 2>&1

    {
        printf '=== font requests ===\n'
        printf 'App UI font: GPUI .SystemUIFont -> IBM Plex Sans (with GPUI fallback stack)\n'
        printf 'App code font (theme.rs): monospace\n'
        printf '=== fc-match ===\n'
        printf 'IBM Plex Sans: '
        fc-match 'IBM Plex Sans' || true
        printf 'sans-serif: '
        fc-match 'sans-serif' || true
        printf 'monospace: '
        fc-match 'monospace' || true
        printf 'DejaVu Sans: '
        fc-match 'DejaVu Sans' || true
        printf '=== installed families ===\n'
        fc-list : family | sort -u || true
    } > "$LOG_DIR/fonts.txt" 2>&1
}

collect_gpu_info() {
    local tag="$1"
    if command -v vulkaninfo >/dev/null 2>&1; then
        vulkaninfo --summary > "$LOG_DIR/${tag}-vulkaninfo.txt" 2>&1 || true
    else
        printf 'vulkaninfo not installed\n' > "$LOG_DIR/${tag}-vulkaninfo.txt"
    fi
    if command -v eglinfo >/dev/null 2>&1; then
        eglinfo > "$LOG_DIR/${tag}-eglinfo.txt" 2>&1 || true
    else
        printf 'eglinfo not installed\n' > "$LOG_DIR/${tag}-eglinfo.txt"
    fi
}

check_picture_pixels() {
    local image_path="$1"
    local stats_path="$2"
    if [ ! -s "$image_path" ]; then
        printf 'missing or empty picture: %s\n' "$image_path" > "$stats_path"
        return 1
    fi
    python3 - "$image_path" > "$stats_path" 2>&1 <<'PY'
import sys
from PIL import Image

path = sys.argv[1]
img = Image.open(path).convert("RGB")
width, height = img.size
colors = img.getcolors(maxcolors=512)
if colors is None:
    color_count_text = ">512"
    unique_enough = True
    top = []
else:
    color_count_text = str(len(colors))
    unique_enough = len(colors) > 1
    top = sorted(colors, reverse=True)[:5]

print(f"size={width}x{height} unique_colors={color_count_text}")
for count, rgb in top:
    print(f"color_rgb={rgb} pixels={count}")
if width <= 0 or height <= 0 or not unique_enough:
    sys.exit(1)
PY
}

find_welcome_button_center() {
    local image_path="$1"
    local win_x="$2"
    local win_y="$3"
    local win_w="$4"
    local win_h="$5"
    python3 - "$image_path" "$win_x" "$win_y" "$win_w" "$win_h" <<'PY'
import sys
from PIL import Image

path = sys.argv[1]
win_x, win_y, win_w, win_h = (int(v) for v in sys.argv[2:6])
img = Image.open(path).convert("RGB")
width, height = img.size
cx = max(0, min(width - 1, win_x + win_w // 2))
border = (216, 218, 223)

lines = []
y_start = max(0, win_y + 150)
y_end = min(height, win_y + min(win_h, 600))
for y in range(y_start, y_end):
    if img.getpixel((cx, y)) != border:
        continue
    run = 0
    for dx in range(-100, 101, 10):
        px = cx + dx
        if 0 <= px < width and img.getpixel((px, y)) == border:
            run += 1
    if run >= 18:
        lines.append(y)

boxes = []
idx = 0
while idx + 1 < len(lines):
    top = lines[idx]
    bottom = lines[idx + 1]
    if 24 <= (bottom - top) <= 50:
        boxes.append((top, bottom))
        idx += 2
    else:
        idx += 1

if len(boxes) >= 2:
    top, bottom = boxes[1]
    print(f"{cx} {(top + bottom) // 2}")
else:
    print(f"{cx} {win_y + 321}")
PY
}

check_picture_changed() {
    local before_path="$1"
    local after_path="$2"
    local stats_path="$3"
    if [ ! -s "$before_path" ] || [ ! -s "$after_path" ]; then
        printf 'missing picture for diff\n' > "$stats_path"
        return 1
    fi
    python3 - "$before_path" "$after_path" > "$stats_path" 2>&1 <<'PY'
import sys
from PIL import Image, ImageChops

before = Image.open(sys.argv[1]).convert("RGB")
after = Image.open(sys.argv[2]).convert("RGB")
if before.size != after.size:
    print(f"size_changed={before.size}->{after.size}")
    sys.exit(0)

diff = ImageChops.difference(before, after)
raw = diff.tobytes()
changed = sum(
    1
    for i in range(0, len(raw), 3)
    if raw[i] > 8 or raw[i + 1] > 8 or raw[i + 2] > 8
)
total = before.size[0] * before.size[1]
pct = (changed * 100.0) / total if total else 0.0
print(f"changed_pixels={changed} total_pixels={total} changed_percent={pct:.2f}")
if pct < 1.0:
    sys.exit(1)
PY
}

server_log_has_ready() {
    local data_dir="$1"
    local logs_dir="$data_dir/raktar-code/logs"
    if [ ! -d "$logs_dir" ]; then
        return 1
    fi
    grep -q -E '"event":"server_ready"|"message":"server is ready"' "$logs_dir"/server-log-*.log 2>/dev/null
}

wait_for_server_ready() {
    local data_dir="$1"
    local max_seconds="$2"
    local elapsed=0
    local steps=$((max_seconds * 4))
    while [ "$elapsed" -lt "$steps" ]; do
        if server_log_has_ready "$data_dir"; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

copy_server_logs() {
    local tag="$1"
    local data_dir="$2"
    local dest="$LOG_DIR/${tag}-server"
    mkdir -p "$dest"
    if [ -d "$data_dir/raktar-code/logs" ]; then
        cp -a "$data_dir/raktar-code/logs/." "$dest/" || true
    fi
}

find_leftover_server_pids() {
    local data_dir="$1"
    local pids=''
    local pid=''
    for proc_dir in /proc/[0-9]*; do
        pid="${proc_dir#/proc/}"
        [ -r "$proc_dir/comm" ] || continue
        if [ "$(cat "$proc_dir/comm" 2>/dev/null || true)" != 'raktar-server' ]; then
            continue
        fi
        if tr '\0' ' ' < "$proc_dir/cmdline" 2>/dev/null | grep -Fq "$data_dir"; then
            pids="${pids} ${pid}"
        elif [ -r "$proc_dir/fd" ] && ls -l "$proc_dir/fd" 2>/dev/null | grep -Fq "$data_dir"; then
            pids="${pids} ${pid}"
        fi
    done
    printf '%s' "${pids# }"
}

wait_for_process_exit() {
    local pid="$1"
    local max_seconds="$2"
    local elapsed=0
    local steps=$((max_seconds * 4))
    while [ "$elapsed" -lt "$steps" ]; do
        if ! kill -0 "$pid" 2>/dev/null; then
            return 0
        fi
        sleep "$POLL_INTERVAL"
        elapsed=$((elapsed + 1))
    done
    return 1
}

kill_leftover_servers() {
    local data_dir="$1"
    local pids
    pids="$(find_leftover_server_pids "$data_dir")"
    if [ -n "$pids" ]; then
        # shellcheck disable=SC2086
        kill -TERM $pids 2>/dev/null || true
        sleep 1
        # shellcheck disable=SC2086
        kill -KILL $pids 2>/dev/null || true
    fi
}

scan_logs_for_secrets() {
    local hits=''
    hits="$(grep -rnE "$SECRET_PATTERN" "$LOG_DIR" "$SUMMARY_PATH" 2>/dev/null | grep -v 'commit\|sha\|SHA' || true)"
    if [ -n "$hits" ]; then
        printf '%s\n' "$hits" > "$LOG_DIR/secret-scan-hits.txt"
        failure_add 'Secret scan found a 64-hex-character value in the run logs.'
        return 1
    fi
    return 0
}
