//! Tabs are a segmented control on macOS, as in Finder's and Xcode's inspectors.

use gpui::{App, Style, Window};

use crate::controls::NativeTabs;
use crate::core::element::NativeElement;
use crate::platform::macos::host::{NativeHost, Slot, hosted_element};

impl NativeElement for NativeTabs {
    type Host = NativeHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        self.segmented().layout(window, cx)
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        self.as_segmented().paint(slot, window, cx);
    }
}

hosted_element!(NativeTabs);
