#!/usr/bin/env bash
# Launches an example on a device or emulator, screenshots it in light and dark and after a
# fling, measures its CPU at rest, and fails if the app died, crashed or panicked. An example
# that logs "smoke: tap <x> <y> expect <line>" (pixels) is tapped there once, and the run fails
# unless it then logs <line>.
#
# NG_SMOKE_PAGE=<page> is passed to the app as a launch extra and names the outputs
# android-<example>-<page>-*. An example that logs "smoke: step <n> <tap|type:TEXT> <x> <y>
# expect <line>" or "smoke: step <n> text <label> expect <line>" is driven through those steps
# in order (type taps, then types TEXT; text taps whatever shows <label>, found with UI
# Automator), each of which must log its <line> ("-" expects nothing) and is screenshotted as
# -step<n>.png. SMOKE_FLINGS=<n> flings and screenshots n times (default 1); SMOKE_FLING=0 skips
# the fling. Dark mode is switched on while the app runs (-dark.png, whose status bar icons must
# turn light), then the app is launched again in dark (-dark-launch.png).
#
#   scripts/android/smoke.sh <example> <serial> <out-dir> [seconds]
#
# Writes <out-dir>/android-<example>-{light,tapped,scrolled,dark}.png, <out-dir>/android-<example>.log
# (logcat for the whole run), <out-dir>/android-<example>-idle.txt and
# <out-dir>/android-<example>-fling.txt (the window's frame stats over the fling). Builds an optimized
# library for the emulator ABI through build.sh; set SMOKE_APK to install an APK built already.
# SMOKE_EMULATOR_LOG names the emulator's output file, which a black capture is checked against.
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
[[ -z $page || $page =~ ^[a-z0-9_]+$ ]] || { printf 'smoke: bad page name %s\n' "$page" >&2; exit 2; }
flings=${SMOKE_FLINGS:-1}
[[ $flings =~ ^[1-9]$ ]] || { printf 'smoke: bad SMOKE_FLINGS %s\n' "$flings" >&2; exit 2; }
name=$example${page:+-$page}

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
    if [[ -n ${stopped_at:-} ]]; then
      printf 'smoke: stopped at %s\n' "$stopped_at" >&2
    fi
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
# The command that stopped the run under set -e, which finish names, so no failure is silent.
stopped_at=""
err=0
set -E
trap 'err=$?; stopped_at="line $LINENO${FUNCNAME[0]:+ in ${FUNCNAME[0]}}: $BASH_COMMAND exited $err"' ERR

# Whether the top of a capture (status bar over GPUI's surface) is all black.
black_top() {
  python3 -I -c 'import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB").crop((0, 0, 400, 120))
sys.exit(0 if im.getextrema() == ((0, 0), (0, 0), (0, 0)) else 1)' "$1"
}

# The emulator's own output (SMOKE_EMULATOR_LOG, from its -stdouterr-file). When a guest's
# Vulkan present takes longer than the host waits for its fence, the host logs this timeout and
# shows the buffer without the frame: GPUI's surface stays black until it presents again.
emulator_log=${SMOKE_EMULATOR_LOG:-}
fence_timeouts() {
  if [[ -n $emulator_log && -r $emulator_log ]]; then
    grep -c 'Timeout when waiting for the Qsri fence' "$emulator_log" || true
  else
    echo 0
  fi
}
# Timeouts that no longer explain a black capture: those before the last capture that was not.
fences_seen=$(fence_timeouts)

# Waits up to 8 s (the host logs a timeout about 4 s after the present) for a fence timeout
# after $fences_seen.
fence_timed_out() {
  local _
  [[ -n $emulator_log ]] || return 1
  for _ in $(seq 1 16); do
    (( $(fence_timeouts) > fences_seen )) && return 0
    sleep 0.5
  done
  return 1
}

# Asks the app to draw its window again and waits up to 15 s for it to log that a frame
# produced after the request was presented.
redraw() {
  local since _
  since=$(device_now)
  "${adb[@]}" shell am start -n "$activity" -f 0x20000000 --ez NG_SMOKE_REDRAW true >/dev/null
  for _ in $(seq 1 30); do
    "${adb[@]}" logcat -d -T "$since" --pid="$pid" -s gpui:I | tr -d '\r' \
      | grep -E 'render: frame [0-9]+ presented on request' >/dev/null && return 0
    sleep 0.5
  done
  return 1
}

