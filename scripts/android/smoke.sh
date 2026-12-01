#!/usr/bin/env bash
# Launches an example on a device or emulator, screenshots it in light and dark and after a
# fling, measures its CPU at rest, and fails if the app died, crashed or panicked. An example
# that logs "smoke: tap <x> <y> expect <line>" (pixels) is tapped there once, and the run fails
# unless it then logs <line>. Scripted steps run in order after it: "smoke: step <n> tap <x> <y>
# expect <line>" taps a point, "smoke: step <n> text <label> expect <line>" taps whatever shows
# <label> (found with UI Automator); each is screenshotted as -step<n>.png, and "-" expects
# nothing. Dark mode is switched on while the app runs (-dark.png, whose status bar icons must
# turn light), then the app is launched again in dark (-dark-launch.png).
#
#   [NG_SMOKE_PAGE=<page>] scripts/android/smoke.sh <example> <serial> <out-dir> [seconds]
#
# NG_SMOKE_PAGE is passed to the app as a launch extra and names the outputs
# android-<example>-<page>-*. Writes <out-dir>/android-<example>-{light,tapped,scrolled,dark}.png, <out-dir>/android-<example>.log
# (logcat for the whole run), <out-dir>/android-<example>-idle.txt and
# <out-dir>/android-<example>-fling.txt (the window's frame stats over the fling). Builds an optimized
# library for the emulator ABI through build.sh; set SMOKE_APK to install an APK built already.
# Restores the device's night mode afterwards.
set -euo pipefail

