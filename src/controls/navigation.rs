//! An app's top level navigation: tabs, each with its own stack of pages, and each page's bar.
//! iOS realizes it as a `UITabBarController` whose tabs each hold a `UINavigationController`,
//! with GPUI drawing every page under its bar. Elsewhere the tabs become the window's sidebar and
//! the selected tab's top page is drawn alone (see [`NativeNavigation`](crate::NativeNavigation)).
//! Android realizes it with Material 3 Expressive: a navigation bar or rail for the tabs, and
//! each page's bar as its top app bar, floating action button and floating toolbar.

// Bars and the accessory are read only by the iOS and Android realizers.
#![cfg_attr(not(any(target_os = "ios", target_os = "android")), allow(dead_code))]

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, SharedString, Window};

use crate::controls::page_search::PageSearch;
use crate::core::menu::MenuEntry;

pub(crate) type Action = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub(crate) type PageContent = Rc<dyn Fn(&PageRef, &mut Window, &mut App) -> AnyElement>;

/// One tab: a noun in title case and its SF Symbol, which other platforms map to their icons.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tab {
    pub(crate) id: SharedString,
    pub(crate) title: SharedString,
    pub(crate) symbol: SharedString,
    pub(crate) badge: Option<SharedString>,
    pub(crate) search: bool,
}

pub fn tab(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    symbol: impl Into<SharedString>,
) -> Tab {
    Tab {
        id: id.into(),
        title: title.into(),
        symbol: symbol.into(),
        badge: None,
        search: false,
    }
}

impl Tab {
    /// A count or short word on the tab; empty clears it.
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        let badge = badge.into();
        self.badge = (!badge.is_empty()).then_some(badge);
        self
    }

    /// The search tab: on iOS it sits apart at the bar's trailing end and opens with its field
    /// active, the text reaching [`NativeNavigation::on_search`](crate::NativeNavigation::on_search).
    /// Elsewhere it is an ordinary tab.
    pub fn search(mut self) -> Self {
        self.search = true;
        self
    }

    pub fn id(&self) -> &SharedString {
        &self.id
    }
}

/// What runs now, shown above the iOS tab bar and folded into it when the bar minimizes: a
/// timer, a cook or a focus session. Ignored elsewhere, where the app shows it in its own place.
#[derive(Clone)]
pub struct TabAccessory {
    pub(crate) symbol: SharedString,
    pub(crate) title: SharedString,
    pub(crate) subtitle: Option<SharedString>,
    pub(crate) on_tap: Option<Action>,
}

pub fn tab_accessory(
    symbol: impl Into<SharedString>,
    title: impl Into<SharedString>,
) -> TabAccessory {
    TabAccessory {
        symbol: symbol.into(),
        title: title.into(),
        subtitle: None,
        on_tap: None,
    }
}

impl TabAccessory {
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn on_tap(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_tap = Some(Rc::new(handler));
        self
    }

    /// What the accessory shows, without its handler: equal looks need no new views.
    pub(crate) fn looks(&self) -> (SharedString, SharedString, Option<SharedString>) {
        (
            self.symbol.clone(),
            self.title.clone(),
            self.subtitle.clone(),
        )
    }
}

/// A button or menu in a page's navigation bar: an SF Symbol, with a label for VoiceOver and
/// the long press that shows it.
#[derive(Clone)]
pub enum BarItem {
    Button {
        id: SharedString,
        symbol: SharedString,
        label: SharedString,
        enabled: bool,
        on_click: Action,
    },
    Menu {
        id: SharedString,
        symbol: SharedString,
        label: SharedString,
        entries: Vec<MenuEntry>,
        on_pick: Pick,
    },
    /// Items sharing one glass capsule, as + and More share theirs.
    Group(Vec<BarItem>),
}

