//! `pelage::kit` on Linux: the tokens Linux's own composed controls draw with, from the
//! current Adwaita or Breeze palette. Linux hosts no views, so a `native_view` draws its fallback.

use gpui::FontWeight;

use super::controls::{control_height, ease_out_quad};
use super::feedback::form::card_shadow;
use super::style::{Palette, palette};
use super::tokens::adwaita::{metrics as m, motion as adw, typography as t};
use super::tokens::breeze::{metrics as b, typography as bt};
use crate::core::motion::{Easing, Motion};
use crate::core::theme::Theme;
use crate::core::value::ControlSize;
use crate::kit::{Design, Idiom, Ink, Table};

pub(crate) fn design(theme: &Theme) -> Design {
    from_palette(&palette(), theme)
}

fn from_palette(p: &Palette, theme: &Theme) -> Design {
    let body = f32::from(p.font_size);
    let heights = [
        ControlSize::Mini,
        ControlSize::Small,
        ControlSize::Regular,
        ControlSize::Large,
        ControlSize::ExtraLarge,
    ]
    .map(|size| f32::from(control_height(size)));
    let radius = [
        p.radius.button,
        p.radius.check,
        p.radius.card,
        p.radius.popover,
    ]
    .map(f32::from);
    let style = |s: t::TextStyle| {
        (
            body * s.scale,
            FontWeight(s.weight.into()),
            body * s.scale * s.line_height.unwrap_or(1.2),
        )
    };
    let table = if p.kde {
        let small = bt::SMALL_FONT.1 / bt::UI_FONT.1;
        Table {
            idiom: Idiom::Breeze,
            spacing: [
                b::BUTTON_ITEM_SPACING,
                b::LAYOUT_SPACING,
                b::KIRIGAMI_LARGE_SPACING,
                b::KIRIGAMI_GRID_UNIT,
                b::LAYOUT_TOP_LEVEL_MARGIN,
            ],
            radius,
            heights,
            // Kirigami's headings: levels 1 and 2 scale the body font, in its regular weight.
            ramp: [
                (body * 1.35, FontWeight::NORMAL, body * 1.35 * 1.2),
                (body * 1.2, FontWeight::NORMAL, body * 1.2 * 1.2),
                (body, FontWeight::SEMIBOLD, body * 1.2),
                (body, FontWeight::NORMAL, body * 1.2),
                (body * small, FontWeight::NORMAL, body * small * 1.2),
                (body * small, FontWeight::NORMAL, body * small * 1.2),
            ],
            state: states(),
            min_target: b::CHECKBOX_SIZE,
            disabled_opacity: p.alpha.disabled,
            focus: (1., 0.),
            settle: None,
            motion: Motion::ADWAITA,
        }
    } else {
        Table {
            idiom: Idiom::Adwaita,
            spacing: [
                m::ENTRY_SPACING,
                m::ROW_SPACING,
                m::ROW_HEADER_MARGIN_X,
                m::PREFS_GROUP_SPACING,
                m::PREFS_PAGE_MARGIN_X,
            ],
            radius,
            heights,
            ramp: [
                style(t::TITLE_1),
                style(t::TITLE_2),
                style(t::HEADING),
                style(t::BODY),
                style(t::TextStyle {
                    scale: t::SUBTITLE_SCALE,
                    ..t::BODY
                }),
                style(t::CAPTION),
            ],
            state: states(),
            min_target: m::IMAGE_BUTTON_MIN_WIDTH,
            disabled_opacity: p.alpha.disabled,
            focus: (m::FOCUS_WIDTH, m::FOCUS_OFFSET_OUTER),
            settle: Some((
                Easing::Curve(ease_out_quad(), adw::FOCUS.duration),
                adw::FOCUS_START_EXTRA_OFFSET,
            )),
            motion: Motion::ADWAITA,
        }
    };
    let ink = Ink {
        focus: p.focus_ring,
        focus_inner: None,
        container: p.card_bg,
        container_border: p.kde.then_some(p.card_shade),
        container_shadow: if p.kde { Vec::new() } else { card_shadow(p) },
    };
    let mut design = Design::assemble(table, ink, theme, 1.);
    // The palette, not the theme, knows the font Linux settled on.
    design.font_family = p.font_family.clone();
    design
}

fn states() -> [f32; 3] {
    use super::tokens::adwaita::mix;
    [mix::HOVER, mix::ACTIVE, mix::SELECTED]
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;
    use crate::kit::TextRole;
    use crate::platform::linux::desktop::Desktop;
    use crate::platform::linux::style::linux_default_theme;

    fn design(desktop: Desktop, theme: &Theme) -> Design {
        from_palette(&Palette::new(theme, desktop), theme)
    }

    #[test]
    fn gnome_gets_adwaitas_metrics() {
        let theme = linux_default_theme();
        let design = design(Desktop::Gnome, &theme);
        assert_eq!(design.idiom, Idiom::Adwaita);
        assert_eq!(
            design.control_height(ControlSize::Regular),
            px(m::BUTTON_HEIGHT)
        );
        assert_eq!(design.radius.control, px(m::BUTTON_RADIUS));
        assert_eq!(design.radius.container, px(m::CARD_RADIUS));
        assert_eq!(design.focus_ring.width, px(m::FOCUS_WIDTH));
        assert!(!design.container.shadow.is_empty());
    }

    #[test]
    fn kde_gets_breezes_radii_and_no_card_shadow() {
        let theme = linux_default_theme();
        let design = design(Desktop::Kde, &theme);
        assert_eq!(design.idiom, Idiom::Breeze);
        assert_eq!(design.radius.control, px(b::FRAME_RADIUS));
        assert!(design.container.shadow.is_empty());
        assert!(design.container.border.is_some());
    }

    #[test]
    fn titles_are_heavier_and_larger_than_body_text() {
        let design = design(Desktop::Gnome, &linux_default_theme());
        let body = design.text(TextRole::Body);
        let title = design.text(TextRole::LargeTitle);
        assert!(title.size > body.size);
        assert!(title.weight > body.weight);
        assert!(design.text(TextRole::Caption).size < body.size);
    }

    #[test]
    fn the_text_scale_reaches_every_role() {
        let theme = linux_default_theme();
        let larger = Theme {
            font_size: theme.font_size * 1.5,
            ..theme.clone()
        };
        let normal = design(Desktop::Gnome, &theme);
        let scaled = design(Desktop::Gnome, &larger);
        for role in TextRole::ALL {
            assert!(scaled.text(role).size > normal.text(role).size, "{role:?}");
        }
    }

    #[test]
    fn high_contrast_strengthens_the_focus_ring() {
        let theme = linux_default_theme();
        let normal = design(Desktop::Gnome, &theme);
        let high = design(
            Desktop::Gnome,
            &Theme {
                high_contrast: true,
                ..theme
            },
        );
        assert!(high.focus_ring.color.a > normal.focus_ring.color.a);
    }
}
