//! The system's look on Android: the Material colour scheme Compose draws hosted controls with
//! (dynamic colour from the wallpaper), the semantic colours GPUI content uses resolved to its
//! roles, and the accessibility settings, published into [`Theme`](crate::Theme) only when they
//! change. GPUI-drawn content and hosted controls read the same scheme, so they match.

use std::sync::RwLock;
use std::time::Duration;

use gpui::{App, Hsla, Rgba};

pub use crate::core::theme::{Appearance, SystemColor};
pub use crate::platform::android::system::theme::MaterialRole;
use crate::platform::android::system::theme::SystemTheme;

/// The scheme Kotlin last reported, read from anywhere; the baseline until then.
static CURRENT: RwLock<Option<SystemTheme>> = RwLock::new(None);

fn with_theme<R>(read: impl FnOnce(&SystemTheme) -> R) -> R {
    let current = CURRENT
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match current.as_ref() {
        Some(theme) => read(theme),
        None => read(&SystemTheme::baseline(false)),
    }
}

/// The current record's text key: it changes whenever text measures differently.
pub(crate) fn text_key() -> u32 {
    with_theme(|theme| theme.text_key)
}

pub(crate) fn set_current(theme: SystemTheme) -> bool {
    let mut current = CURRENT
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if current.as_ref() == Some(&theme) {
        return false;
    }
    *current = Some(theme);
    true
}

pub(crate) fn argb(argb: u32) -> Hsla {
    Rgba {
        r: ((argb >> 16) & 0xff) as f32 / 255.,
        g: ((argb >> 8) & 0xff) as f32 / 255.,
        b: (argb & 0xff) as f32 / 255.,
        a: (argb >> 24) as f32 / 255.,
    }
    .into()
}

/// A role of the Material colour scheme hosted controls are drawn with: the wallpaper's
/// dynamic colours, in the current light or dark appearance and contrast.
pub fn material(role: MaterialRole) -> Hsla {
    argb(with_theme(|theme| theme.color(role)))
}

/// The family Android's UI text is set in, and what `Theme::font_family` names on Android.
pub const fn system_font_family() -> &'static str {
    "Roboto"
}