pub fn bar_button(
    id: impl Into<SharedString>,
    symbol: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> BarItem {
    BarItem::Button {
        id: id.into(),
        symbol: symbol.into(),
        label: label.into(),
        enabled: true,
        on_click: Rc::new(on_click),
    }
}

/// A button that opens `entries` at a tap; the picked row's depth-first index reaches `on_pick`.
pub fn bar_menu(
    id: impl Into<SharedString>,
    symbol: impl Into<SharedString>,
    label: impl Into<SharedString>,
    entries: impl IntoIterator<Item = MenuEntry>,
    on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> BarItem {
    BarItem::Menu {
        id: id.into(),
        symbol: symbol.into(),
        label: label.into(),
        entries: entries.into_iter().collect(),
        on_pick: Rc::new(on_pick),
    }
}

pub fn bar_group(items: impl IntoIterator<Item = BarItem>) -> BarItem {
    BarItem::Group(items.into_iter().collect())
}

impl BarItem {
    /// Dims a button and stops its taps; menus and groups ignore it.
    pub fn enabled(mut self, enabled: bool) -> Self {
        if let BarItem::Button { enabled: held, .. } = &mut self {
            *held = enabled;
        }
        self
    }

    pub(crate) fn hash_looks(&self, state: &mut impl Hasher) {
        match self {
            BarItem::Button {
                id,
                symbol,
                label,
                enabled,
                ..
            } => (0u8, id, symbol, label, enabled).hash(state),
            BarItem::Menu {
                id,
                symbol,
                label,
                entries,
                ..
            } => (1u8, id, symbol, label, entries).hash(state),
            BarItem::Group(items) => {
                (2u8, items.len()).hash(state);
                for item in items {
                    item.hash_looks(state);
                }
            }
        }
    }
}

/// Which page is drawn: the tab it belongs to, its key in that tab's stack (the tab's id for the
/// tab's root page) and how deep it sits (0 for the root).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageRef {
    pub tab: SharedString,
    pub key: SharedString,
    pub depth: usize,
}

/// A page and its navigation bar. On iOS the bar is the page's `UINavigationItem`: the title,
/// large or inline, buttons at either end and the primary action, prominent at the trailing end.
/// On Android it is the page's top app bar, floating action button and floating toolbar.
/// Elsewhere only `child` is drawn: put the actions in the platform's own place (macOS's toolbar).
pub fn native_page(child: impl IntoElement) -> NativePage {
    NativePage {
        child: child.into_any_element(),
        bar: PageBar::default(),
    }
}

pub struct NativePage {
    pub(crate) child: AnyElement,
    pub(crate) bar: PageBar,
}

#[derive(Clone, Default)]
pub(crate) struct PageBar {
    pub(crate) title: Option<SharedString>,
    pub(crate) large_title: bool,
    pub(crate) leading: Vec<BarItem>,
    pub(crate) trailing: Vec<BarItem>,
    pub(crate) primary: Option<BarItem>,
    pub(crate) toolbar: Vec<BarItem>,
    pub(crate) search: Option<PageSearch>,
}

impl PageBar {
    pub(crate) fn looks(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&self.title, self.large_title).hash(&mut hasher);
        for (side, items) in [(0u8, &self.leading), (1, &self.trailing)] {
            (side, items.len()).hash(&mut hasher);
            for item in items {
                item.hash_looks(&mut hasher);
            }
        }
        if let Some(primary) = &self.primary {
            primary.hash_looks(&mut hasher);
        }
        hasher.finish()
    }
}

impl NativePage {
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.bar.title = Some(title.into());
        self
    }

    /// iOS only: the title large under the bar, collapsing into it as the page scrolls. Root
    /// pages of a tab use it; pushed pages keep the inline title.
    pub fn large_title(mut self, large: bool) -> Self {
        self.bar.large_title = large;
        self
    }

    /// iOS only: items at the bar's leading end, after the back button.
    pub fn leading(mut self, item: BarItem) -> Self {
        self.bar.leading.push(item);
        self
    }

    /// Items at the bar's trailing end, in reading order. On Android each button is a top app
    /// bar action, those that don't fit and every menu's rows going under More options. Ignored
    /// on other platforms.
    pub fn trailing(mut self, item: BarItem) -> Self {
        self.bar.trailing.push(item);
        self
    }

    /// The page's one main action: on iOS outermost at the trailing end in the tinted prominent
    /// glass style, a group's items all taking that style; on Android the floating action
    /// button, a menu opening as the FAB menu and a group showing its first item. Ignored on
    /// other platforms.
    pub fn primary(mut self, item: BarItem) -> Self {
        self.bar.primary = Some(item);
        self
    }

    /// Android only: an item in the page's floating toolbar, which holds the primary action
    /// as its floating action button when both are given.
    pub fn toolbar(mut self, item: BarItem) -> Self {
        self.bar.toolbar.push(item);
        self
    }

    /// Android only: the page's search, a search bar in the top app bar that expands into a
    /// search view. iOS searches in the search tab.
    pub fn search(mut self, search: PageSearch) -> Self {
        self.bar.search = Some(search);
        self
    }
}

/// The selected tab's pages. Pelage calls `content` for each page it draws: the top page, and
/// during a push, pop or back swipe the page under it too, so both move with the bar.
pub fn native_pages(
    content: impl Fn(&PageRef, &mut Window, &mut App) -> AnyElement + 'static,
) -> NativePages {
    NativePages {
        content: Rc::new(content),
    }
}

pub struct NativePages {
    pub(crate) content: PageContent,
}
