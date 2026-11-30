//! `GtkSeparator`: a 1 px line in the border colour, sized by its parent.

use gpui::{AnyElement, App, IntoElement, Styled, Window, div, px};

use crate::controls::NativeRule;
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::linux::style::palette;

impl ComposedElement for NativeRule {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let color = self
            .tint
            .unwrap_or_else(|| palette().system_color(self.color));
        div()
            .size_full()
            .bg(color)
            .rounded(px(self.corner_radius as f32))
            .into_any_element()
    }
}

composed_element!(NativeRule);
