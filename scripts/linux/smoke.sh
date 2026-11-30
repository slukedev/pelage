#!/usr/bin/env bash
# usage: smoke.sh [out-dir]   (default: shots)
#   Launch the first Linux-runnable showcase example under Xvfb and screenshot it in light and
#   dark. Exits 0 with a SKIP line when no such example is built yet, or when a tool is missing
#   and SMOKE_REQUIRE is unset; CI sets SMOKE_REQUIRE=1 so a missing tool fails instead.
# env: SMOKE_EXAMPLES  candidates in order (default: "gallery linux_showcase")
#      SMOKE_SECONDS   settle time before each shot (default 3)
set -uo pipefail
cd "$(dirname "$0")/../.." || exit 1

out=${1:-shots}
target=${CARGO_TARGET_DIR:-target}

skip() {
  printf 'SKIP  %s\n' "$1"
  [[ ${SMOKE_REQUIRE:-} == 1 && ${2:-} == tool ]] && exit 1
  exit 0
}

bin=
for name in ${SMOKE_EXAMPLES:-gallery linux_showcase}; do
  candidate=$target/release/examples/$name
  [[ -x $candidate ]] && { bin=$candidate; break; }
done
[[ -n $bin ]] || skip "no Linux showcase example built in $target/release/examples"

for tool in Xvfb xdotool import dbus-daemon dbus-send; do
  command -v "$tool" >/dev/null 2>&1 || skip "$tool is not installed" tool
done

fail=0
for appearance in light dark; do
  shot=$out/linux-$appearance.png
  if SHOT_APPEARANCE=$appearance scripts/linux/shot.sh "$bin" "$shot" "${SMOKE_SECONDS:-3}"; then
    printf 'ok    %s %s\n' "$appearance" "$shot"
  else
    printf 'FAIL  %s; last lines of %s:\n' "$appearance" "${shot%.png}.log"
    tail -n 20 "${shot%.png}.log" 2>/dev/null | sed 's/^/        /'
    fail=1
  fi
done
exit "$fail"
