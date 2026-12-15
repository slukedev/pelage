use std::rc::Rc;

use gpui::{AnyElement, App, ElementId, IntoElement, Length, Pixels, Point, SharedString, Window};

use crate::controls::button::ButtonBezel;
pub use crate::core::menu::{MenuEntry, MenuOrigin, MenuView};
use crate::core::value::{ControlSize, NativeDispatch};

/// `selected` is the index you own; wire `on_change` to keep it.
pub fn native_popup(id: impl Into<ElementId>, selected: usize) -> NativePopup {
    NativePopup {
        id: id.into(),
        accessible_label: None,
        selected,
        entries: Vec::new(),
        pull_down: false,
        bezel: ButtonBezel::Automatic,
        bordered: true,
        control_size: ControlSize::default(),
        font_size: None,
        width: None,
        enabled: true,
        tinted: false,
        on_change: None,
    }
}

pub struct NativePopup {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) selected: usize,
    pub(crate) entries: Vec<MenuEntry>,
    pub(crate) pull_down: bool,
    pub(crate) bezel: ButtonBezel,
    pub(crate) bordered: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) font_size: Option<Pixels>,
    pub(crate) width: Option<Length>,
    pub(crate) enabled: bool,
    pub(crate) tinted: bool,
    pub(crate) on_change: Option<NativeDispatch>,
}

impl NativePopup {
    /// A pull-down whose entry 0 has a symbol and no title shows only that symbol.
    pub(crate) fn symbol_face(&self) -> Option<&str> {
        match self.entries.first() {
            Some(MenuEntry::Item { title, symbol, .. }) if self.pull_down && title.is_empty() => {
                symbol.as_deref()
            }
            _ => None,
        }
    }

    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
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

    /// AppKit lifts entry 0 onto a pull-down's face, so its pickable rows start at 1.
    pub fn pull_down(mut self, pull_down: bool) -> Self {
        self.pull_down = pull_down;
        self
    }

    /// macOS only; ignored elsewhere.
    pub fn bezel_style(mut self, bezel: ButtonBezel) -> Self {
        self.bezel = bezel;
        self
    }

    /// macOS only; ignored elsewhere.
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    /// The system font at this size; AppKit keeps a pop-up's font whatever its control size.
    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.font_size = Some(font_size);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = Some(width.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// A secondary-prominence button's face: the accent title on an accent tint.
    pub fn tinted(mut self, tinted: bool) -> Self {
        self.tinted = tinted;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(move |value, window, cx| {
            let Ok(index) = value.downcast::<isize>() else {
                return;
            };
            if *index >= 0 {
                handler(&(*index as usize), window, cx);
            }
        }));
        self
    }
}

/// A button showing only `symbol` whose click opens a menu of its entries: a pull-down
/// `NSPopUpButton` with an image face on macOS, a `UIButton` showing its menu on iOS,
/// `GtkMenuButton` with an icon on Linux (flat in a header bar, raised in content, as Adwaita
/// draws them), a `DropDownButton` with a `FontIcon` on Windows and
/// an `IconButton` opening a `DropdownMenu` on Android.
pub fn native_menu_button(id: impl Into<ElementId>, symbol: impl Into<String>) -> NativeMenuButton {
    NativeMenuButton {
        id: id.into(),
        face: MenuEntry::item("").symbol(symbol),
        accessible_label: None,
        entries: Vec::new(),
        control_size: ControlSize::default(),
        enabled: true,
        on_select: None,
    }
}

/// A button showing `title` and a disclosure whose click opens a menu of its entries, for a
/// value picked from a menu, such as a due date's "Tomorrow": a pull-down `NSPopUpButton` with
/// its title and arrow on macOS, a `UIButton` with its title and pop-up indicator showing its
/// menu on iOS, a `DropDownButton` on Windows, `GtkMenuButton` with a label and its arrow on
/// Linux, and an `OutlinedButton` with a dropdown arrow opening a `DropdownMenu` on Android.
/// The title is the app's: update it when a pick changes what it names.
pub fn native_titled_menu_button(
    id: impl Into<ElementId>,
    title: impl Into<String>,
) -> NativeMenuButton {
    NativeMenuButton {
        id: id.into(),
        face: MenuEntry::item(title),
        accessible_label: None,
        entries: Vec::new(),
        control_size: ControlSize::default(),
        enabled: true,
        on_select: None,
    }
}

