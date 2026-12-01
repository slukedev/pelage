use gpui::{AnyElement, App, IntoElement, Styled, Window, div};

use crate::controls::scroller::NativeScrollBars;
use crate::core::element::{ComposedElement, composed_element};

/// Android's scroll indicators belong to GPUI's own scrolling, which draws and fades them;
/// there is no platform overlay to lend it.
impl ComposedElement for NativeScrollBars {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        div().size_full().into_any_element()
    }
}

composed_element!(NativeScrollBars);
