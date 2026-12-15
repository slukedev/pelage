//! The source list, as iPhone shows one: a root list that pushes the selected item's page, as
//! Settings, Mail and Notes do. The app's selection is the source of truth: selecting pushes and
//! deselecting pops. Content starts below the bar and inside the safe area, which
//! [`native_root`](crate::native_root) publishes as [`SidebarMetrics`].

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyWindowHandle, App, Global, Pixels, SharedString, Window, px};

use crate::controls::MenuEntry;
pub use crate::core::sidebar::{
    PaneAlign, SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMetrics,
    SidebarMove, SidebarRowDrop, SidebarRowSize, sidebar_group, sidebar_item,
};
use crate::platform::ios::navigation::Navigation;

#[derive(Clone, Debug)]
pub struct SidebarOptions {
    pub thickness: Pixels,
    pub min_thickness: Pixels,
    /// Ignored unless above `min_thickness`.
    pub max_thickness: Pixels,
    /// macOS only; ignored elsewhere.
    pub toolbar: bool,
    pub collapsed: bool,
    pub expand_groups: bool,
    /// macOS only; ignored elsewhere.
    pub row_size: SidebarRowSize,
    /// macOS only; ignored elsewhere.
    pub align: PaneAlign,
    /// macOS only; ignored elsewhere.
    pub adopt_below_layer: bool,
    /// macOS only; ignored elsewhere. iPhone lists reorder in an Edit mode the app does not have.
    pub reorderable: bool,
    /// Rows set [`draggable`](SidebarItem::draggable) drag onto rows that accept drops,
    /// reported by `on_drop_row`. macOS sets up the drag when the sidebar is installed.
    pub draggable_rows: bool,
    /// macOS only; ignored elsewhere.
    pub content_min_thickness: Pixels,
    /// macOS only; ignored elsewhere.
    pub edge_rule: bool,
}

impl Default for SidebarOptions {
    fn default() -> Self {
        Self {
            thickness: px(240.),
            min_thickness: px(180.),
            max_thickness: px(360.),
            toolbar: true,
            collapsed: false,
            expand_groups: true,
            row_size: SidebarRowSize::default(),
            align: PaneAlign::WindowAligned,
            adopt_below_layer: true,
            reorderable: false,
            draggable_rows: false,
            content_min_thickness: px(0.),
            edge_rule: false,
        }
    }
}

struct State {
    navigation: Navigation,
    collapsed: Cell<bool>,
    row_size: Cell<SidebarRowSize>,
    thickness: Cell<Pixels>,
}

#[derive(Clone)]
pub struct NativeSidebar(Rc<State>);

#[derive(Default)]
struct Sidebars(HashMap<AnyWindowHandle, NativeSidebar>);

impl Global for Sidebars {}

impl NativeSidebar {
    pub fn install(window: &mut Window, cx: &mut App, options: SidebarOptions) -> Self {
        if let Some(existing) = Self::get(window, cx) {
            return existing;
        }
        let sidebar = Self(Rc::new(State {
            navigation: Navigation::new(window, cx, options.expand_groups),
            collapsed: Cell::new(options.collapsed),
            row_size: Cell::new(options.row_size),
            thickness: Cell::new(options.thickness),
        }));
        if cx.try_global::<Sidebars>().is_none() {
            cx.on_window_closed(|cx, closed| {
                cx.default_global::<Sidebars>()
                    .0
                    .retain(|handle, _| handle.window_id() != closed);
            })
            .detach();
        }
        cx.default_global::<Sidebars>()
            .0
            .insert(window.window_handle(), sidebar.clone());
        sidebar
    }

    pub fn get(window: &Window, cx: &App) -> Option<Self> {
        cx.try_global::<Sidebars>()?
            .0
            .get(&window.window_handle())
            .cloned()
    }

    pub(crate) fn navigation(&self) -> &Navigation {
        &self.0.navigation
    }

    pub fn update(&self, items: &[SidebarItem]) -> SidebarDiff {
        self.0.navigation.update(items)
    }

    /// Selecting pushes the item's page; `None` pops back to the list.
    pub fn set_selected(&self, id: Option<&str>) {
        self.0.navigation.set_selected(id);
    }

    pub fn selected(&self) -> Option<SharedString> {
        self.0.navigation.selected()
    }

    /// Called a turn after a row is tapped, with the row's id, and with `None` after a person goes
    /// back to the list.
    pub fn on_select(
        &self,
        handler: impl Fn(&Option<SharedString>, &mut Window, &mut App) + 'static,
    ) {
        self.0.navigation.on_select(Rc::new(handler));
    }

    /// A long press on a row lifts it and opens a `UIMenu` of `entries` for its id, as Mail and
    /// Files do; a group's header has none, and nor does a row whose entries are empty.
    /// `picked` runs a turn later with the row's id and the entry's index.
    pub fn on_menu(
        &self,
        entries: impl Fn(&SharedString) -> Vec<MenuEntry> + 'static,
        picked: impl Fn(&SharedString, usize, &mut Window, &mut App) + 'static,
    ) {
        self.0.navigation.on_menu(Rc::new(entries), Rc::new(picked));
    }