pub fn current_appearance() -> Appearance {
    if with_theme(|theme| theme.dark) {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

/// The dynamic `primary` colour.
pub fn accent() -> Hsla {
    material(MaterialRole::Primary)
}

/// Material's `surface`, the window's background.
pub fn window_background() -> Hsla {
    material(MaterialRole::Surface)
}

/// `duration` stretched to the user's accessibility "time to take action", as
/// `AccessibilityManager.getRecommendedTimeoutMillis` does; `controls` when the content has
/// something to press.
pub fn recommended_timeout(duration: Duration, controls: bool) -> Duration {
    with_theme(|theme| theme.recommended_timeout(duration, controls))
}

/// Where each semantic colour comes from: a role at an opacity, or a fixed hue.
#[derive(Copy, Clone, PartialEq, Debug)]
enum Source {
    Role(MaterialRole, f32),
    /// Tone 40 in light and tone 80 in dark of a fixed hue.
    Hue(u32, u32),
}

fn source(color: SystemColor) -> Source {
    use MaterialRole as R;
    use SystemColor as S;
    let role = |role| Source::Role(role, 1.);
    match color {
        S::Label | S::Text | S::HeaderText | S::ControlText | S::SelectedText => role(R::OnSurface),
        S::SecondaryLabel | S::PlaceholderText => role(R::OnSurfaceVariant),
        S::TertiaryLabel => Source::Role(R::OnSurfaceVariant, 0.7),
        S::QuaternaryLabel => Source::Role(R::OnSurfaceVariant, 0.5),
        S::QuinaryLabel => Source::Role(R::OnSurfaceVariant, 0.3),
        S::TextBackground
        | S::UnemphasizedSelectedTextBackground
        | S::UnemphasizedSelectedContentBackground => role(R::SurfaceContainerHighest),
        S::SelectedTextBackground => Source::Role(R::Primary, 0.4),
        S::TextInsertionPoint | S::Link | S::ControlAccent | S::KeyboardFocusIndicator => {
            role(R::Primary)
        }
        S::WindowBackground => role(R::Surface),
        S::UnderPageBackground => role(R::SurfaceContainerLowest),
        S::ControlBackground => role(R::SurfaceContainer),
        S::Control => role(R::SurfaceContainerHigh),
        S::DisabledControlText => Source::Role(R::OnSurface, 0.38),
        S::SelectedControl | S::SelectedContentBackground => role(R::SecondaryContainer),
        S::SelectedControlText => role(R::OnSecondaryContainer),
        S::AlternateSelectedControlText => role(R::OnPrimary),
        S::Separator | S::Grid => role(R::OutlineVariant),
        S::FindHighlight => role(R::TertiaryContainer),
        S::Shadow => role(R::Scrim),
        S::SystemFill => Source::Role(R::OnSurface, 0.12),
        S::SecondarySystemFill => Source::Role(R::OnSurface, 0.08),
        S::TertiarySystemFill => Source::Role(R::OnSurface, 0.06),
        S::QuaternarySystemFill => Source::Role(R::OnSurface, 0.04),
        S::QuinarySystemFill => Source::Role(R::OnSurface, 0.02),
        S::SystemRed => role(R::Error),
        S::SystemOrange => Source::Hue(0xff8b5000, 0xffffb870),
        S::SystemYellow => Source::Hue(0xff6d5e00, 0xffe2c541),
        S::SystemGreen => Source::Hue(0xff006e1c, 0xff78dc77),
        S::SystemMint => Source::Hue(0xff006b5e, 0xff53dbc6),
        S::SystemTeal => Source::Hue(0xff006a6a, 0xff4cdada),
        S::SystemCyan => Source::Hue(0xff00677f, 0xff5dd5fc),
        S::SystemBlue => Source::Hue(0xff0061a4, 0xff9ecaff),
        S::SystemIndigo => Source::Hue(0xff4355b9, 0xffbac3ff),
        S::SystemPurple => Source::Hue(0xff7c4e7e, 0xffeeb4ec),
        S::SystemPink => Source::Hue(0xff984061, 0xffffb0c8),
        S::SystemBrown => Source::Hue(0xff7a5733, 0xffecbe91),
        S::SystemGray => role(R::Outline),
    }
}

/// A semantic colour resolved against the current scheme. Hues outside the scheme (orange,
/// green, blue and the rest) are fixed Material tones, not yet harmonized toward `primary`.
pub fn system_color(color: SystemColor) -> Hsla {
    with_theme(|theme| resolve(theme, color))
}

fn resolve(theme: &SystemTheme, color: SystemColor) -> Hsla {
    match source(color) {
        Source::Role(role, alpha) => {
            let mut color = argb(theme.color(role));
            color.a *= alpha;
            color
        }
        Source::Hue(light, dark) => argb(if theme.dark { dark } else { light }),
    }
}

/// Starts following the system's look: the scheme, light or dark, contrast, animation scale
/// and font scale are fed into [`Theme`](crate::Theme) now and again whenever they change.
/// Android apps get this before their launch function runs; calling it again does nothing.
#[cfg(target_os = "android")]
pub fn init(cx: &mut App) {
    super::follow(cx);
}

#[cfg(not(target_os = "android"))]
pub fn init(_: &mut App) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_semantic_colour_resolves_to_an_opaque_or_deliberately_faded_colour() {
        let theme = SystemTheme::baseline(false);
        for color in SystemColor::ALL {
            let resolved = resolve(&theme, *color);
            assert!(resolved.a > 0., "{color:?} is invisible");
        }
    }

    #[test]
    fn labels_and_backgrounds_follow_the_scheme() {
        let mut theme = SystemTheme::baseline(true);
        theme.colors[MaterialRole::OnSurface as usize] = 0xff112233;
        assert_eq!(resolve(&theme, SystemColor::Label), argb(0xff112233));
        assert_eq!(
            resolve(&theme, SystemColor::WindowBackground),
            argb(theme.color(MaterialRole::Surface))
        );
        let tertiary = resolve(&theme, SystemColor::TertiaryLabel);
        assert!((tertiary.a - 0.7).abs() < 1e-3);
    }

    #[test]
    fn fixed_hues_take_their_dark_tone_in_dark_mode() {
        let light = resolve(&SystemTheme::baseline(false), SystemColor::SystemBlue);
        let dark = resolve(&SystemTheme::baseline(true), SystemColor::SystemBlue);
        assert!(dark.l > light.l);
    }
}
