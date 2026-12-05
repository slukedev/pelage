//! The generator: one manifest in, every platform's files out.

use crate::error::{Error, Result};
use crate::image::{self, Resizer};
use crate::manifest::Manifest;
use crate::output::{self, Output};
use crate::platforms;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// A platform the generator writes files for, each into `<out>/<platform>/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    /// `macos/`: `AppIcon.icns`, `Info.plist`.
    Macos,
    /// `ios/`: an asset catalog, bundle-ready PNGs, `Info.plist`.
    Ios,
    /// `windows/`: `app.ico`, `app.manifest`, `app.rc`, `app.res`, an MSIX manifest and assets.
    Windows,
    /// `linux/`: desktop entry, AppStream metainfo, hicolor icons.
    Linux,
    /// `android/`: launcher icons, `strings.xml`, a manifest fragment, `app.properties`.
    Android,
}

impl Platform {
    /// Every platform, in output order.
    pub const ALL: [Platform; 5] = [
        Self::Macos,
        Self::Ios,
        Self::Windows,
        Self::Linux,
        Self::Android,
    ];

    /// The directory name and command-line spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Ios => "ios",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Android => "android",
        }
    }

    /// The platform a Cargo `target_os` builds for, if the generator knows it.
    pub fn from_target_os(target_os: &str) -> Option<Self> {
        match target_os {
            "macos" => Some(Self::Macos),
            "ios" => Some(Self::Ios),
            "windows" => Some(Self::Windows),
            "linux" => Some(Self::Linux),
            "android" => Some(Self::Android),
            _ => None,
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Platform {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.name() == text)
            .ok_or_else(|| {
                Error::invalid(
                    "--platform",
                    format!(
                        "{text:?} is not a platform; use macos, ios, windows, linux or android"
                    ),
                )
            })
    }
}

/// The decoded icons, shared by every platform in one run.
pub(crate) struct Icons {
    pub source: Resizer,
    pub dark: Option<Resizer>,
    pub tinted: Option<Resizer>,
    pub linux_svg: Option<Vec<u8>>,
}

/// Largest scalable icon copied, in bytes.
const MAX_SVG_BYTES: u64 = 4 * 1024 * 1024;

/// Checks the scalable icon: UTF-8, an `<svg` root, no DTD or entities, no scripts, no external
/// references.
fn check_svg(path: &Path) -> Result<Vec<u8>> {
    let field = "[icon] linux_svg";
    let metadata = std::fs::metadata(path).map_err(|e| Error::io("read", path, e))?;
    if metadata.len() > MAX_SVG_BYTES {
        return Err(Error::icon(
            field,
            path,
            "is over 4 MiB; simplify or optimize the SVG",
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| Error::io("read", path, e))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| Error::icon(field, path, "is not UTF-8 text"))?;
    let lower = text.to_ascii_lowercase();
    if !lower.contains("<svg") || (!lower.contains("</svg>") && !lower.contains("/>")) {
        return Err(Error::icon(
            field,
            path,
            "has no <svg> element; is it an SVG file?",
        ));
    }
    for (needle, why) in [
        (
            "<!doctype",
            "has a DOCTYPE; remove it (entities can expand without bound)",
        ),
        ("<!entity", "declares entities; remove them"),
        ("<script", "contains a script; icons must not"),
        (
            "<foreignobject",
            "contains foreignObject; icon themes do not render it",
        ),
        ("javascript:", "contains a javascript: URL"),
        (
            "href=\"http",
            "references a remote resource; embed it instead",
        ),
        (
            "href='http",
            "references a remote resource; embed it instead",
        ),
        ("href=\"file:", "references a local file; embed it instead"),
        ("href='file:", "references a local file; embed it instead"),
    ] {
        if lower.contains(needle) {
            return Err(Error::icon(field, path, why));
        }
    }
    Ok(bytes)
}

/// Resolves, checks and (with `decode`) decodes every icon the manifest names.
fn load_icons(manifest: &Manifest, manifest_dir: &Path, decode: bool) -> Result<Option<Icons>> {
    let png = |field: &'static str, relative: &Path| -> Result<Option<Resizer>> {
        let path = output::resolve_input(field, manifest_dir, relative)?;
        if decode {
            Ok(Some(Resizer::new(image::decode_png(field, &path)?)))
        } else {
            image::check_png(field, &path)?;
            Ok(None)
        }
    };
    let source = png("[icon] source", &manifest.icon.source)?;
    let dark = manifest
        .icon
        .dark
        .as_deref()
        .map(|p| png("[icon] dark", p))
        .transpose()?
        .flatten();
    let tinted = manifest
        .icon
        .tinted
        .as_deref()
        .map(|p| png("[icon] tinted", p))
        .transpose()?
        .flatten();
    let linux_svg = manifest
        .icon
        .linux_svg
        .as_deref()
        .map(|relative| {
            check_svg(&output::resolve_input(
                "[icon] linux_svg",
                manifest_dir,
                relative,
            )?)
        })
        .transpose()?;
    Ok(source.map(|source| Icons {
        source,
        dark,
        tinted,
        linux_svg,
    }))
}

