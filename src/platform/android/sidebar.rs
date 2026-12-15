//! The source list as Android shows one: a Material list-detail. Below 600 dp the list is the
//! root screen and selecting a row pushes its page with the Material forward transition, which
//! the system back gesture previews and pops; from 600 dp the list pane sits beside the page.
//! The app's selection is the source of truth: selecting pushes (or highlights), deselecting pops.
//!
//! Kotlin draws the list natively (it scrolls, flings and reads with TalkBack on its own); GPUI
//! draws each page. The model reaches Kotlin as one window node's props, written only when they
//! change, and Kotlin applies the rows by id so only changed rows recompose.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyWindowHandle, App, Global, Pixels, SharedString, Window, px};

use crate::controls::MenuEntry;
use crate::core::sidebar::model::Model;
use crate::core::sidebar::plan::{Plan, plan_diff};
pub use crate::core::sidebar::{
    PaneAlign, SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMetrics,
    SidebarMove, SidebarRowDrop, SidebarRowSize, sidebar_group, sidebar_item,
};
use crate::core::value::{NativeDispatch, hash_of};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};

/// The page's top app bar under the status bar: M3 Expressive's large flexible bar, expanded
/// (`LargeFlexibleAppBarWithoutSubtitleExpandedHeight`). The bar is the page's title, so pages
/// do not repeat it; it collapses to the small bar as the page scrolls.
pub(crate) const APP_BAR: f32 = 120.;

/// Fields per row in the `Items` prop: id, title, symbol, badge, depth, flags.
const STRIDE: usize = 6;

/// Row flag bits, as Kotlin's `NavigationModel` reads them.
const GROUP: u8 = 1;
const MUTED: u8 = 2;
const PARENT: u8 = 4;
const EXPANDED: u8 = 8;

/// Event channels on the navigation node.
const SELECT: u16 = 0;
const EXPAND: u16 = 1;
const COLLAPSE: u16 = 2;
const MENU_ASK: u16 = 3;
const MENU_PICK: u16 = 4;
const SCROLLED: u16 = 5;
/// Back while the app's own pages are pushed in the content.
const CONTENT_BACK: u16 = 6;

fn node_key() -> u64 {
    hash_of("pelage.android.navigation")
}

#[derive(Clone, Debug)]
pub struct SidebarOptions {
    /// The list pane's width beside the page, clamped to Material's 320 to 412 dp.
    pub thickness: Pixels,
    /// macOS only; ignored elsewhere.
    pub min_thickness: Pixels,
    /// macOS only; ignored elsewhere.
    pub max_thickness: Pixels,
    /// macOS only; ignored elsewhere.
    pub toolbar: bool,
    /// Hides the list pane beside the page; a phone-sized window shows the list or a page.
    pub collapsed: bool,
    pub expand_groups: bool,
    /// macOS only; ignored elsewhere.
    pub row_size: SidebarRowSize,
    /// macOS only; ignored elsewhere.
    pub align: PaneAlign,
    /// macOS only; ignored elsewhere.
    pub adopt_below_layer: bool,
    /// macOS only; ignored elsewhere.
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
            thickness: px(360.),
            min_thickness: px(180.),
            max_thickness: px(412.),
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

type SelectHandler = Rc<dyn Fn(&Option<SharedString>, &mut Window, &mut App)>;
type ExpandHandler = Rc<dyn Fn(&SidebarExpand, &mut Window, &mut App)>;
type MenuBuilder = Rc<dyn Fn(&SharedString) -> Vec<MenuEntry>>;
type MenuHandler = Rc<dyn Fn(&SharedString, usize, &mut Window, &mut App)>;

/// A row menu asked for by a long press: its row, entries, and the serial Kotlin opens it by.
struct OpenMenu {
    row: SharedString,
    entries: Vec<MenuEntry>,
    serial: i64,
}

struct State {
    /// Where a change made outside a frame asks for one; `None` in tests.
    cx: Option<gpui::AsyncWindowContext>,
    model: RefCell<Model>,
    selected: RefCell<Option<SharedString>>,
    expanded: RefCell<HashMap<u64, bool>>,
    expand_groups: Cell<bool>,
    collapsed: Cell<bool>,
    row_size: Cell<SidebarRowSize>,
    thickness: Cell<Pixels>,
    scroll_offset: Cell<f32>,
    on_select: RefCell<Option<SelectHandler>>,
    on_expand: RefCell<Option<ExpandHandler>>,
    on_menu: RefCell<Option<(MenuBuilder, MenuHandler)>>,
    menu: RefCell<Option<OpenMenu>>,
    /// Bumped by every change to the rows; the rows prop is rebuilt only when it moved.
    generation: Cell<u64>,
    written: Cell<u64>,
    rows: RefCell<Vec<String>>,
    wired: Cell<bool>,
    /// On a phone-sized window, whether the page is pushed over the list.
    showing: Cell<bool>,
    hidden: Cell<bool>,
    content_back: Cell<bool>,
    on_content_back: RefCell<Option<Rc<dyn Fn(&mut Window, &mut App)>>>,
}

impl State {
    fn changed(&self) {
        self.generation.set(self.generation.get() + 1);
        self.refresh();
    }

