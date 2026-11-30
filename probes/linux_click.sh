#!/usr/bin/env bash
# Drives probes/linux_click.rs under Xvfb with xdotool and checks every handler fired.
# usage: probes/linux_click.sh [path/to/linux_click]   (needs Xvfb, xdotool, dbus-daemon)
set -euo pipefail
BIN=${1:-target/debug/examples/linux_click}
export DISPLAY=${PROBE_DISPLAY:-:98}
unset WAYLAND_DISPLAY
Xvfb "$DISPLAY" -screen 0 800x600x24 -nolisten tcp >/dev/null 2>&1 & XVFB=$!
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | { read -r a; read -r p; echo "export DBUS_SESSION_BUS_ADDRESS='$a' BUS=$p"; })"
OUT=$(mktemp)
trap 'kill $APP $XVFB $BUS 2>/dev/null || true; rm -f "$OUT"' EXIT
for _ in $(seq 50); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.1; done
"$BIN" >"$OUT" 2>/dev/null & APP=$!
WID=
for _ in $(seq 100); do WID=$(xdotool search --onlyvisible --pid "$APP" 2>/dev/null | tail -1 || true); [ -n "$WID" ] && break; sleep 0.1; done
[ -n "$WID" ] || { echo "no window" >&2; exit 1; }
sleep 1
xdotool windowfocus --sync "$WID" 2>/dev/null || true
click() { xdotool mousemove --window "$WID" "$1" "$2" click 1; sleep 0.3; }
click 70 57                      # button
click 60 113                     # switch
click 120 177                    # field, then type and submit
xdotool type --window "$WID" --delay 20 "hello"; xdotool key --window "$WID" Return; sleep 0.3
click 50 237                     # checkbox
xdotool mousemove --window "$WID" 52 297 mousedown 1 mousemove --window "$WID" 150 297 mouseup 1
sleep 0.5
click 60 357                     # stepper's value: select it, type a new one, commit
xdotool key --window "$WID" ctrl+a; xdotool type --window "$WID" --delay 40 "427"
xdotool key --window "$WID" Return; sleep 0.3
xdotool key --window "$WID" Escape; sleep 0.2
xdotool key --window "$WID" ctrl+o; sleep 0.2
xdotool key --window "$WID" ctrl+s; sleep 0.3
xdotool keyup ctrl
fail=0
for want in "clicked" "switch true" "submit hello" "check On" "slider" "stepper 427" "open" "save"; do
  grep -q "^$want" "$OUT" && echo "ok   $want" || { echo "FAIL $want"; fail=1; }
done
exit $fail
