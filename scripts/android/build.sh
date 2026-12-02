#!/usr/bin/env bash
# Builds an example as an Android app and prints the APK's path.
#
#   scripts/android/build.sh <example> [--release] [--abi arm64-v8a|x86_64]...
#
# --release builds the Rust library optimized; the APK is always the debuggable, debug-signed
# variant, which installs anywhere. Release signing is the app's own.
#
# Each ABI's library is built with cargo-ndk, checked for 16 KB page alignment and copied into
# android/sample/build/rust/<abi>/, then Gradle packages the sample app around it as
# <prefix>.<example> (prefix: $ANDROID_APP_ID_PREFIX, default dev.sluke.nativegpui). Without
# --abi both device (arm64-v8a) and emulator (x86_64) libraries are built.
#
# Cargo builds an example as an executable. Linking it with -shared and a version script that
# exports only JNI_OnLoad makes it the app's JNI library instead, so the same example file keeps
# its `main` for the desktop.
set -euo pipefail

usage() { printf 'usage: %s <example> [--release] [--abi arm64-v8a|x86_64]...\n' "$0" >&2; exit 2; }
(( $# >= 1 )) || usage
example=$1
shift
[[ $example =~ ^[a-z0-9_]+$ ]] || { printf 'build: bad example name %s\n' "$example" >&2; exit 2; }

profile=debug
cargo_profile=()
abis=()
while (( $# > 0 )); do
  case $1 in
    --release) profile=release; cargo_profile=(--release) ;;
    --abi)
      (( $# >= 2 )) || usage
      case $2 in arm64-v8a|x86_64) abis+=("$2") ;; *) usage ;; esac
      shift
      ;;
    *) usage ;;
  esac
  shift
done
(( ${#abis[@]} > 0 )) || abis=(arm64-v8a x86_64)

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
# shellcheck source=env.sh
source "$here/env.sh"
command -v cargo-ndk >/dev/null || { printf 'build: install cargo-ndk (cargo install cargo-ndk)\n' >&2; exit 1; }

target_dir=${CARGO_TARGET_DIR:-$root/target}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
exports=$work/exports.map
printf '{\n  global: JNI_OnLoad;\n  local: *;\n};\n' >"$exports"

# An ABI left over from an earlier build would ship another example's library.
rm -rf "$root/android/sample/build/rust"

readelf=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf
[[ -x $readelf ]] || readelf=$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -name llvm-readelf -type f | head -n 1)

for abi in "${abis[@]}"; do
  case $abi in
    arm64-v8a) triple=aarch64-linux-android ;;
    x86_64) triple=x86_64-linux-android ;;
  esac
  (
    cd "$root"
    cargo ndk --target "$abi" --platform "$ANDROID_API" \
      rustc --locked "${cargo_profile[@]}" --example "$example" -- \
      -C link-arg=-shared \
      -C "link-arg=-Wl,--version-script=$exports" \
      -C "link-arg=-Wl,-soname,lib$example.so" \
      -C link-arg=-Wno-unused-command-line-argument \
      -C strip=debuginfo >&2
  )
  built=$target_dir/$triple/$profile/examples/$example
  [[ -f $built ]] || { printf 'build: no %s\n' "$built" >&2; exit 1; }

  # Android 15 devices with 16 KB pages, and Play, need every LOAD segment 16 KB aligned.
  if ! "$readelf" -lW "$built" | awk '$1 == "LOAD" { print $NF }' | "$here/align16k.sh"; then
    printf 'build: %s has a LOAD segment not aligned to 16 KB\n' "$built" >&2
    exit 1
  fi
  "$readelf" --dyn-syms -W "$built" | grep -q ' JNI_OnLoad$' || {
    printf 'build: %s does not export JNI_OnLoad; does the example call android_main!?\n' "$example" >&2
    exit 1
  }

  libs=$root/android/sample/build/rust/$abi
  mkdir -p "$libs"
  cp "$built" "$libs/lib$example.so"
done

(
  cd "$root/android"
  ./gradlew --quiet :sample:assembleDebug "-PngExample=$example" >&2
)
apk=$(find "$root/android/sample/build/outputs/apk/debug" -name '*.apk' | head -n 1)
[[ -n $apk ]] || { printf 'build: Gradle made no APK\n' >&2; exit 1; }
printf '%s\n' "$apk"
