#!/usr/bin/env bash
set -euo pipefail

# Keep the clipboard and the input driver inside this proof's private display.
unset WAYLAND_DISPLAY
xvfb-run -a -s '-screen 0 1280x800x24' bash -euo pipefail -s -- "$1" <<'EOF'
check_geometry() {
  local geometry
  geometry=$(xdotool getwindowgeometry --shell "$1")
  printf '%s\n' "$geometry"
  grep -Fxq "WIDTH=$2" <<< "$geometry"
  grep -Fxq "HEIGHT=$3" <<< "$geometry"
}

printf %s "Raktar clipboard probe" | xclip -selection clipboard -in
"$1" --native &
pid=$!

# The host waits for each X11 input event while it serves selection requests.
expanded=$(timeout 30s xdotool search --onlyvisible --sync --name '^Raktar UI proof - Expanded$')
check_geometry "$expanded" 496 288
test "$(timeout 5s xclip -selection clipboard -out)" = "Raktar café"
echo "External X11 clipboard read passed"
xdotool mousemove --window "$expanded" 48 72 click 1

restored=$(timeout 15s xdotool search --onlyvisible --sync --name '^Raktar UI proof - Restored$')
test "$expanded" = "$restored"
check_geometry "$restored" 480 272
xdotool key --window "$restored" z
wait "$pid"
echo "X11 click, key and size checks passed"
EOF
