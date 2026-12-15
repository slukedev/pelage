//! The system theme record Kotlin's `ThemeWriter` sends through `nativeTheme`: light or dark,
//! the Material colour scheme Compose draws hosted controls with (dynamic colour from the
//! wallpaper), contrast, the animator duration scale, the font scale and the accessibility
//! timeouts, the 12 or 24 hour clock and the first day of the week. Pure, so its tests run on any
//! host.
//!
//! Layout, little-endian 32-bit words: `u32` magic `"NGT1"`, `u32` version, `u32` flags
//! ([`Flag`]; bits 8 to 10 hold the first weekday, Sunday as 1 to Saturday as 7, 0 when
//! unknown), `f32` contrast (-1 to 1), `f32` animator duration scale, `f32` font scale, `f32`
//! body text size in dp (16 sp after the font scale), `u32` interactive timeout in ms, `u32`
//! content timeout in ms (0 when the user set none), `u32` text key (a hash of what else changes
//! measured text: the locales, the 12 or 24 hour clock and the font weight adjustment), `u32`
//! colour count, then that many ARGB colours in [`MaterialRole`] order. Extra trailing colours
//! from a newer writer are ignored.

use std::time::Duration;

use crate::core::locale::{ClockFormat, Weekday};

pub(crate) const THEME_MAGIC: u32 = u32::from_le_bytes(*b"NGT1");
pub(crate) const THEME_VERSION: u32 = 3;
const HEADER_WORDS: usize = 11;

/// Flag bits in the record's third word.
pub(crate) struct Flag;

impl Flag {
    pub(crate) const DARK: u32 = 1;
    pub(crate) const HIGH_CONTRAST: u32 = 2;
    /// "Remove animations", or an animator duration scale of 0.
    pub(crate) const NO_ANIMATIONS: u32 = 4;
    /// The colours come from the wallpaper rather than the baseline scheme.
    pub(crate) const DYNAMIC: u32 = 8;
    /// `DateFormat.is24HourFormat`.
    pub(crate) const CLOCK_24_HOUR: u32 = 16;
    pub(crate) const FIRST_WEEKDAY_SHIFT: u32 = 8;
}

macro_rules! material_roles {
    ($($variant:ident = $kotlin:literal,)+) => {
        /// The roles of Material 3's colour scheme, as Compose's `ColorScheme` names them.
        #[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
        #[repr(u8)]
        pub enum MaterialRole {
            $($variant,)+
        }

        impl MaterialRole {
            pub const ALL: &'static [MaterialRole] = &[$(MaterialRole::$variant,)+];

            /// The `ColorScheme` property Kotlin reads this role from.
            pub const fn kotlin_name(self) -> &'static str {
                match self {
                    $(MaterialRole::$variant => $kotlin,)+
                }
            }
        }
    };
}

material_roles! {
    Primary = "primary",
    OnPrimary = "onPrimary",
    PrimaryContainer = "primaryContainer",
    OnPrimaryContainer = "onPrimaryContainer",
    InversePrimary = "inversePrimary",
    Secondary = "secondary",
    OnSecondary = "onSecondary",
    SecondaryContainer = "secondaryContainer",
    OnSecondaryContainer = "onSecondaryContainer",
    Tertiary = "tertiary",
    OnTertiary = "onTertiary",
    TertiaryContainer = "tertiaryContainer",
    OnTertiaryContainer = "onTertiaryContainer",
    Background = "background",
    OnBackground = "onBackground",
    Surface = "surface",
    OnSurface = "onSurface",
    SurfaceVariant = "surfaceVariant",
    OnSurfaceVariant = "onSurfaceVariant",
    SurfaceTint = "surfaceTint",
    InverseSurface = "inverseSurface",
    InverseOnSurface = "inverseOnSurface",
    Error = "error",
    OnError = "onError",
    ErrorContainer = "errorContainer",
    OnErrorContainer = "onErrorContainer",
    Outline = "outline",
    OutlineVariant = "outlineVariant",
    Scrim = "scrim",
    SurfaceBright = "surfaceBright",
    SurfaceDim = "surfaceDim",
    SurfaceContainer = "surfaceContainer",
    SurfaceContainerHigh = "surfaceContainerHigh",
    SurfaceContainerHighest = "surfaceContainerHighest",
    SurfaceContainerLow = "surfaceContainerLow",
    SurfaceContainerLowest = "surfaceContainerLowest",
    PrimaryFixed = "primaryFixed",
    PrimaryFixedDim = "primaryFixedDim",
    OnPrimaryFixed = "onPrimaryFixed",
    OnPrimaryFixedVariant = "onPrimaryFixedVariant",
    SecondaryFixed = "secondaryFixed",
    SecondaryFixedDim = "secondaryFixedDim",
    OnSecondaryFixed = "onSecondaryFixed",
    OnSecondaryFixedVariant = "onSecondaryFixedVariant",
    TertiaryFixed = "tertiaryFixed",
    TertiaryFixedDim = "tertiaryFixedDim",
    OnTertiaryFixed = "onTertiaryFixed",
    OnTertiaryFixedVariant = "onTertiaryFixedVariant",
}