    fn refresh(&self) {
        #[cfg(target_os = "android")]
        if let Some(cx) = &self.cx {
            crate::platform::android::host::defer(cx, |window, _| window.refresh());
        }
    }

    fn is_expanded(&self, key: u64, group: bool) -> bool {
        self.expanded
            .borrow()
            .get(&key)
            .copied()
            .unwrap_or(group && self.expand_groups.get())
    }

    /// Every row in preorder, `STRIDE` strings each.
    fn flatten(&self) -> Vec<String> {
        let model = self.model.borrow();
        let mut out = Vec::with_capacity(model.nodes.len() * STRIDE);
        let mut stack: Vec<(usize, usize)> = model.roots.iter().rev().map(|&i| (i, 0)).collect();
        while let Some((index, depth)) = stack.pop() {
            let node = &model.nodes[index];
            let has_children = !node.children.is_empty();
            let mut flags = 0;
            if node.group {
                flags |= GROUP;
            }
            if node.muted {
                flags |= MUTED;
            }
            if has_children {
                flags |= PARENT;
            }
            if has_children && self.is_expanded(node.key, node.group) {
                flags |= EXPANDED;
            }
            let symbol = match &node.icon {
                Some(SidebarIcon::Symbol(name))
                | Some(SidebarIcon::SymbolOrResource(name, _))
                | Some(SidebarIcon::TintedSymbol(name, _)) => Some(material_name(name)),
                Some(SidebarIcon::Dot(_)) | Some(SidebarIcon::Dots) => Some("circle"),
                Some(SidebarIcon::SystemResource(_)) | None => None,
            };
            out.push(node.id.to_string());
            out.push(node.title.to_string());
            out.push(symbol.unwrap_or_default().to_owned());
            out.push(node.badge.map(|n| n.to_string()).unwrap_or_default());
            out.push(depth.to_string());
            out.push(flags.to_string());
            stack.extend(node.children.iter().rev().map(|&child| (child, depth + 1)));
        }
        out
    }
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
            cx: Some(window.to_async(cx)),
            model: RefCell::default(),
            selected: RefCell::default(),
            expanded: RefCell::default(),
            expand_groups: Cell::new(options.expand_groups),
            collapsed: Cell::new(options.collapsed),
            row_size: Cell::new(options.row_size),
            thickness: Cell::new(options.thickness),
            scroll_offset: Cell::new(0.),
            on_select: RefCell::default(),
            on_expand: RefCell::default(),
            on_menu: RefCell::default(),
            menu: RefCell::default(),
            generation: Cell::new(1),
            written: Cell::new(0),
            rows: RefCell::default(),
            wired: Cell::new(false),
            showing: Cell::new(false),
            hidden: Cell::new(false),
            content_back: Cell::new(false),
            on_content_back: RefCell::new(None),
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
        window.refresh();
        sidebar
    }