    /// A search field in the root list's navigation bar (`UISearchController`), as Settings and
    /// Mail's mailbox list have. `handler` gets the query a turn after each change, and an empty
    /// one when the search ends; filter the items and pass them to [`Self::update`]. The list
    /// itself shows the results. Ignored on the other platforms; on macOS put the field in the
    /// toolbar with `ToolbarItem::search`, as Mail and Notes do.
    pub fn on_search(&self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {
        self.0.navigation.on_search(Rc::new(handler));
    }

    /// Windows only; ignored elsewhere.
    pub fn on_settings(&self, _: impl Fn(&mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_reorder(&self, _: impl Fn(&SidebarMove, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_drop_paths(&self, _: impl Fn(&SidebarDrop, &mut Window, &mut App) + 'static) {}
    /// Not on iOS: rows do not drag, so this never fires.
    pub fn on_drop_row(&self, _: impl Fn(&SidebarRowDrop, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_eject(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    pub fn on_expand(&self, handler: impl Fn(&SidebarExpand, &mut Window, &mut App) + 'static) {
        self.0.navigation.on_expand(Rc::new(handler));
    }

    pub fn toggle(&self) {
        self.set_collapsed(!self.is_collapsed());
    }

    pub fn set_collapsed(&self, collapsed: bool) {
        self.0.collapsed.set(collapsed);
    }

    pub fn is_collapsed(&self) -> bool {
        self.0.collapsed.get()
    }

    /// macOS only; ignored elsewhere.
    pub fn set_row_size(&self, size: SidebarRowSize) {
        self.0.row_size.set(size);
    }

    pub fn row_size(&self) -> SidebarRowSize {
        self.0.row_size.get()
    }

    pub fn set_thickness(&self, thickness: Pixels) {
        self.0.thickness.set(thickness);
    }

    pub fn thickness(&self) -> Pixels {
        self.0.thickness.get()
    }

    /// Nothing is dragged on iOS, so there is never a resize to take.
    pub fn take_sidebar_resize(&self) -> Option<Pixels> {
        None
    }

    pub fn set_thickness_limits(&self, _: Pixels, _: Pixels) {}

    /// iPhone has no room for an inspector beside the content; ignored.
    pub fn set_inspector(&self, _: Option<Pixels>, _: Pixels, _: Pixels) {}

    pub fn set_inspector_thickness(&self, _: Pixels) {}

    pub fn take_inspector_resize(&self) -> Option<Pixels> {
        None
    }

    /// macOS only; ignored elsewhere.
    pub fn set_inspector_footer(&self, _: Pixels) {}

    /// macOS only; ignored elsewhere.
    pub fn set_toolbar(&self, _: bool) {}

    pub fn has_toolbar(&self) -> bool {
        false
    }

    pub fn set_expand_groups(&self, expand: bool) {
        self.0.navigation.set_expand_groups(expand);
    }

    pub fn expands_groups(&self) -> bool {
        self.0.navigation.expands_groups()
    }

    pub fn set_expanded(&self, id: &str, expanded: bool) {
        self.0.navigation.set_expanded(id, expanded);
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.0.navigation.is_expanded(id)
    }

    pub fn scroll_offset(&self) -> f32 {
        self.0.navigation.scroll_offset()
    }

    pub fn scroll_to(&self, offset: f32) {
        self.0.navigation.scroll_to(offset);
    }

    pub fn metrics(&self) -> SidebarMetrics {
        SidebarMetrics::default()
    }

    pub fn focus_content(&self) {}

    /// Pushes the content's page over the list (`true`) or pops back to the list (`false`), as
    /// a selection and Back do, without changing the selection.
    pub fn show_content(&self, shown: bool) {
        self.0.navigation.show_content(shown);
    }

    /// Whether the content's page is pushed over the list.
    pub fn is_showing_content(&self) -> bool {
        self.0.navigation.is_showing_content()
    }

    /// Hides the list and its bar entirely: the content fills the window with no back button
    /// and no edge swipe, as a first-run welcome does. `false` brings them back.
    pub fn set_hidden(&self, hidden: bool) {
        self.0.navigation.set_hidden(hidden);
    }

    pub fn is_hidden(&self) -> bool {
        self.0.navigation.is_hidden()
    }

    /// Whether the content has pushed pages of its own. While it has, the bar's back button,
    /// the edge swipe and the keyboard's Back run [`Self::on_content_back`] instead of returning
    /// to the list, so a pushed page never shows two back buttons.
    pub fn set_content_back(&self, can_go_back: bool) {
        self.0.navigation.set_content_back(can_go_back);
    }

    /// Pops the app's own page; runs a turn after Back while [`Self::set_content_back`] is on.
    pub fn on_content_back(&self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        self.0.navigation.on_content_back(Rc::new(handler));
    }
}
