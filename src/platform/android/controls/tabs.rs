//! `native_tabs` as Material 3's primary tab row, and `native_link` as a text button in the link
//! colour that TalkBack reads as a link.

use crate::controls::{NativeLink, NativeTabs};
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::rules::control_size;
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::controls::{fields, write_label};
use crate::platform::android::host::Props;

pub(crate) fn tab_symbols(tabs: &NativeTabs) -> Vec<&str> {
    tabs.symbols
        .iter()
        .map(|name| material_name(name))
        .collect()
}

pub(crate) fn write_tabs(tabs: &NativeTabs, name: Option<&str>, props: &mut Props<'_>) {
    let selected = i32::try_from(tabs.selected).unwrap_or(-1);
    props
        .strs(Prop::Items, &tabs.tabs)
        .strs(Prop::Symbols, &tab_symbols(tabs))
        .i32(Prop::SelectedIndex, selected)
        .bools(Prop::SegmentsEnabled, &tabs.tabs_enabled)
        .bool(Prop::Enabled, tabs.enabled);
    write_label(props, name);
}

/// Titles and symbols, each list joined by U+001E, for `Metrics`.
pub(crate) fn tabs_measure_key(tabs: &NativeTabs) -> Vec<u8> {
    fields(&[&tabs.tabs.join("\u{1e}"), &tab_symbols(tabs).join("\u{1e}")])
}

pub(crate) fn write_link(link: &NativeLink, name: Option<&str>, props: &mut Props<'_>) {
    props
        .str(Prop::Title, &link.title)
        .i32(Prop::ControlSize, control_size(link.control_size))
        .bool(Prop::Enabled, link.enabled);
    write_label(props, name);
}

pub(crate) fn link_measure_key(link: &NativeLink) -> Vec<u8> {
    fields(&[&link.title, &control_size(link.control_size).to_string()])
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window};

    use super::*;
    use crate::core::a11y::{accessible_name, titled_name};
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    impl NativeElement for NativeTabs {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            measured(window, Kind::Tabs, &tabs_measure_key(self), (270., 48.))
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Tabs);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write_tabs(self, name.as_deref(), props));
            slot.on_change(ValueKind::Int, self.on_change.take());
        }
    }

    hosted_element!(NativeTabs);

    impl NativeElement for NativeLink {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            measured(window, Kind::Link, &link_measure_key(self), (120., 48.))
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Link);
            let name = titled_name(self.accessible_label.as_ref(), &self.title);
            slot.host
                .props(node, |props| write_link(self, name.as_deref(), props));
            slot.on_change(ValueKind::None, self.activation());
        }
    }

    hosted_element!(NativeLink);
}
