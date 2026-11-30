#!/usr/bin/env bash
# Regenerates src/bindings.rs from the Windows App SDK metadata.
#
# Inputs:
#   Microsoft.WindowsAppSDK.WinUI                   metadata/Microsoft.UI.Xaml.winmd, Microsoft.UI.Text.winmd
#   Microsoft.WindowsAppSDK.InteractiveExperiences  metadata/10.0.18362.0/Microsoft.UI.winmd (+ Foundation, Graphics)
#   Microsoft.WindowsAppSDK.Foundation              metadata/*.winmd (referenced by Microsoft.UI.Xaml)
#   windows-bindgen's bundled Windows.winmd / Windows.Win32.winmd ("default")
#
# The filter lives in tools/regen/filter.txt. Requires curl, unzip, sha256sum and cargo.
set -euo pipefail

WINAPPSDK_VERSION=2.7.0
ROOT="$(cd "$(dirname "$0")" && pwd)"
CACHE="${WINUI_REGEN_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/native-gpui-winui/$WINAPPSDK_VERSION}"
WINMD="$CACHE/winmd"

# SHA-256 of each 2.7.0 package as nuget.org serves it. A new version needs new hashes.
fetch() {
    local id="$1" sha256="$2"
    local dir="$CACHE/$id"
    if [ ! -f "$dir.nupkg" ]; then
        curl -fsSL -o "$dir.nupkg.part" "https://www.nuget.org/api/v2/package/$id/$WINAPPSDK_VERSION"
        mv "$dir.nupkg.part" "$dir.nupkg"
    fi
    if ! echo "$sha256  $dir.nupkg" | sha256sum --check --status; then
        echo "$id $WINAPPSDK_VERSION does not match its pinned SHA-256; delete $dir.nupkg to refetch" >&2
        exit 1
    fi
    # Unpacked fresh from the verified package every run: the cache is not trusted.
    rm -rf "$dir"
    unzip -q -o "$dir.nupkg" -d "$dir"
}

mkdir -p "$CACHE"
fetch Microsoft.WindowsAppSDK.WinUI 027ecdc0c51a2d31fd25985616ef2e9438f02ee3e7b6e72fd0601ddb119688b4
fetch Microsoft.WindowsAppSDK.InteractiveExperiences 5df51fd9e30a6093f737698ae8ad4e8d62d87f7081b00aa6a4ea0b893f03e1c2
fetch Microsoft.WindowsAppSDK.Foundation 4131660bda7476eef751ce134c9847b5a79e4051809bffbf9dd171f4246afdf8

rm -rf "$WINMD"
mkdir -p "$WINMD"
cp "$CACHE"/Microsoft.WindowsAppSDK.WinUI/metadata/*.winmd "$WINMD"/
cp "$CACHE"/Microsoft.WindowsAppSDK.InteractiveExperiences/metadata/10.0.18362.0/*.winmd "$WINMD"/
cp "$CACHE"/Microsoft.WindowsAppSDK.Foundation/metadata/*.winmd "$WINMD"/

cargo run --quiet --release --manifest-path "$ROOT/tools/regen/Cargo.toml" -- \
    "$WINMD" "$ROOT/src/bindings.rs"

echo "wrote $ROOT/src/bindings.rs ($(wc -c < "$ROOT/src/bindings.rs") bytes) from Windows App SDK $WINAPPSDK_VERSION"
