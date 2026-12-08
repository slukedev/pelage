use std::rc::Rc;

use gpui::{App, ElementId, SharedString, Window};

use crate::controls::menu::SelectHandler;
use crate::core::menu::MenuEntry;
use crate::core::value::{ControlSize, NativeHandler};

/// A button for the action used most, joined to an arrow that opens a menu of the others, such
/// as Export beside Export As. Clicking the face runs the action; the arrow only opens the menu.
///
/// - Linux: an `AdwSplitButton`: the face and a 16 px arrow linked into one raised button, the
///   menu a `GtkPopoverMenu` under it. Each half is its own Tab stop; Up or Down on the arrow
///   opens the menu.
/// - Windows: WinUI's `SplitButton` with a `MenuFlyout`. Fluent has no accent split button, so
///   `suggested` is ignored there.
/// - Android: Material 3 Expressive's split button (`SplitButtonLayout`), the trailing half
///   turning its chevron as it opens a dropdown menu; filled when suggested, tonal otherwise.
/// - macOS and iOS: a native button beside a pull-down menu button, until those platforms
///   realize it (`NSComboButton` on macOS).
pub fn native_split_button(
    id: impl Into<ElementId>,
    title: impl Into<String>,
) -> NativeSplitButton {
    NativeSplitButton {
        id: id.into(),
        accessible_label: None,
        title: title.into(),
        symbol: None,
        entries: Vec::new(),
        suggested: false,
        control_size: ControlSize::default(),
        enabled: true,
        on_click: None,
        on_select: None,
    }
}

pub struct NativeSplitButton {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) title: String,
    pub(crate) symbol: Option<String>,
    pub(crate) entries: Vec<MenuEntry>,
    pub(crate) suggested: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) enabled: bool,
    pub(crate) on_click: Option<NativeHandler>,
    pub(crate) on_select: Option<SelectHandler>,
}

impl NativeSplitButton {
    /// The name assistive technology reads for the face, in place of its title.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// An SF Symbol on the face instead of the title, which stays its accessible name.
    pub fn symbol(mut self, name: impl Into<String>) -> Self {
        self.symbol = Some(name.into());
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.entries = items.into_iter().map(MenuEntry::item).collect();
        self
    }

    pub fn entries(mut self, entries: impl IntoIterator<Item = MenuEntry>) -> Self {
        self.entries = entries.into_iter().collect();
        self
    }

    /// In the accent style, for the window's main action. It is not the default button: Return
    /// does not press it.
    pub fn suggested(mut self, suggested: bool) -> Self {
        self.suggested = suggested;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(move |_, window, cx| handler(&(), window, cx)));
        self
    }

    /// The chosen row's depth-first index into the entries, separators and submenu rows counted,
    /// as [`NativeContextMenu::on_select`](crate::NativeContextMenu::on_select) reports it.
    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

/// What a hosted split button reports for its face, as opposed to a row's depth-first index.
#[cfg_attr(
    not(any(target_os = "windows", target_os = "android", test)),
    allow(dead_code)
)]
pub(crate) const FACE_CLICK: isize = -1;

#[cfg_attr(
    not(any(target_os = "windows", target_os = "android")),
    allow(dead_code)
)]
impl NativeSplitButton {
    /// One handler for a hosted split button's events: [`FACE_CLICK`] runs `on_click`, a row's
    /// index runs `on_select`, and anything else is dropped.
    pub(crate) fn route(&self) -> Option<crate::core::value::NativeDispatch> {
        let (on_click, on_select) = (self.on_click.clone(), self.on_select.clone());
        if on_click.is_none() && on_select.is_none() {
            return None;
        }
        Some(Rc::new(move |value, window, cx| {
            let Ok(index) = value.downcast::<isize>() else {
                return;
            };
            if *index == FACE_CLICK {
                if let Some(handler) = &on_click {
                    handler(crate::core::value::NativeValue::None, window, cx);
                }
            } else if let (Ok(row), Some(handler)) = (usize::try_from(*index), &on_select) {
                handler(&row, window, cx);
            }
        }))
    }
}

/// Where each top-level entry starts in the depth-first count `on_select` reports.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", test)),
    allow(dead_code)
)]
pub(crate) fn depth_first_starts(entries: &[MenuEntry]) -> Vec<usize> {
    fn count(entry: &MenuEntry) -> usize {
        match entry {
            MenuEntry::Item { submenu, .. } => 1 + submenu.iter().map(count).sum::<usize>(),
            _ => 1,
        }
    }
    entries
        .iter()
        .scan(0, |next, entry| {
            let start = *next;
            *next += count(entry);
            Some(start)
        })
        .collect()
}

/// A native button and a pull-down beside it, for platforms without a split button.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios")),
    allow(dead_code, unused_imports)
)]
mod composed {
    use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window, div, px};

    use super::*;
    use crate::controls::button::native_button;
    use crate::controls::menu::native_popup;
    use crate::core::value::NativeValue;

    pub(super) fn render(split: &mut NativeSplitButton) -> AnyElement {
        let id = split.id.clone();
        let mut face = native_button((id.clone(), "face"), split.title.clone())
            .control_size(split.control_size)
            .enabled(split.enabled);
        if let Some(symbol) = &split.symbol {
            face = face.symbol(symbol.clone());
        }
        if let Some(label) = &split.accessible_label {
            face = face.accessible_label(label.clone());
        }
        if let Some(handler) = split.on_click.clone() {
            face = face.on_click(move |_, window, cx| handler(NativeValue::None, window, cx));
        }
        let starts = depth_first_starts(&split.entries);
        let on_select = split.on_select.clone();
        let arrow = native_popup((id, "menu"), 0)
            .pull_down(true)
            .entries(
                std::iter::once(MenuEntry::item("").symbol("chevron.down"))
                    .chain(split.entries.iter().cloned()),
            )
            .control_size(split.control_size)
            .enabled(split.enabled)
            .accessible_label(SharedString::from(format!("More {}", split.title)))
            .on_change(move |index, window, cx| {
                let Some(start) = index.checked_sub(1).and_then(|i| starts.get(i)) else {
                    return;
                };
                if let Some(handler) = &on_select {
                    handler(start, window, cx);
                }
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(1.))
            .child(face)
            .child(arrow)
            .into_any_element()
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    impl crate::core::element::ComposedElement for NativeSplitButton {
        fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
            render(self)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    crate::core::element::composed_element!(NativeSplitButton);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_entries_start_where_the_depth_first_count_puts_them() {
        let entries = [
            MenuEntry::item("PDF"),
            MenuEntry::separator(),
            MenuEntry::item("Image").submenu([MenuEntry::item("PNG"), MenuEntry::item("JPEG")]),
            MenuEntry::item("Text"),
        ];
        assert_eq!(depth_first_starts(&entries), vec![0, 1, 2, 5]);
        assert!(depth_first_starts(&[]).is_empty());
    }
}
