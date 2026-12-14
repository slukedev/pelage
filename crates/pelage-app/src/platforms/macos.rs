//! macOS: `AppIcon.icns`, `Info.plist`, and `App.entitlements` when the app claims links.

use crate::error::Result;
use crate::generate::Icons;
use crate::icns;
use crate::manifest::Manifest;
use crate::output::Output;
use crate::platforms::apple;
use crate::plist::{self, set};

pub(crate) fn generate(manifest: &Manifest, icons: &mut Icons, out: &mut Output) -> Result<()> {
    let entries: Vec<(&[u8; 4], Vec<u8>)> = icns::ENTRIES
        .iter()
        .map(|(kind, size)| (*kind, icons.source.square(*size).to_png()))
        .collect();
    out.write("macos/AppIcon.icns", &icns::write(&entries))?;
    if let Some(entitlements) = apple::entitlements(manifest) {
        out.write("macos/App.entitlements", entitlements.as_bytes())?;
    }
    out.write("macos/Info.plist", info_plist(manifest).as_bytes())
}

pub(crate) fn info_plist(manifest: &Manifest) -> String {
    let mut dict = apple::common(manifest, false);
    set(&mut dict, "CFBundleIconFile", "AppIcon");
    set(&mut dict, "CFBundleSupportedPlatforms", vec!["MacOSX"]);
    set(
        &mut dict,
        "LSMinimumSystemVersion",
        manifest.platforms.macos_minimum.as_str(),
    );
    set(&mut dict, "NSHighResolutionCapable", true);
    set(&mut dict, "NSPrincipalClass", "NSApplication");
    if let Some(category) = manifest.app.category {
        set(&mut dict, "LSApplicationCategoryType", category.apple());
    }
    if let Some(copyright) = &manifest.app.copyright {
        set(&mut dict, "NSHumanReadableCopyright", copyright.as_str());
    }
    plist::to_xml(&dict)
}
