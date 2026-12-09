//! Tabs that switch a pane are a segmented control on iOS; a tab bar is the app's navigation.

use gpui::{App, Style, Window};

use crate::controls::NativeTabs;
use crate::core::element::NativeElement;
use crate::platform::ios::host::{NativeHost, Slot, hosted_element};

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
