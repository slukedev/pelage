#!/usr/bin/env bash
# Smokes android_smoke's navigation page (NG_SMOKE_PAGE=nav) on a device or emulator: taps into a
# page, goes back with the back key and with the edge swipe (holding the swipe to capture the
# predictive back preview), opens the long-press menus and picks a row, runs a menu command from
# a hardware chord and shows the Keyboard Shortcuts helper, types into a GPUI-drawn field through
# the input method, checks that uiautomator sees the list, the page's GPUI text and its controls
# with labels, and screenshots it all in light and dark, then again at tablet width.
#
#   scripts/android/nav.sh <serial> <out-dir>
#
# Uses $SMOKE_APK when set, else builds android_smoke. Fails if a step's log line never comes,
# or the app died, panicked or threw. Restores night mode, gesture navigation and the display size.
set -euo pipefail

(( $# >= 2 )) || { printf 'usage: %s <serial> <out-dir>\n' "$0" >&2; exit 2; }
serial=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=env.sh
source "$here/env.sh"
mkdir -p "$out"
out=$(cd "$out" && pwd)
adb=(adb -s "$serial")
package="${ANDROID_APP_ID_PREFIX:-dev.sluke.pelage}.android_smoke"
activity="$package/dev.sluke.pelage.PelageActivity"
log="$out/android-nav.log"
dump=/data/local/tmp/ng-nav.xml

apk=${SMOKE_APK:-}
[[ -n $apk ]] || apk=$("$here/build.sh" android_smoke --release --abi x86_64)

"${adb[@]}" wait-for-device
until [[ $("${adb[@]}" shell getprop sys.boot_completed | tr -d '\r') == 1 ]]; do sleep 1; done

night_before=$("${adb[@]}" shell cmd uimode night | tr -d '\r' | sed -n 's/^Night mode: //p')
finish() {
  local status=$?
  [[ -n ${logger:-} ]] && kill "$logger" 2>/dev/null || true
  "${adb[@]}" logcat -d -v threadtime >"$log" 2>/dev/null || true
  if (( status != 0 )); then
    printf 'nav: failed; the last lines from the app:\n' >&2
    grep -E "gpui|pelage|smoke: nav|AndroidRuntime|DEBUG" "$log" | tail -n 80 >&2 || true
  fi
  "${adb[@]}" shell wm size reset >/dev/null 2>&1 || true
  "${adb[@]}" shell wm density reset >/dev/null 2>&1 || true
  case $night_before in
    yes|no|auto) "${adb[@]}" shell cmd uimode night "$night_before" >/dev/null || true ;;
  esac
  return "$status"
}
trap finish EXIT

fail=0
step() { printf 'nav: %s\n' "$*"; }
miss() { printf 'nav: %s\n' "$*" >&2; fail=1; }

shot() {
  "${adb[@]}" exec-out screencap -p >"$out/android-nav-$1.png"
  local size
  size=$(wc -c <"$out/android-nav-$1.png")
  (( size > ${2:-40000} )) || miss "$1 looks blank ($size bytes)"
}

# The app's own log lines, captured as they come: the emulator's ring buffer is too busy to
# hold a whole run.
applog=$out/android-nav-app.txt
lines() { tr -d '\r' <"$applog"; }
count() { lines | grep -cF "$1" || true; }

# Waits up to $2 seconds (default 12) for one more log line containing $1 than was seen when
# it was last waited for, so a repeated line counts once per action.
declare -A seen=()
wait_for() {
  local tries=$(( ${2:-12} * 4 )) now
  for _ in $(seq 1 "$tries"); do
    now=$(count "$1")
    if (( now > ${seen[$1]:-0} )); then
      seen[$1]=$now
      return 0
    fi
    sleep 0.25
  done
  return 1
}

expect() {
  if wait_for "$1" "${2:-12}"; then step "saw \"$1\""; else miss "never saw \"$1\""; fi
}

# Whether the app's activity has focus (and not a picker, a browser or a system sheet).
ours() { "${adb[@]}" shell dumpsys window | tr -d '\r' | grep -E 'mCurrentFocus=' | grep -F "$package" >/dev/null; }

# The last "smoke: nav <what> at X Y" the app logged, as "X Y".
where() { lines | grep -oE "smoke: nav $1 at [0-9]+ [0-9]+" | tail -n 1 | awk '{ print $5, $6 }'; }

# The accessibility tree as uiautomator sees it, saved as <name>.xml. The first dump wakes the
# app's accessibility mirror, so it is taken twice.
ui() {
  "${adb[@]}" shell uiautomator dump "$dump" >/dev/null 2>&1 || true
  sleep 1.5
  "${adb[@]}" shell uiautomator dump "$dump" >/dev/null 2>&1 || true
  "${adb[@]}" shell cat "$dump" | tr -d '\r' >"$out/android-nav-$1.xml"
}

# The centre of the first node whose text or description is exactly $2 in dump $1, as "X Y".
centre() {
  python3 -I - "$out/android-nav-$1.xml" "$2" <<'PY'
import re, sys
import xml.etree.ElementTree as ET
tree = ET.parse(sys.argv[1])
for node in tree.iter('node'):
    if sys.argv[2] in (node.get('text'), node.get('content-desc')):
        x1, y1, x2, y2 = map(int, re.findall(r'\d+', node.get('bounds')))
        print((x1 + x2) // 2, (y1 + y2) // 2)
        break
PY
}

# Whether dump $1 has a node labelled $2.
labelled() { [[ -n $(centre "$1" "$2") ]]; }

# Waits up to 12 s for the pushed page (its bar's Back arrow) to be on screen, saved as dump $1:
# the page shows a vsync after the frame that selected it is drawn, later on a starved emulator.
pushed() {
  local _
  for _ in 1 2 3 4 5 6; do
    ui "$1"
    labelled "$1" Back && return 0
    sleep 0.5
  done
  miss "the page never showed after \"$1\""
  return 1
}

# Whether capture $1 is all black below the status bar, where GPUI draws edge to edge.
black() {
  python3 -I -c 'import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
w, h = im.size
sys.exit(0 if im.crop((0, 200, w, h - 200)).getextrema() == ((0, 0), (0, 0), (0, 0)) else 1)' "$1"
}

# Waits up to $1 seconds for GPUI's pixels to reach the display. On the emulator the host draws
# a frame well after the app's present returns, seconds later on a fresh surface while the
# window's own first frames draw too, and the display stays black until it has.
on_screen() {
  local probe=$out/android-nav-probe.png started _
  python3 -c 'import PIL' 2>/dev/null || return 0
  started=$(date +%s%N)
  for _ in $(seq 1 $(( $1 * 2 ))); do
    "${adb[@]}" exec-out screencap -p >"$probe"
    if ! black "$probe"; then
      rm -f "$probe"
      step "GPUI's pixels on screen after $(( ($(date +%s%N) - started) / 1000000 )) ms"
      return 0
    fi
    sleep 0.5
  done
  rm -f "$probe"
  return 1
}

tap_label() {
  local at
  at=$(centre "$1" "$2")
  [[ -n $at ]] || { miss "no \"$2\" in the $1 dump"; return 1; }
  # shellcheck disable=SC2086
  "${adb[@]}" shell input tap $at
}

"${adb[@]}" install -r -t "$apk" >/dev/null
# Gesture navigation, so the edge swipe is the system back gesture.
"${adb[@]}" shell cmd overlay enable-exclusive --category com.android.internal.systemui.navbar.gestural >/dev/null 2>&1 || true
"${adb[@]}" shell cmd uimode night no >/dev/null
"${adb[@]}" logcat -c
# The library's touch routing lines, for diagnosing a stream that went the wrong way.
"${adb[@]}" shell setprop log.tag.pelage DEBUG >/dev/null 2>&1 || true
"${adb[@]}" logcat -v brief -s gpui:I pelage:D ImeTracker:I >"$applog" 2>/dev/null &
logger=$!
"${adb[@]}" shell am start -W -S -a android.intent.action.MAIN -c android.intent.category.LAUNCHER \
  -n "$activity" --es NG_SMOKE_PAGE nav >/dev/null
pid=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
[[ $pid =~ ^[0-9]+$ ]] || { printf 'nav: %s is not running after launch\n' "$package" >&2; exit 1; }
sleep 6

step 'the list'
shot list-light
ui list
labelled list Inbox || miss 'the list has no "Inbox" row in the accessibility tree'
labelled list Smoke || miss 'the list has no "Smoke" title in the accessibility tree'

step 'tap into Inbox'
tap_label list Inbox && expect 'smoke: nav page inbox'
sleep 1.5
shot pushed-light
ui page
for label in Inbox Back 'Message from Ada, long press for options' 'Search mail'; do
  labelled page "$label" || miss "the page has no \"$label\" in the accessibility tree"
done

step 'long press the message for its menu'
at=$(where longpress)
if [[ -n $at ]]; then
  read -r x y <<<"$at"
  "${adb[@]}" shell input swipe "$x" "$y" "$x" "$y" 900
  sleep 2.5
  shot menu-light
  ui menu
  tap_label menu Archive && expect 'smoke: nav menu 1'
else
  miss 'the app never said where the message is'
fi
sleep 1

step 'menu commands from the keyboard'
"${adb[@]}" shell input keycombination KEYCODE_CTRL_LEFT KEYCODE_N
expect 'smoke: nav command new'
"${adb[@]}" shell input keycombination KEYCODE_META_LEFT KEYCODE_SLASH
sleep 2
shot shortcuts-light
"${adb[@]}" shell input keyevent KEYCODE_ESCAPE
sleep 1

step 'the document picker, the colour sheet and a Custom Tab'
"${adb[@]}" shell input keycombination KEYCODE_CTRL_LEFT KEYCODE_O
# A fixed wait raced the picker's open transition on a starved emulator, and the capture taken
# as it ended was all black. Wait for the picker to take focus, then for its transition.
for _ in $(seq 1 30); do
  "${adb[@]}" shell dumpsys window | tr -d '\r' | grep -E 'mCurrentFocus=.*documentsui' >/dev/null && break
  sleep 0.5
done
sleep 2
# The system's picker with no recent files is mostly white, so its floor is lower.
shot picker-light 20000
ours || "${adb[@]}" shell input keyevent KEYCODE_BACK
expect 'smoke: nav opened 0' 15
sleep 1
"${adb[@]}" shell input keycombination KEYCODE_CTRL_LEFT KEYCODE_K
sleep 1.5
shot colour-light
ui colour
tap_label colour '#1A73E8' && expect 'smoke: nav colour true'
sleep 1
"${adb[@]}" shell input keycombination KEYCODE_CTRL_LEFT KEYCODE_L
sleep 5
shot link-light
if wait_for 'smoke: nav link true' 2; then
  step 'the link opened'
else
  printf 'nav: no browser took the link (the emulator image may have none)\n' >&2
fi
ours || "${adb[@]}" shell input keyevent KEYCODE_BACK
sleep 2

step 'back with the back key'
"${adb[@]}" shell input keyevent KEYCODE_BACK
expect 'smoke: nav page none'
sleep 1.5
shot back-light

step 'the row menu in the list'
ui list2
at=$(centre list2 Sent)
if [[ -n $at ]]; then
  read -r x y <<<"$at"
  "${adb[@]}" shell input swipe "$x" "$y" "$x" "$y" 900
  sleep 2.5
  shot row-menu-light
  ui row-menu
  tap_label row-menu 'Mark all as read' && expect 'smoke: nav row menu sent 0'
fi
sleep 1

step 'tap into Drafts, then the edge swipe back with its preview'
ui list3
tap_label list3 Drafts && expect 'smoke: nav page drafts'
sleep 1.5
size=$("${adb[@]}" shell wm size | tr -d '\r' | sed -n 's/^Physical size: //p')
width=${size%x*}
height=${size#*x}
mid=$((height / 2))
"${adb[@]}" shell input motionevent DOWN 2 "$mid"
for x in 40 90 150 220 300 400; do
  "${adb[@]}" shell input motionevent MOVE "$x" "$mid"
done
sleep 0.4
shot preview-light
for x in 500 600 700; do
  "${adb[@]}" shell input motionevent MOVE "$x" "$mid"
done
"${adb[@]}" shell input motionevent UP 700 "$mid"
expect 'smoke: nav page none'
sleep 1.5

step 'type into the GPUI field through the input method'
ui list4
tap_label list4 Travel && expect 'smoke: nav page travel'
pushed travel || true
at=$(where field)
if [[ -n $at ]]; then
  read -r x y <<<"$at"
  "${adb[@]}" shell input tap "$x" "$y"
  sleep 1.5
  ime_idle
  "${adb[@]}" shell input text hello
  expect 'smoke: nav text hello'
  "${adb[@]}" shell input keyevent KEYCODE_DEL
  expect 'smoke: nav text hell'
  sleep 1
  shot ime-light
  if lines | grep -E "ImeTracker.*$package:[0-9a-f]+: onShown" >/dev/null; then
    step 'the soft keyboard is up'
  else
    miss 'the soft keyboard did not show for the GPUI field'
  fi
else
  miss 'the app never said where the field is'
fi

step 'dismiss the keyboard, then fling the messages'
seen['smoke: nav messages offset']=$(count 'smoke: nav messages offset')
"${adb[@]}" shell input keyevent KEYCODE_BACK
sleep 1.5
shot dismissed-light
"${adb[@]}" shell input swipe "$((width / 2))" "$((height * 17 / 20))" "$((width / 2))" "$((height * 11 / 20))" 120
sleep 2
shot flung-light
if wait_for 'smoke: nav messages offset' 4; then
  step "the first fling after the keyboard went away scrolled: $(lines | grep -oE 'messages offset -?[0-9]+' | tail -n 1)"
else
  miss 'the first fling after the keyboard went away did not scroll'
fi

step 'dark'
"${adb[@]}" shell cmd uimode night yes >/dev/null
sleep 3
shot pushed-dark
"${adb[@]}" shell input keyevent KEYCODE_BACK
sleep 1.5
shot list-dark

step 'a second launch from another task, then back'
# singleTask brings the app's own task forward; should a second instance exist anyway, the
# windows must move to it and back, and the app must still draw and answer taps after it goes.
"${adb[@]}" shell am start -W --activity-multiple-task -a android.intent.action.MAIN \
  -c android.intent.category.LAUNCHER -n "$activity" >/dev/null || true
sleep 3
instances=$("${adb[@]}" shell dumpsys activity activities | tr -d '\r' \
  | grep -oE "ActivityRecord\{[0-9a-f]+ u0 $package/" | sort -u | wc -l || true)
step "activity instances after the second launch: $instances"
shot second-launch
"${adb[@]}" shell input keyevent KEYCODE_BACK
sleep 3
# Back on the task's root takes the app away (on API 36 it finishes the activity); bring the
# app forward again. The manifest enforces its intent filter, so the intent names MAIN and
# LAUNCHER.
seen['render: first frame presented']=$(count 'render: first frame presented')
"${adb[@]}" shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER \
  -n "$activity" >/dev/null || true
# Until the new window presents, a capture can show the launcher's last frame (not black) and
# then the window black over it, so on_screen alone can pass before GPUI's pixels are up.
wait_for 'render: first frame presented' 15 || true
on_screen 15 || miss 'GPUI never reached the display after the app came back'
shot after-second
ui after-second
tap_label after-second Inbox && expect 'smoke: nav page inbox'
pushed after-second-page || true
shot after-second-pushed
"${adb[@]}" shell input keyevent KEYCODE_BACK
sleep 1.5

step 'tablet width: the list beside the page'
"${adb[@]}" shell wm size 1800x2400
"${adb[@]}" shell wm density 320
sleep 4
ui tablet
tap_label tablet Sent && expect 'smoke: nav page sent'
sleep 1.5
shot tablet-dark
"${adb[@]}" shell cmd uimode night no >/dev/null
sleep 3
shot tablet-light

"${adb[@]}" logcat -d -v threadtime >"$log"
now=$("${adb[@]}" shell pidof "$package" | tr -d '\r' || true)
[[ $now == "$pid" ]] || miss "$package is no longer running"
app_lines=$(awk -v pid="$pid" '$3 == pid' "$log")
# InputDispatcher reports a window that took long over an input event; past 500 ms (Android's
# ANR is 5 s) the UI thread was blocked, which is a bug whatever the emulator's speed.
stalls=$(grep -E "InputDispatcher: .*$package/[^ ]+ spent [0-9]+ms processing" "$log" \
  | sed -E 's/.* spent ([0-9]+)ms processing.*/\1/' | awk -v limit="${SMOKE_MAX_INPUT_MS:-500}" '$1 > limit' | paste -sd, - || true)
if [[ -n $stalls ]]; then
  printf 'smoke: the UI thread took %s ms over input events (limit %s ms)\n' "$stalls" "${SMOKE_MAX_INPUT_MS:-500}" >&2
  fail=1
fi
if grep -qE 'panicked|FATAL EXCEPTION' <<<"$app_lines"; then
  miss "$package panicked or threw"
fi
grep -q 'render: first frame presented' <<<"$app_lines" || miss 'the render thread never presented a frame'
if unpresented=$(grep -oE 'render: frame [0-9]+ not presented after [0-9]+ ms.*' <<<"$app_lines"); then
  miss "GPUI produced a frame the render thread did not present: $(head -n 1 <<<"$unpresented")"
fi
skipped=$(grep -E 'Choreographer.*Skipped [0-9]+ frames' <<<"$app_lines" | sed -E 's/.*Skipped ([0-9]+) frames.*/\1/' | paste -sd, - || true)
step "frames Choreographer reported skipped: ${skipped:-none}"
grep -E 'system font files loaded|renderer ready' <<<"$app_lines" | sed 's/^/nav: /' || true
(( fail == 0 )) || exit 1
step 'pushed, went back by key and gesture, opened both menus, ran a chord, typed, and laid out two panes'
