//! `native_popup` as Material's exposed dropdown menu: a read-only field showing the selected
//! row, its menu the entries (submenus open in place with a back row, Android's `PopupMenu`
//! way). `pull_down(true)` is a button opening the menu, entry 0 on its face. Rows are the
//! Expressive menu items: the selected one in the selected shape and colours.
//!
//! A titled pull-down is an outlined button; `bezel_style` picks another as for a button;
//! `bordered` is macOS only and ignored; `tinted` gives the pull-down the tonal button. `control_size`, `font_size` and
//! `width` size it as a text field.

use std::rc::Rc;

use crate::controls::button::ButtonBezel;
use crate::controls::menu::NativePopup;
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::rules::{ButtonKind, button_kind, control_size};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::controls::write_label;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeRead, Props};

pub(crate) fn write(popup: &NativePopup, name: Option<&str>, props: &mut Props<'_>) {
    let kind = face_kind(popup);
    props
        .menu(Prop::Menu, &popup.entries, &material_name)
        .i32(
            Prop::SelectedIndex,
            i32::try_from(popup.selected).unwrap_or(-1),
        )
        .bool(Prop::PullDown, popup.pull_down)
        .i32(Prop::ButtonKind, kind as i32)
        .bool(Prop::Emphasized, popup.tinted)
        .i32(Prop::ControlSize, control_size(popup.control_size))
        .opt(Prop::FontSize, popup.font_size.map(f32::from), Props::f32)
        .bool(Prop::Enabled, popup.enabled);
    write_label(props, name);
}

/// A titled pull-down at the automatic bezel is Material's menu button, an outlined button with
/// a dropdown arrow; any other takes its bezel's button.
fn face_kind(popup: &NativePopup) -> ButtonKind {
    if popup.pull_down
        && popup.symbol_face().is_none()
        && popup.bezel == ButtonBezel::Automatic
        && !popup.tinted
    {
        ButtonKind::Outlined
    } else {
        button_kind(popup.bezel, popup.tinted, true, false)
    }
}

/// A pick as the `isize` the handler takes: the row's depth-first index.
pub(crate) fn pick_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| match event.payload {
        EventPayload::MenuPick(index) => Box::new(index as isize),
        _ => Box::new(-1isize),
    })
}

/// The face a pop-up shows: the selected row's title, or entry 0 for a pull-down.
pub(crate) fn face(popup: &NativePopup) -> String {
    use crate::core::menu::MenuEntry;
    let mut index = 0;
    let wanted = if popup.pull_down { 0 } else { popup.selected };
    fn find(entries: &[MenuEntry], wanted: usize, index: &mut usize) -> Option<String> {
        for entry in entries {
            let here = *index;
            *index += 1;
            if let MenuEntry::Item { title, submenu, .. } = entry {
                if here == wanted {
                    return Some(title.clone());
                }
                if let Some(found) = find(submenu, wanted, index) {
                    return Some(found);
                }
            }
        }
        None
    }
    find(&popup.entries, wanted, &mut index).unwrap_or_default()
}

fn top_titles(popup: &NativePopup) -> Vec<String> {
    popup
        .entries
        .iter()
        .filter_map(|entry| match entry {
            crate::core::menu::MenuEntry::Item { title, .. } => Some(title.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window};

    use super::*;
    use crate::controls::with_width;
    use crate::core::a11y::accessible_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::fields;
    use crate::platform::android::host::{NativeHost, Slot, hosted_element, measured};

    impl NativeElement for NativePopup {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let pull_down = if self.pull_down { "1" } else { "0" };
            let icon = if self.symbol_face().is_some() {
                "1"
            } else {
                "0"
            };
            let size = control_size(self.control_size).to_string();
            let font = self
                .font_size
                .map(|size| f32::from(size).to_string())
                .unwrap_or_default();
            // A field is as wide as its widest row, so picking one never moves the layout; a
            // pull-down is as wide as its face.
            let titles = if self.pull_down {
                face(self)
            } else {
                top_titles(self).join("\u{1e}")
            };
            let style = measured(
                window,
                Kind::Popup,
                &fields(&[pull_down, &titles, &size, &font, icon]),
                (200., 56.),
            );
            with_width(style, self.width)
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Popup);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write(self, name.as_deref(), props));
            slot.on_event(pick_read(), self.on_change.take());
        }
    }

    hosted_element!(NativePopup);
}
