use gpui::{Hsla, Rgba, px};

use crate::core::locale::{ClockFormat, Weekday};
use crate::core::theme::{Appearance, SystemColor, Theme};

pub(crate) type Rgb8 = [u8; 4];

/// What `UISettings` and `AccessibilitySettings` report, read in one place so the mapping to
/// [`Theme`] is plain arithmetic.
#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) struct SystemValues {
    pub(crate) foreground: Rgb8,
    pub(crate) accent_light2: Rgb8,
    pub(crate) accent_dark1: Rgb8,
    pub(crate) high_contrast: bool,
    pub(crate) animations: bool,
    pub(crate) transparency: bool,
    pub(crate) text_scale: f64,
    pub(crate) clock: ClockFormat,
    pub(crate) first_weekday: Weekday,
}

/// `UISettings` dark mode is a light foreground, the test Microsoft documents.
pub(crate) fn is_dark(foreground: Rgb8) -> bool {
    let [r, g, b, _] = foreground.map(u32::from);
    5 * g + 2 * r + b > 8 * 128
}

/// WinUI's `AccentFillColorDefaultBrush`: Light 2 on dark, Dark 1 on light.
pub(crate) fn accent(values: &SystemValues) -> Hsla {
    let [r, g, b, _] = if is_dark(values.foreground) {
        values.accent_light2
    } else {
        values.accent_dark1
    };
    Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: 1.,
    }
    .into()
}

/// An opaque sRGB colour such as a menu row's dot.
pub(crate) fn rgb8((r, g, b): (u8, u8, u8)) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: 1.,
    }
    .into()
}

/// Fluent's body text is 14 epx; Windows lets people scale text from 100% to 225%.
pub(crate) fn body_size(text_scale: f64) -> f32 {
    let scale = if text_scale.is_finite() {
        text_scale.clamp(1., 2.25)
    } else {
        1.
    };
    (14. * scale) as f32
}

pub(crate) fn apply(values: &SystemValues, theme: &mut Theme) {
    theme.appearance = if is_dark(values.foreground) {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    theme.accent = accent(values);
    theme.high_contrast = values.high_contrast;
    theme.reduced_motion = !values.animations;
    theme.reduced_transparency = !values.transparency || values.high_contrast;
    theme.font_family = "Segoe UI".into();
    theme.font_size = px(body_size(values.text_scale));
    theme.clock = values.clock;
    theme.first_weekday = values.first_weekday;
}

/// `#AARRGGBB` in Light, then Dark: WinUI's Fluent theme resources.
pub(crate) fn token(light: u32, dark: u32, appearance: Appearance) -> Hsla {
    argb(match appearance {
        Appearance::Light => light,
        Appearance::Dark => dark,
    })
}

pub(crate) fn argb(argb: u32) -> Hsla {
    let channel = |shift: u32| ((argb >> shift) & 0xFF) as f32 / 255.;
    Rgba {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: channel(24),
    }
    .into()
}

/// The window's own chrome: the title bar, its caption buttons and the layer content sits on.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub(crate) text: Hsla,
    pub(crate) text_inactive: Hsla,
    pub(crate) hover: Hsla,
    pub(crate) pressed: Hsla,
    pub(crate) close: Hsla,
    pub(crate) close_pressed: Hsla,
    pub(crate) layer: Hsla,
    pub(crate) layer_stroke: Hsla,
    /// Mica's own fallback, for windows without it.
    pub(crate) base: Hsla,
}

pub(crate) fn chrome(appearance: Appearance) -> Chrome {
    let pick = |light, dark| token(light, dark, appearance);
    Chrome {
        text: pick(0xE400_0000, 0xFFFF_FFFF),
        text_inactive: pick(0x5C00_0000, 0x5DFF_FFFF),
        hover: pick(0x0900_0000, 0x0FFF_FFFF),
        pressed: pick(0x0600_0000, 0x0AFF_FFFF),
        close: pick(0xFFC4_2B1C, 0xFFC4_2B1C),
        close_pressed: pick(0xE6C4_2B1C, 0xE6C4_2B1C),
        layer: pick(0x80FF_FFFF, 0x4C3A_3A3A),
        layer_stroke: pick(0x0F00_0000, 0x1900_0000),
        base: pick(0xFFF3_F3F3, 0xFF20_2020),
    }
}

