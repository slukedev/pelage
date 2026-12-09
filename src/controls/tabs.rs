use std::rc::Rc;

use gpui::{App, ElementId, SharedString, Window};

use crate::controls::button::{NativeSegmented, TrackingMode, native_segmented};
use crate::core::value::{ControlSize, NativeHandler, NativeValue};

/// The tabs that switch the pane below them, whose content the app draws: tabs styled as
/// `NSTabView` draws them on macOS, a `UISegmentedControl` on iOS (a tab bar is the app's
/// navigation there), a `SelectorBar` on Windows, `AdwInlineViewSwitcher` on Linux and Material's
/// primary tab row on Android. Reports the picked tab; selection follows the arrow keys.
pub fn native_tabs(id: impl Into<ElementId>, selected: usize) -> NativeTabs {
    NativeTabs {
        id: id.into(),
        accessible_label: None,
        selected,
        tabs: Vec::new(),
        symbols: Vec::new(),
        control_size: ControlSize::default(),
        enabled: true,
        tabs_enabled: Vec::new(),
        on_change: None,
    }
}

pub struct NativeTabs {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) selected: usize,
    pub(crate) tabs: Vec<String>,
    pub(crate) symbols: Vec<String>,
    pub(crate) control_size: ControlSize,
    pub(crate) enabled: bool,
    pub(crate) tabs_enabled: Vec<bool>,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeTabs {
    /// The name assistive technology reads for the whole tab list.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Tab titles: nouns in title case, at most six.
    pub fn tabs(mut self, tabs: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tabs = tabs.into_iter().map(Into::into).collect();
        self
    }

    /// SF Symbols beside the titles (above them on Android). Titles stay, and name each tab.
    pub fn symbols(mut self, symbols: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.symbols = symbols.into_iter().map(Into::into).collect();
        self
    }

    /// Ignored on Android, where tabs have one height.
    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn tab_enabled(mut self, tab: usize, enabled: bool) -> Self {
        if self.tabs_enabled.len() <= tab {
            self.tabs_enabled.resize(tab + 1, true);
        }
        self.tabs_enabled[tab] = enabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(move |value, window, cx| {
            if let NativeValue::Int(raw) = value {
                if let Ok(index) = usize::try_from(raw) {
                    handler(&index, window, cx);
                }
            }
        }));
        self
    }

    /// The segmented control that draws these tabs where a platform's tabs are one, without
    /// the handler: for measuring.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub(crate) fn segmented(&self) -> NativeSegmented {
        let mut segmented = native_segmented(self.id.clone(), self.selected)
            .segments(self.tabs.iter().cloned())
            .tracking_mode(TrackingMode::SelectOne)
            .control_size(self.control_size)
            .enabled(self.enabled);
        segmented.symbols = self.symbols.clone();
        segmented.segments_enabled = self.tabs_enabled.clone();
        segmented.accessible_label = self.accessible_label.clone();
        segmented
    }

    /// [`segmented`](Self::segmented) with the handler, which it takes: call it once, from
    /// `paint`.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub(crate) fn as_segmented(&mut self) -> NativeSegmented {
        let mut segmented = self.segmented();
        segmented.on_change = self.on_change.take();
        segmented
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_enabled_past_the_end_leaves_the_tabs_before_it_enabled() {
        let tabs = native_tabs("t", 0).tab_enabled(2, false);
        assert_eq!(tabs.tabs_enabled, vec![true, true, false]);
    }

    #[test]
    fn the_segmented_form_selects_one_and_carries_every_prop() {
        let mut tabs = native_tabs("t", 1)
            .tabs(["A", "B"])
            .symbols(["a", "b"])
            .tab_enabled(0, false)
            .enabled(false)
            .control_size(ControlSize::Small)
            .accessible_label("Views")
            .on_change(|_, _, _| {});
        let segmented = tabs.as_segmented();
        assert_eq!(segmented.selected, 1);
        assert_eq!(segmented.segments, ["A", "B"]);
        assert_eq!(segmented.symbols, ["a", "b"]);
        assert_eq!(segmented.segments_enabled, [false]);
        assert!(!segmented.enabled);
        assert_eq!(segmented.tracking, TrackingMode::SelectOne);
        assert_eq!(segmented.control_size, ControlSize::Small);
        assert_eq!(segmented.accessible_label.as_deref(), Some("Views"));
        assert!(segmented.on_change.is_some() && tabs.on_change.is_none());
    }
}
