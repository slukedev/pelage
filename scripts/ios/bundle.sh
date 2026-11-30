#!/usr/bin/env bash
# Builds an example for iOS and wraps it in an .app bundle; prints the bundle's path.
#
#   scripts/ios/bundle.sh <example> [--sim|--device] [--release] [--binary <path>]
#
# --sim (default) builds for aarch64-apple-ios-sim and signs ad hoc, which the simulator accepts.
# --device builds for aarch64-apple-ios and signs with your team: $IOS_SIGN_IDENTITY names the
#   certificate (`security find-identity -v -p codesigning` lists them) and
#   $IOS_PROVISIONING_PROFILE is a development profile for that team covering the bundle ID. The
#   profile is embedded and its entitlements are signed in.
# The bundle ID is $IOS_BUNDLE_ID_PREFIX.<example>, the prefix dev.sluke.nativegpui by default;
#   a device build for another team needs a prefix of that team's.
# --binary bundles an executable built elsewhere instead of running cargo.
# Uses $CARGO_TARGET_DIR when set. Runs offline: nothing here touches the network.
set -euo pipefail

usage() {
  printf 'usage: %s <example> [--sim|--device] [--release] [--binary <path>]\n' "$0" >&2
  exit 2
}

(( $# >= 1 )) || usage
example=$1
shift
[[ $example =~ ^[a-z0-9_]+$ ]] || { printf 'bundle: bad example name %s\n' "$example" >&2; exit 2; }

platform=sim
profile=debug
binary=
while (( $# > 0 )); do
  case $1 in
    --sim) platform=sim ;;
    --device) platform=device ;;
    --release) profile=release ;;
    --binary) shift; (( $# > 0 )) || usage; binary=$1 ;;
    *) usage ;;
  esac
  shift
done

root=$(cd "$(dirname "$0")/../.." && pwd)
if [[ $platform == sim ]]; then
  triple=aarch64-apple-ios-sim
  supported_platform=iPhoneSimulator
  dt_platform=iphonesimulator
else
  triple=aarch64-apple-ios
  supported_platform=iPhoneOS
  dt_platform=iphoneos
fi
target_dir=${CARGO_TARGET_DIR:-$root/target}
out_dir="$target_dir/$triple/$profile/examples"
export IPHONEOS_DEPLOYMENT_TARGET=26.0

if [[ -z $binary ]]; then
  cargo_args=(build --manifest-path "$root/Cargo.toml" --target "$triple" --example "$example")
  [[ $profile == release ]] && cargo_args+=(--release)
  cargo "${cargo_args[@]}" >&2
  binary="$out_dir/$example"
fi
[[ -f $binary ]] || { printf 'bundle: no executable at %s\n' "$binary" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)
prefix=${IOS_BUNDLE_ID_PREFIX:-dev.sluke.nativegpui}
[[ $prefix =~ ^[A-Za-z0-9.-]+$ ]] || { printf 'bundle: bad bundle ID prefix %s\n' "$prefix" >&2; exit 2; }
bundle_id="$prefix.${example//_/-}"
app="$out_dir/$example.app"
mkdir -p "$out_dir"
rm -rf "$app"
mkdir -p "$app"
cp "$binary" "$app/$example"

cat >"$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>$example</string>
  <key>CFBundleExecutable</key><string>$example</string>
  <key>CFBundleIdentifier</key><string>$bundle_id</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>$example</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleSupportedPlatforms</key><array><string>$supported_platform</string></array>
  <key>DTPlatformName</key><string>$dt_platform</string>
  <key>LSRequiresIPhoneOS</key><true/>
  <key>MinimumOSVersion</key><string>26.0</string>
  <key>UIDeviceFamily</key><array><integer>1</integer></array>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key><false/>
  </dict>
  <key>UILaunchScreen</key><dict/>
  <key>UIRequiresFullScreen</key><false/>
  <key>UIApplicationSupportsIndirectInputEvents</key><true/>
  <key>CADisableMinimumFrameDurationOnPhone</key><true/>
  <key>UISupportedInterfaceOrientations</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
    <string>UIInterfaceOrientationLandscapeRight</string>
  </array>
</dict>
</plist>
PLIST
plutil -lint "$app/Info.plist" >&2
printf 'APPL????' >"$app/PkgInfo"

if [[ $platform == sim ]]; then
  # Debug builds let leaks, sample and lldb attach.
  entitlements=()
  if [[ $profile == debug ]]; then
    plist="$out_dir/$example.entitlements"
    cat >"$plist" <<'ENTITLEMENTS'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
ENTITLEMENTS
    entitlements=(--entitlements "$plist")
  fi
  # macOS bash 3.2 calls an empty array unbound under `set -u`; expand it only when set.
  codesign --force --sign - --timestamp=none ${entitlements[@]+"${entitlements[@]}"} "$app" >&2
else
  [[ -n ${IOS_SIGN_IDENTITY:-} ]] || { printf 'bundle: set IOS_SIGN_IDENTITY to sign for a device\n' >&2; exit 1; }
  profile_path=${IOS_PROVISIONING_PROFILE:-}
  [[ -f $profile_path ]] || { printf 'bundle: set IOS_PROVISIONING_PROFILE to a provisioning profile\n' >&2; exit 1; }
  # The decoded profile names the team and devices; it never lands next to the build.
  decode_dir=$(mktemp -d "${TMPDIR:-/tmp}/ng-profile.XXXXXX")
  trap 'rm -rf "$decode_dir"' EXIT
  decoded="$decode_dir/profile.plist"
  entitlements="$out_dir/$example.device.entitlements"
  security cms -D -i "$profile_path" >"$decoded"
  plutil -extract Entitlements xml1 -o "$entitlements" "$decoded"
  # The profile covers this app if its application identifier is TEAM.<bundle ID> or TEAM.*.
  app_id=$(plutil -extract application-identifier raw -o - "$entitlements")
  team=${app_id%%.*}
  allowed=${app_id#*.}
  if [[ $allowed != "$bundle_id" && ! ( $allowed == *'*' && $bundle_id == "${allowed%'*'}"* ) ]]; then
    printf 'bundle: the profile is for %s, not %s; set IOS_BUNDLE_ID_PREFIX\n' "$allowed" "$bundle_id" >&2
    exit 1
  fi
  plutil -replace application-identifier -string "$team.$bundle_id" "$entitlements"
  cp "$profile_path" "$app/embedded.mobileprovision"
  codesign --force --sign "$IOS_SIGN_IDENTITY" --timestamp=none --entitlements "$entitlements" "$app" >&2
fi

printf '%s\n' "$app"
