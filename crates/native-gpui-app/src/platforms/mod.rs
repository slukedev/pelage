//! One module per platform; each writes its files under `<out>/<platform>/`.

pub(crate) mod android;
pub(crate) mod apple;
pub(crate) mod ios;
pub(crate) mod linux;
pub(crate) mod macos;
pub(crate) mod windows;

/// `#RRGGBB` for a colour.
pub(crate) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}
