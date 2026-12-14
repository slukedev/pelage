//! iOS: an asset catalog for Xcode, PNGs for bundling without `actool`, `Info.plist`, and
//! `App.entitlements` when the app claims links.

use crate::error::Result;
use crate::escape;
use crate::generate::Icons;
use crate::manifest::Manifest;
use crate::output::Output;
use crate::platforms::apple;
use crate::plist::{self, Dict, set};

/// What iOS composites a transparent light icon onto when no background is set.
const DEFAULT_BACKGROUND: [u8; 3] = [255, 255, 255];

const CATALOG_INFO: &str =
    "{\n  \"info\" : {\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }\n}\n";

pub(crate) fn generate(manifest: &Manifest, icons: &mut Icons, out: &mut Output) -> Result<()> {
    // The App Store refuses a light icon with transparency: flatten it.
    let background = manifest.icon.background.unwrap_or(DEFAULT_BACKGROUND);
    let catalog = "ios/Assets.xcassets";
    out.write(&format!("{catalog}/Contents.json"), CATALOG_INFO.as_bytes())?;

    let icon_set = format!("{catalog}/AppIcon.appiconset");
    out.write(
        &format!("{icon_set}/AppIcon.png"),
        &icons.source.square(1024).flatten(background).to_png(),
    )?;
    if let Some(dark) = &mut icons.dark {
        out.write(
            &format!("{icon_set}/AppIcon-Dark.png"),
            &dark.square(1024).to_png(),
        )?;
    }
    if let Some(tinted) = &mut icons.tinted {
        out.write(
            &format!("{icon_set}/AppIcon-Tinted.png"),
            &tinted.square(1024).to_png(),
        )?;
    }
    out.write(
        &format!("{icon_set}/Contents.json"),
        icon_set_json(icons.dark.is_some(), icons.tinted.is_some()).as_bytes(),
    )?;

    if let Some(accent) = manifest.app.accent {
        out.write(
            &format!("{catalog}/AccentColor.colorset/Contents.json"),
            color_set_json(accent).as_bytes(),
        )?;
    }

    for (name, size) in [("AppIcon60x60@2x.png", 120), ("AppIcon60x60@3x.png", 180)] {
        out.write(
            &format!("ios/bundle/{name}"),
            &icons.source.square(size).flatten(background).to_png(),
        )?;
    }
    out.write(
        "ios/AppIcon-1024.png",
        &icons.source.square(1024).flatten(background).to_png(),
    )?;
    if let Some(entitlements) = apple::entitlements(manifest) {
        out.write("ios/App.entitlements", entitlements.as_bytes())?;
    }
    out.write("ios/Info.plist", info_plist(manifest).as_bytes())
}

fn icon_set_json(dark: bool, tinted: bool) -> String {
    let image = |appearance: Option<&str>, file: &str| {
        let appearances = appearance.map_or(String::new(), |value| {
            format!(
                "      \"appearances\" : [\n        {{\n          \"appearance\" : \"luminosity\",\n          \"value\" : \"{value}\"\n        }}\n      ],\n"
            )
        });
        format!(
            "    {{\n{appearances}      \"filename\" : \"{}\",\n      \"idiom\" : \"universal\",\n      \"platform\" : \"ios\",\n      \"size\" : \"1024x1024\"\n    }}",
            escape::json(file)
        )
    };
    let mut images = vec![image(None, "AppIcon.png")];
    if dark {
        images.push(image(Some("dark"), "AppIcon-Dark.png"));
    }
    if tinted {
        images.push(image(Some("tinted"), "AppIcon-Tinted.png"));
    }
    format!(
        "{{\n  \"images\" : [\n{}\n  ],\n  \"info\" : {{\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }}\n}}\n",
        images.join(",\n")
    )
}

