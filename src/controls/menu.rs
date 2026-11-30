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