pub(crate) const ROLE_COUNT: usize = MaterialRole::ALL.len();

/// The system's look, decoded.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct SystemTheme {
    pub dark: bool,
    pub high_contrast: bool,
    pub no_animations: bool,
    pub dynamic: bool,
    pub contrast: f32,
    pub duration_scale: f32,
    pub font_scale: f32,
    /// dp.
    pub body_size: f32,
    pub interactive_timeout: Duration,
    pub content_timeout: Duration,
    /// Changes whenever text measures differently for a reason besides density and font scale.
    pub text_key: u32,
    pub clock: ClockFormat,
    pub first_weekday: Weekday,
    /// ARGB by [`MaterialRole`].
    pub colors: [u32; ROLE_COUNT],
}

impl SystemTheme {
    /// Material 3 Expressive's baseline scheme, used until Kotlin reports the real one.
    pub(crate) fn baseline(dark: bool) -> Self {
        Self {
            dark,
            high_contrast: false,
            no_animations: false,
            dynamic: false,
            contrast: 0.,
            duration_scale: 1.,
            font_scale: 1.,
            body_size: 16.,
            interactive_timeout: Duration::ZERO,
            content_timeout: Duration::ZERO,
            text_key: 0,
            clock: ClockFormat::TwentyFourHour,
            first_weekday: Weekday::Monday,
            colors: if dark { BASELINE_DARK } else { BASELINE_LIGHT },
        }
    }

    pub(crate) fn color(&self, role: MaterialRole) -> u32 {
        self.colors[role as usize]
    }

    /// Whether GPUI-driven motion should land at once.
    pub(crate) fn reduced_motion(&self) -> bool {
        self.no_animations || self.duration_scale == 0.
    }