fn color_set_json([r, g, b]: [u8; 3]) -> String {
    format!(
        "{{\n  \"colors\" : [\n    {{\n      \"color\" : {{\n        \"color-space\" : \"srgb\",\n        \"components\" : {{\n          \"alpha\" : \"1.000\",\n          \"blue\" : \"0x{b:02X}\",\n          \"green\" : \"0x{g:02X}\",\n          \"red\" : \"0x{r:02X}\"\n        }}\n      }},\n      \"idiom\" : \"universal\"\n    }}\n  ],\n  \"info\" : {{\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }}\n}}\n"
    )
}

/// The keys `scripts/ios/bundle.sh` writes and docs/ios.md explains, plus the manifest's.
///
/// `CFBundleSupportedPlatforms` and `DTPlatformName` are the device's; a simulator bundle
/// replaces them with `iPhoneSimulator` and `iphonesimulator`.
pub(crate) fn info_plist(manifest: &Manifest) -> String {
    let mut dict = apple::common(manifest, true);
    set(&mut dict, "CADisableMinimumFrameDurationOnPhone", true);
    set(&mut dict, "CFBundleSupportedPlatforms", vec!["iPhoneOS"]);
    set(&mut dict, "DTPlatformName", "iphoneos");
    set(&mut dict, "LSRequiresIPhoneOS", true);
    set(
        &mut dict,
        "MinimumOSVersion",
        manifest.platforms.ios_minimum.as_str(),
    );
    set(&mut dict, "UIApplicationSupportsIndirectInputEvents", true);
    set(
        &mut dict,
        "UIDeviceFamily",
        plist::Value::Array(vec![plist::Value::Integer(1)]),
    );
    set(&mut dict, "UILaunchScreen", Dict::new());
    set(&mut dict, "UIRequiredDeviceCapabilities", vec!["arm64"]);
    set(&mut dict, "UIRequiresFullScreen", false);
    set(
        &mut dict,
        "UISupportedInterfaceOrientations",
        vec![
            "UIInterfaceOrientationPortrait",
            "UIInterfaceOrientationLandscapeLeft",
            "UIInterfaceOrientationLandscapeRight",
        ],
    );
    let mut scenes = Dict::new();
    set(&mut scenes, "UIApplicationSupportsMultipleScenes", false);
    set(&mut dict, "UIApplicationSceneManifest", scenes);

    let mut primary = Dict::new();
    set(&mut primary, "CFBundleIconFiles", vec!["AppIcon60x60"]);
    set(&mut primary, "CFBundleIconName", "AppIcon");
    let mut bundle_icons = Dict::new();
    set(&mut bundle_icons, "CFBundlePrimaryIcon", primary);
    set(&mut dict, "CFBundleIcons", bundle_icons);
    if manifest.app.accent.is_some() {
        set(&mut dict, "NSAccentColorName", "AccentColor");
    }
    if manifest.background.refresh {
        // pelage::system's refresh registers under this identifier and needs the fetch mode.
        set(
            &mut dict,
            "BGTaskSchedulerPermittedIdentifiers",
            vec![format!("{}.refresh", manifest.app.id)],
        );
        set(&mut dict, "UIBackgroundModes", vec!["fetch"]);
    }
    plist::to_xml(&dict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_set_without_variants_lists_one_image() {
        let json = icon_set_json(false, false);
        assert_eq!(json.matches("\"filename\"").count(), 1);
        assert!(!json.contains("appearances"));
    }

    #[test]
    fn icon_set_lists_dark_and_tinted_appearances() {
        let json = icon_set_json(true, true);
        assert!(
            json.contains("\"value\" : \"dark\"") && json.contains("\"value\" : \"tinted\""),
            "{json}"
        );
    }

    #[test]
    fn color_set_writes_hex_components() {
        let json = color_set_json([0x0A, 0x84, 0xFF]);
        assert!(
            json.contains("\"red\" : \"0x0A\"") && json.contains("\"blue\" : \"0xFF\""),
            "{json}"
        );
    }
}