/// Checks the files the manifest names: each icon resolves inside `manifest_dir`, is a PNG
/// within the limits, square and at least 1024 pixels; the SVG passes its checks. Pixels are not
/// decoded.
pub fn check(manifest: &Manifest, manifest_dir: &Path) -> Result<()> {
    load_icons(manifest, manifest_dir, false).map(|_| ())
}

/// Writes the files for `platforms` into `out_dir/<platform>/` and returns their paths relative
/// to `out_dir`, sorted. Output is byte-for-byte the same for the same inputs.
///
/// Icon paths resolve against `manifest_dir` and must stay inside it. Every output path is made
/// of fixed names and the validated app id, and is checked to stay inside `out_dir`.
pub fn generate(
    manifest: &Manifest,
    manifest_dir: &Path,
    out_dir: &Path,
    platforms: &[Platform],
) -> Result<Vec<PathBuf>> {
    let mut icons = load_icons(manifest, manifest_dir, true)?
        .ok_or_else(|| Error::output(out_dir, "icons were not decoded"))?;
    let mut out = Output::open(out_dir)?;
    let mut platforms = platforms.to_vec();
    platforms.sort();
    platforms.dedup();
    for platform in platforms {
        match platform {
            Platform::Macos => platforms::macos::generate(manifest, &mut icons, &mut out)?,
            Platform::Ios => platforms::ios::generate(manifest, &mut icons, &mut out)?,
            Platform::Windows => platforms::windows::generate(manifest, &mut icons, &mut out)?,
            Platform::Linux => platforms::linux::generate(manifest, &mut icons, &mut out)?,
            Platform::Android => platforms::android::generate(manifest, &mut icons, &mut out)?,
        }
    }
    Ok(out.written())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_parses_its_name() {
        for platform in Platform::ALL {
            assert_eq!(platform.name().parse::<Platform>().unwrap(), platform);
        }
    }

    #[test]
    fn unknown_platform_lists_the_choices() {
        let message = "tvos".parse::<Platform>().unwrap_err().to_string();
        assert!(
            message.contains("macos, ios, windows, linux or android"),
            "{message}"
        );
    }

    #[test]
    fn target_os_maps_to_platforms() {
        assert_eq!(Platform::from_target_os("windows"), Some(Platform::Windows));
        assert_eq!(Platform::from_target_os("freebsd"), None);
    }

    fn svg(name: &str, text: &str) -> Result<Vec<u8>> {
        let dir = std::env::temp_dir().join(format!("ng-app-svg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        check_svg(&path)
    }

    #[test]
    fn svg_check_accepts_a_plain_svg() {
        assert!(svg("ok.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>").is_ok());
    }

    #[test]
    fn svg_check_rejects_entities() {
        let text = "<?xml version=\"1.0\"?><!DOCTYPE svg [<!ENTITY a \"aaaa\">]><svg>&a;</svg>";
        assert!(
            svg("bomb.svg", text)
                .unwrap_err()
                .to_string()
                .contains("DOCTYPE")
        );
    }

    #[test]
    fn svg_check_rejects_scripts() {
        assert!(
            svg("script.svg", "<svg><script>alert(1)</script></svg>")
                .unwrap_err()
                .to_string()
                .contains("script")
        );
    }

    #[test]
    fn svg_check_rejects_remote_references() {
        assert!(svg("remote.svg", "<svg><image href=\"https://x/y.png\"/></svg>").is_err());
    }

    #[test]
    fn svg_check_rejects_non_svg() {
        assert!(
            svg("not.svg", "hello")
                .unwrap_err()
                .to_string()
                .contains("<svg>")
        );
    }

    #[test]
    fn svg_check_rejects_binary() {
        let dir = std::env::temp_dir().join(format!("ng-app-svg-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bin.svg"), [0xFF, 0xFE, 0x00]).unwrap();
        assert!(
            check_svg(&dir.join("bin.svg"))
                .unwrap_err()
                .to_string()
                .contains("UTF-8")
        );
    }
}