# Captures <png>. A capture black where GPUI draws fails, unless the emulator logged a fence
# timeout since the last good capture: then the app must present a newer frame, which is
# captured again (black ones are kept as <name>-black-<n>.png), up to three times.
shot() {
  local attempt fences size
  for attempt in 1 2 3 4; do
    fences=$(fence_timeouts)
    "${adb[@]}" exec-out screencap -p >"$1"
    if ! python3 -c 'import PIL' 2>/dev/null || ! black_top "$1"; then
      fences_seen=$fences
      break
    fi
    cp "$1" "${1%.png}-black-$attempt.png"
    if (( attempt == 4 )) || ! fence_timed_out; then
      printf 'smoke: %s stays black where GPUI draws\n' "$1" >&2
      return 1
    fi
    fences_seen=$(fence_timeouts)
    printf 'smoke: %s captured black after the emulator timed out on a present fence (attempt %s); asking for a newer frame\n' "$1" "$attempt" >&2
    if ! redraw; then
      printf 'smoke: the app presented no frame when asked to draw again\n' >&2
      return 1
    fi
    sleep 1
  done
  # A uniform frame compresses to a few kilobytes; drawn content does not.
  size=$(wc -c <"$1")
  (( size > 40000 )) || { printf 'smoke: %s looks blank (%s bytes)\n' "$1" "$size" >&2; return 1; }
}

# The device's clock, in the form logcat -T takes.
device_now() {
  "${adb[@]}" shell date +'%m-%d\ %H:%M:%S.000' | tr -d '\r'
}

# Waits up to 10 s for the app to log that the soft keyboard finished showing over it since
# <time>. The input method service's mInputShown is not enough: it turns true on the first
# start of input, and a hosted Compose field restarts input a frame later, so keys typed in
# between go to the connection the restart retired and are dropped.
keyboard_up() {
  local since=$1 _
  for _ in $(seq 1 20); do
    "${adb[@]}" logcat -d -T "$since" --pid="$pid" -s ImeTracker:I | tr -d '\r' \
      | grep -E "$package:[0-9a-f]+: onShown" >/dev/null && return 0
    sleep 0.5
  done
  return 1
}

