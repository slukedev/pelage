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
