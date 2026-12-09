#!/usr/bin/env bash
# shellcheck disable=SC2317 # step runs these functions indirectly
# The gate, per host OS. Every OS: examples build, formatting, unit tests, docs, zero warnings,
#   pinned git sources, and the packaging crate (crates/pelage-app): its tests and clippy.
#   macOS:   both feature configs with clippy, the in-process probes and the public surface. Opens a
#            few small unfocused windows; needs an unlocked session.
#            With the aarch64-apple-ios-sim and aarch64-apple-ios rustup targets, also the iOS
#            builds (simulator examples, device library) and clippy for the simulator.
#   Linux:   clippy, and the showcase example screenshotted under Xvfb (scripts/linux/smoke.sh).
#            With the Android rustup targets and ANDROID_NDK_HOME, also clippy for Android; with
#            the SDK and a JDK too, the Kotlin library's unit tests and lint.
#   Windows: clippy (run from Git Bash). The WinUI smoke runs in CI, where the runtime is installed.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

case $(uname -s) in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  MINGW* | MSYS* | CYGWIN*) os=windows ;;
  *) printf 'check: unsupported host %s\n' "$(uname -s)" >&2; exit 2 ;;
esac
printf 'host: %s\n' "$os"

fail=0
step() {
  printf '\n== %s\n' "$1"
  shift
  "$@"
  local code=$?
  if (( code == 0 )); then
    printf 'PASS\n'
  else
    printf 'FAIL\n'
    fail=1
  fi
}

# `cargo fmt --check` exits 0 when rustfmt rejects an option and only warns on stderr.
formatting() {
  local err status
  err=$(cargo fmt --all --check 2>&1 >/dev/null)
  status=$?
  [[ -n $err ]] && { printf '%s\n' "$err"; return 1; }
  return "$status"
}

own_docs() {
  touch src/lib.rs
  RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p pelage -p pelage-app 2>&1 |
    grep -vE '^\s*(Documenting|Finished|Generated|Compiling|Checking)|future version of Rust|future-incompat'
  return "${PIPESTATUS[0]}"
}

# Cargo does not replay diagnostics for units it did not rebuild, so touch our sources first.
own_warnings() {
  local out status
  find src examples probes -name '*.rs' -exec touch {} + || return 1
  out=$(cargo build --release --lib --examples "$@" --message-format=short 2>&1)
  status=$?
  (( status )) && { printf 'build failed; warning state unknown\n'; return 1; }
  out=$(printf '%s\n' "$out" | grep -E '^(src|examples|probes)[/\\].*: warning:' || true)
  [[ -z $out ]] && return 0
  printf '%s\n' "$out"
  return 1
}

# All three arms: the pass arm's verdict is an absence, and `noclear` proves the click lands.
dispatch_arms() {
  local bin=${CARGO_TARGET_DIR:-target}/release/examples/ngdispatch code
  "$bin" >/dev/null 2>&1; code=$?
  printf '  pass arm      exit %-3s want 0\n' "$code"; [[ $code -eq 0 ]] || return 1
  NGD_SABOTAGE=nohandler "$bin" >/dev/null 2>&1; code=$?
  printf '  nohandler arm exit %-3s want 90 (VOID)\n' "$code"; [[ $code -eq 90 ]] || return 1
  NGD_SABOTAGE=noclear "$bin" >/dev/null 2>&1; code=$?
  printf '  noclear arm   exit %-3s want 1  (FAIL)\n' "$code"; [[ $code -eq 1 ]] || return 1
}

macos() {
  step 'build (default features)'     cargo build --release --examples
  step 'build (private-api)'          cargo build --release --examples --features private-api
  step 'formatting'                   formatting
  step 'clippy'                       cargo clippy --release --all-targets -- -D warnings
  step 'clippy (private-api)'         cargo clippy --release --all-targets --features private-api -- -D warnings
  step 'unit tests'                   cargo test --release --lib
  step 'packaging tests'              cargo test -p pelage-app
  step 'packaging clippy'             cargo clippy -p pelage-app --all-targets -- -D warnings
  step 'git sources pinned'           scripts/sources.sh
  step 'z-order holds paint order'    cargo run --release --example z_order
  step 'glass container declines'     cargo run --release --example glass_hit
  step 'decorations decline'          cargo run --release --example decoration_hit
  step 'tabular figures apply'        cargo run --release --example tabular_figures
  step 'docs resolve'                 own_docs
  step 'hosted controls reach their handler' dispatch_arms
  step 'public surface holds'         ./scripts/surface.sh
  step 'no warnings in src/, examples/ or probes/' own_warnings --features private-api
  ios
}

