#!/usr/bin/env bash
# Bundles an example for the simulator, installs it and launches it; prints the process id.
#
#   scripts/ios/run.sh <example> [udid] [-- bundle.sh options]
#
# The simulator defaults to $IOS_SIMULATOR_UDID, else the booted one. A shut-down simulator is
# booted headless (no Simulator.app window). Environment variables named SIMCTL_CHILD_<NAME>
# reach the app as <NAME>.
set -euo pipefail

(( $# >= 1 )) || { printf 'usage: %s <example> [udid] [-- bundle options]\n' "$0" >&2; exit 2; }
example=$1
shift
udid=${IOS_SIMULATOR_UDID:-booted}
if (( $# > 0 )) && [[ $1 != -- ]]; then
  udid=$1
  shift
fi
[[ ${1:-} == -- ]] && shift

here=$(cd "$(dirname "$0")" && pwd)
app=$("$here/bundle.sh" "$example" --sim "$@")
bundle_id="${IOS_BUNDLE_ID_PREFIX:-dev.sluke.nativegpui}.${example//_/-}"

if [[ $udid != booted ]]; then
  state=$(xcrun simctl list devices | grep -F "($udid)" | sed -n 's/.*(\([A-Za-z]*\)) *$/\1/p' || true)
  [[ -n $state ]] || { printf 'run: no simulator %s\n' "$udid" >&2; exit 1; }
  if [[ $state != Booted ]]; then
    xcrun simctl boot "$udid"
    xcrun simctl bootstatus "$udid" >&2
  fi
fi

xcrun simctl install "$udid" "$app"
xcrun simctl launch --terminate-running-process "$udid" "$bundle_id" | sed -n 's/^.*: *\([0-9][0-9]*\)$/\1/p'
