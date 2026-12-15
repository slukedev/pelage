#!/usr/bin/env bash
# usage: shot.sh <binary> <out.png> [seconds] [KEY=VALUE ...]
#   Screenshot a GPUI app's window on a headless Xvfb at scale 1. The app's output goes to
#   <out>.log. KEY=VALUE pairs are passed to the app's environment.
# env: SHOT_APPEARANCE=light|dark  serve that color scheme from a fake Settings portal
#      SHOT_DISPLAY                X display to use (default :99); an X server already on it is reused
#      SHOT_SIZE                   Xvfb screen (default 1280x800x24)
#      SHOT_WINDOW_SIZE            resize the window to WxH before settling, e.g. 400x720
#      SHOT_CLICKS                 after settling, click these window points in order, e.g. "40,60 120,200"
#      SHOT_KEEP_X=1               leave an Xvfb this script started running, for the next shot
#      SHOT_PYTHON                 interpreter with python3-gi (default: the first python3 that has it)
#      VK_ICD_FILENAMES            Vulkan driver (default: lavapipe, the software rasterizer, if installed)
# needs: Xvfb, xdotool, ImageMagick (import), dbus-daemon, python3-gi and a Vulkan driver.
set -euo pipefail

bin=${1:?usage: shot.sh <binary> <out.png> [seconds] [KEY=VALUE ...]}
out=${2:?usage: shot.sh <binary> <out.png> [seconds] [KEY=VALUE ...]}
settle=${3:-3}
shift $(( $# >= 3 ? 3 : 2 ))
[[ -x $bin ]] || { echo "shot: $bin is not an executable" >&2; exit 2; }
[[ $settle =~ ^[0-9]+([.][0-9]+)?$ ]] || { echo "shot: seconds must be a number" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
log=${out%.png}.log
mkdir -p "$(dirname "$out")"

export DISPLAY=${SHOT_DISPLAY:-:99}
if [[ -z ${VK_ICD_FILENAMES:-} ]]; then
  for icd in /usr/share/vulkan/icd.d/lvp_icd*.json; do
    [[ -f $icd ]] && export VK_ICD_FILENAMES=$icd && break
  done
fi
export RUST_LOG=${RUST_LOG:-info}
unset WAYLAND_DISPLAY

pids=()
app=
cleanup() {
  [[ -n $app ]] && kill "$app" 2>/dev/null
  (( ${#pids[@]} )) && kill "${pids[@]}" 2>/dev/null
  return 0
}
trap cleanup EXIT

wait_for() {
  local tries=$1
  shift
  for (( i = 0; i < tries; i++ )); do
    "$@" >/dev/null 2>&1 && return 0
    sleep 0.1
  done
  return 1
}

if ! xdotool getdisplaygeometry >/dev/null 2>&1; then
  Xvfb "$DISPLAY" -screen 0 "${SHOT_SIZE:-1280x800x24}" -nolisten tcp >/dev/null 2>&1 &
  [[ ${SHOT_KEEP_X:-} == 1 ]] || pids+=("$!")
  wait_for 50 xdotool getdisplaygeometry || { echo "shot: Xvfb did not start on $DISPLAY" >&2; exit 1; }
fi

{ read -r DBUS_SESSION_BUS_ADDRESS; read -r bus; } < <(dbus-daemon --session --fork --print-address=1 --print-pid=1)
export DBUS_SESSION_BUS_ADDRESS
pids+=("$bus")

portal_up() {
  dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
    org.freedesktop.DBus.NameHasOwner string:org.freedesktop.portal.Desktop | grep -q true
}
gi_python() {
  local py
  for py in ${SHOT_PYTHON:-} python3 /usr/bin/python3.12 /usr/bin/python3.13 /usr/bin/python3.11; do
    command -v "$py" >/dev/null 2>&1 && "$py" -c 'import gi' 2>/dev/null && { printf '%s\n' "$py"; return 0; }
  done
  return 1
}
if [[ -n ${SHOT_APPEARANCE:-} ]]; then
  py=$(gi_python) || { echo "shot: no python3 with python3-gi; set SHOT_PYTHON" >&2; exit 1; }
  "$py" "$here/fake_portal.py" "$SHOT_APPEARANCE" &
  pids+=("$!")
  wait_for 50 portal_up || { echo "shot: fake portal did not start" >&2; exit 1; }
fi

env "$@" "$bin" >"$log" 2>&1 &
app=$!

window=
for (( i = 0; i < 100; i++ )); do
  window=$(xdotool search --onlyvisible --pid "$app" 2>/dev/null | tail -n 1 || true)
  [[ -n $window ]] && break
  kill -0 "$app" 2>/dev/null || { echo "shot: app exited before showing a window; see $log" >&2; exit 1; }
  sleep 0.1
done
[[ -n $window ]] || { echo "shot: no window after 10 s; see $log" >&2; exit 1; }
if [[ -n ${SHOT_WINDOW_SIZE:-} ]]; then
  [[ $SHOT_WINDOW_SIZE =~ ^([0-9]+)x([0-9]+)$ ]] || { echo "shot: SHOT_WINDOW_SIZE must be WxH" >&2; exit 2; }
  xdotool windowsize "$window" "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}"
fi

sleep "$settle"
kill -0 "$app" 2>/dev/null || { echo "shot: app exited while settling; see $log" >&2; exit 1; }
for point in ${SHOT_CLICKS:-}; do
  [[ $point =~ ^([0-9]+),([0-9]+)$ ]] || { echo "shot: SHOT_CLICKS takes X,Y points" >&2; exit 2; }
  xdotool mousemove --window "$window" "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" click 1
  sleep 1
done
import -window "$window" "$out"
printf '%s (window %s, log %s)\n' "$out" "$window" "$log"
