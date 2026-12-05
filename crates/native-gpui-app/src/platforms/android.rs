//! Android: launcher icons (legacy and adaptive, with a themed monochrome layer), the label, a
//! manifest fragment for the manifest merger and Gradle properties.

use crate::error::Result;
use crate::escape::{android_string, xml};
use crate::generate::Icons;
use crate::image::Resizer;
use crate::manifest::Manifest;
use crate::output::Output;
use crate::platforms::hex;

/// Density buckets and their scale from mdpi.
const DENSITIES: &[(&str, u32)] = &[
    ("mdpi", 2),
    ("hdpi", 3),
    ("xhdpi", 4),
    ("xxhdpi", 6),
    ("xxxhdpi", 8),
];
/// Adaptive icon canvas, dp.
const CANVAS_DP: u32 = 108;
/// Legacy launcher icon, dp.
const LEGACY_DP: u32 = 48;
/// The background when the manifest sets none.
const DEFAULT_BACKGROUND: [u8; 3] = [255, 255, 255];

/// `dp` at a density whose scale is `half_scale / 2`.
fn px(dp: u32, half_scale: u32) -> u32 {
    dp * half_scale / 2
}

pub(crate) fn generate(manifest: &Manifest, icons: &mut Icons, out: &mut Output) -> Result<()> {
    let inset = u32::from(manifest.icon.android_inset);
    for &(density, scale) in DENSITIES {
        let legacy = icons.source.square(px(LEGACY_DP, scale));
        out.write(
            &format!("android/res/mipmap-{density}/ic_launcher.png"),
            &legacy.to_png(),
        )?;
        out.write(
            &format!("android/res/mipmap-{density}/ic_launcher_round.png"),
            &legacy.circle().to_png(),
        )?;

        let canvas = px(CANVAS_DP, scale);
        let art = px(CANVAS_DP - 2 * inset, scale);
        let offset = (canvas - art) / 2;
        let layer = |resizer: &mut Resizer| {
            resizer
                .square(art)
                .place_on(canvas, canvas, offset, offset, None)
        };
        out.write(
            &format!("android/res/drawable-{density}/ic_launcher_foreground.png"),
            &layer(&mut icons.source).to_png(),
        )?;
        if let Some(tinted) = &mut icons.tinted {
            out.write(
                &format!("android/res/drawable-{density}/ic_launcher_monochrome.png"),
                &layer(tinted).to_png(),
            )?;
        }
    }
    let adaptive = adaptive_icon(icons.tinted.is_some());
    out.write(
        "android/res/mipmap-anydpi-v26/ic_launcher.xml",
        adaptive.as_bytes(),
    )?;
    out.write(
        "android/res/mipmap-anydpi-v26/ic_launcher_round.xml",
        adaptive.as_bytes(),
    )?;
    out.write(
        "android/res/values/ic_launcher_background.xml",
        background_xml(manifest).as_bytes(),
    )?;
    out.write(
        "android/res/values/strings.xml",
        strings_xml(manifest).as_bytes(),
    )?;
    out.write(
        "android/AndroidManifest.xml",
        manifest_fragment(manifest).as_bytes(),
    )?;
    out.write("android/app.properties", properties(manifest).as_bytes())
}

fn adaptive_icon(monochrome: bool) -> String {
    let monochrome = if monochrome {
        "    <monochrome android:drawable=\"@drawable/ic_launcher_monochrome\" />\n"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    <background android:drawable=\"@color/ic_launcher_background\" />\n    <foreground android:drawable=\"@drawable/ic_launcher_foreground\" />\n{monochrome}</adaptive-icon>\n"
    )
}

fn background_xml(manifest: &Manifest) -> String {
    let color = hex(manifest.icon.background.unwrap_or(DEFAULT_BACKGROUND));
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <color name=\"ic_launcher_background\">{color}</color>\n</resources>\n"
    )
}

pub(crate) fn strings_xml(manifest: &Manifest) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <string name=\"app_name\" translatable=\"false\" formatted=\"false\">{}</string>\n</resources>\n",
        android_string(&manifest.app.name)
    )
}

