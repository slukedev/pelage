#!/usr/bin/env bash
# Launches an example on a booted simulator, waits for it to draw and settle, screenshots it, and
# fails if the screen stayed blank, never settled, or the app died or panicked.
#
#   scripts/ios/smoke.sh <example> <udid> <out-dir> [seconds]
#
# `seconds` (default 60) is how long the app has to draw something and hold still.
# Writes <out-dir>/ios-<example>.png and <out-dir>/ios-<example>.log (the app's stdout and
# stderr). Bundles a release build through bundle.sh; set SMOKE_BINARY to bundle an executable
# built already. SMOKE_NAME names the files instead of the example, for a second capture of one
# example; SIMCTL_CHILD_<NAME> variables reach the app as <NAME>. Leaves the app installed and
# running.
set -euo pipefail

(( $# >= 3 )) || { printf 'usage: %s <example> <udid> <out-dir> [seconds]\n' "$0" >&2; exit 2; }
example=$1
udid=$2
out=$3
seconds=${4:-60}
[[ $example =~ ^[a-z0-9_]+$ ]] || { printf 'smoke: bad example name %s\n' "$example" >&2; exit 2; }
[[ $seconds =~ ^[0-9]+$ ]] || { printf 'smoke: bad seconds %s\n' "$seconds" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
name=${SMOKE_NAME:-$example}
[[ $name =~ ^[a-z0-9_-]+$ ]] || { printf 'smoke: bad name %s\n' "$name" >&2; exit 2; }
log="$out/ios-$name.log"
shot="$out/ios-$name.png"
bundle_id="${IOS_BUNDLE_ID_PREFIX:-dev.sluke.pelage}.${example//_/-}"

bundle_args=("$example" --sim --release)
[[ -n ${SMOKE_BINARY:-} ]] && bundle_args+=(--binary "$SMOKE_BINARY")
app=$("$here/bundle.sh" "${bundle_args[@]}")

xcrun simctl install "$udid" "$app"
: >"$log"
launched=$(xcrun simctl launch --terminate-running-process --stdout="$log" --stderr="$log" \
  "$udid" "$bundle_id")
pid=${launched##*: }
[[ $pid =~ ^[0-9]+$ ]] || { printf 'smoke: launch printed %s\n' "$launched" >&2; exit 1; }
printf 'smoke: %s is pid %s\n' "$bundle_id" "$pid"

# Polls until the screen shows more than one color below the status bar and two shots a second
# apart match, so the capture never depends on how long a cold launch takes.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
started=$SECONDS
state=""
# A shot can take many seconds on a busy runner: content that arrives at the deadline still gets
# the one more shot that can show it holding still.
confirm=1
while :; do
  xcrun simctl io "$udid" screenshot --type=bmp "$work/now.bmp" >/dev/null 2>&1
  if [[ -f $work/last.bmp ]]; then
    state=$(python3 -I "$here/screen.py" "$work/now.bmp" "$work/last.bmp")
  else
    state=$(python3 -I "$here/screen.py" "$work/now.bmp")
  fi
  printf 'smoke: %s at %s seconds\n' "$state" "$(( SECONDS - started ))"
  [[ $state == "content settled" ]] && break
  kill -0 "$pid" 2>/dev/null || break
  if (( SECONDS - started >= seconds )); then
    if [[ $state != content* ]] || (( ! confirm )); then
      break
    fi
    confirm=0
  fi
  mv "$work/now.bmp" "$work/last.bmp"
  sleep 1
done
waited=$(( SECONDS - started ))
sips -s format png "$work/now.bmp" --out "$shot" >/dev/null

fail=0
# A simulator app is a host process, so the host can see whether it is still alive.
if ! kill -0 "$pid" 2>/dev/null; then
  printf 'smoke: %s exited within %s seconds\n' "$example" "$waited" >&2
  fail=1
elif [[ $state == blank* ]]; then
  printf 'smoke: %s drew nothing in %s seconds; %s\n' "$name" "$waited" "$shot" >&2
  fail=1
elif [[ $state != "content settled" ]]; then
  printf 'smoke: %s never held still in %s seconds; %s\n' "$name" "$waited" "$shot" >&2
  fail=1
fi
if grep -q 'panicked' "$log"; then
  printf 'smoke: %s panicked\n' "$example" >&2
  fail=1
fi
if (( fail )); then
  tail -n 40 "$log" >&2
  exit 1
fi
printf 'smoke: %s drew and settled after %s seconds; %s\n' "$name" "$waited" "$shot"
