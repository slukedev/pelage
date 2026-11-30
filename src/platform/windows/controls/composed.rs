//! Controls with nothing to interact with, drawn by GPUI rather than each given an island.
//!
//! A label is DirectWrite text either way; drawing it here costs no child window, keeps it in
//! GPUI's z-order and clips it exactly. Rules, icons and images likewise.

use std::sync::Arc;

use gpui::{
    AnyElement, App, FontFeatures, IntoElement, ParentElement, Styled, Window, div, px, relative,
};

use crate::controls::image::{NativeImage, Source, Tint};
use crate::controls::label::{LabelAlign, NativeLabel};
use crate::controls::rule::NativeRule;
use crate::controls::scroller::NativeScrollBars;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::theme::{SystemColor, Theme};
use crate::platform::windows::glyphs::fluent_glyph;
use crate::platform::windows::palette::fluent_color;
use crate::platform::windows::window::windows_build;

fn ink(color: SystemColor, cx: &App) -> gpui::Hsla {
    let theme = Theme::global(cx);
    fluent_color(color, theme.appearance, theme.accent)
}

impl ComposedElement for NativeLabel {
    fn render(&mut self, _: &mut Window, cx: &mut App) -> AnyElement {
        let theme = Theme::global(cx);
        let color = if self.disabled {
            SystemColor::DisabledControlText
        } else {
            self.color
        };
        let mut label = div()
            .w(relative(1.))
            .font_family(theme.font_family.clone())
            .text_size(self.font_size.unwrap_or(theme.font_size))
            .font_weight(self.weight)
            .text_color(ink(color, cx));
        if self.tabular {
            label = label.font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
        }
        label = match self.align {
            LabelAlign::Natural | LabelAlign::Left => label.text_left(),
            LabelAlign::Center => label.text_center(),
            LabelAlign::Right => label.text_right(),
        };
        label = if self.wraps {
            label.h(relative(1.))
        } else if self.truncates {
            label.truncate()
        } else {
            label.whitespace_nowrap()
        };
        label.child(self.text.clone()).into_any_element()
    }
}

composed_element!(NativeLabel);

impl ComposedElement for NativeRule {
    fn render(&mut self, _: &mut Window, cx: &mut App) -> AnyElement {
        let color = self.tint.unwrap_or_else(|| ink(self.color, cx));
        div()
            .size_full()
            .bg(color)
            .rounded(px(self.corner_radius as f32))
            .into_any_element()
    }
}

composed_element!(NativeRule);

/// Segoe Fluent Icons ships with Windows 11; Windows 10 has the same code points in MDL2 Assets.
fn icon_font() -> &'static str {
    if windows_build() >= 22000 {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}

impl ComposedElement for NativeImage {
    fn render(&mut self, _: &mut Window, cx: &mut App) -> AnyElement {
        let color = match self.tint {
            Tint::System(color) => ink(color, cx),
            Tint::Fixed(color) => color,
            Tint::Untinted => ink(SystemColor::Label, cx),
        };
        let (name, side, weight) = match &self.source {
            Source::Raster(raster) => return raster.img().into_any_element(),
            Source::Named(name) => (name.as_str(), 16., gpui::FontWeight::NORMAL),
            Source::Symbol((name, size, weight)) => (
                name.as_str(),
                f32::from_bits(*size),
                gpui::FontWeight(f32::from_bits(*weight)),
            ),
        };
        let side = if side.is_finite() && side > 0. {
            side.min(512.)
        } else {
            16.
        };
        let glyph = fluent_glyph(name).map(String::from).unwrap_or_default();
        div()
            .size(px(side))
            .flex()
            .items_center()
            .justify_center()
            .font_family(icon_font())
            .text_size(px(side))
            .line_height(px(side))
            .font_weight(weight)
            .text_color(color)
            .child(glyph)
            .into_any_element()
    }
}

composed_element!(NativeImage);

/// Windows has no overlay scroll bars to lend GPUI content; GPUI's own scrolling stands.
impl ComposedElement for NativeScrollBars {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        div().size_full().into_any_element()
    }
}

composed_element!(NativeScrollBars);