/// Android permissions each manifest permission declares.
pub(crate) fn permissions(manifest: &Manifest) -> Vec<&'static str> {
    let p = &manifest.permissions;
    let mut list = Vec::new();
    for (granted, names) in [
        (p.camera.is_some(), &["android.permission.CAMERA"][..]),
        (p.microphone.is_some(), &["android.permission.RECORD_AUDIO"]),
        (
            p.location.is_some(),
            &[
                "android.permission.ACCESS_COARSE_LOCATION",
                "android.permission.ACCESS_FINE_LOCATION",
            ],
        ),
        (p.contacts.is_some(), &["android.permission.READ_CONTACTS"]),
        (
            p.calendars.is_some(),
            &[
                "android.permission.READ_CALENDAR",
                "android.permission.WRITE_CALENDAR",
            ],
        ),
        (
            p.bluetooth.is_some(),
            &[
                "android.permission.BLUETOOTH_CONNECT",
                "android.permission.BLUETOOTH_SCAN",
            ],
        ),
        (p.local_network.is_some(), &["android.permission.INTERNET"]),
        (
            p.notifications.is_some(),
            &["android.permission.POST_NOTIFICATIONS"],
        ),
    ] {
        if granted {
            list.extend_from_slice(names);
        }
    }
    list
}

/// A manifest for the manifest merger, at higher priority than the app's main manifest: it adds
/// permissions, the icons and label, and intent filters to the launcher activity, which is the
/// only exported component.
pub(crate) fn manifest_fragment(manifest: &Manifest) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- Generated by native-gpui-app from NativeApp.toml. Do not edit. -->\n<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    xmlns:tools=\"http://schemas.android.com/tools\">\n\n",
    );
    for permission in permissions(manifest) {
        out.push_str(&format!(
            "    <uses-permission android:name=\"{permission}\" />\n"
        ));
    }
    if !permissions(manifest).is_empty() {
        out.push('\n');
    }
    let category = manifest
        .app
        .category
        .and_then(|category| category.android())
        .map_or(String::new(), |category| {
            format!("\n        android:appCategory=\"{category}\"")
        });
    out.push_str(&format!(
        "    <application\n        android:icon=\"@mipmap/ic_launcher\"\n        android:roundIcon=\"@mipmap/ic_launcher_round\"\n        android:label=\"@string/app_name\"{category}\n        tools:replace=\"android:icon,android:label\">\n"
    ));
    let mut filters = String::new();
    for scheme in &manifest.url_schemes {
        filters.push_str(&format!(
            "            <intent-filter>\n                <action android:name=\"android.intent.action.VIEW\" />\n                <category android:name=\"android.intent.category.DEFAULT\" />\n                <category android:name=\"android.intent.category.BROWSABLE\" />\n                <data android:scheme=\"{}\" />\n            </intent-filter>\n",
            xml(scheme)
        ));
    }
    for document in &manifest.documents {
        filters.push_str(&format!(
            "            <intent-filter>\n                <action android:name=\"android.intent.action.VIEW\" />\n                <category android:name=\"android.intent.category.DEFAULT\" />\n                <data android:scheme=\"content\" android:mimeType=\"{}\" />\n            </intent-filter>\n",
            xml(&document.mime)
        ));
    }
    if !filters.is_empty() {
        out.push_str(&format!(
            "        <activity android:name=\"dev.sluke.nativegpui.NativeGpuiActivity\">\n{filters}        </activity>\n"
        ));
    }
    out.push_str("    </application>\n</manifest>\n");
    out
}

/// Gradle properties: `java.util.Properties` text, values from validated fields only.
pub(crate) fn properties(manifest: &Manifest) -> String {
    let app = &manifest.app;
    let escape = |text: &str| {
        let mut out = String::new();
        for c in text.chars() {
            match c {
                '\\' | ':' | '=' | '#' | '!' => {
                    out.push('\\');
                    out.push(c);
                }
                c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
                c => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        out.push_str(&format!("\\u{unit:04X}"));
                    }
                }
            }
        }
        out
    };
    format!(
        "# Generated by native-gpui-app from NativeApp.toml. Do not edit.\napplicationId={}\nversionCode={}\nversionName={}\nminSdk={}\nlabel={}\n",
        escape(&manifest.platforms.android_application_id),
        app.build,
        escape(&app.version.text),
        manifest.platforms.android_min_sdk,
        escape(&app.name),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn densities_scale_the_108_dp_canvas() {
        let canvases: Vec<u32> = DENSITIES
            .iter()
            .map(|(_, scale)| px(CANVAS_DP, *scale))
            .collect();
        assert_eq!(canvases, [108, 162, 216, 324, 432]);
    }

    #[test]
    fn densities_scale_the_48_dp_legacy_icon() {
        let sizes: Vec<u32> = DENSITIES
            .iter()
            .map(|(_, scale)| px(LEGACY_DP, *scale))
            .collect();
        assert_eq!(sizes, [48, 72, 96, 144, 192]);
    }

    #[test]
    fn adaptive_icon_names_monochrome_only_when_there_is_one() {
        assert!(adaptive_icon(true).contains("<monochrome"));
        assert!(!adaptive_icon(false).contains("<monochrome"));
    }
}
