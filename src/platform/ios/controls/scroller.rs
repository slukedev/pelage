use gpui::{App, Style, Window};

use crate::controls::scroller::*;
use crate::core::element::NativeElement;
use crate::platform::ios::host::{NativeHost, Slot, hosted_element};

/// Places nothing: a touch screen has no scroll bar to drag, and iOS shows only a transient
/// indicator while content moves, which belongs to the scrolling view, not to a control.
impl NativeElement for NativeScrollBars {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        Style::default()
    }

    fn paint(&mut self, _: Slot, _: &mut Window, _: &mut App) {}
}

hosted_element!(NativeScrollBars);