    /// `AccessibilityManager.getRecommendedTimeoutMillis`: the user's "time to take action"
    /// when it is longer than `original`, for content with controls or text alone.
    pub(crate) fn recommended_timeout(&self, original: Duration, controls: bool) -> Duration {
        let setting = if controls {
            self.interactive_timeout.max(self.content_timeout)
        } else {
            self.content_timeout
        };
        original.max(setting)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, ThemeError> {
        if bytes.len() < HEADER_WORDS * 4 {
            return Err(ThemeError::Short(bytes.len()));
        }
        let word = |index: usize| {
            let at = index * 4;
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let float = |index: usize| {
            let value = f32::from_bits(word(index));
            value.is_finite().then_some(value)
        };
        if word(0) != THEME_MAGIC {
            return Err(ThemeError::Magic(word(0)));
        }
        if word(1) != THEME_VERSION {
            return Err(ThemeError::Version(word(1)));
        }
        let count = word(10) as usize;
        if count < ROLE_COUNT || bytes.len() < (HEADER_WORDS + count) * 4 {
            return Err(ThemeError::Colors(count));
        }
        let flags = word(2);
        let mut colors = [0; ROLE_COUNT];
        for (role, color) in colors.iter_mut().enumerate() {
            *color = word(HEADER_WORDS + role);
        }
        let positive =
            |value: Option<f32>, fallback: f32| value.filter(|v| *v > 0.).unwrap_or(fallback);
        // A timeout past ten minutes is not a setting a person chose.
        let timeout = |ms: u32| Duration::from_millis(u64::from(ms.min(600_000)));
        Ok(Self {
            dark: flags & Flag::DARK != 0,
            high_contrast: flags & Flag::HIGH_CONTRAST != 0,
            no_animations: flags & Flag::NO_ANIMATIONS != 0,
            dynamic: flags & Flag::DYNAMIC != 0,
            contrast: float(3).unwrap_or(0.).clamp(-1., 1.),
            duration_scale: float(4).filter(|v| *v >= 0.).unwrap_or(1.).min(10.),
            font_scale: positive(float(5), 1.),
            body_size: positive(float(6), 16.),
            interactive_timeout: timeout(word(7)),
            content_timeout: timeout(word(8)),
            text_key: word(9),
            clock: if flags & Flag::CLOCK_24_HOUR != 0 {
                ClockFormat::TwentyFourHour
            } else {
                ClockFormat::TwelveHour
            },
            first_weekday: Weekday::from_sunday_one(u64::from(
                (flags >> Flag::FIRST_WEEKDAY_SHIFT) & 7,
            ))
            .unwrap_or_default(),
            colors,
        })
    }

    #[cfg(test)]
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |value: u32| out.extend_from_slice(&value.to_le_bytes());
        put(THEME_MAGIC);
        put(THEME_VERSION);
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        put(flag(self.dark, Flag::DARK)
            | flag(self.high_contrast, Flag::HIGH_CONTRAST)
            | flag(self.no_animations, Flag::NO_ANIMATIONS)
            | flag(self.dynamic, Flag::DYNAMIC)
            | flag(self.clock.is_24_hour(), Flag::CLOCK_24_HOUR)
            | (u32::from(self.first_weekday.days_from_sunday()) + 1) << Flag::FIRST_WEEKDAY_SHIFT);
        put(self.contrast.to_bits());
        put(self.duration_scale.to_bits());
        put(self.font_scale.to_bits());
        put(self.body_size.to_bits());
        put(self.interactive_timeout.as_millis() as u32);
        put(self.content_timeout.as_millis() as u32);
        put(self.text_key);
        put(ROLE_COUNT as u32);
        for color in self.colors {
            put(color);
        }
        out
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ThemeError {
    Short(usize),
    Magic(u32),
    Version(u32),
    Colors(usize),
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Short(len) => write!(f, "theme record is {len} bytes, shorter than its header"),
            Self::Magic(magic) => write!(f, "theme record magic {magic:#x}"),
            Self::Version(version) => {
                write!(
                    f,
                    "theme record version {version}, expected {THEME_VERSION}"
                )
            }
            Self::Colors(count) => write!(f, "theme record holds {count} colours, or fewer bytes"),
        }
    }
}

const BASELINE_LIGHT: [u32; ROLE_COUNT] = [
    0xff6750a4, 0xffffffff, 0xffeaddff, 0xff4f378b, 0xffd0bcff, 0xff625b71, 0xffffffff, 0xffe8def8,
    0xff4a4458, 0xff7d5260, 0xffffffff, 0xffffd8e4, 0xff633b48, 0xfffef7ff, 0xff1d1b20, 0xfffef7ff,
    0xff1d1b20, 0xffe7e0ec, 0xff49454f, 0xff6750a4, 0xff322f35, 0xfff5eff7, 0xffb3261e, 0xffffffff,
    0xfff9dedc, 0xff8c1d18, 0xff79747e, 0xffcac4d0, 0xff000000, 0xfffef7ff, 0xffded8e1, 0xfff3edf7,
    0xffece6f0, 0xffe6e0e9, 0xfff7f2fa, 0xffffffff, 0xffeaddff, 0xffd0bcff, 0xff21005d, 0xff4f378b,
    0xffe8def8, 0xffccc2dc, 0xff1d192b, 0xff4a4458, 0xffffd8e4, 0xffefb8c8, 0xff31111d, 0xff633b48,
];

const BASELINE_DARK: [u32; ROLE_COUNT] = [
    0xffd0bcff, 0xff381e72, 0xff4f378b, 0xffeaddff, 0xff6750a4, 0xffccc2dc, 0xff332d41, 0xff4a4458,
    0xffe8def8, 0xffefb8c8, 0xff492532, 0xff633b48, 0xffffd8e4, 0xff141218, 0xffe6e0e9, 0xff141218,
    0xffe6e0e9, 0xff49454f, 0xffcac4d0, 0xffd0bcff, 0xffe6e0e9, 0xff322f35, 0xfff2b8b5, 0xff601410,
    0xff8c1d18, 0xfff9dedc, 0xff938f99, 0xff49454f, 0xff000000, 0xff3b383e, 0xff141218, 0xff211f26,
    0xff2b2930, 0xff36343b, 0xff1d1b20, 0xff0f0d13, 0xffeaddff, 0xffd0bcff, 0xff21005d, 0xff4f378b,
    0xffe8def8, 0xffccc2dc, 0xff1d192b, 0xff4a4458, 0xffffd8e4, 0xffefb8c8, 0xff31111d, 0xff633b48,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SystemTheme {
        SystemTheme {
            dark: true,
            high_contrast: true,
            no_animations: false,
            dynamic: true,
            contrast: 0.5,
            duration_scale: 0.5,
            font_scale: 1.3,
            body_size: 20.8,
            interactive_timeout: Duration::from_secs(30),
            content_timeout: Duration::from_secs(10),
            text_key: 0x5eed_1234,
            clock: ClockFormat::TwelveHour,
            first_weekday: Weekday::Sunday,
            colors: std::array::from_fn(|i| 0xff00_0000 | i as u32),
        }
    }

    #[test]
    fn decode_reads_every_field_kotlin_writes() {
        assert_eq!(SystemTheme::decode(&sample().encode()), Ok(sample()));
    }

    #[test]
    fn decode_refuses_another_version_or_a_short_scheme() {
        let mut bytes = sample().encode();
        bytes[4] = 9;
        assert_eq!(SystemTheme::decode(&bytes), Err(ThemeError::Version(9)));
        let bytes = sample().encode();
        assert!(matches!(
            SystemTheme::decode(&bytes[..bytes.len() - 4]),
            Err(ThemeError::Colors(_))
        ));
        assert_eq!(SystemTheme::decode(&[0; 8]), Err(ThemeError::Short(8)));
    }

    #[test]
    fn decode_ignores_colours_a_newer_writer_appends() {
        let mut bytes = sample().encode();
        let count_at = 10 * 4;
        bytes[count_at..count_at + 4].copy_from_slice(&(ROLE_COUNT as u32 + 2).to_le_bytes());
        bytes.extend_from_slice(&[0xff; 8]);
        assert_eq!(SystemTheme::decode(&bytes), Ok(sample()));
    }

    #[test]
    fn an_unknown_first_weekday_starts_on_monday() {
        let mut bytes = sample().encode();
        bytes[2 * 4 + 1] = 0;
        let decoded = SystemTheme::decode(&bytes).unwrap();
        assert_eq!(decoded.first_weekday, Weekday::Monday);
        assert_eq!(decoded.clock, ClockFormat::TwelveHour);
    }

    #[test]
    fn broken_numbers_fall_back_to_their_defaults() {
        let mut theme = sample();
        theme.duration_scale = f32::NAN;
        theme.font_scale = -2.;
        theme.contrast = 7.;
        let decoded = SystemTheme::decode(&theme.encode()).unwrap();
        assert_eq!(decoded.duration_scale, 1.);
        assert_eq!(decoded.font_scale, 1.);
        assert_eq!(decoded.contrast, 1.);
    }

    #[test]
    fn a_zero_animator_scale_or_removed_animations_reduce_motion() {
        let mut theme = SystemTheme::baseline(false);
        assert!(!theme.reduced_motion());
        theme.duration_scale = 0.;
        assert!(theme.reduced_motion());
        theme.duration_scale = 1.;
        theme.no_animations = true;
        assert!(theme.reduced_motion());
    }

    #[test]
    fn timeouts_stretch_only_to_the_users_longer_setting() {
        let theme = sample();
        let five = Duration::from_secs(5);
        assert_eq!(
            theme.recommended_timeout(five, true),
            Duration::from_secs(30)
        );
        assert_eq!(
            theme.recommended_timeout(five, false),
            Duration::from_secs(10)
        );
        assert_eq!(
            SystemTheme::baseline(false).recommended_timeout(five, true),
            five
        );
        assert_eq!(
            theme.recommended_timeout(Duration::from_secs(60), true),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn baseline_surfaces_match_material_3() {
        let light = SystemTheme::baseline(false);
        let dark = SystemTheme::baseline(true);
        assert_eq!(light.color(MaterialRole::Surface), 0xfffef7ff);
        assert_eq!(dark.color(MaterialRole::Surface), 0xff141218);
        assert_eq!(light.color(MaterialRole::Primary), 0xff6750a4);
        assert_eq!(dark.color(MaterialRole::SurfaceContainer), 0xff211f26);
    }

    /// Kotlin's `ThemeWriter` writes the header this file reads.
    #[test]
    fn kotlin_writes_this_version_and_header() {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/android/pelage/src/main/kotlin/dev/sluke/pelage/theme/ThemeWriter.kt"
        ));
        let has = |line: String| source.lines().any(|l| l.trim() == line);
        assert!(has(format!("const val VERSION = {THEME_VERSION}")));
        assert!(has(format!("const val HEADER_WORDS = {HEADER_WORDS}")));
    }

    /// Kotlin's `ThemeWriter` writes the scheme in this file's role order.
    #[test]
    fn kotlin_writes_the_roles_in_this_order() {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/android/pelage/src/main/kotlin/dev/sluke/pelage/theme/ThemeWriter.kt"
        ));
        let written: Vec<&str> = source
            .lines()
            .filter_map(|line| line.trim().strip_prefix("scheme."))
            .map(|rest| rest.trim_end_matches(','))
            .collect();
        let expected: Vec<&str> = MaterialRole::ALL.iter().map(|r| r.kotlin_name()).collect();
        assert_eq!(written, expected);
    }
}
