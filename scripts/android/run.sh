#!/usr/bin/env bash
# Builds an example, installs it on a device or emulator and launches it; prints the pid.
#
#   scripts/android/run.sh <example> [serial] [-- build.sh options]
#
# The device defaults to $ANDROID_SERIAL, else the only one adb sees. Environment variables named
# NG_<NAME> are passed to a debug build as launch extras, which NativeGpuiActivity sets in the
# app's environment before loading the library.
set -euo pipefail

(( $# >= 1 )) || { printf 'usage: %s <example> [serial] [-- build options]\n' "$0" >&2; exit 2; }
example=$1
shift
[[ $example =~ ^[a-z0-9_]+$ ]] || { printf 'run: bad example name %s\n' "$example" >&2; exit 2; }
serial=${ANDROID_SERIAL:-}
if (( $# > 0 )) && [[ $1 != -- ]]; then
  serial=$1
  shift
fi
[[ ${1:-} == -- ]] && shift

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=env.sh
source "$here/env.sh"
adb=(adb)
[[ -n $serial ]] && adb+=(-s "$serial")

apk=$("$here/build.sh" "$example" "$@")
package="${ANDROID_APP_ID_PREFIX:-dev.sluke.nativegpui}.$example"

# adb joins its arguments into one command line for the device's shell, so each value is
# single-quoted for that shell.
quote() { printf "'%s'" "${1//\'/\'\\\'\'}"; }
extras=()
while IFS= read -r name; do
  [[ $name =~ ^NG_[A-Z0-9_]+$ ]] || continue
  extras+=(--es "$name" "$(quote "${!name}")")
done < <(compgen -e)

"${adb[@]}" install -r -t "$apk" >&2
# The sample opts into Android 16's enforceIntentFilter, so the launch names the launcher
# filter's action and category, not only the component.
"${adb[@]}" shell am start -W -S -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n "$package/dev.sluke.nativegpui.NativeGpuiActivity" "${extras[@]}" >&2
"${adb[@]}" shell pidof "$package"
