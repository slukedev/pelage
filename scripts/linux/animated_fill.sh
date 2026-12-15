#!/usr/bin/env bash
# usage: animated_fill.sh <animated_fill binary>
#   Clicks the first check of the animated_fill probe on a headless Xvfb and checks the fill:
#   it moved over several frames, landed on 1, and nothing drew once the row had gone.
# needs: Xvfb, xdotool, dbus-daemon and a Vulkan driver (lavapipe when VK_ICD_FILENAMES is unset).
set -euo pipefail

bin=${1:?usage: animated_fill.sh <animated_fill binary>}
[[ -x $bin ]] || { echo "animated_fill: $bin is not an executable" >&2; exit 2; }

export DISPLAY=${FILL_DISPLAY:-:98}
if [[ -z ${VK_ICD_FILENAMES:-} ]]; then
  for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do
    [[ -f $icd ]] && export VK_ICD_FILENAMES=$icd && break
  done
fi
unset WAYLAND_DISPLAY
log=$(mktemp)
pids=()
app=
cleanup() {
  [[ -n $app ]] && kill "$app" 2>/dev/null
  (( ${#pids[@]} )) && kill "${pids[@]}" 2>/dev/null
  rm -f "$log"
  return 0
}
trap cleanup EXIT

Xvfb "$DISPLAY" -screen 0 800x600x24 -nolisten tcp >/dev/null 2>&1 &
pids+=("$!")
for (( i = 0; i < 50; i++ )); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.1; done
{ read -r DBUS_SESSION_BUS_ADDRESS; read -r bus; } < <(dbus-daemon --session --fork --print-address=1 --print-pid=1)
export DBUS_SESSION_BUS_ADDRESS
pids+=("$bus")

"$bin" >"$log" 2>&1 &
app=$!
window=
for (( i = 0; i < 100; i++ )); do
  window=$(xdotool search --onlyvisible --pid "$app" 2>/dev/null | tail -n 1 || true)
  [[ -n $window ]] && break
  sleep 0.1
done
[[ -n $window ]] || { echo "animated_fill: no window" >&2; cat "$log" >&2; exit 1; }
sleep 1
xdotool mousemove --window "$window" 22 22 click 1
wait "$app" || true
app=

fail() { echo "animated_fill: $*" >&2; grep -v '^\[' "$log" >&2; exit 1; }
grep -q '^click' "$log" || fail "the click never reached the check"
grep -q '^stuck' "$log" && fail "the fill did not move"
moving=$(awk '$1 == "render" && $6 > 0 && $6 < 1' "$log" | wc -l)
(( moving >= 3 )) || fail "the fill moved over $moving frames"
awk '$1 == "render"' "$log" | tail -n 1 | grep -q 'value 1.000' || fail "the fill did not land on 1"
hidden=$(awk '$1 == "hidden" { print $2 }' "$log")
[[ -n $hidden ]] || fail "the row was never removed"
# The list redraws without the row and its scroll bar may fade; then nothing draws while idle.
late=$(awk -v at="$hidden" '$1 == "frame" && $2 > at + 1500' "$log" | wc -l)
(( late == 0 )) || fail "$late frames drew while idle"
echo "animated_fill: the fill moved over $moving frames, landed and went idle"
