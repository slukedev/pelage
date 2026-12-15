//! Symbols an app brings itself, for the names the platform's own set lacks.
//!
//! On Linux a symbol is a freedesktop icon name looked up in the user's icon theme, so an app's
//! own glyphs (a school, a briefcase) are found only once installed into hicolor, which
//! `pelage-app` does from `[icon] symbols`. [`register`] makes them work before that, from
//! bytes built into the binary: a registered name wins over the theme. Elsewhere symbols come
//! from the platform's set (SF Symbols, Segoe Fluent Icons, Material Symbols), so registering
//! checks the icon and keeps nothing.

use std::sync::Arc;

use gpui::App;

/// Largest SVG registered, in bytes; a symbolic icon is a few kilobytes.
pub const MAX_SVG_BYTES: usize = 256 * 1024;

/// Why [`register`] refused an icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconError {
    /// Empty, or holds something besides ASCII letters, digits, `-`, `_` and `.`.
    Name(String),
    /// Over [`MAX_SVG_BYTES`].
    TooLarge(usize),
    /// Not UTF-8 text with an `<svg` element.
    NotSvg,
}

impl std::fmt::Display for IconError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Name(name) => write!(
                f,
                "icon name {name:?} must be ASCII letters, digits, '-', '_' or '.'"
            ),
            Self::TooLarge(len) => write!(f, "icon is {len} bytes, over {MAX_SVG_BYTES}"),
            Self::NotSvg => f.write_str("icon is not SVG text"),
        }
    }
}

impl std::error::Error for IconError {}

/// Draws `name` with `svg` wherever a symbol is asked for by that name, as an icon theme's
/// `name.svg` would be: `register("school-symbolic", include_bytes!("school-symbolic.svg"), cx)`
/// answers `school` and `school-symbolic` alike. Draw it in one color, as symbolic icons are;
/// the control tints it. Registering a name again replaces its icon.
pub fn register(name: &str, svg: impl Into<Arc<[u8]>>, cx: &mut App) -> Result<(), IconError> {
    let svg = svg.into();
    check(name, &svg)?;
    #[cfg(target_os = "linux")]
    crate::platform::linux::icons::register(name, svg, cx);
    #[cfg(not(target_os = "linux"))]
    let _ = cx;
    Ok(())
}

fn check(name: &str, svg: &[u8]) -> Result<(), IconError> {
    let named = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !name.starts_with('.');
    if !named {
        return Err(IconError::Name(name.to_owned()));
    }
    if svg.len() > MAX_SVG_BYTES {
        return Err(IconError::TooLarge(svg.len()));
    }
    match std::str::from_utf8(svg) {
        Ok(text) if text.contains("<svg") => Ok(()),
        _ => Err(IconError::NotSvg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"/>";

    #[test]
    fn names_are_icon_file_stems() {
        assert_eq!(check("school-symbolic", SVG), Ok(()));
        assert_eq!(check("money_2.0", SVG), Ok(()));
        for bad in ["", "../etc", "a/b", ".hidden", "café"] {
            assert_eq!(check(bad, SVG), Err(IconError::Name(bad.into())));
        }
    }

    #[test]
    fn only_small_svg_text_is_taken() {
        assert_eq!(check("a", b"\x89PNG"), Err(IconError::NotSvg));
        let big = vec![b' '; MAX_SVG_BYTES + 1];
        assert_eq!(
            check("a", &big),
            Err(IconError::TooLarge(MAX_SVG_BYTES + 1))
        );
    }
}
