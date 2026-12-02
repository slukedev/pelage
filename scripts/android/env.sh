# Sourced by the other scripts: finds the SDK and NDK and checks the tools they need.
# Honours ANDROID_HOME (or ANDROID_SDK_ROOT) and ANDROID_NDK_HOME when set.

ANDROID_HOME=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
if [[ -z $ANDROID_HOME ]]; then
  for candidate in "$HOME/Android/Sdk" /opt/android-sdk /usr/local/lib/android/sdk; do
    if [[ -d $candidate ]]; then
      ANDROID_HOME=$candidate
      break
    fi
  done
fi
[[ -n $ANDROID_HOME && -d $ANDROID_HOME ]] || {
  printf 'android: set ANDROID_HOME to the Android SDK\n' >&2
  exit 1
}
export ANDROID_HOME ANDROID_SDK_ROOT=$ANDROID_HOME

# The NDK the Gradle project and the CI job pin.
NDK_VERSION=30.0.16248370
if [[ -z ${ANDROID_NDK_HOME:-} ]]; then
  ANDROID_NDK_HOME=$ANDROID_HOME/ndk/$NDK_VERSION
fi
[[ -d $ANDROID_NDK_HOME ]] || {
  printf 'android: no NDK at %s (sdkmanager "ndk;%s")\n' "$ANDROID_NDK_HOME" "$NDK_VERSION" >&2
  exit 1
}
export ANDROID_NDK_HOME ANDROID_NDK_ROOT=$ANDROID_NDK_HOME

case ":$PATH:" in
  *":$ANDROID_HOME/platform-tools:"*) ;;
  *) PATH=$ANDROID_HOME/platform-tools:$PATH ;;
esac
export PATH

# The minSdk the library and the sample target.
ANDROID_API=31

# Returns once the input method's main thread has stayed free for about 3 s, or after 40 tries. A key
# event reaches the app's window but is finished only after the input method has seen it, so
# keys typed while it draws its first keyboard, or does the work it defers until after that,
# count its time against the 500 ms input guard. Dumping the service runs on its main thread,
# so a dump that comes back quickly means nothing was ahead of it.
# Callers define the adb array.
# shellcheck disable=SC2154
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
