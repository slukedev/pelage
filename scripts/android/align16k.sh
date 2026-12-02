#!/usr/bin/env bash
# Reads ELF LOAD segment alignments (llvm-readelf -lW's last column, e.g. 0x4000) on stdin and
# fails unless every one is a multiple of 16 KB, which is what Android 15 devices with 16 KB
# pages and Play require: 0x4000 and 0x10000 pass, 0x1000 does not.
#
#   llvm-readelf -lW lib.so | awk '$1 == "LOAD" { print $NF }' | scripts/android/align16k.sh
#   scripts/android/align16k.sh --self-test
set -euo pipefail

check() {
  local align seen=0
  while read -r align; do
    [[ -z $align ]] && continue
    seen=1
    [[ $align =~ ^0x[0-9a-fA-F]{1,16}$ ]] || { printf 'align16k: not an alignment: %s\n' "$align" >&2; return 1; }
    if (( align == 0 || align % 0x4000 != 0 )); then
      printf 'align16k: LOAD segment aligned to %s, not a multiple of 16 KB\n' "$align" >&2
      return 1
    fi
  done
  (( seen )) || { printf 'align16k: no LOAD segments\n' >&2; return 1; }
}

if [[ ${1:-} == --self-test ]]; then
  expect() {
    local want=$1 input=$2 got=0
    printf '%b' "$input" | check 2>/dev/null || got=1
    (( got == want )) || { printf 'align16k self-test: %q gave %d, want %d\n' "$input" "$got" "$want" >&2; exit 1; }
  }
  expect 0 '0x4000\n0x4000\n'
  expect 0 '0x10000\n0x4000\n'
  expect 0 '0x8000\n'
  expect 1 '0x4000\n0x1000\n'
  expect 1 '0x2000\n'
  expect 1 '0x0\n'
  expect 1 '16384\n'
  expect 1 ''
  printf 'align16k self-test: ok\n'
  exit 0
fi

check
