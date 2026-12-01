//! `SystemColor` as Material 3 colour roles (design 4.5), so a label or symbol follows the
//! wallpaper's dynamic scheme, light and dark, without Rust knowing either. Sent as
//! `Prop::Style` (labels, symbols, rules): the role in the low byte, the alpha percent above it.
//! The hues have no role; they are baseline tones sent as `Prop::Color`.

use crate::core::theme::SystemColor;

/// Kotlin's `ColorRole` mirrors these values.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[repr(i32)]
pub(crate) enum Role {
    OnSurface = 0,
    OnSurfaceVariant = 1,
    Primary = 2,
    OnPrimary = 3,
    SecondaryContainer = 4,
    OnSecondaryContainer = 5,
    TertiaryContainer = 6,
    Surface = 7,
    SurfaceContainerLowest = 8,
    SurfaceContainer = 9,
    SurfaceContainerHigh = 10,
    SurfaceContainerHighest = 11,
    OutlineVariant = 12,
    Error = 13,
    Shadow = 14,
}

/// How a `SystemColor` is drawn on Android.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Ink {
    /// A scheme role at an alpha percent.
    Role(Role, u8),
    /// A fixed `0xAARRGGBB` light and dark pair.
    Fixed(u32, u32),
}

impl Ink {
    /// `Prop::Style`'s value for a role.
    pub(crate) fn style(self) -> Option<i32> {
        match self {
            Ink::Role(role, alpha) => Some(role as i32 | i32::from(alpha) << 8),
            Ink::Fixed(..) => None,
        }
    }
}

pub(crate) fn ink(color: SystemColor) -> Ink {
    use Role::*;
    use SystemColor as C;
    let role = |role, alpha| Ink::Role(role, alpha);
    match color {
        C::Label | C::Text | C::ControlText | C::HeaderText | C::SelectedText => {
            role(OnSurface, 100)
        }
        C::SecondaryLabel | C::PlaceholderText => role(OnSurfaceVariant, 100),
        C::TertiaryLabel => role(OnSurfaceVariant, 70),
        C::QuaternaryLabel => role(OnSurfaceVariant, 50),
        C::QuinaryLabel => role(OnSurfaceVariant, 30),
        C::DisabledControlText => role(OnSurface, 38),
        C::TextBackground
        | C::UnemphasizedSelectedTextBackground
        | C::UnemphasizedSelectedContentBackground => role(SurfaceContainerHighest, 100),
        C::SelectedTextBackground => role(Primary, 40),
        C::TextInsertionPoint | C::Link | C::ControlAccent | C::KeyboardFocusIndicator => {
            role(Primary, 100)
        }
        C::WindowBackground => role(Surface, 100),
        C::UnderPageBackground => role(SurfaceContainerLowest, 100),
        C::ControlBackground => role(SurfaceContainer, 100),
        C::Control => role(SurfaceContainerHigh, 100),
        C::SelectedControl | C::SelectedContentBackground => role(SecondaryContainer, 100),
        C::SelectedControlText => role(OnSecondaryContainer, 100),
        C::AlternateSelectedControlText => role(OnPrimary, 100),
        C::Separator | C::Grid => role(OutlineVariant, 100),
        C::FindHighlight => role(TertiaryContainer, 100),
        C::Shadow => role(Shadow, 100),
        C::SystemFill => role(OnSurface, 12),
        C::SecondarySystemFill => role(OnSurface, 8),
        C::TertiarySystemFill => role(OnSurface, 6),
        C::QuaternarySystemFill => role(OnSurface, 4),
        C::QuinarySystemFill => role(OnSurface, 2),
        C::SystemRed => role(Error, 100),
        // Material's baseline tone 40 (light) and 80 (dark) of each hue.
        C::SystemOrange => Ink::Fixed(0xff8b_5000, 0xffff_b77c),
        C::SystemYellow => Ink::Fixed(0xff6d_5e00, 0xffe2_c54b),
        C::SystemGreen => Ink::Fixed(0xff1b_6d24, 0xff88_d982),
        C::SystemMint => Ink::Fixed(0xff00_6b5e, 0xff53_dbc4),
        C::SystemTeal => Ink::Fixed(0xff00_6874, 0xff4f_d8eb),
        C::SystemCyan => Ink::Fixed(0xff00_6782, 0xff5d_d5fc),
        C::SystemBlue => Ink::Fixed(0xff00_5ac1, 0xffad_c6ff),
        C::SystemIndigo => Ink::Fixed(0xff4a_53b6, 0xffbd_c2ff),
        C::SystemPurple => Ink::Fixed(0xff83_3ba3, 0xffef_b0ff),
        C::SystemPink => Ink::Fixed(0xffa0_2c6c, 0xffff_afd2),
        C::SystemBrown => Ink::Fixed(0xff7b_5733, 0xffef_bd93),
        C::SystemGray => Ink::Fixed(0xff5e_5e62, 0xffc7_c6ca),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_follow_the_surface_roles_and_fills_are_translucent() {
        assert_eq!(ink(SystemColor::Label).style(), Some(100 << 8));
        assert_eq!(
            ink(SystemColor::TertiaryLabel).style(),
            Some(Role::OnSurfaceVariant as i32 | 70 << 8)
        );
        assert_eq!(ink(SystemColor::SystemFill), Ink::Role(Role::OnSurface, 12));
    }

    #[test]
    fn every_system_color_is_drawn() {
        for color in SystemColor::ALL {
            match ink(*color) {
                Ink::Role(_, alpha) => assert!((1..=100).contains(&alpha)),
                Ink::Fixed(light, dark) => assert!(light >> 24 == 0xff && dark >> 24 == 0xff),
            }
        }
    }
}