/// The Fluent token closest in role to each shared semantic colour; the accent stands in for
/// every selection and link colour, as it does on Windows.
pub(crate) fn fluent_color(color: SystemColor, appearance: Appearance, accent: Hsla) -> Hsla {
    use SystemColor::*;
    let pick = |light, dark| token(light, dark, appearance);
    match color {
        SecondaryLabel | PlaceholderText => pick(0x9E00_0000, 0xC5FF_FFFF),
        TertiaryLabel | QuaternaryLabel | QuinaryLabel => pick(0x7200_0000, 0x87FF_FFFF),
        DisabledControlText => pick(0x5C00_0000, 0x5DFF_FFFF),
        Separator | Grid => pick(0x0F00_0000, 0x15FF_FFFF),
        WindowBackground | UnderPageBackground => pick(0xFFF3_F3F3, 0xFF20_2020),
        ControlBackground | TextBackground | Control => pick(0xB3FF_FFFF, 0x0FFF_FFFF),
        ControlAccent
        | Link
        | SelectedContentBackground
        | SelectedControl
        | KeyboardFocusIndicator
        | SelectedTextBackground
        | TextInsertionPoint
        | SystemBlue => accent,
        SystemRed => pick(0xFFC4_2B1C, 0xFFFF_99A4),
        SystemGreen => pick(0xFF0F_7B0F, 0xFF6C_CB5F),
        SystemYellow => pick(0xFF9D_5D00, 0xFFFC_E100),
        // Windows has no system hue for the rest: the Windows accent palette's named swatches,
        // their lighter tints in Dark.
        SystemOrange => pick(0xFFCA_5010, 0xFFF7_894A),
        SystemMint => pick(0xFF00_8272, 0xFF00_CC9A),
        SystemTeal => pick(0xFF03_8387, 0xFF00_B7C3),
        SystemCyan => pick(0xFF00_99BC, 0xFF4D_C7E8),
        SystemIndigo => pick(0xFF5B_5FC7, 0xFF9A_9CF0),
        SystemPurple => pick(0xFF87_64B8, 0xFFB4_A0FF),
        SystemPink => pick(0xFFE3_008C, 0xFFEE_5FB7),
        SystemBrown => pick(0xFF8E_562E, 0xFFC5_9573),
        SystemGray => pick(0xFF7A_7574, 0xFFA1_9F9D),
        SystemFill | SecondarySystemFill => pick(0x0F00_0000, 0x15FF_FFFF),
        TertiarySystemFill | QuaternarySystemFill | QuinarySystemFill => {
            pick(0x0900_0000, 0x0BFF_FFFF)
        }
        _ => pick(0xE400_0000, 0xFFFF_FFFF),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(foreground: Rgb8) -> SystemValues {
        SystemValues {
            foreground,
            accent_light2: [0x99, 0xEB, 0xFF, 0xFF],
            accent_dark1: [0x00, 0x5A, 0x9E, 0xFF],
            high_contrast: false,
            animations: true,
            transparency: true,
            text_scale: 1.,
            clock: ClockFormat::TwelveHour,
            first_weekday: Weekday::Sunday,
        }
    }

    #[test]
    fn the_regions_clock_and_first_day_reach_the_theme() {
        let mut theme = Theme::default();
        apply(&values([0, 0, 0, 255]), &mut theme);
        assert_eq!(theme.clock, ClockFormat::TwelveHour);
        assert_eq!(theme.first_weekday, Weekday::Sunday);
    }

    #[test]
    fn a_white_foreground_is_dark_mode_and_black_is_light() {
        assert!(is_dark([255, 255, 255, 255]));
        assert!(!is_dark([0, 0, 0, 255]));
    }

    #[test]
    fn the_accent_follows_the_fill_brush_of_each_mode() {
        let mut theme = Theme::default();
        apply(&values([255, 255, 255, 255]), &mut theme);
        assert_eq!(theme.appearance, Appearance::Dark);
        assert!((Rgba::from(theme.accent).b - 1.).abs() < 1e-3);
        apply(&values([0, 0, 0, 255]), &mut theme);
        assert_eq!(theme.appearance, Appearance::Light);
        let light = Rgba::from(theme.accent);
        assert!((light.g - 0x5A as f32 / 255.).abs() < 1e-3);
    }

    #[test]
    fn system_switches_map_to_the_shared_flags() {
        let mut theme = Theme::default();
        let mut v = values([0, 0, 0, 255]);
        v.animations = false;
        v.transparency = false;
        apply(&v, &mut theme);
        assert!(theme.reduced_motion && theme.reduced_transparency);
        v = values([0, 0, 0, 255]);
        v.high_contrast = true;
        apply(&v, &mut theme);
        assert!(theme.high_contrast && theme.reduced_transparency && !theme.reduced_motion);
    }

    #[test]
    fn text_scale_is_clamped_to_what_windows_offers() {
        assert_eq!(body_size(1.), 14.);
        assert_eq!(body_size(1.5), 21.);
        assert_eq!(body_size(9.), 31.5);
        assert_eq!(body_size(0.2), 14.);
        assert_eq!(body_size(f64::NAN), 14.);
    }

    #[test]
    fn the_layer_lets_mica_through_and_the_base_does_not() {
        let light = chrome(Appearance::Light);
        let dark = chrome(Appearance::Dark);
        assert!((light.layer.a - 0.5).abs() < 0.01);
        assert!((dark.layer.a - 0.3).abs() < 0.01);
        assert_eq!((light.base.a, dark.base.a), (1., 1.));
        assert!(light.base.l > 0.9 && dark.base.l < 0.2);
        assert_eq!(light.close, dark.close);
    }

    #[test]
    fn every_hue_has_a_colour_of_its_own() {
        let accent = Theme::default().accent;
        let hues = [
            SystemColor::SystemRed,
            SystemColor::SystemOrange,
            SystemColor::SystemYellow,
            SystemColor::SystemGreen,
            SystemColor::SystemMint,
            SystemColor::SystemTeal,
            SystemColor::SystemCyan,
            SystemColor::SystemIndigo,
            SystemColor::SystemPurple,
            SystemColor::SystemPink,
            SystemColor::SystemBrown,
            SystemColor::SystemGray,
        ];
        for appearance in [Appearance::Light, Appearance::Dark] {
            let text = fluent_color(SystemColor::Label, appearance, accent);
            let colors: Vec<_> = hues
                .iter()
                .map(|hue| fluent_color(*hue, appearance, accent))
                .collect();
            for (i, color) in colors.iter().enumerate() {
                assert_ne!(*color, text);
                assert!(colors[i + 1..].iter().all(|other| other != color));
            }
        }
    }

    #[test]
    fn label_tiers_fade_and_follow_the_mode() {
        let accent = Theme::default().accent;
        let alpha = |color| fluent_color(color, Appearance::Light, accent).a;
        assert!(alpha(SystemColor::Label) > alpha(SystemColor::SecondaryLabel));
        assert!(alpha(SystemColor::SecondaryLabel) > alpha(SystemColor::TertiaryLabel));
        let dark = Rgba::from(fluent_color(SystemColor::Label, Appearance::Dark, accent));
        assert!(dark.r > 0.99 && dark.a > 0.99);
        assert_eq!(
            fluent_color(SystemColor::Link, Appearance::Dark, accent),
            accent
        );
    }
}
