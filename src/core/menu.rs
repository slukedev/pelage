use std::ffi::{CStr, CString};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{Action, Modifiers, Pixels, Size};

use super::value::{CheckState, FileType};

/// A native menu row; a separator takes an index as in `NSMenu`, and view rows never report.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum MenuEntry {
    Item {
        title: String,
        symbol: Option<String>,
        /// A filled disc in this sRGB colour, drawn where the symbol would go.
        dot: Option<(u8, u8, u8)>,
        file_icon: Option<String>,
        enabled: bool,
        checked: CheckState,
        /// Drawn at the trailing edge only; a transient menu is not listening.
        key: Option<(String, Modifiers)>,
        alternate: bool,
        submenu: Vec<MenuEntry>,
    },
    Separator,
    View(MenuView),
}

impl MenuEntry {
    pub fn item(title: impl Into<String>) -> Self {
        Self::Item {
            title: title.into(),
            symbol: None,
            dot: None,
            file_icon: None,
            enabled: true,
            checked: CheckState::Off,
            key: None,
            alternate: false,
            submenu: Vec::new(),
        }
    }

    pub fn separator() -> Self {
        Self::Separator
    }

    pub fn view(view: MenuView) -> Self {
        Self::View(view)
    }

    pub fn symbol(mut self, name: impl Into<String>) -> Self {
        if let Self::Item { symbol, .. } = &mut self {
            *symbol = Some(name.into());
        }
        self
    }

    pub fn dot(mut self, color: (u8, u8, u8)) -> Self {
        if let Self::Item { dot, .. } = &mut self {
            *dot = Some(color);
        }
        self
    }

    pub fn file_icon(mut self, kind: FileType<'_>) -> Self {
        if let Self::Item { file_icon, .. } = &mut self {
            *file_icon = Some(kind.tag());
        }
        self
    }

    pub fn disabled(mut self) -> Self {
        if let Self::Item { enabled, .. } = &mut self {
            *enabled = false;
        }
        self
    }

    pub fn checked<S: Into<CheckState>>(mut self, state: S) -> Self {
        if let Self::Item { checked, .. } = &mut self {
            *checked = state.into();
        }
        self
    }

    /// `equivalent` is the unmodified lowercase character.
    pub fn key(mut self, equivalent: impl Into<String>, modifiers: Modifiers) -> Self {
        if let Self::Item { key, .. } = &mut self {
            *key = Some((equivalent.into(), modifiers));
        }
        self
    }

    /// Stands in for the row above while ⌥ is held; only a row without a key equivalent can.
    pub fn option_alternate(mut self) -> Self {
        if let Self::Item { alternate, .. } = &mut self {
            *alternate = true;
        }
        self
    }

    /// A real submenu under this row; its rows report by depth-first position in the whole tree.
    pub fn submenu(mut self, entries: impl IntoIterator<Item = MenuEntry>) -> Self {
        if let Self::Item { submenu, .. } = &mut self {
            *submenu = entries.into_iter().collect();
        }
        self
    }
}

/// A caller-built platform view as a menu row, outside GPUI layout; `build` runs only for a new
/// `key`.
#[derive(Clone)]
pub struct MenuView {
    pub(crate) key: u64,
    pub(crate) size: Size<Pixels>,
    #[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
    pub(crate) build: crate::platform::MenuViewBuild,
}

impl PartialEq for MenuView {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for MenuView {}

impl Hash for MenuView {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

impl fmt::Debug for MenuView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MenuView")
            .field("key", &self.key)
            .field(
                "size",
                &(self.size.width.to_f64(), self.size.height.to_f64()),
            )
            .finish_non_exhaustive()
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum MenuOrigin {
    #[default]
    Pointer,
    ElementTopLeft,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum MenuSection {
    App,
    File,
    Edit,
    View,
    Window,
    Help,
}

/// A stock Edit command of the text being typed in, or of an image view editing its image.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum TextCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl TextCommand {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::SelectAll => "Select All",
        }
    }
}