ios_targets=(aarch64-apple-ios-sim aarch64-apple-ios)

has_ios_targets() {
  local installed target
  installed=$(rustup target list --installed 2>/dev/null) || return 1
  for target in "${ios_targets[@]}"; do
    grep -qx "$target" <<<"$installed" || return 1
  done
}

ios() {
  if ! has_ios_targets; then
    printf '\n== iOS skipped: run `rustup target add %s` to check it\n' "${ios_targets[*]}"
    return
  fi
  export IPHONEOS_DEPLOYMENT_TARGET=26.0
  step 'iOS simulator examples build' cargo build --release --target aarch64-apple-ios-sim --examples
  step 'iOS device library builds'    cargo build --release --target aarch64-apple-ios --lib
  step 'iOS clippy'                   cargo clippy --release --target aarch64-apple-ios-sim \
                                        --all-targets -p pelage -p gpui_ios -- -D warnings
}

android_targets=(aarch64-linux-android x86_64-linux-android)

has_android_targets() {
  local installed target
  installed=$(rustup target list --installed 2>/dev/null) || return 1
  for target in "${android_targets[@]}"; do
    grep -qx "$target" <<<"$installed" || return 1
  done
}

android_sdk() {
  local candidate
  for candidate in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk" /opt/android-sdk; do
    [[ -n $candidate && -d $candidate/platforms ]] && { printf '%s\n' "$candidate"; return 0; }
  done
  return 1
}

has_jdk() {
  [[ -n ${JAVA_HOME:-} && -x $JAVA_HOME/bin/java ]] || command -v java >/dev/null
}

kotlin_checks() {
  (cd android && ANDROID_HOME=$1 ANDROID_SDK_ROOT=$1 ./gradlew --no-daemon --quiet \
    :pelage:testDebugUnitTest :pelage:lint)
}

android() {
  step 'Android 16 KB alignment check' scripts/android/align16k.sh --self-test
  if ! has_android_targets || [[ ! -d ${ANDROID_NDK_HOME:-} ]]; then
    printf '\n== Android skipped: run `rustup target add %s` and set ANDROID_NDK_HOME to NDK r30 to check it\n' \
      "${android_targets[*]}"
    return
  fi
  step 'Android clippy'               cargo clippy --locked --release --target aarch64-linux-android \
                                        -p pelage -p gpui_android --lib --tests \
                                        --example android_smoke -- -D warnings
  local sdk
  if ! sdk=$(android_sdk) || ! has_jdk; then
    printf '\n== Kotlin skipped: set ANDROID_HOME to the Android SDK and install JDK 21 to check it\n'
    return
  fi
  step 'Kotlin unit tests and lint'   kotlin_checks "$sdk"
}

portable() {
  step 'build'                        cargo build --release --examples
  step 'formatting'                   formatting
  step 'clippy'                       cargo clippy --release --all-targets -- -D warnings
  step 'unit tests'                   cargo test --release --lib
  step 'packaging tests'              cargo test -p pelage-app
  step 'packaging clippy'             cargo clippy -p pelage-app --all-targets -- -D warnings
  step 'docs resolve'                 own_docs
  step 'git sources pinned'           scripts/sources.sh
  step 'no warnings in src/, examples/ or probes/' own_warnings
}

case $os in
  macos) macos ;;
  linux)
    portable
    step 'showcase renders in light and dark' scripts/linux/smoke.sh
    android
    ;;
  windows) portable ;;
esac

if (( fail )); then
  printf '\n== VERDICT: FAIL\n'
else
  printf '\n== VERDICT: PASS\n'
fi
exit $fail
