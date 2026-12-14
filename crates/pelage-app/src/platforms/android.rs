//! Android: launcher icons (legacy and adaptive, with a themed monochrome layer), the
//! notification icon, the label, a manifest fragment for the manifest merger and Gradle
//! properties.

use crate::error::Result;
use crate::escape::{android_string, xml};
use crate::generate::Icons;
use crate::image::{Resizer, Rgba};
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
/// Notification small icon, dp.
const NOTIFY_DP: u32 = 24;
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
    notification_icons(icons, out)?;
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

/// `ic_stat_notify`, which replaces the pelage library's bell: a white mask on transparency,
/// as Android draws status bar icons from alpha alone. The mask is the tinted icon's brightness
/// times its alpha, else the source's alpha. An opaque source without a tinted icon has no shape
/// to mask, so the library's bell stays. The mdpi size goes in `drawable/`, the library's
/// folder, so it replaces the library's vector there.
fn notification_icons(icons: &mut Icons, out: &mut Output) -> Result<()> {
    let (resizer, brightness) = match &mut icons.tinted {
        Some(tinted) => (tinted, true),
        None if icons.source.source().is_opaque() => return Ok(()),
        None => (&mut icons.source, false),
    };
    for &(density, scale) in DENSITIES {
        let folder = if density == "mdpi" {
            "drawable".to_owned()
        } else {
            format!("drawable-{density}")
        };
        let mask = white_mask(&resizer.square(px(NOTIFY_DP, scale)), brightness);
        out.write(
            &format!("android/res/{folder}/ic_stat_notify.png"),
            &mask.to_png(),
        )?;
    }
    Ok(())
}

/// White, with alpha from `image`'s alpha, times its brightness when `brightness` is set.
fn white_mask(image: &Rgba, brightness: bool) -> Rgba {
    let mut pixels = Vec::with_capacity(image.pixels.len());
    for p in image.pixels.as_chunks::<4>().0 {
        let alpha = if brightness {
            // Rec. 709 luma, weights out of 256.
            let luma =
                (54 * u32::from(p[0]) + 183 * u32::from(p[1]) + 19 * u32::from(p[2]) + 128) >> 8;
            ((luma * u32::from(p[3]) + 127) / 255) as u8
        } else {
            p[3]
        };
        pixels.extend_from_slice(&[255, 255, 255, alpha]);
    }
    Rgba {
        width: image.width,
        height: image.height,
        pixels,
    }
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

/// Android permissions each manifest permission declares. Not `POST_NOTIFICATIONS`: the
/// pelage library declares it, and an app that never notifies removes it in its own
/// manifest with `tools:node="remove"`.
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
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- Generated by pelage-app from NativeApp.toml. Do not edit. -->\n<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    xmlns:tools=\"http://schemas.android.com/tools\">\n\n",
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
    for link in &manifest.app_links {
        let path = if link.path == "/" {
            String::new()
        } else {
            format!(" android:pathPrefix=\"{}\"", xml(&link.path))
        };
        filters.push_str(&format!(
            "            <intent-filter android:autoVerify=\"true\">\n                <action android:name=\"android.intent.action.VIEW\" />\n                <category android:name=\"android.intent.category.DEFAULT\" />\n                <category android:name=\"android.intent.category.BROWSABLE\" />\n                <data android:scheme=\"https\" android:host=\"{}\"{path} />\n            </intent-filter>\n",
            xml(&link.host)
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
            "        <activity android:name=\"dev.sluke.pelage.PelageActivity\">\n{filters}        </activity>\n"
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
        "# Generated by pelage-app from NativeApp.toml. Do not edit.\napplicationId={}\nversionCode={}\nversionName={}\nminSdk={}\nlabel={}\n",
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
    use crate::Defaults;
    use std::path::Path;

    /// A minimal manifest with `extra` appended.
    fn toml_manifest(extra: &str) -> Manifest {
        let text = format!(
            "[app]\nname = \"Notes\"\nid = \"com.example.notes\"\nversion = \"1.0.0\"\n\n[icon]\nsource = \"icon.png\"\n\n{extra}"
        );
        Manifest::parse(&text, Path::new("NativeApp.toml"), &Defaults::default()).unwrap()
    }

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
    fn densities_scale_the_24_dp_notification_icon() {
        let sizes: Vec<u32> = DENSITIES
            .iter()
            .map(|(_, scale)| px(NOTIFY_DP, *scale))
            .collect();
        assert_eq!(sizes, [24, 36, 48, 72, 96]);
    }

    #[test]
    fn the_notification_mask_is_white_with_the_shape_in_alpha() {
        let image = Rgba {
            width: 3,
            height: 1,
            pixels: vec![0, 0, 0, 255, 255, 255, 255, 128, 10, 200, 30, 0],
        };
        assert_eq!(
            white_mask(&image, false).pixels,
            [255, 255, 255, 255, 255, 255, 255, 128, 255, 255, 255, 0]
        );
        assert_eq!(
            white_mask(&image, true).pixels,
            [255, 255, 255, 0, 255, 255, 255, 128, 255, 255, 255, 0]
        );
    }

    #[test]
    fn the_fragment_leaves_post_notifications_to_the_library() {
        let manifest = toml_manifest("[permissions]\nnotifications = \"Remind you.\"\n");
        assert!(permissions(&manifest).is_empty());
        assert!(!manifest_fragment(&manifest).contains("POST_NOTIFICATIONS"));
    }

    #[test]
    fn adaptive_icon_names_monochrome_only_when_there_is_one() {
        assert!(adaptive_icon(true).contains("<monochrome"));
        assert!(!adaptive_icon(false).contains("<monochrome"));
    }
}