    pub fn get(window: &Window, cx: &App) -> Option<Self> {
        cx.try_global::<Sidebars>()?
            .0
            .get(&window.window_handle())
            .cloned()
    }

    /// Replaces the rows, keeping selection and expansion for rows whose ids survive. Kotlin
    /// recomposes only the rows whose content changed.
    pub fn update(&self, items: &[SidebarItem]) -> SidebarDiff {
        let state = &*self.0;
        let next = Model::build(items);
        let diff = diff_of(&state.model.borrow(), &next);
        if diff.unchanged {
            return diff;
        }
        state
            .expanded
            .borrow_mut()
            .retain(|key, _| next.node(*key).is_some());
        let gone = state
            .selected
            .borrow()
            .as_deref()
            .is_some_and(|id| next.key_for_id(id).is_none());
        if gone {
            state.selected.replace(None);
        }
        *state.model.borrow_mut() = next;
        state.changed();
        diff
    }

    /// Selecting pushes the item's page (beside the list on a wide window, highlights it);
    /// `None` pops back to the list.
    pub fn set_selected(&self, id: Option<&str>) {
        let id = id.and_then(|id| {
            let model = self.0.model.borrow();
            model.key_for_id(id).and_then(|key| model.id_for(key))
        });
        self.0.showing.set(id.is_some());
        if *self.0.selected.borrow() != id {
            self.0.selected.replace(id);
        }
        self.0.refresh();
    }

    pub fn selected(&self) -> Option<SharedString> {
        self.0.selected.borrow().clone()
    }

    /// Called a turn after a row is tapped, with the row's id, and with `None` after a person goes
    /// back to the list.
    pub fn on_select(
        &self,
        handler: impl Fn(&Option<SharedString>, &mut Window, &mut App) + 'static,
    ) {
        self.0.on_select.replace(Some(Rc::new(handler)));
    }

    /// A long press on a row opens the menu `entries` builds for it, at the row; a pick calls
    /// `handler` with the row's id and the pick's depth-first index.
    pub fn on_menu(
        &self,
        entries: impl Fn(&SharedString) -> Vec<MenuEntry> + 'static,
        handler: impl Fn(&SharedString, usize, &mut Window, &mut App) + 'static,
    ) {
        self.0
            .on_menu
            .replace(Some((Rc::new(entries), Rc::new(handler))));
        self.0.changed();
    }

