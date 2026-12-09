//! `pelage::kit`'s numbers for Windows 11: Fluent 2's type ramp, control heights, corner
//! radii, subtle fills and two-tone focus visual, as WinUI 3's theme resources define them.

use gpui::FontWeight;

use crate::core::motion::Motion;
use crate::core::theme::{Appearance, Theme};
use crate::kit::{Design, Idiom, Ink, Table};
use crate::platform::windows::palette::{body_size, token};

pub(crate) fn fluent(theme: &Theme) -> Design {
    let dark = theme.appearance == Appearance::Dark;
    let pick = |light, dark| token(light, dark, theme.appearance);
    let table = Table {
        idiom: Idiom::Fluent,
        spacing: [8., 8., 16., 24., 24.],
        // ControlCornerRadius for controls and Settings cards, OverlayCornerRadius for flyouts.
        radius: [4., 4., 4., 8.],
        heights: [24., 28., 32., 40., 48.],
        // Title large, title, body strong, body, caption, caption.
        ramp: [
            (40., FontWeight::SEMIBOLD, 52.),
            (28., FontWeight::SEMIBOLD, 36.),
            (14., FontWeight::SEMIBOLD, 20.),
            (14., FontWeight::NORMAL, 20.),
            (12., FontWeight::NORMAL, 16.),
            (12., FontWeight::NORMAL, 16.),
        ],
        // SubtleFillColorSecondary on hover, Tertiary when pressed: Fluent presses lighter.
        state: if dark {
            [0x0F as f32 / 255., 0x0A as f32 / 255., 0x0F as f32 / 255.]
        } else {
            [0x09 as f32 / 255., 0x06 as f32 / 255., 0x09 as f32 / 255.]
        },
        min_target: 32.,
        // TextFillColorDisabled over TextFillColorPrimary.
        disabled_opacity: 0.36,
        // FocusVisualPrimaryThickness 2, three pixels out with FocusVisualMargin -3.
        focus: (2., 1.),
        settle: None,
        motion: Motion::FLUENT,
    };
    // Opaque, as the Windows form draws its Settings cards over Mica.
    let ink = Ink {
        focus: pick(0xE400_0000, 0xFFFF_FFFF),
        focus_inner: Some(pick(0xB3FF_FFFF, 0xB300_0000)),
        container: pick(0xFFFD_FDFD, 0xFF2F_2F2F),
        container_border: Some(pick(0xFFE5_E5E5, 0xFF1D_1D1D)),
        container_shadow: Vec::new(),
    };
    let scale = f32::from(theme.font_size) / body_size(1.);
    Design::assemble(table, ink, theme, scale)
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;
    use crate::core::value::ControlSize;
    use crate::kit::TextRole;

    fn theme(appearance: Appearance, text_scale: f64) -> Theme {
        Theme {
            appearance,
            font_size: px(body_size(text_scale)),
            ..Theme::default()
        }
    }

    #[test]
    fn body_text_is_fourteen_and_follows_the_text_size_setting() {
        let normal = fluent(&theme(Appearance::Light, 1.));
        assert_eq!(normal.text(TextRole::Body).size, px(14.));
        assert_eq!(normal.control_height(ControlSize::Regular), px(32.));
        let larger = fluent(&theme(Appearance::Light, 1.5));
        assert_eq!(larger.text(TextRole::Body).size, px(21.));
    }

    #[test]
    fn the_focus_visual_is_two_tone_and_flips_with_the_appearance() {
        let light = fluent(&theme(Appearance::Light, 1.));
        let dark = fluent(&theme(Appearance::Dark, 1.));
        assert!(light.focus_ring.inner.is_some());
        assert!(light.focus_ring.color.l < 0.5);
        assert!(dark.focus_ring.color.l > 0.5);
    }

    #[test]
    fn a_subtle_press_is_lighter_than_its_hover() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let design = fluent(&theme(appearance, 1.));
            assert!(design.state.pressed < design.state.hover);
        }
    }
}