(( $# >= 3 )) || { printf 'usage: %s <example> <serial> <out-dir> [seconds]\n' "$0" >&2; exit 2; }
example=$1
serial=$2
out=$3
seconds=${4:-6}
[[ $example =~ ^[a-z0-9_]+$ ]] || { printf 'smoke: bad example name %s\n' "$example" >&2; exit 2; }
[[ $seconds =~ ^[0-9]+$ ]] || { printf 'smoke: bad seconds %s\n' "$seconds" >&2; exit 2; }
page=${NG_SMOKE_PAGE:-}
[[ -z $page || $page =~ ^[a-z0-9_]+$ ]] || { printf 'smoke: bad page %s\n' "$page" >&2; exit 2; }
name=$example${page:+-$page}
launch_extras=()
[[ -n $page ]] && launch_extras=(--es NG_SMOKE_PAGE "$page")

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=env.sh
source "$here/env.sh"
mkdir -p "$out"
out=$(cd "$out" && pwd)
adb=(adb -s "$serial")
package="${ANDROID_APP_ID_PREFIX:-dev.sluke.nativegpui}.$example"
activity="$package/dev.sluke.nativegpui.NativeGpuiActivity"
log="$out/android-$name.log"
idle="$out/android-$name-idle.txt"

apk=${SMOKE_APK:-}
if [[ -z $apk ]]; then
  apk=$("$here/build.sh" "$example" --release --abi x86_64)
fi

"${adb[@]}" wait-for-device
until [[ $("${adb[@]}" shell getprop sys.boot_completed | tr -d '\r') == 1 ]]; do sleep 1; done

night_before=$("${adb[@]}" shell cmd uimode night | tr -d '\r' | sed -n 's/^Night mode: //p')
# Always: keep the log, show the app's last lines on failure, restore night mode.
finish() {
  local status=$?
  "${adb[@]}" logcat -d -v threadtime >"$log" 2>/dev/null || true
  if (( status != 0 )); then
    printf 'smoke: failed; the last lines from the app and the runtime:\n' >&2
    grep -E "gpui|nativegpui|AndroidRuntime|DEBUG|libc|linker|$package" "$log" | tail -n 80 >&2 || true
    # An ANR's stacks, readable on the emulator's debuggable image once adbd runs as root.
    if grep -qF "ANR in $package" "$log"; then
      "${adb[@]}" root >/dev/null 2>&1 && "${adb[@]}" wait-for-device
      "${adb[@]}" shell 'cat /data/anr/anr_* 2>/dev/null' >"$out/android-$name-anr.txt" || true
    fi
  fi
  case $night_before in
    yes|no|auto) "${adb[@]}" shell cmd uimode night "$night_before" >/dev/null || true ;;
  esac
  return "$status"
}
trap finish EXIT

# Whether the top of a capture (status bar over GPUI's surface) is all black: the emulator's
# SurfaceFlinger sometimes captures without the surface view and the status bar while it is
# starved. Such a capture is kept as <name>-black-<n>.png and retaken.
black_top() {
  python3 -I -c 'import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB").crop((0, 0, 400, 120))
sys.exit(0 if im.getextrema() == ((0, 0), (0, 0), (0, 0)) else 1)' "$1"
}

shot() {
  local attempt
  for attempt in 1 2 3; do
    "${adb[@]}" exec-out screencap -p >"$1"
    if python3 -c 'import PIL' 2>/dev/null && black_top "$1"; then
      cp "$1" "${1%.png}-black-$attempt.png"
      printf 'smoke: %s captured black at the top (attempt %s); retaking\n' "$1" "$attempt" >&2
      sleep 1
      continue
    fi
    break
  done
  # A uniform frame compresses to a few kilobytes; drawn content does not.
  local size
  size=$(wc -c <"$1")
  (( size > 40000 )) || { printf 'smoke: %s looks blank (%s bytes)\n' "$1" "$size" >&2; return 1; }
  if python3 -c 'import PIL' 2>/dev/null && black_top "$1"; then
    printf 'smoke: %s stays black where GPUI draws\n' "$1" >&2
    return 1
  fi
}

alive() {
  local now
  now=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
  [[ -n $now && $now == "$pid" ]]
}

# Process CPU in clock ticks (utime + stime) from /proc/<pid>/stat.
ticks() {
  "${adb[@]}" shell cat "/proc/$pid/stat" | tr -d '\r' | sed 's/^.*) //' | awk '{ print $12 + $13 }'
}

printf 'smoke: installing %s\n' "$apk"
"${adb[@]}" install -r -t "$apk" >/dev/null
"${adb[@]}" shell cmd uimode night no >/dev/null
"${adb[@]}" logcat -c
launch() {
  "${adb[@]}" shell am start -W -S -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n "$activity" "${launch_extras[@]}" >/dev/null
}

# Whether the status bar's icons in a dark capture are light: icons drawn dark over the dark
# surface leave the strip with no bright pixels.
light_icons() {
  python3 -I -c 'import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("L")
strip = im.crop((0, 0, im.width, max(40, im.height // 30)))
bright = sum(1 for p in strip.getdata() if p > 180)
sys.exit(0 if bright > 150 else 1)' "$1"
}

# The centre of the first view showing exactly <label>, from a UI Automator dump, as "x y".
find_text() {
  local dump="$out/android-$name-ui.xml"
  "${adb[@]}" shell uiautomator dump /sdcard/ng-ui.xml >/dev/null 2>&1 || true
  "${adb[@]}" exec-out cat /sdcard/ng-ui.xml >"$dump" 2>/dev/null || true
  python3 -I -c 'import re, sys
import xml.etree.ElementTree as ET
label = sys.argv[2]
try:
    root = ET.parse(sys.argv[1]).getroot()
except ET.ParseError:
    sys.exit(1)
for node in root.iter("node"):
    if label in (node.get("text"), node.get("content-desc")):
        m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", node.get("bounds", ""))
        if m:
            x1, y1, x2, y2 = map(int, m.groups())
            print((x1 + x2) // 2, (y1 + y2) // 2)
            sys.exit(0)
sys.exit(1)' "$dump" "$1"
}

# Waits up to fifteen seconds for the app to log <line> (not counting the step requests): the
# CI emulator renders on the CPU and can take seconds over a frame.
await_line() {
  local _
  for _ in $(seq 1 60); do
    if "${adb[@]}" logcat -d -v brief | grep -vF ' expect ' | grep -qF "$1"; then
      return 0
    fi
    sleep 0.25
  done
  return 1
}

launch
pid=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
[[ $pid =~ ^[0-9]+$ ]] || { printf 'smoke: %s is not running after launch\n' "$package" >&2; exit 1; }
printf 'smoke: %s is pid %s\n' "$package" "$pid"

fail=0
sleep "$seconds"
shot "$out/android-$name-light.png" || fail=1

# At rest nothing should tick: no frames, no timers.
before=$(ticks)
sleep 5
after=$(ticks)
printf 'cpu ticks over 5 s at rest: %s\n' "$((after - before))" | tee "$idle"
"${adb[@]}" shell dumpsys gfxinfo "$package" | sed -n '/Total frames rendered/,/Number Frame deadline missed/p' >>"$idle" || true

# Tap the target the app reported, and wait for the line it promised.
target=$("${adb[@]}" logcat -d -v brief | grep -oE 'smoke: tap [0-9]+ [0-9]+ expect .+$' | tail -n 1 || true)
if [[ -n $target ]]; then
  read -r _ _ tap_x tap_y _ expect <<<"$target"
  expect=${expect%$'\r'}
  printf 'smoke: tapping %s,%s, expecting "%s"\n' "$tap_x" "$tap_y" "$expect"
  "${adb[@]}" shell input tap "$tap_x" "$tap_y"
  seen=0
  for _ in $(seq 1 60); do
    if "${adb[@]}" logcat -d -v brief | grep -vF ' expect ' | grep -qF "$expect"; then
      seen=1
      break
    fi
    sleep 0.25
  done
  sleep 1
  shot "$out/android-$name-tapped.png" || fail=1
  if (( seen )); then
    printf 'smoke: the tap logged "%s"\n' "$expect"
  else
    printf 'smoke: the tap at %s,%s never logged "%s"\n' "$tap_x" "$tap_y" "$expect" >&2
    fail=1
  fi
fi

# Scripted steps, in order, until a page logs no more.
step=1
while :; do
  request=""
  for _ in $(seq 1 8); do
    request=$("${adb[@]}" logcat -d -v brief | grep -oE "smoke: step $step (tap [0-9]+ [0-9]+|text .+) expect .+\$" | tail -n 1 || true)
    [[ -n $request ]] && break
    sleep 0.25
  done
  [[ -n $request ]] || break
  request=${request%$'\r'}
  expect=${request##* expect }
  action=${request#smoke: step $step }
  action=${action% expect *}
  case $action in
    tap\ *)
      read -r _ x y <<<"$action"
      ;;
    text\ *)
      label=${action#text }
      point=""
      for _ in 1 2 3 4 5 6; do
        point=$(find_text "$label" || true)
        [[ -n $point ]] && break
        sleep 0.5
      done
      if [[ -z $point ]]; then
        printf 'smoke: step %s found nothing showing "%s"\n' "$step" "$label" >&2
        fail=1
        break
      fi
      read -r x y <<<"$point"
      ;;
  esac
  printf 'smoke: step %s taps %s,%s (%s), expecting "%s"\n' "$step" "$x" "$y" "$action" "$expect"
  "${adb[@]}" shell input tap "$x" "$y"
  if [[ $expect != - ]] && ! await_line "$expect"; then
    printf 'smoke: step %s never logged "%s"\n' "$step" "$expect" >&2
    fail=1
  fi
  sleep 1.2
  shot "$out/android-$name-step$step.png" || fail=1
  step=$((step + 1))
done

size=$("${adb[@]}" shell wm size | tr -d '\r' | sed -n 's/^Physical size: //p')
width=${size%x*}
height=${size#*x}
if [[ ${SMOKE_FLING:-1} == 1 && $width =~ ^[0-9]+$ && $height =~ ^[0-9]+$ ]]; then
  # Starts on the trailing switches, so the drag must be stolen from them to scroll.
  x=$((width * 7 / 8))
  "${adb[@]}" shell dumpsys gfxinfo "$package" reset >/dev/null || true
  "${adb[@]}" shell input swipe "$x" "$((height * 3 / 4))" "$x" "$((height / 4))" 120
  sleep 2
  "${adb[@]}" shell dumpsys gfxinfo "$package" | sed -n '/Total frames rendered/,/Number Frame deadline missed/p' >"$out/android-$name-fling.txt" || true
  shot "$out/android-$name-scrolled.png" || fail=1
  before_fling="$out/android-$name-tapped.png"
  [[ -f $before_fling ]] || before_fling="$out/android-$name-light.png"
  if cmp -s "$before_fling" "$out/android-$name-scrolled.png"; then
    printf 'smoke: the fling did not scroll\n' >&2
    fail=1
  fi
  if [[ -n $target ]]; then
    toggles=$("${adb[@]}" logcat -d -v brief | grep -vF ' expect ' | grep -cE 'smoke: switch [0-9]+ is ' || true)
    if (( toggles != 1 )); then
      printf 'smoke: expected the tap alone to change a control, saw %s changes\n' "$toggles" >&2
      fail=1
    fi
  fi
fi

"${adb[@]}" shell cmd uimode night yes >/dev/null
sleep 3
shot "$out/android-$name-dark.png" || fail=1

if cmp -s "$out/android-$name-light.png" "$out/android-$name-dark.png"; then
  printf 'smoke: light and dark screenshots are identical\n' >&2
  fail=1
fi
if python3 -c 'import PIL' 2>/dev/null && ! light_icons "$out/android-$name-dark.png"; then
  printf 'smoke: after switching to dark mode the status bar icons stayed dark\n' >&2
  fail=1
fi

# The run so far is checked for panics below along with the relaunch.
first_pid=$pid
"${adb[@]}" shell am force-stop "$package"
launch
pid=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
sleep "$seconds"
shot "$out/android-$name-dark-launch.png" || fail=1

"${adb[@]}" logcat -d -v threadtime >"$log"
if ! alive; then
  printf 'smoke: %s is no longer running\n' "$package" >&2
  fail=1
fi
app_lines=$(awk -v pid="$pid" -v first="$first_pid" '$3 == pid || $3 == first' "$log")
if grep -qE 'panicked|FATAL EXCEPTION' <<<"$app_lines"; then
  printf 'smoke: %s panicked or threw\n' "$package" >&2
  fail=1
fi
if grep -E ' F DEBUG ' "$log" | grep -qF ">>> $package <<<"; then
  printf 'smoke: a native crash report names %s\n' "$package" >&2
  fail=1
fi
if (( fail )); then
  tail -n 60 <<<"$app_lines" >&2
  exit 1
fi
printf 'smoke: %s ran %s seconds and drew light, scrolled and dark frames\n' "$example" "$seconds"
