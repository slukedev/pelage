//! libadwaita (GNOME) and Breeze (KDE) design tokens; every value is cited in its doc.
//!
//! Read from libadwaita 1.9.4 (`dfc1d654`), GTK 4.22.5 (`bd25f1e2`) and Breeze 6.8.3 (`fae34ee8`).
//! Colors are `0xRRGGBBAA`; overlay alphas are fractions of the widget's foreground
//! (`currentColor`); lengths are logical pixels.

pub mod adwaita;
pub mod breeze;

/// 0xRRGGBBAA
pub type Rgba = u32;

/// Build 0xRRGGBBAA from 8-bit channels and a CSS alpha percentage.
pub const fn rgba_pct(r: u8, g: u8, b: u8, alpha_pct: f32) -> Rgba {
    let a = (alpha_pct * 255.0 / 100.0 + 0.5) as u32;
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | (a & 0xff)
}

/// Opaque color from 0xRRGGBB.
pub const fn rgb(hex: u32) -> Rgba {
    (hex << 8) | 0xff
}

/// Replace alpha with `alpha` (0..=1) times the existing alpha.
pub fn with_alpha(c: Rgba, alpha: f32) -> Rgba {
    let a = (c & 0xff) as f32 / 255.0 * alpha;
    (c & 0xffff_ff00) | ((a * 255.0 + 0.5).clamp(0.0, 255.0) as u32)
}

fn split(c: Rgba) -> [f32; 4] {
    [
        ((c >> 24) & 0xff) as f32 / 255.0,
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    ]
}

fn join(c: [f32; 4]) -> Rgba {
    let q = |v: f32| ((v.clamp(0.0, 1.0) * 255.0) + 0.5) as u32;
    (q(c[0]) << 24) | (q(c[1]) << 16) | (q(c[2]) << 8) | q(c[3])
}

/// CSS `color-mix(in srgb, a p, b)` with p in 0..=1 (premultiplied, as in CSS
/// Color 5). Used by libadwaita for opaque_button bg, slider color, etc.
pub fn color_mix_srgb(a: Rgba, p: f32, b: Rgba) -> Rgba {
    let (ca, cb) = (split(a), split(b));
    let alpha = ca[3] * p + cb[3] * (1.0 - p);
    if alpha <= 0.0 {
        return 0;
    }
    let mut out = [0.0; 4];
    for i in 0..3 {
        out[i] = (ca[i] * ca[3] * p + cb[i] * cb[3] * (1.0 - p)) / alpha;
    }
    out[3] = alpha;
    join(out)
}

/// Source-over composite of `top` onto `bottom` (result alpha from both).
pub fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let (t, b) = (split(top), split(bottom));
    let a = t[3] + b[3] * (1.0 - t[3]);
    if a <= 0.0 {
        return 0;
    }
    let mut o = [0.0; 4];
    for i in 0..3 {
        o[i] = (t[i] * t[3] + b[i] * b[3] * (1.0 - t[3])) / a;
    }
    o[3] = a;
    join(o)
}

/// KDE `KColorUtils::mix(c1, c2, bias)`: linear blend c1*(1-bias)+c2*bias
/// in sRGB (plain lerp per channel, as used by Breeze helpers).
pub fn kde_mix(c1: Rgba, c2: Rgba, bias: f32) -> Rgba {
    let (a, b) = (split(c1), split(c2));
    let mut o = [0.0; 4];
    for i in 0..4 {
        o[i] = a[i] + (b[i] - a[i]) * bias;
    }
    join(o)
}

// --- Oklab, matrices copied from libadwaita src/adw-color-utils.c ---------

fn unapply_gamma(v: f32) -> f32 {
    if v >= 0.04045 {
        ((v + 0.055) / 1.055).powf(2.4)
    } else {
        v / 12.92
    }
}

fn apply_gamma(v: f32) -> f32 {
    if v > 0.0031308 {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    } else {
        12.92 * v
    }
}

/// sRGB (0..1) to Oklab (L, a, b). The matrices are libadwaita's, digit for digit.
#[allow(clippy::excessive_precision)]
pub fn srgb_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (r, g, b) = (unapply_gamma(r), unapply_gamma(g), unapply_gamma(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

/// Oklab to sRGB (0..1, may be out of gamut; caller clamps).
#[allow(clippy::excessive_precision)]
pub fn oklab_to_srgb(lab_l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l = (lab_l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lab_l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lab_l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    (
        apply_gamma(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
        apply_gamma(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
        apply_gamma(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
    )
}

pub use super::settings::init;
pub use super::style::{accent, system_color, window_background};
pub use crate::core::theme::{Appearance, SystemColor};
