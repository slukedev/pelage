use gpui::{AnyElement, App, IntoElement, Styled, Window, canvas};

use crate::controls::scroller::NativeScrollBars;
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::android::batch::ScrollRegion;
use crate::platform::android::host::NativeHost;

/// Android's scroll indicators belong to GPUI's own scrolling, which draws and fades them. What
/// the bars add is the scroll area itself, so a drag that starts on a hosted control inside it
/// still scrolls once it passes the touch slop.
impl ComposedElement for NativeScrollBars {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let vertical = self.vertical.is_some();
        let vertical_handle = self.vertical.clone();
        let horizontal = self.horizontal.is_some();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                if let Some(handle) = &vertical_handle {
                    crate::platform::android::root::scrolled(f32::from(-handle.offset().y));
                }
                NativeHost::get(window, cx).scroll_region(ScrollRegion {
                    bounds: visible,
                    horizontal,
                    vertical,
                });
            },
        )
        .size_full()
        .into_any_element()
    }
}

composed_element!(NativeScrollBars);