pub struct NativeMenuButton {
    id: ElementId,
    /// Entry 0 of the pull-down it becomes: a symbol alone, or a title.
    face: MenuEntry,
    accessible_label: Option<SharedString>,
    entries: Vec<MenuEntry>,
    control_size: ControlSize,
    enabled: bool,
    on_select: Option<SelectHandler>,
}

impl NativeMenuButton {
    /// The button's name for assistive technology; a symbol alone names nothing.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.entries = items.into_iter().map(MenuEntry::item).collect();
        self
    }

    /// Items, separators and submenus (`MenuEntry::submenu`): an `NSMenu` submenu on macOS, a
    /// `UIMenu` child on iOS, a sliding `GtkPopoverMenu` page on Linux, a `MenuFlyoutSubItem` on
    /// Windows and a submenu opened in place on Android.
    pub fn entries(mut self, entries: impl IntoIterator<Item = MenuEntry>) -> Self {
        self.entries = entries.into_iter().collect();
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

    /// The chosen row's depth-first index into the entries, separators and submenu rows
    /// counted, as `NativeContextMenu::on_select` reports it; without submenus, the entry's index.
    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl IntoElement for NativeMenuButton {
    type Element = NativePopup;

    fn into_element(self) -> NativePopup {
        let on_select = self.on_select;
        let mut popup = native_popup(self.id, 0)
            .pull_down(true)
            .entries(std::iter::once(self.face).chain(self.entries))
            .control_size(self.control_size)
            .enabled(self.enabled)
            .on_change(move |index, window, cx| {
                if let (Some(handler), Some(index)) = (&on_select, index.checked_sub(1)) {
                    handler(&index, window, cx);
                }
            });
        popup.accessible_label = self.accessible_label;
        popup
    }
}

/// A real `NSMenu` on a GPUI-drawn region, shown on right-click or control-click.
pub fn native_context_menu(id: impl Into<ElementId>, child: impl IntoElement) -> NativeContextMenu {
    NativeContextMenu {
        id: id.into(),
        child: child.into_any_element(),
        entries: Vec::new(),
        build: None,
        origin: MenuOrigin::default(),
        on_select: None,
        on_close: None,
        on_click: false,
    }
}

pub(crate) type SelectHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

pub(crate) type EntryBuilder = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App) -> Vec<MenuEntry>>;

pub(crate) type CloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct NativeContextMenu {
    pub(crate) id: ElementId,
    pub(crate) child: AnyElement,
    pub(crate) entries: Vec<MenuEntry>,
    pub(crate) build: Option<EntryBuilder>,
    pub(crate) origin: MenuOrigin,
    pub(crate) on_select: Option<SelectHandler>,
    pub(crate) on_close: Option<CloseHandler>,
    pub(crate) on_click: bool,
}

impl NativeContextMenu {
    pub fn opens_on_click(mut self) -> Self {
        self.on_click = true;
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

    pub fn entries_at(
        mut self,
        build: impl Fn(Point<Pixels>, &mut Window, &mut App) -> Vec<MenuEntry> + 'static,
    ) -> Self {
        self.build = Some(Rc::new(build));
        self
    }

    pub fn origin(mut self, origin: MenuOrigin) -> Self {
        self.origin = origin;
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// The chosen row's depth-first index into the entries, separators and submenu rows counted.
    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_button_is_a_pull_down_with_a_symbol_face() {
        let popup = native_menu_button("more", "ellipsis.circle")
            .items(["Rename", "Delete"])
            .into_element();
        assert!(popup.pull_down);
        assert_eq!(popup.symbol_face(), Some("ellipsis.circle"));
        assert_eq!(popup.entries.len(), 3);
    }

    #[test]
    fn a_titled_menu_button_is_a_pull_down_with_its_title_on_the_face() {
        let popup = native_titled_menu_button("due", "Tomorrow")
            .items(["Today", "Tomorrow", "Next Week"])
            .on_select(|_, _, _| {})
            .into_element();
        assert!(popup.pull_down);
        assert_eq!(popup.symbol_face(), None);
        assert!(matches!(
            popup.entries.first(),
            Some(MenuEntry::Item { title, symbol: None, .. }) if title == "Tomorrow"
        ));
        assert_eq!(popup.entries.len(), 4);
        assert!(popup.on_change.is_some());
    }

    #[test]
    fn a_titled_pull_down_keeps_its_title() {
        let popup = native_popup("p", 0).pull_down(true).entries([
            MenuEntry::item("Add").symbol("plus"),
            MenuEntry::item("One"),
        ]);
        assert_eq!(popup.symbol_face(), None);
    }
}
