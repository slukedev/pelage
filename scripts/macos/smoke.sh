#!/usr/bin/env bash
# Launches an example in light and then dark, screenshots its window after a few seconds, and
# fails if the app died or panicked.
#
#   scripts/macos/smoke.sh <binary> <out-dir> [seconds]
#
# Writes <out-dir>/macos-<example>-{light,dark}.png and a .log of the app's output next to each.
# Needs a logged-in session, which hosted macOS runners have. Dark is forced for the app alone
# through the argument domain (-AppleInterfaceStyle Dark), so the system setting is left alone.
# SMOKE_NAME names the files instead of the binary; SMOKE_SCREEN=1 captures the whole screen, so
# a sheet, a window of its own, shows with its parent.
# Without it, an app with more than one window on screen is captured as the rectangle around them.
set -euo pipefail

(( $# >= 2 )) || { printf 'usage: %s <binary> <out-dir> [seconds]\n' "$0" >&2; exit 2; }
bin=$1
out=$2
seconds=${3:-5}
[[ -x $bin ]] || { printf 'smoke: %s is not an executable\n' "$bin" >&2; exit 2; }
[[ $seconds =~ ^[0-9]+$ ]] || { printf 'smoke: bad seconds %s\n' "$seconds" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
example=${SMOKE_NAME:-$(basename "$bin")}
[[ $example =~ ^[a-z0-9_-]+$ ]] || { printf 'smoke: bad name %s\n' "$example" >&2; exit 2; }
mkdir -p "$out"
tmp=$(mktemp -d)
pid=
cleanup() {
  [[ -n $pid ]] && kill "$pid" 2>/dev/null
  rm -rf "$tmp"
}
trap cleanup EXIT

xcrun swiftc -O -o "$tmp/window_id" "$here/window_id.swift"

fail=0
for appearance in light dark; do
  shot="$out/macos-$example-$appearance.png"
  log="${shot%.png}.log"
  args=()
  [[ $appearance == dark ]] && args=(-AppleInterfaceStyle Dark)
  "$bin" ${args[@]+"${args[@]}"} >"$log" 2>&1 &
  pid=$!
  sleep "$seconds"

  if ! kill -0 "$pid" 2>/dev/null; then
    printf 'smoke: %s (%s) exited within %s seconds\n' "$example" "$appearance" "$seconds" >&2
    fail=1
  elif found=$("$tmp/window_id" "$pid"); then
    read -r window count around <<<"$found"
    if [[ ${SMOKE_SCREEN:-} == 1 ]]; then
      screencapture -x "$shot"
    elif (( count > 1 )); then
      # A sheet is a window of its own, so the shot is the screen around the app's windows.
      screencapture -x -R "$around" "$shot"
    else
      screencapture -x -o -l "$window" "$shot"
    fi
  else
    # No window on screen to name, so the whole screen shows what there is.
    printf 'smoke: %s (%s) has no window on screen\n' "$example" "$appearance" >&2
    screencapture -x "$shot"
    fail=1
  fi
  if grep -q 'panicked' "$log"; then
    printf 'smoke: %s (%s) panicked\n' "$example" "$appearance" >&2
    fail=1
  fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  pid=
  if (( fail )); then
    tail -n 40 "$log" >&2
    exit 1
  fi
  printf 'smoke: %s (%s) still running after %s seconds; %s\n' "$example" "$appearance" "$seconds" "$shot"
done