# Returns once the input method's main thread has stayed free for about 3 s, or after 40 tries. A key
# event reaches the app's window but is finished only after the input method has seen it, so
# keys typed while it draws its first keyboard, or does the work it defers until after that,
# count its time against the 500 ms input guard. Dumping the service runs on its main thread,
# so a dump that comes back quickly means nothing was ahead of it.
ime_idle() {
  local ime quiet=0 started took _
  ime=$("${adb[@]}" shell settings get secure default_input_method | tr -d '\r')
  [[ $ime == */* ]] || return 0
  for _ in $(seq 1 40); do
    started=$(date +%s%N)
    "${adb[@]}" shell dumpsys activity service "$ime" >/dev/null 2>&1 || true
    took=$(( ($(date +%s%N) - started) / 1000000 ))
    if (( took < 400 )); then
      quiet=$((quiet + 1))
      if (( quiet >= 6 )); then return 0; fi
    else
      quiet=0
    fi
    sleep 0.5
  done
}

# The y the app last reported for step <n>, in pixels; negative once scrolled above the top.
step_y() {
  "${adb[@]}" logcat -d -v brief | grep -oE "smoke: step $1 [^ ]+ -?[0-9]+ -?[0-9]+ expect" \
    | tail -n 1 | awk '{ print $6 }' || true
}

# Scrolls the page until the field step <n> typed into is above the top, keyboard still up,
# types one more letter, and checks the field reported it (its line is <expect> plus the
# letter): a field scrolled away keeps focus and its input connection. Scrolls back after.
scrolled_type() {
  local n=$1 expect=$2 size width height y=""
  size=$("${adb[@]}" shell wm size | tr -d '\r' | sed -n 's/^Physical size: //p')
  width=${size%x*}
  height=${size#*x}
  [[ $width =~ ^[0-9]+$ && $height =~ ^[0-9]+$ ]] || return 0
  # Slow drags above the keyboard, so the page moves by about their length.
  local x=$((width / 2)) from=$((height * 45 / 100)) to=$((height * 15 / 100)) ok=0 _
  for _ in 1 2 3 4; do
    y=$(step_y "$n")
    [[ $y =~ ^-?[0-9]+$ ]] && (( y < 0 )) && break
    "${adb[@]}" shell input swipe "$x" "$from" "$x" "$to" 1000
    sleep 1.5
  done
  y=$(step_y "$n")
  if ! [[ $y =~ ^-?[0-9]+$ ]] || (( y >= 0 )); then
    printf 'smoke: step %s: the field never scrolled out of view (y %s)\n' "$n" "${y:-unknown}" >&2
    return 1
  fi
  ime_idle
  "${adb[@]}" shell input text s
  if logged "${expect}s"; then
    printf 'smoke: step %s: the field kept the keyboard once scrolled out of view\n' "$n"
    ok=1
  else
    printf 'smoke: step %s: the field scrolled out of view never logged "%ss"\n' "$n" "$expect" >&2
  fi
  for _ in 1 2 3 4 5 6; do
    y=$(step_y "$n")
    [[ $y =~ ^-?[0-9]+$ ]] && (( y >= 0 )) && break
    "${adb[@]}" shell input swipe "$x" "$to" "$x" "$from" 1000
    sleep 1.5
  done
  (( ok ))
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

extras=()
[[ -n $page ]] && extras=(--es NG_SMOKE_PAGE "$page")

printf 'smoke: installing %s\n' "$apk"
"${adb[@]}" install -r -t "$apk" >/dev/null
"${adb[@]}" shell cmd uimode night no >/dev/null
"${adb[@]}" logcat -c
launch() {
  "${adb[@]}" shell am start -W -S -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n "$activity" "${extras[@]}" >/dev/null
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

# Whether the status bar in <png> has dark icons (SystemUI draws them mid grey, about 100) over
# a light surface: the light mode counterpart of light_icons.
dark_icons() {
  python3 -I -c 'import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("L")
strip = im.crop((0, 0, im.width, max(40, im.height // 30)))
dark = sum(1 for p in strip.getdata() if p < 140)
sys.exit(0 if dark > 150 else 1)' "$1"
}

# Checks that <png> shows <light|dark> status bar icons. SystemUI redraws the bar on its own
# thread and on a freshly booted emulator can lag the app by seconds, so it captures again for
# up to ten seconds before failing; the pixel check itself never changes.
bar_icons() {
  local png=$1 want=$2 _
  for _ in $(seq 1 10); do
    "${want}_icons" "$png" && return 0
    sleep 1
    "${adb[@]}" exec-out screencap -p >"$png"
  done
  "${want}_icons" "$png" && return 0
  printf 'smoke: %s shows status bar icons that are not %s\n' "$png" "$want" >&2
  "${adb[@]}" shell dumpsys window windows 2>/dev/null | grep -iE 'appearance|LIGHT_STATUS' >"${png%.png}-appearance.txt" || true
  return 1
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

# The library's touch routing lines, for diagnosing a stream that went the wrong way.
"${adb[@]}" shell setprop log.tag.nativegpui DEBUG >/dev/null 2>&1 || true
launch
pid=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
[[ $pid =~ ^[0-9]+$ ]] || { printf 'smoke: %s is not running after launch\n' "$package" >&2; exit 1; }
printf 'smoke: %s is pid %s\n' "$package" "$pid"

fail=0
sleep "$seconds"
shot "$out/android-$name-light.png" || fail=1
# The light capture stays as taken for the comparisons below; the icon check retakes a copy.
cp "$out/android-$name-light.png" "$out/android-$name-light-bars.png"
if python3 -c 'import PIL' 2>/dev/null && ! bar_icons "$out/android-$name-light-bars.png" dark; then
  printf 'smoke: in light mode the status bar icons are not dark\n' >&2
  fail=1
fi

# At rest nothing should tick: no frames, no timers.
before=$(ticks)
sleep 5
after=$(ticks)
printf 'cpu ticks over 5 s at rest: %s\n' "$((after - before))" | tee "$idle"
"${adb[@]}" shell dumpsys gfxinfo "$package" | sed -n '/Total frames rendered/,/Number Frame deadline missed/p' >>"$idle" || true

# Waits up to fifteen seconds for the app to log <line> (not counting the step lines themselves):
# the CI emulator renders on the CPU and can take seconds over a frame.
logged() {
  local _
  for _ in $(seq 1 60); do
    # Not grep -q: it stops reading early, and pipefail counts the writer's SIGPIPE as a miss.
    if "${adb[@]}" logcat -d -v brief | grep -vE ' expect |smoke: step ' | grep -F -- "$1" >/dev/null; then
      return 0
    fi
    sleep 0.25
  done
  return 1
}

# Scripted steps, each with the latest position the app reported for it.
mapfile -t steps < <("${adb[@]}" logcat -d -v brief \
  | grep -oE 'smoke: step [0-9]+ ([^ ]+ [0-9]+ [0-9]+|text .+) expect .+$' \
  | tr -d '\r' | awk '{ last[$3] = $0 } END { for (n in last) print last[n] }' | sort -k3,3n)
typed=0
for step in "${steps[@]}"; do
  read -r _ _ n action rest <<<"$step"
  expect=${step##* expect }
  if [[ $action == text ]]; then
    label=${rest% expect *}
    point=""
    for _ in 1 2 3 4 5 6 7 8; do
      point=$(find_text "$label" || true)
      [[ -n $point ]] && break
      sleep 0.5
    done
    if [[ -z $point ]]; then
      printf 'smoke: step %s found nothing showing "%s"\n' "$n" "$label" >&2
      fail=1
      continue
    fi
    read -r x y <<<"$point"
  else
    read -r x y _ <<<"$rest"
  fi
  printf 'smoke: step %s: %s at %s,%s, expecting "%s"\n' "$n" "$action" "$x" "$y" "$expect"
  [[ $action == type:* ]] && since=$(device_now)
  "${adb[@]}" shell input tap "$x" "$y"
  if [[ $action == type:* ]]; then
    typed=1
    # A starved emulator can cancel the first show, so the field is tapped once more if the
    # keyboard has not come up.
    keyboard_up "$since" || { sleep 1; "${adb[@]}" shell input tap "$x" "$y"; keyboard_up "$since" || true; }
    ime_idle
    "${adb[@]}" shell input text "${action#type:}"
  fi
  if [[ $expect == - ]]; then
    sleep 1
  elif logged "$expect"; then
    printf 'smoke: step %s logged "%s"\n' "$n" "$expect"
    if [[ $action == type:* ]] && ! scrolled_type "$n" "$expect"; then
      fail=1
    fi
  else
    printf 'smoke: step %s never logged "%s"\n' "$n" "$expect" >&2
    fail=1
  fi
  sleep 1
  shot "$out/android-$name-step$n.png" || fail=1
done
if (( ${#steps[@]} > 0 )); then
  sleep 1
  shot "$out/android-$name-tapped.png" || fail=1
  if (( typed )); then
    # The keyboard a typing step raised goes before the fling.
    "${adb[@]}" shell input keyevent KEYCODE_BACK
    sleep 1
    # What the fling must move: the page as it stands once the keyboard has gone.
    shot "$out/android-$name-dismissed.png" || fail=1
  fi
fi

# Tap the target the app reported, and wait for the line it promised.
target=$("${adb[@]}" logcat -d -v brief | grep -oE 'smoke: tap [0-9]+ [0-9]+ expect .+$' | tail -n 1 || true)
if [[ -n $target ]]; then
  read -r _ _ tap_x tap_y _ expect <<<"$target"
  expect=${expect%$'\r'}
  printf 'smoke: tapping %s,%s, expecting "%s"\n' "$tap_x" "$tap_y" "$expect"
  "${adb[@]}" shell input tap "$tap_x" "$tap_y"
  seen=0
  for _ in $(seq 1 60); do
    # Not grep -q: the first launch's log is long enough for the writer's SIGPIPE to count as
    # a miss under pipefail.
    if "${adb[@]}" logcat -d -v brief | grep -vF ' expect ' | grep -F -- "$expect" >/dev/null; then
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
  before_fling="$out/android-$name-dismissed.png"
  [[ -f $before_fling ]] || before_fling="$out/android-$name-tapped.png"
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
  for (( more = 2; more <= flings; more++ )); do
    "${adb[@]}" shell input swipe "$x" "$((height * 3 / 4))" "$x" "$((height / 4))" 120
    sleep 2
    shot "$out/android-$name-scrolled-$more.png" || fail=1
  done
fi

"${adb[@]}" shell cmd uimode night yes >/dev/null
# A debuggable app logs this once it has set the bar appearance for the new mode.
if ! logged 'system bars: settled, night true'; then
  printf 'smoke: the app never set the bar appearance for dark mode\n' >&2
  fail=1
fi
sleep 3
shot "$out/android-$name-dark.png" || fail=1

if cmp -s "$out/android-$name-light.png" "$out/android-$name-dark.png"; then
  printf 'smoke: light and dark screenshots are identical\n' >&2
  fail=1
fi
if python3 -c 'import PIL' 2>/dev/null && ! bar_icons "$out/android-$name-dark.png" light; then
  printf 'smoke: after switching to dark mode the status bar icons stayed dark\n' >&2
  fail=1
fi

# The run so far is checked for panics below along with the relaunch in dark.
first_pid=$pid
"${adb[@]}" shell am force-stop "$package"
launch
pid=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
sleep "$seconds"
shot "$out/android-$name-dark-launch.png" || fail=1
cp "$out/android-$name-dark-launch.png" "$out/android-$name-dark-launch-bars.png"
if python3 -c 'import PIL' 2>/dev/null && ! bar_icons "$out/android-$name-dark-launch-bars.png" light; then
  printf 'smoke: launched in dark mode, the status bar icons are not light\n' >&2
  fail=1
fi

"${adb[@]}" logcat -d -v threadtime >"$log"
if ! alive; then
  printf 'smoke: %s is no longer running\n' "$package" >&2
  fail=1
fi
app_lines=$(awk -v pid="$pid" -v first="$first_pid" '$3 == pid || $3 == first' "$log")
# InputDispatcher reports a window that took long over an input event; past 500 ms (Android's
# ANR is 5 s) the UI thread was blocked, which is a bug whatever the emulator's speed.
stalls=$(grep -E "InputDispatcher: .*$package/[^ ]+ spent [0-9]+ms processing" "$log" \
  | sed -E 's/.* spent ([0-9]+)ms processing.*/\1/' | awk -v limit="${SMOKE_MAX_INPUT_MS:-500}" '$1 > limit' | paste -sd, - || true)
if [[ -n $stalls ]]; then
  printf 'smoke: the UI thread took %s ms over input events (limit %s ms)\n' "$stalls" "${SMOKE_MAX_INPUT_MS:-500}" >&2
  fail=1
fi
if grep -qE 'panicked|FATAL EXCEPTION' <<<"$app_lines"; then
  printf 'smoke: %s panicked or threw\n' "$package" >&2
  fail=1
fi
# GPUI's frames reach the screen through the render thread: it must present the first, and
# never leave one GPUI produced undrawn.
if ! grep -q 'render: first frame presented' <<<"$app_lines"; then
  printf 'smoke: the render thread never presented a frame (did GPUI launch?)\n' >&2
  fail=1
fi
if unpresented=$(grep -oE 'render: frame [0-9]+ not presented after [0-9]+ ms.*' <<<"$app_lines"); then
  printf 'smoke: GPUI produced a frame the render thread did not present: %s\n' "$(head -n 1 <<<"$unpresented")" >&2
  fail=1
fi
if grep -E ' F DEBUG ' "$log" | grep -F ">>> $package <<<" >/dev/null; then
  printf 'smoke: a native crash report names %s\n' "$package" >&2
  fail=1
fi
if (( fail )); then
  tail -n 60 <<<"$app_lines" >&2
  exit 1
fi
printf 'smoke: %s ran %s seconds and drew light, scrolled and dark frames\n' "$name" "$seconds"