    /// iOS only; ignored elsewhere.
    pub fn on_search(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    /// Windows only; ignored elsewhere.
    pub fn on_settings(&self, _: impl Fn(&mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_reorder(&self, _: impl Fn(&SidebarMove, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_drop_paths(&self, _: impl Fn(&SidebarDrop, &mut Window, &mut App) + 'static) {}
    /// Not on Android: rows do not drag, so this never fires.
    pub fn on_drop_row(&self, _: impl Fn(&SidebarRowDrop, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_eject(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    pub fn on_expand(&self, handler: impl Fn(&SidebarExpand, &mut Window, &mut App) + 'static) {
        self.0.on_expand.replace(Some(Rc::new(handler)));
    }

    pub fn toggle(&self) {
        self.set_collapsed(!self.is_collapsed());
    }

    /// Hides or shows the list pane beside the page. A phone-sized window has no pane to hide:
    /// it shows the list or a page, and this only takes effect once the window is wide.
    pub fn set_collapsed(&self, collapsed: bool) {
        if self.0.collapsed.replace(collapsed) != collapsed {
            self.0.refresh();
        }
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

    /// The list pane's width beside the page, clamped to 320 to 412 dp.
    pub fn set_thickness(&self, thickness: Pixels) {
        if self.0.thickness.replace(thickness) != thickness {
            self.0.refresh();
        }
    }

    pub fn thickness(&self) -> Pixels {
        self.0.thickness.get()
    }

    /// Nothing is dragged on Android, so there is never a resize to take.
    pub fn take_sidebar_resize(&self) -> Option<Pixels> {
        None
    }

    pub fn set_thickness_limits(&self, _: Pixels, _: Pixels) {}

    /// Android lists have no inspector pane; ignored.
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
        if self.0.expand_groups.replace(expand) != expand {
            self.0.changed();
        }
    }

    pub fn expands_groups(&self) -> bool {
        self.0.expand_groups.get()
    }

    /// Rows with children expand beside the page; a phone-sized list shows every group open,
    /// with its title as a subheader.
    pub fn set_expanded(&self, id: &str, expanded: bool) {
        let Some(key) = self.0.model.borrow().key_for_id(id) else {
            return;
        };
        if self.0.expanded.borrow_mut().insert(key, expanded) != Some(expanded) {
            self.0.changed();
        }
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        let model = self.0.model.borrow();
        match model.key_for_id(id).and_then(|key| model.node(key)) {
            Some(node) => self.0.is_expanded(node.key, node.group),
            None => self.0.expand_groups.get(),
        }
    }

    /// How far the list has scrolled, in dp, as it last reported.
    pub fn scroll_offset(&self) -> f32 {
        self.0.scroll_offset.get()
    }

    /// The list keeps its own scroll position; ignored.
    pub fn scroll_to(&self, _: f32) {}

    pub fn metrics(&self) -> SidebarMetrics {
        SidebarMetrics::default()
    }

    /// macOS only; ignored elsewhere.
    pub fn focus_content(&self) {}

    /// Below 600 dp, pushes the page over the list (`true`) or pops back to it (`false`), as a
    /// selection and Back do, without changing the selection. From 600 dp both show; it decides
    /// which shows once the window narrows.
    pub fn show_content(&self, shown: bool) {
        if self.0.showing.replace(shown) != shown {
            self.0.refresh();
        }
    }

    pub fn is_showing_content(&self) -> bool {
        self.0.showing.get()
    }

    /// Hides the list entirely: the page fills the window with no top app bar, back arrow or
    /// back gesture of the list's, as a first-run welcome does. `false` brings it back.
    pub fn set_hidden(&self, hidden: bool) {
        if self.0.hidden.replace(hidden) != hidden {
            self.0.refresh();
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.0.hidden.get()
    }

    /// Whether the content has pushed pages of its own. While it has, the top app bar's back
    /// arrow and the back gesture run [`Self::on_content_back`] instead of returning to the
    /// list, so a pushed page never shows two back arrows.
    pub fn set_content_back(&self, can_go_back: bool) {
        if self.0.content_back.replace(can_go_back) != can_go_back {
            self.0.refresh();
        }
    }

    /// Pops the app's own page, a turn after Back while [`Self::set_content_back`] is on.
    pub fn on_content_back(&self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        *self.0.on_content_back.borrow_mut() = Some(Rc::new(handler));
    }
}

fn diff_of(old: &Model, next: &Model) -> SidebarDiff {
    match plan_diff(old, next) {
        Plan::Nothing => SidebarDiff {
            unchanged: true,
            ..SidebarDiff::default()
        },
        Plan::Reload => SidebarDiff {
            full_reloads: 1,
            inserted: next.nodes.len(),
            ..SidebarDiff::default()
        },
        Plan::Content(keys) => SidebarDiff {
            reloaded_items: keys.len(),
            ..SidebarDiff::default()
        },
        Plan::Structural { content, .. } => SidebarDiff {
            reloaded_items: content.len(),
            inserted: next
                .nodes
                .iter()
                .filter(|node| old.node(node.key).is_none())
                .count(),
            removed: old
                .nodes
                .iter()
                .filter(|node| next.node(node.key).is_none())
                .count(),
            ..SidebarDiff::default()
        },
    }
}

/// Whether `window` shows a sidebar, so its pages sit under a top app bar.
pub(crate) fn installed(window: &Window, cx: &App) -> bool {
    NativeSidebar::get(window, cx).is_some_and(|sidebar| !sidebar.is_hidden())
}

/// Writes the window's sidebar into this frame's batch: only what changed since the last frame.
/// `title` is the root list's large title.
/// `scrolled` is how far the page's GPUI scrolling is from its top, in dp: the page bar
/// collapses by as much.
pub(crate) fn sync(title: Option<&SharedString>, scrolled: f32, window: &mut Window, cx: &mut App) {
    let Some(sidebar) = NativeSidebar::get(window, cx) else {
        return;
    };
    let state = &sidebar.0;
    let host = NativeHost::get(window, cx);
    let key = node_key();
    let node = host.window_node(key, Kind::Navigation);
    if !state.wired.replace(true) {
        wire(&host, key, &sidebar);
    }
    let generation = state.generation.get();
    let rows_changed = state.written.replace(generation) != generation;
    if rows_changed {
        *state.rows.borrow_mut() = state.flatten();
    }
    let selected = state.selected.borrow().clone().unwrap_or_default();
    let thickness = f32::from(state.thickness.get()).clamp(320., 412.);
    let menu = state.menu.borrow();
    host.props(node, |props| {
        if rows_changed {
            props.strs(Prop::Items, &state.rows.borrow());
        }
        props
            .str(Prop::Title, title.map(|t| t.as_ref()).unwrap_or_default())
            .str(Prop::Text, &selected)
            .bool(Prop::Expanded, !state.collapsed.get())
            .bool(Prop::Activatable, state.on_menu.borrow().is_some())
            .bool(Prop::Shown, state.showing.get())
            .bool(Prop::On, state.content_back.get())
            .i32(Prop::Style, i32::from(state.hidden.get()))
            .f32(Prop::Width, thickness)
            .f64(Prop::Value, f64::from(scrolled));
        if let Some(menu) = &*menu {
            props
                .menu(Prop::Menu, &menu.entries, &material_name)
                .str(Prop::Subtitle, &menu.row)
                .i64(Prop::OpenSerial, menu.serial);
        }
    });
}

fn event_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn Any>)
}

/// Routes the navigation node's events. Each runs a turn after Kotlin sent it.
fn wire(host: &NativeHost, key: u64, sidebar: &NativeSidebar) {
    let on = |channel: u16, run: Rc<dyn Fn(&State, EventPayload, &mut Window, &mut App)>| {
        let weak = Rc::downgrade(&sidebar.0);
        let dispatch: NativeDispatch = Rc::new(move |value: Box<dyn Any>, window, cx| {
            let (Some(state), Ok(event)) = (weak.upgrade(), value.downcast::<NativeEvent>()) else {
                return;
            };
            run(&state, event.payload, window, cx);
        });
        host.on_event_channel(key, key ^ u64::from(channel), event_read(), Some(dispatch));
    };
    on(
        SELECT,
        Rc::new(|state, payload, window, cx| {
            let EventPayload::Text(id) = payload else {
                return;
            };
            let id = {
                let model = state.model.borrow();
                model.key_for_id(&id).and_then(|key| model.id_for(key))
            };
            state.showing.set(id.is_some());
            if *state.selected.borrow() == id {
                window.refresh();
                return;
            }
            state.selected.replace(id.clone());
            let handler = state.on_select.borrow().clone();
            if let Some(handler) = handler {
                handler(&id, window, cx);
            }
            window.refresh();
        }),
    );
    for (channel, expanded) in [(EXPAND, true), (COLLAPSE, false)] {
        on(
            channel,
            Rc::new(move |state, payload, window, cx| {
                let EventPayload::Text(id) = payload else {
                    return;
                };
                let Some(key) = state.model.borrow().key_for_id(&id) else {
                    return;
                };
                state.expanded.borrow_mut().insert(key, expanded);
                state.changed();
                let handler = state.on_expand.borrow().clone();
                if let Some(handler) = handler {
                    let id = state.model.borrow().id_for(key).unwrap_or_default();
                    handler(&SidebarExpand { id, expanded }, window, cx);
                }
            }),
        );
    }
    on(
        MENU_ASK,
        Rc::new(|state, payload, window, _| {
            let EventPayload::Text(id) = payload else {
                return;
            };
            let Some(row) = ({
                let model = state.model.borrow();
                model.key_for_id(&id).and_then(|key| model.id_for(key))
            }) else {
                return;
            };
            let builder = state
                .on_menu
                .borrow()
                .as_ref()
                .map(|(build, _)| build.clone());
            let Some(builder) = builder else {
                return;
            };
            let entries = builder(&row);
            if entries.is_empty() {
                return;
            }
            let serial = state
                .menu
                .borrow()
                .as_ref()
                .map_or(1, |menu| menu.serial + 1);
            state.menu.replace(Some(OpenMenu {
                row,
                entries,
                serial,
            }));
            window.refresh();
        }),
    );
    on(
        MENU_PICK,
        Rc::new(|state, payload, window, cx| {
            let EventPayload::MenuPick(index) = payload else {
                return;
            };
            let row = state.menu.borrow().as_ref().map(|menu| menu.row.clone());
            let handler = state
                .on_menu
                .borrow()
                .as_ref()
                .map(|(_, pick)| pick.clone());
            if let (Some(row), Some(handler)) = (row, handler) {
                handler(&row, index as usize, window, cx);
            }
        }),
    );
    on(
        CONTENT_BACK,
        Rc::new(|state, _, window, cx| {
            let handler = state.on_content_back.borrow().clone();
            if let Some(handler) = handler {
                handler(window, cx);
                window.refresh();
            }
        }),
    );
    on(
        SCROLLED,
        Rc::new(|state, payload, _, _| {
            if let EventPayload::Number(offset) = payload {
                state.scroll_offset.set(offset as f32);
            }
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(items: &[SidebarItem]) -> State {
        State {
            cx: None,
            model: RefCell::new(Model::build(items)),
            selected: RefCell::default(),
            expanded: RefCell::default(),
            expand_groups: Cell::new(true),
            collapsed: Cell::new(false),
            row_size: Cell::new(SidebarRowSize::default()),
            thickness: Cell::new(px(360.)),
            scroll_offset: Cell::new(0.),
            on_select: RefCell::default(),
            on_expand: RefCell::default(),
            on_menu: RefCell::default(),
            menu: RefCell::default(),
            generation: Cell::new(1),
            written: Cell::new(0),
            rows: RefCell::default(),
            wired: Cell::new(false),
            showing: Cell::new(false),
            hidden: Cell::new(false),
            content_back: Cell::new(false),
            on_content_back: RefCell::new(None),
        }
    }

    fn rows(state: &State) -> Vec<Vec<String>> {
        state
            .flatten()
            .chunks(STRIDE)
            .map(<[String]>::to_vec)
            .collect()
    }

    #[test]
    fn rows_flatten_in_preorder_with_depth_badge_symbol_and_flags() {
        let state = state(&[sidebar_group("g", "Mail").children([
            sidebar_item("inbox", "Inbox").symbol("tray.full").badge(12),
            sidebar_item("sent", "Sent"),
        ])]);
        assert_eq!(
            rows(&state),
            [
                ["g", "Mail", "", "", "0", "13"],
                ["inbox", "Inbox", "inbox", "12", "1", "0"],
                ["sent", "Sent", "", "", "1", "0"],
            ]
        );
    }

    #[test]
    fn a_collapsed_parent_drops_its_expanded_flag() {
        let state = state(&[sidebar_item("p", "Parent").child(sidebar_item("c", "Child"))]);
        assert_eq!(rows(&state)[0][5], "4");
        let key = state.model.borrow().key_for_id("p").unwrap();
        state.expanded.borrow_mut().insert(key, true);
        assert_eq!(rows(&state)[0][5], "12");
    }

    #[test]
    fn a_title_change_is_a_content_diff_and_a_new_row_an_insert() {
        let old = Model::build(&[sidebar_item("a", "A"), sidebar_item("b", "B")]);
        let retitled = Model::build(&[sidebar_item("a", "A2"), sidebar_item("b", "B")]);
        assert_eq!(diff_of(&old, &retitled).reloaded_items, 1);
        let grown = Model::build(&[
            sidebar_item("a", "A"),
            sidebar_item("b", "B"),
            sidebar_item("c", "C"),
        ]);
        assert_eq!(diff_of(&old, &grown).inserted, 1);
        assert!(diff_of(&old, &old).unchanged);
    }
}
