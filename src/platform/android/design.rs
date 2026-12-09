//! `pelage::kit`'s numbers for Android: Material 3 Expressive's type scale, shape scale,
//! state layers and focus indicator, coloured from the scheme Kotlin reports.

use gpui::FontWeight;

use crate::core::motion::Motion;
use crate::core::theme::Theme;
use crate::kit::{Design, Idiom, Ink, Table};
use crate::platform::android::system::tokens::{MaterialRole, material};

/// `bodyLarge`, what `Theme::font_size` holds at the default font scale.
const BODY: f32 = 16.;

pub(crate) fn material_design(theme: &Theme) -> Design {
    let table = Table {
        idiom: Idiom::Material,
        spacing: [8., 8., 16., 24., 16.],
        // A 40 dp button's full radius, the small (chips), medium (cards) and large (menus)
        // shapes.
        radius: [20., 8., 12., 16.],
        // The library's button heights by control size: XS, XS, S, M, L.
        heights: [32., 32., 40., 56., 96.],
        // headlineLarge, titleLarge, titleMedium, bodyLarge, bodyMedium, bodySmall.
        ramp: [
            (32., FontWeight::NORMAL, 40.),
            (22., FontWeight::NORMAL, 28.),
            (16., FontWeight::MEDIUM, 24.),
            (BODY, FontWeight::NORMAL, 24.),
            (14., FontWeight::NORMAL, 20.),
            (12., FontWeight::NORMAL, 16.),
        ],
        // The state layer opacities: hover, pressed, and selected as focused.
        state: [0.08, 0.10, 0.10],
        min_target: 48.,
        disabled_opacity: 0.38,
        // The focus indicator: 3 dp thick, 2 dp outside the component.
        focus: (3., 2.),
        settle: None,
        motion: Motion::MATERIAL,
    };
    let ink = Ink {
        focus: material(MaterialRole::Secondary),
        focus_inner: None,
        container: material(MaterialRole::SurfaceContainerHighest),
        container_border: None,
        container_shadow: Vec::new(),
    };
    Design::assemble(table, ink, theme, f32::from(theme.font_size) / BODY)
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;
    use crate::core::value::ControlSize;
    use crate::kit::TextRole;

    #[test]
    fn the_font_scale_reaches_the_type_scale_but_not_the_shapes() {
        let theme = Theme {
            font_size: px(BODY * 1.3),
            ..Theme::default()
        };
        let design = material_design(&theme);
        assert_eq!(design.text(TextRole::Body).size, px(21.));
        assert_eq!(design.radius.container, px(12.));
        assert_eq!(design.min_target, px(48.));
        assert_eq!(design.control_height(ControlSize::Regular), px(40.));
    }
}
