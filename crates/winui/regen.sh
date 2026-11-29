#!/usr/bin/env bash
# Regenerates src/bindings.rs from the Windows App SDK metadata.
#
# Inputs:
#   Microsoft.WindowsAppSDK.WinUI                   metadata/Microsoft.UI.Xaml.winmd, Microsoft.UI.Text.winmd
#   Microsoft.WindowsAppSDK.InteractiveExperiences  metadata/10.0.18362.0/Microsoft.UI.winmd (+ Foundation, Graphics)
#   Microsoft.WindowsAppSDK.Foundation              metadata/*.winmd (referenced by Microsoft.UI.Xaml)
#   windows-bindgen's bundled Windows.winmd / Windows.Win32.winmd ("default")
#
# The filter lives in tools/regen/filter.txt. Requires curl, unzip and cargo.
set -euo pipefail

WINAPPSDK_VERSION="${WINAPPSDK_VERSION:-2.7.0}"
ROOT="$(cd "$(dirname "$0")" && pwd)"
CACHE="${WINUI_REGEN_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/native-gpui-winui/$WINAPPSDK_VERSION}"
WINMD="$CACHE/winmd"

fetch() {
    local id="$1"
    local dir="$CACHE/$id"
    if [ ! -d "$dir" ]; then
        mkdir -p "$dir"
        curl -fsSL -o "$dir.nupkg" "https://www.nuget.org/api/v2/package/$id/$WINAPPSDK_VERSION"
        unzip -q -o "$dir.nupkg" -d "$dir"
    fi
}

fetch Microsoft.WindowsAppSDK.WinUI
fetch Microsoft.WindowsAppSDK.InteractiveExperiences
fetch Microsoft.WindowsAppSDK.Foundation

rm -rf "$WINMD"
mkdir -p "$WINMD"
cp "$CACHE"/Microsoft.WindowsAppSDK.WinUI/metadata/*.winmd "$WINMD"/
cp "$CACHE"/Microsoft.WindowsAppSDK.InteractiveExperiences/metadata/10.0.18362.0/*.winmd "$WINMD"/
cp "$CACHE"/Microsoft.WindowsAppSDK.Foundation/metadata/*.winmd "$WINMD"/

cargo run --quiet --release --manifest-path "$ROOT/tools/regen/Cargo.toml" -- \
    "$WINMD" "$ROOT/src/bindings.rs"

echo "wrote $ROOT/src/bindings.rs ($(wc -c < "$ROOT/src/bindings.rs") bytes) from Windows App SDK $WINAPPSDK_VERSION"