/// The chord is the item's key equivalent, not a GPUI keymap binding.
pub struct MenuCommand {
    pub(crate) title: String,
    pub(crate) chord: Option<String>,
    pub(crate) action: Option<Box<dyn Action>>,
    pub(crate) rows: Vec<MenuCommand>,
    pub(crate) alternate: bool,
    pub(crate) option_only: bool,
    pub(crate) checked: CheckState,
    pub(crate) text: Option<TextCommand>,
    pub(crate) selector: Option<CString>,
    pub(crate) main_window: bool,
    pub(crate) fill: Option<Rc<Fill>>,
    pub(crate) view: Option<Rc<ViewFill>>,
}

pub(crate) type Fill = dyn Fn() -> Vec<MenuCommand>;

pub(crate) type ViewFill = dyn Fn() -> MenuView;

impl MenuCommand {
    pub fn new(title: impl Into<String>, action: impl Action) -> Self {
        Self {
            title: title.into(),
            action: Some(Box::new(action)),
            ..Self::separator()
        }
    }

    /// A row that sends `selector` up the responder chain, as AppKit's own rows do.
    /// macOS only; elsewhere the row is left out.
    pub fn appkit(title: impl Into<String>, selector: &CStr) -> Self {
        Self {
            title: title.into(),
            selector: Some(selector.to_owned()),
            ..Self::separator()
        }
    }

    /// Sends the row's selector to the main window, which answers for it even while a panel is key.
    /// macOS only; ignored elsewhere.
    pub fn to_main_window(mut self) -> Self {
        self.main_window = true;
        self
    }

    /// A row showing the view `view` builds each time its menu opens; a pick sends `action`.
    pub fn view(view: impl Fn() -> MenuView + 'static, action: impl Action) -> Self {
        Self {
            view: Some(Rc::new(view)),
            ..Self::new(String::new(), action)
        }
    }

    /// Nests `rows` under this row, which its action then only enables.
    pub fn rows(mut self, rows: impl IntoIterator<Item = MenuCommand>) -> Self {
        self.rows = rows.into_iter().collect();
        self
    }

    /// Nests the rows `fill` builds each time the submenu is about to show.
    pub fn filled(mut self, fill: impl Fn() -> Vec<MenuCommand> + 'static) -> Self {
        self.fill = Some(Rc::new(fill));
        self
    }

    pub fn checked<S: Into<CheckState>>(mut self, state: S) -> Self {
        self.checked = state.into();
        self
    }

    /// Stands in for the row above it while Option is held.
    pub fn option_alternate(mut self) -> Self {
        self.alternate = true;
        self
    }

    pub fn option_only(mut self) -> Self {
        self.option_only = true;
        self
    }

    pub fn submenu(title: impl Into<String>, rows: impl IntoIterator<Item = MenuCommand>) -> Self {
        Self {
            title: title.into(),
            rows: rows.into_iter().collect(),
            ..Self::separator()
        }
    }

    pub fn separator() -> Self {
        Self {
            title: String::new(),
            chord: None,
            action: None,
            rows: Vec::new(),
            alternate: false,
            option_only: false,
            checked: CheckState::Off,
            text: None,
            selector: None,
            main_window: false,
            fill: None,
            view: None,
        }
    }

    pub fn key(mut self, chord: impl Into<String>) -> Self {
        self.chord = Some(chord.into());
        self
    }

    /// While text or an editable image view is being edited, the row acts as `text`'s stock row.
    pub fn edits_text(mut self, text: TextCommand) -> Self {
        self.text = Some(text);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::value::hash_of;

    #[test]
    fn equal_rows_hash_alike_so_a_rebuilt_menu_is_recognised() {
        let row = || {
            MenuEntry::item("Open")
                .symbol("folder")
                .checked(true)
                .submenu([MenuEntry::item("Recent"), MenuEntry::separator()])
        };
        assert_eq!(row(), row());
        assert_eq!(hash_of(row()), hash_of(row()));
        assert_ne!(hash_of(row()), hash_of(row().disabled()));
    }

    #[test]
    fn item_setters_leave_a_separator_alone() {
        let separator = MenuEntry::separator().symbol("x").disabled().checked(true);
        assert_eq!(separator, MenuEntry::Separator);
    }

    #[test]
    fn an_appkit_row_keeps_its_selector_for_the_platform() {
        let row = MenuCommand::appkit("Minimize", c"performMiniaturize:");
        assert_eq!(row.selector.as_deref(), Some(c"performMiniaturize:"));
        assert!(row.action.is_none());
    }
}
