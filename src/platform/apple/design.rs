//! `pelage::kit`'s numbers for macOS 26 and iOS 26, from the HIG's type ramps and what
//! the realizers measured. Pure, so the tables are tested on any host.

use gpui::{FontWeight, Hsla};

use crate::core::motion::Motion;
use crate::core::theme::{SystemColor, Theme};
use crate::kit::{Design, Idiom, Ink, Table};
#[cfg(any(target_os = "ios", test))]
use crate::platform::ios::plan::{TextStyle, min_touch_height};

#[cfg(any(target_os = "macos", test))]
/// System Settings' measured card radius and margins, which the macOS form draws too.
const MAC_CARD_RADIUS: f32 = 12.;
#[cfg(any(target_os = "macos", test))]
const MAC_MARGIN: f32 = 20.;
#[cfg(any(target_os = "macos", test))]
const MAC_ROW_INSET: f32 = 10.;

#[cfg(any(target_os = "macos", test))]
pub(crate) fn mac(theme: &Theme, color: impl Fn(SystemColor) -> Hsla) -> Design {
    let table = Table {
        idiom: Idiom::Mac,
        spacing: [6., 8., MAC_ROW_INSET, MAC_MARGIN, MAC_MARGIN],
        radius: [6., 4., MAC_CARD_RADIUS, MAC_CARD_RADIUS],
        // AppKit's mini, small, regular, large and extra large control heights.
        heights: [16., 20., 24., 28., 36.],
        // The macOS text styles: large title, title 1, headline, body, subheadline, caption 1.
        ramp: [
            (26., FontWeight::NORMAL, 32.),
            (22., FontWeight::NORMAL, 26.),
            (13., FontWeight::BOLD, 16.),
            (13., FontWeight::NORMAL, 16.),
            (11., FontWeight::NORMAL, 14.),
            (10., FontWeight::NORMAL, 13.),
        ],
        state: [0.05, 0.1, 0.1],
        min_target: 28.,
        disabled_opacity: 0.35,
        focus: (3., 0.),
        settle: None,
        motion: Motion::APPLE,
    };
    let ink = Ink {
        focus: color(SystemColor::KeyboardFocusIndicator),
        focus_inner: None,
        container: color(SystemColor::QuaternarySystemFill),
        container_border: None,
        container_shadow: Vec::new(),
    };
    Design::assemble(table, ink, theme, f32::from(theme.font_size) / 13.)
}

#[cfg(any(target_os = "ios", test))]
pub(crate) fn phone(theme: &Theme, color: impl Fn(SystemColor) -> Hsla) -> Design {
    let style = |style: TextStyle, weight: FontWeight, line: f32| (style.base_size(), weight, line);
    let body = TextStyle::Body.base_size();
    let table = Table {
        idiom: Idiom::Phone,
        spacing: [6., 8., 16., 24., 16.],
        radius: [12., 6., 26., 26.],
        heights: [28., 28., 34., 50., 50.],
        // Dynamic Type at Large: large title, title 2, headline, body, subheadline, footnote.
        ramp: [
            (34., FontWeight::NORMAL, 41.),
            style(TextStyle::Title2, FontWeight::NORMAL, 28.),
            (body, FontWeight::SEMIBOLD, 22.),
            style(TextStyle::Body, FontWeight::NORMAL, 22.),
            style(TextStyle::Subheadline, FontWeight::NORMAL, 20.),
            style(TextStyle::Footnote, FontWeight::NORMAL, 18.),
        ],
        state: [0.04, 0.12, 0.12],
        min_target: min_touch_height(crate::core::value::ControlSize::Regular),
        disabled_opacity: 0.35,
        focus: (3., 0.),
        settle: None,
        motion: Motion::APPLE,
    };
    let ink = Ink {
        focus: color(SystemColor::KeyboardFocusIndicator),
        focus_inner: None,
        container: color(SystemColor::ControlBackground),
        container_border: None,
        container_shadow: Vec::new(),
    };
    Design::assemble(table, ink, theme, f32::from(theme.font_size) / body)
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;
    use crate::core::value::ControlSize;
    use crate::kit::TextRole;

    fn ink(_: SystemColor) -> Hsla {
        gpui::blue()
    }

    #[test]
    fn the_mac_reads_at_thirteen_points_and_an_iphone_at_seventeen() {
        let mac = mac(&Theme::default(), ink);
        assert_eq!(mac.text(TextRole::Body).size, px(13.));
        let phone = phone(
            &Theme {
                font_size: px(17.),
                ..Theme::default()
            },
            ink,
        );
        assert_eq!(phone.text(TextRole::Body).size, px(17.));
        assert_eq!(phone.min_target, px(44.));
    }

    #[test]
    fn dynamic_type_scales_the_iphone_ramp() {
        let larger = phone(
            &Theme {
                font_size: px(23.),
                ..Theme::default()
            },
            ink,
        );
        assert_eq!(larger.text(TextRole::LargeTitle).size, px(46.));
        assert_eq!(larger.control_height(ControlSize::Regular), px(34.));
    }
}
