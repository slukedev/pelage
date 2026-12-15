//! `AdwNavigationSplitView`'s sidebar pane, GPUI-drawn: 36 px rows with neutral grey selection,
//! bold section headers, badges, disclosure for nested rows, a draggable edge, rows that drag
//! onto each other and take file drops, and, in a window too narrow for both panes, a page of its
//! own that a selection pushes the content over, as a collapsed `AdwNavigationSplitView` does.

mod nav;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, AsyncApp, ClickEvent, Context, DragMoveEvent,
    Entity, ExternalPaths, FocusHandle, ForegroundExecutor, Global, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use self::nav::{Line, Nav, Typeahead};
use super::undershoot::{self, Pane};
use crate::core::menu::MenuEntry;
use crate::core::motion::{Animation, Curve, Easing, Motion, Spring, animate};
use crate::core::sidebar::drop::{Allowed, DropTarget, moved_index, row_target};
use crate::core::sidebar::model::Model;
use crate::core::sidebar::plan::{Plan, plan_diff};
pub use crate::core::sidebar::{
    PaneAlign, SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMetrics,
    SidebarMove, SidebarRowDrop, SidebarRowSize, sidebar_group, sidebar_item,
};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::controls::menu::{Hooks, OpenMenu, Pick, Row, panel, rows_of};
use crate::platform::linux::controls::{BOLD, shape, symbol};
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::popover::Placement;
use crate::platform::linux::style::{Palette, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;
use crate::platform::linux::tokens::adwaita::motion as adw_motion;

/// The content's narrowest width beside the sidebar unless the app sets one: GNOME's smallest
/// supported window, 360 px.
const CONTENT_MIN: Pixels = px(360.);

/// `AdwNavigationSplitView`'s defaults: a quarter of the window, from 180 to 280 sp.
const WIDTH_FRACTION: f32 = 0.25;
const DEFAULT_THICKNESS: Pixels = px(240.);

#[derive(Clone, Debug)]
pub struct SidebarOptions {
    /// Left at the default, the sidebar takes a quarter of the window within the limits, as
    /// GNOME's split view does, until the app sets a width or the user drags the edge.
    pub thickness: Pixels,
    pub min_thickness: Pixels,
    /// Ignored unless above `min_thickness`.
    pub max_thickness: Pixels,
    /// The sidebar's own header bar segment above it.
    pub toolbar: bool,
    pub collapsed: bool,
    pub expand_groups: bool,
    pub row_size: SidebarRowSize,
    /// macOS only; ignored elsewhere.
    pub align: PaneAlign,
    /// macOS only; ignored elsewhere.
    pub adopt_below_layer: bool,
    /// Rows drag within their parent to reorder; see [`NativeSidebar::on_reorder`].
    pub reorderable: bool,
    /// Rows set [`draggable`](SidebarItem::draggable) drag onto rows that accept drops,
    /// reported by `on_drop_row`. macOS sets up the drag when the sidebar is installed.
    pub draggable_rows: bool,
    /// The content's narrowest width beside the sidebar. A window narrower than this and the
    /// sidebar's minimum shows one pane at a time; zero means 360 px.
    pub content_min_thickness: Pixels,
    /// Adwaita always draws its 1 px pane edge; ignored on Linux.
    pub edge_rule: bool,
}

impl Default for SidebarOptions {
    fn default() -> Self {
        Self {
            thickness: DEFAULT_THICKNESS,
            min_thickness: px(180.),
            max_thickness: px(280.),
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
type EjectHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type MenuHandler = Rc<dyn Fn(&SharedString) -> Vec<MenuEntry>>;
type MenuPickHandler = Rc<dyn Fn(&SharedString, usize, &mut Window, &mut App)>;
type ReorderHandler = Rc<dyn Fn(&SidebarMove, &mut Window, &mut App)>;
type DropRowHandler = Rc<dyn Fn(&SidebarRowDrop, &mut Window, &mut App)>;
type DropPathsHandler = Rc<dyn Fn(&SidebarDrop, &mut Window, &mut App)>;

struct Handlers {
    select: Option<SelectHandler>,
    expand: Option<ExpandHandler>,
    eject: Option<EjectHandler>,
    menu: Option<(MenuHandler, MenuPickHandler)>,
    reorder: Option<ReorderHandler>,
    drop_row: Option<DropRowHandler>,
    drop_paths: Option<DropPathsHandler>,
}

struct Resize {
    from_x: Pixels,
    from_width: Pixels,
}

/// A row on the move; files from elsewhere have no source row.
struct Dragging {
    source: Option<u64>,
    target: Option<DropTarget>,
}

/// What a dragged row carries.
#[derive(Clone)]
struct RowDrag {
    key: u64,
    title: SharedString,
}

/// The row under the pointer while it drags.
struct Ghost {
    title: SharedString,
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = palette();
        div()
            .px(px(m::ADW_SIDEBAR_ROW_PAD_X))
            .py(px(m::ADW_SIDEBAR_ROW_PAD_Y))
            .rounded(p.radius.button)
            .bg(p.popover_bg)
            .shadow(p.popover_shadow())
            .text_color(p.popover_fg)
            .font_family(p.font_family.clone())
            .text_size(p.font_size)
            .child(self.title.clone())
    }
}

pub(crate) struct SidebarState {
    model: RefCell<Model>,
    lines: RefCell<Rc<Vec<Line>>>,
    lines_stale: Cell<bool>,
    expanded: RefCell<HashSet<u64>>,
    selected: Cell<Option<u64>>,
    expand_groups: Cell<bool>,
    width: Cell<Pixels>,
    /// The width follows the window's until the app or the user picks one.
    adaptive: Cell<bool>,
    limits: Cell<(Pixels, Pixels)>,
    resized: Cell<Option<Pixels>>,
    collapsed: Cell<bool>,
    /// In a narrow window, whether the content's page is pushed over the sidebar's.
    show_content: Cell<bool>,
    /// The content page's slide, 0 the sidebar's page to 1 the content's.
    page: Cell<(f32, f32, Option<Instant>)>,
    page_now: Cell<f32>,
    /// Whether the last layout showed one pane at a time.
    pushed: Cell<bool>,
    content_min: Cell<Pixels>,
    reorderable: Cell<bool>,
    drag: RefCell<Option<Dragging>>,
    toolbar: Cell<bool>,
    row_size: Cell<SidebarRowSize>,
    shown: Cell<(f32, f32, Option<Instant>)>,
    resize: RefCell<Option<Resize>>,
    typeahead: RefCell<Typeahead>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    inspector: Cell<Option<Pixels>>,
    scroll: ScrollHandle,
    handlers: RefCell<Handlers>,
    menu: Entity<RowMenu>,
    refresh: Refresh,
    /// No sidebar at all: the content fills the window.
    hidden: Cell<bool>,
    /// The content has pushed pages of its own, which Back pops first.
    content_back: Cell<bool>,
    on_content_back: RefCell<Option<Rc<dyn Fn(&mut Window, &mut App)>>>,
}

/// Asks for a repaint from outside a frame, without borrowing the app re-entrantly.
struct Refresh {
    executor: ForegroundExecutor,
    cx: AsyncApp,
    pending: Rc<Cell<bool>>,
}

impl Refresh {
    fn request(&self) {
        if self.pending.replace(true) {
            return;
        }
        let pending = self.pending.clone();
        let cx = self.cx.clone();
        self.executor
            .spawn(async move {
                pending.set(false);
                cx.update(|cx| cx.refresh_windows());
            })
            .detach();
    }
}

#[derive(Clone)]
pub struct NativeSidebar(Rc<SidebarState>);

#[derive(Default)]
struct Sidebars(HashMap<AnyWindowHandle, NativeSidebar>);

impl Global for Sidebars {}

impl NativeSidebar {
    pub fn install(window: &mut Window, cx: &mut App, options: SidebarOptions) -> Self {
        if let Some(existing) = Self::get(window, cx) {
            return existing;
        }
        let (min, max) = limits(options.min_thickness, options.max_thickness);
        let shown = if options.collapsed { 0. } else { 1. };
        let sidebar = NativeSidebar(Rc::new(SidebarState {
            model: RefCell::default(),
            lines: RefCell::default(),
            lines_stale: Cell::new(true),
            expanded: RefCell::default(),
            selected: Cell::new(None),
            expand_groups: Cell::new(options.expand_groups),
            width: Cell::new(options.thickness.clamp(min, max)),
            adaptive: Cell::new(options.thickness == DEFAULT_THICKNESS),
            limits: Cell::new((min, max)),
            resized: Cell::new(None),
            collapsed: Cell::new(options.collapsed),
            show_content: Cell::new(false),
            page: Cell::new((0., 0., None)),
            page_now: Cell::new(0.),
            pushed: Cell::new(false),
            content_min: Cell::new(if options.content_min_thickness > px(0.) {
                options.content_min_thickness
            } else {
                CONTENT_MIN
            }),
            reorderable: Cell::new(options.reorderable),
            drag: RefCell::default(),
            toolbar: Cell::new(options.toolbar),
            row_size: Cell::new(options.row_size),
            shown: Cell::new((shown, shown, None)),
            resize: RefCell::default(),
            typeahead: RefCell::default(),
            focus: cx.focus_handle(),
            window: window.window_handle(),
            inspector: Cell::new(None),
            scroll: ScrollHandle::new(),
            handlers: RefCell::new(Handlers {
                select: None,
                expand: None,
                eject: None,
                menu: None,
                reorder: None,
                drop_row: None,
                drop_paths: None,
            }),
            menu: cx.new(|_| RowMenu {
                id: None,
                open: None,
            }),
            refresh: Refresh {
                executor: cx.foreground_executor().clone(),
                cx: cx.to_async(),
                pending: Rc::default(),
            },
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
        sidebar
    }

    pub fn get(window: &Window, cx: &App) -> Option<Self> {
        cx.try_global::<Sidebars>()?
            .0
            .get(&window.window_handle())
            .cloned()
    }

    /// Replaces the rows, keeping selection and expansion for rows whose ids survive.
    pub fn update(&self, items: &[SidebarItem]) -> SidebarDiff {
        let state = &*self.0;
        let next = Model::build(items);
        let plan = plan_diff(&state.model.borrow(), &next);
        let diff = match &plan {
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
            Plan::Structural { content, .. } => {
                let old = state.model.borrow();
                let inserted = next
                    .nodes
                    .iter()
                    .filter(|n| old.node(n.key).is_none())
                    .count();
                let removed = old
                    .nodes
                    .iter()
                    .filter(|n| next.node(n.key).is_none())
                    .count();
                SidebarDiff {
                    reloaded_items: content.len(),
                    inserted,
                    removed,
                    moved: 0,
                    ..SidebarDiff::default()
                }
            }
        };
        if diff.unchanged {
            return diff;
        }
        state
            .expanded
            .borrow_mut()
            .retain(|key| next.node(*key).is_some());
        if state
            .selected
            .get()
            .is_some_and(|key| next.node(key).is_none())
        {
            state.selected.set(None);
        }
        *state.model.borrow_mut() = next;
        state.lines_stale.set(true);
        state.refresh.request();
        diff
    }

    pub fn set_selected(&self, id: Option<&str>) {
        let state = &*self.0;
        let key = id.and_then(|id| state.model.borrow().key_for_id(id));
        if state.selected.get() == key {
            return;
        }
        if let Some(key) = key {
            self.reveal(key);
        }
        state.selected.set(key);
        state.refresh.request();
    }

    pub fn selected(&self) -> Option<SharedString> {
        let state = &*self.0;
        state
            .selected
            .get()
            .and_then(|key| state.model.borrow().id_for(key))
    }

    pub fn on_select(
        &self,
        handler: impl Fn(&Option<SharedString>, &mut Window, &mut App) + 'static,
    ) {
        self.0.handlers.borrow_mut().select = Some(Rc::new(handler));
    }

    pub fn on_menu(
        &self,
        entries: impl Fn(&SharedString) -> Vec<MenuEntry> + 'static,
        picked: impl Fn(&SharedString, usize, &mut Window, &mut App) + 'static,
    ) {
        self.0.handlers.borrow_mut().menu = Some((Rc::new(entries), Rc::new(picked)));
    }

    /// A row dragged to another place in its parent, with `reorderable` set.
    pub fn on_reorder(&self, handler: impl Fn(&SidebarMove, &mut Window, &mut App) + 'static) {
        self.0.handlers.borrow_mut().reorder = Some(Rc::new(handler));
    }

    /// A [`draggable`](SidebarItem::draggable) row dropped on one that
    /// [`accepts_drops`](SidebarItem::accepts_drops).
    pub fn on_drop_row(&self, handler: impl Fn(&SidebarRowDrop, &mut Window, &mut App) + 'static) {
        self.0.handlers.borrow_mut().drop_row = Some(Rc::new(handler));
    }

    /// Files dropped on a row that accepts drops, or folders dropped between a group's rows.
    pub fn on_drop_paths(&self, handler: impl Fn(&SidebarDrop, &mut Window, &mut App) + 'static) {
        self.0.handlers.borrow_mut().drop_paths = Some(Rc::new(handler));
    }

    pub fn on_eject(&self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {
        self.0.handlers.borrow_mut().eject = Some(Rc::new(handler));
    }

    /// iOS only; ignored elsewhere.
    pub fn on_search(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    /// Windows only; GNOME puts Preferences in the primary menu.
    pub fn on_settings(&self, _handler: impl Fn(&mut Window, &mut App) + 'static) {}

    pub fn on_expand(&self, handler: impl Fn(&SidebarExpand, &mut Window, &mut App) + 'static) {
        self.0.handlers.borrow_mut().expand = Some(Rc::new(handler));
    }

    /// Hides or shows the sidebar; in a window showing one pane at a time, switches pages.
    pub fn toggle(&self) {
        let state = &*self.0;
        if state.pushed.get() {
            show_page(self, !state.show_content.get());
            return;
        }
        self.set_collapsed(!self.is_collapsed());
    }

    pub fn set_collapsed(&self, collapsed: bool) {
        let state = &*self.0;
        if state.collapsed.replace(collapsed) == collapsed {
            return;
        }
        let (_, current, _) = state.shown.get();
        state.shown.set((
            current,
            if collapsed { 0. } else { 1. },
            Some(Instant::now()),
        ));
        state.refresh.request();
    }

    pub fn is_collapsed(&self) -> bool {
        self.0.collapsed.get()
    }

    pub fn set_row_size(&self, size: SidebarRowSize) {
        self.0.row_size.set(size);
        self.0.refresh.request();
    }

    pub fn row_size(&self) -> SidebarRowSize {
        self.0.row_size.get()
    }

    pub fn set_thickness(&self, thickness: Pixels) {
        let (min, max) = self.0.limits.get();
        self.0.adaptive.set(false);
        self.0.width.set(thickness.clamp(min, max));
        self.0.refresh.request();
    }

    /// The sidebar's width while shown.
    pub fn thickness(&self) -> Pixels {
        self.0.width.get()
    }

    /// The width the user dragged the edge to since the last call, to persist it.
    pub fn take_sidebar_resize(&self) -> Option<Pixels> {
        self.0.resized.take()
    }

    pub fn set_thickness_limits(&self, min: Pixels, max: Pixels) {
        let limits = limits(min, max);
        self.0.limits.set(limits);
        self.0
            .width
            .set(self.0.width.get().clamp(limits.0, limits.1));
        self.0.refresh.request();
    }

    /// Reserves `thickness` at the right edge for an inspector GPUI draws, published as
    /// [`SidebarMetrics::right`]; the limits are macOS only.
    pub fn set_inspector(&self, thickness: Option<Pixels>, _min: Pixels, _max: Pixels) {
        self.0.inspector.set(thickness);
        self.0.refresh.request();
    }

    pub fn set_inspector_thickness(&self, thickness: Pixels) {
        if self.0.inspector.get().is_some() {
            self.set_inspector(Some(thickness), thickness, thickness);
        }
    }

    /// The inspector is GPUI's own on Linux, so there is never a resize to take.
    pub fn take_inspector_resize(&self) -> Option<Pixels> {
        None
    }

    /// macOS only; ignored elsewhere.
    pub fn set_inspector_footer(&self, _height: Pixels) {}

    /// The content already sits beside the sidebar on Linux, so only the inspector is an inset;
    /// [`native_root`](crate::native_root) adds the room its own panes and bars take as
    /// [`SidebarMetrics::chrome`].
    pub fn metrics(&self) -> SidebarMetrics {
        SidebarMetrics {
            right: self.0.inspector.get().unwrap_or_default(),
            thickness: self.0.width.get(),
            collapsed: self.0.collapsed.get() || self.0.pushed.get(),
            ..SidebarMetrics::default()
        }
    }

    /// In a window showing one pane at a time, pushes the content's page over the sidebar's
    /// (`true`) or returns to the sidebar's (`false`), as a selection and Back do. In a wide
    /// window it decides which page shows once the window narrows, as `AdwNavigationSplitView`'s
    /// `show-content` does.
    pub fn show_content(&self, shown: bool) {
        if self.0.pushed.get() {
            show_page(self, shown);
        } else {
            self.0.show_content.set(shown);
        }
        self.0.refresh.request();
    }

    /// Whether the content's page shows over the sidebar's, or would once the window narrows.
    pub fn is_showing_content(&self) -> bool {
        self.0.show_content.get()
    }

    /// Hides the sidebar entirely: no pane, no back button and no Show Sidebar, the content
    /// filling the window, as a first-run welcome does. `false` brings it back.
    pub fn set_hidden(&self, hidden: bool) {
        if self.0.hidden.replace(hidden) != hidden {
            self.0.refresh.request();
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.0.hidden.get()
    }

    /// Whether the content has pushed pages of its own. While it has, the header bar's back
    /// button, Alt+Left and the mouse's back button run [`Self::on_content_back`] instead of
    /// returning to the sidebar, so a pushed page never shows two back buttons.
    pub fn set_content_back(&self, can_go_back: bool) {
        self.0.content_back.set(can_go_back);
    }

    /// Pops the app's own page, while [`Self::set_content_back`] is on.
    pub fn on_content_back(&self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        *self.0.on_content_back.borrow_mut() = Some(Rc::new(handler));
    }

    /// Moves the keyboard from the rows to the content.
    pub fn focus_content(&self) {
        let (window, focus) = (self.0.window, self.0.focus.clone());
        let mut cx = self.0.refresh.cx.clone();
        self.0
            .refresh
            .executor
            .spawn(async move {
                cx.update_window(window, |_, window, cx| {
                    if focus.contains_focused(window, cx) {
                        window.blur(cx);
                    }
                })
                .ok();
            })
            .detach();
    }

    pub fn set_toolbar(&self, visible: bool) {
        self.0.toolbar.set(visible);
        self.0.refresh.request();
    }

    pub fn has_toolbar(&self) -> bool {
        self.0.toolbar.get()
    }

    pub fn set_expand_groups(&self, expand: bool) {
        self.0.expand_groups.set(expand);
        self.0.lines_stale.set(true);
        self.0.refresh.request();
    }

    pub fn expands_groups(&self) -> bool {
        self.0.expand_groups.get()
    }

    pub fn set_expanded(&self, id: &str, expanded: bool) {
        let state = &*self.0;
        let Some(key) = state.model.borrow().key_for_id(id) else {
            return;
        };
        let changed = if expanded {
            state.expanded.borrow_mut().insert(key)
        } else {
            state.expanded.borrow_mut().remove(&key)
        };
        if changed {
            state.lines_stale.set(true);
            state.refresh.request();
        }
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        let state = &*self.0;
        state
            .model
            .borrow()
            .key_for_id(id)
            .is_some_and(|key| state.expanded.borrow().contains(&key))
    }

    pub fn scroll_offset(&self) -> f32 {
        -f32::from(self.0.scroll.offset().y)
    }

    pub fn scroll_to(&self, offset: f32) {
        let mut at = self.0.scroll.offset();
        at.y = -px(offset.max(0.));
        self.0.scroll.set_offset(at);
        self.0.refresh.request();
    }

    /// Expands every ancestor of `key` so its row is on screen.
    fn reveal(&self, key: u64) {
        let state = &*self.0;
        let model = state.model.borrow();
        let mut parent = model.parent_key(key);
        let mut expanded = state.expanded.borrow_mut();
        while let Some(at) = parent {
            if model
                .node(at)
                .is_some_and(|n| !n.group || n.parent.is_some())
            {
                expanded.insert(at);
            }
            parent = model.parent_key(at);
        }
        state.lines_stale.set(true);
    }

    fn lines(&self) -> Rc<Vec<Line>> {
        let state = &*self.0;
        if state.lines_stale.replace(false) {
            let lines = nav::lines(
                &state.model.borrow(),
                &state.expanded.borrow(),
                state.expand_groups.get(),
            );
            *state.lines.borrow_mut() = Rc::new(lines);
        }
        state.lines.borrow().clone()
    }

    fn select(&self, key: u64, window: &mut Window, cx: &mut App) {
        let state = &*self.0;
        let changed = state.selected.replace(Some(key)) != Some(key);
        if state.pushed.get() {
            show_page(self, true);
        } else {
            // A selection in a wide window keeps the content showing once it narrows.
            state.show_content.set(true);
        }
        window.refresh();
        if !changed {
            return;
        }
        let id = state.model.borrow().id_for(key);
        let handler = state.handlers.borrow().select.clone();
        if let Some(handler) = handler {
            handler(&id, window, cx);
        }
    }

    fn expand(&self, key: u64, expanded: bool, window: &mut Window, cx: &mut App) {
        let state = &*self.0;
        let Some(id) = state.model.borrow().id_for(key) else {
            return;
        };
        self.set_expanded(&id, expanded);
        window.refresh();
        let handler = state.handlers.borrow().expand.clone();
        if let Some(handler) = handler {
            handler(&SidebarExpand { id, expanded }, window, cx);
        }
    }

    fn key_down(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control || keystroke.modifiers.alt || keystroke.modifiers.platform {
            return false;
        }
        let lines = self.lines();
        let key = keystroke.key.as_str();
        let typed = keystroke
            .key_char
            .as_deref()
            .filter(|t| t.chars().count() == 1 && !t.chars().any(char::is_control));
        let prefix = match typed {
            Some(t) if !matches!(key, "space" | "enter") => Some(
                self.0
                    .typeahead
                    .borrow_mut()
                    .push(t, Instant::now())
                    .to_owned(),
            ),
            _ => None,
        };
        match key {
            "enter" | "space" => {
                if let Some(selected) = self.0.selected.get() {
                    self.select(selected, window, cx);
                }
                return true;
            }
            _ => {}
        }
        match nav::navigate(&lines, self.0.selected.get(), key, prefix.as_deref()) {
            Nav::Select(key) => {
                self.select(key, window, cx);
                self.scroll_into_view(key);
                true
            }
            Nav::Expand(key, open) => {
                self.expand(key, open, window, cx);
                true
            }
            Nav::None => matches!(key, "up" | "down" | "left" | "right" | "home" | "end"),
        }
    }

    fn allowed(&self) -> Allowed {
        let handlers = self.0.handlers.borrow();
        Allowed {
            reorder: self.0.reorderable.get() && handlers.reorder.is_some(),
            onto: handlers.drop_row.is_some(),
        }
    }

    /// Follows a dragged row over the row `over`, redrawing when its landing place changes.
    fn drag_over(&self, source: Option<u64>, target: Option<DropTarget>, window: &mut Window) {
        let mut drag = self.0.drag.borrow_mut();
        let same = drag
            .as_ref()
            .is_some_and(|d| d.source == source && d.target == target);
        if !same {
            *drag = Some(Dragging { source, target });
            window.refresh();
        }
    }

    /// The row `source` let go of: a move within its parent or a drop on a row.
    fn drop_row(&self, source: u64, window: &mut Window, cx: &mut App) {
        let Some(target) = self.0.drag.borrow_mut().take().and_then(|d| d.target) else {
            return;
        };
        window.refresh();
        match target {
            DropTarget::Onto(onto) => {
                let model = self.0.model.borrow();
                let (Some(id), Some(onto)) = (model.id_for(source), model.id_for(onto)) else {
                    return;
                };
                drop(model);
                let handler = self.0.handlers.borrow().drop_row.clone();
                if let Some(handler) = handler {
                    handler(&SidebarRowDrop { id, onto }, window, cx);
                }
            }
            DropTarget::Between { parent, index } => {
                let moved = {
                    let mut model = self.0.model.borrow_mut();
                    let Some(to) = moved_index(&model, source, index) else {
                        return;
                    };
                    let Some(from) = model.child_keys(parent).position(|k| k == source) else {
                        return;
                    };
                    if !model.move_child(parent, from, to) {
                        return;
                    }
                    SidebarMove {
                        id: model.id_for(source).unwrap_or_default(),
                        parent: parent.and_then(|key| model.id_for(key)),
                        index: to,
                    }
                };
                self.0.lines_stale.set(true);
                let handler = self.0.handlers.borrow().reorder.clone();
                if let Some(handler) = handler {
                    handler(&moved, window, cx);
                }
            }
        }
    }

    /// Files let go of over a row: on a row that takes them, or folders between a group's rows.
    fn drop_paths(&self, paths: &ExternalPaths, window: &mut Window, cx: &mut App) {
        let Some(target) = self.0.drag.borrow_mut().take().and_then(|d| d.target) else {
            return;
        };
        window.refresh();
        let handler = self.0.handlers.borrow().drop_paths.clone();
        let Some(handler) = handler else {
            return;
        };
        let dropped = {
            let model = self.0.model.borrow();
            let (group, index, onto) = match target {
                DropTarget::Onto(key) => {
                    let parent = model.parent_key(key);
                    let index = model.child_keys(parent).position(|k| k == key);
                    (parent, index.unwrap_or(0), model.id_for(key))
                }
                DropTarget::Between { parent, index } => (parent, index, None),
            };
            let Some(group) = group.and_then(|key| model.id_for(key)) else {
                return;
            };
            SidebarDrop {
                paths: paths.paths().to_vec(),
                group,
                index,
                onto,
            }
        };
        handler(&dropped, window, cx);
    }

    /// Where files held over `over` would land: on a row that takes drops, else between a
    /// group's rows when they are all folders.
    fn path_target(&self, paths: &ExternalPaths, over: u64, y: f32) -> Option<DropTarget> {
        let model = self.0.model.borrow();
        let node = model.node(over)?;
        if node.drops && !node.group {
            return Some(DropTarget::Onto(over));
        }
        let parent = model.parent_key(over)?;
        let in_group = model.node(parent).is_some_and(|n| n.group);
        if !in_group || node.group || !paths.paths().iter().all(|path| path.is_dir()) {
            return None;
        }
        let at = model.child_keys(Some(parent)).position(|k| k == over)?;
        Some(DropTarget::Between {
            parent: Some(parent),
            index: at + usize::from(y > 0.5),
        })
    }

    fn scroll_into_view(&self, key: u64) {
        let lines = self.lines();
        if let Some(index) = lines.iter().position(|l| l.key == key) {
            self.0.scroll.scroll_to_item(index);
        }
    }
}

fn limits(min: Pixels, max: Pixels) -> (Pixels, Pixels) {
    let min = min.max(px(120.));
    (min, if max > min { max } else { min })
}

fn adaptive_width(viewport: Pixels, min: Pixels, max: Pixels) -> Pixels {
    (viewport * WIDTH_FRACTION).clamp(min, max)
}

/// Whether a window `available` wide is too narrow for both panes.
fn too_narrow(available: Pixels, sidebar_min: Pixels, content_min: Pixels) -> bool {
    available < sidebar_min + content_min
}

/// How much of the sidebar shows, 0 hidden to 1 shown, springing like `AdwOverlaySplitView`.
pub(crate) fn shown(sidebar: &NativeSidebar, window: &Window, palette: &Palette) -> f32 {
    let (from, to, started) = sidebar.0.shown.get();
    let Some(started) = started else {
        return to;
    };
    let animation = Animation {
        easing: Motion::ADWAITA.quick,
        started,
        reduced: palette.reduced_motion,
        when_reduced: crate::core::motion::WhenReduced::Jump,
    };
    let t = animate(window, &animation);
    if animation.is_done(Instant::now()) {
        sidebar.0.shown.set((to, to, None));
    }
    from + (to - from) * t
}

pub(crate) struct Layout {
    pub width: Pixels,
    /// One pane at a time, the content's page pushed over the sidebar's.
    pub pushed: bool,
    pub visible: f32,
    pub toolbar: bool,
    /// How far the content's page has slid in while pushed, 0 to 1.
    pub page: f32,
    pub reduced_motion: bool,
}

/// `available` is the window's width inside its frame.
pub(crate) fn layout(
    sidebar: &NativeSidebar,
    available: Pixels,
    window: &Window,
    palette: &Palette,
) -> Layout {
    let state = &*sidebar.0;
    let (min, max) = state.limits.get();
    let pushed = too_narrow(available, min, state.content_min.get());
    if state.pushed.replace(pushed) != pushed {
        // The page that shows is decided again on each change of mode, without a slide.
        let at = if state.show_content.get() { 1. } else { 0. };
        state.page.set((at, at, None));
        state.page_now.set(at);
    }
    if state.adaptive.get() {
        state.width.set(adaptive_width(available, min, max));
    }
    Layout {
        width: state.width.get().min(available - px(48.)).max(px(0.)),
        pushed,
        visible: shown(sidebar, window, palette),
        toolbar: state.toolbar.get(),
        page: page(sidebar, window, palette),
        reduced_motion: palette.reduced_motion,
    }
}

/// Back from the content's page: pops the app's own page while it has one, else returns to the
/// sidebar's page.
pub(crate) fn go_back(sidebar: &NativeSidebar, window: &mut Window, cx: &mut App) {
    let state = &*sidebar.0;
    let handler = state
        .content_back
        .get()
        .then(|| state.on_content_back.borrow().clone())
        .flatten();
    match handler {
        Some(handler) => handler(window, cx),
        None => show_page(sidebar, false),
    }
    window.refresh();
}

/// Pushes the content's page over the sidebar's, or pops back to it.
pub(crate) fn show_page(sidebar: &NativeSidebar, content: bool) {
    let state = &*sidebar.0;
    if state.show_content.replace(content) == content {
        return;
    }
    // A pop mid-push turns back from where the page is, not from where it started.
    let at = state.page_now.get();
    let target = if content { 1. } else { 0. };
    state.page.set((at, target, Some(Instant::now())));
    state.refresh.request();
}

/// The navigation view's slide, `AdwNavigationView`'s critically damped spring; a crossfade of
/// the same length under reduced motion.
fn page(sidebar: &NativeSidebar, window: &Window, palette: &Palette) -> f32 {
    let state = &*sidebar.0;
    let (from, to, started) = state.page.get();
    let Some(started) = started else {
        state.page_now.set(to);
        return to;
    };
    let easing = if palette.reduced_motion {
        Easing::Curve(Curve::new(0.25, 0.1, 0.25, 1.), Duration::from_millis(150))
    } else {
        let s = adw_motion::NAVIGATION_VIEW;
        let omega = (s.stiffness / s.mass).sqrt();
        Easing::Spring(Spring::new(std::f32::consts::TAU / omega, s.damping_ratio))
    };
    let animation = Animation {
        easing,
        started,
        reduced: false,
        when_reduced: crate::core::motion::WhenReduced::Jump,
    };
    let t = animate(window, &animation);
    let now = if animation.is_done(Instant::now()) {
        state.page.set((to, to, None));
        to
    } else {
        from + (to - from) * t
    };
    state.page_now.set(now);
    now
}

/// The sidebar's rows, header segment excluded.
pub(crate) fn pane(
    sidebar: &NativeSidebar,
    corner: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette();
    let state = &*sidebar.0;
    let lines = sidebar.lines();
    let active = window.is_window_active();
    let focused = state.focus.contains_focused(window, cx);
    let keyboard = focused && window.last_input_was_keyboard();
    let row_height = px(match state.row_size.get() {
        SidebarRowSize::Small => 30.,
        SidebarRowSize::Large => 44.,
        _ => m::SIDEBAR_ROW_MIN_HEIGHT,
    });
    let menu_handlers = state.handlers.borrow().menu.clone();
    let open_menu = render_menu(sidebar, &p, cx);

    let mut list = div()
        .id("ng-sidebar-rows")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&state.scroll)
        .pt(px(m::SIDEBAR_LIST_PAD_TOP))
        .pb(px(m::SIDEBAR_LIST_PAD_BOTTOM));
    for line in lines.iter() {
        list = list.child(row(
            sidebar,
            line,
            &p,
            row_height,
            keyboard,
            menu_handlers.is_some(),
            cx,
        ));
    }

    let key_sidebar = sidebar.clone();
    div()
        .id("ng-sidebar")
        .key_context("NativeSidebar")
        .focus_stop(&state.focus, true)
        .role(Role::Tree)
        .flex()
        .flex_col()
        .size_full()
        .rounded_bl(corner)
        .bg(if active {
            p.sidebar_bg
        } else {
            p.sidebar_backdrop
        })
        .text_color(p.fg)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if key_sidebar.key_down(event, window, cx) {
                cx.stop_propagation();
            }
        })
        .child(list)
        .child(scrolled_watch(&state.scroll))
        .children(open_menu)
        .into_any_element()
}

/// Tells a flat header bar above when the rows are scrolled under it.
fn scrolled_watch(scroll: &ScrollHandle) -> AnyElement {
    let scroll = scroll.clone();
    canvas(
        move |_, window, _| {
            if scroll.offset().y < px(-0.5) {
                undershoot::scrolled(window, scroll.bounds(), Pane::Sidebar);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
    .into_any_element()
}

fn row(
    sidebar: &NativeSidebar,
    line: &Line,
    p: &Palette,
    height: Pixels,
    keyboard: bool,
    has_menu: bool,
    cx: &mut App,
) -> AnyElement {
    let state = &*sidebar.0;
    if line.header {
        return div()
            .flex()
            .items_center()
            .h(px(32.))
            .px(px(m::SIDEBAR_HEADER_MARGIN + m::SIDEBAR_ROW_MARGIN_X))
            .when(!line.first, |this| this.mt(px(m::SIDEBAR_HEADER_MARGIN)))
            .font_weight(BOLD)
            .text_color(p.dim())
            .child(div().truncate().child(line.title.clone()))
            .into_any_element();
    }
    let selected = state.selected.get() == Some(line.key);
    let a = &p.alpha;
    let (rest, hover, active) = if selected {
        (a.selected, a.selected_hover, a.selected_active)
    } else {
        (0., a.hover, a.active)
    };
    let (rest, hover, active) = (p.fg(rest), p.fg(hover), p.fg(active));
    let ink = if line.muted { p.dim() } else { p.fg };
    let icon = line.icon.as_ref().map(|icon| icon_of(icon, ink, cx));
    let key = line.key;
    let click_sidebar = sidebar.clone();
    let disclosure_sidebar = sidebar.clone();
    let menu_sidebar = sidebar.clone();
    let expanded = line.expanded;
    let ring = (selected && keyboard).then(|| {
        crate::platform::linux::controls::ring(p.radius.button, m::FOCUS_OFFSET_INSET, p.focus_ring)
    });
    let border = (p.high_contrast && selected).then(|| p.border());
    let dragging = cx.has_active_drag();
    let landing = dragging
        .then(|| state.drag.borrow().as_ref().and_then(|d| d.target))
        .flatten();
    let drop_onto = landing == Some(DropTarget::Onto(key));
    let line_at = match landing {
        Some(DropTarget::Between { parent, index }) if parent == line.parent => {
            let at = state
                .model
                .borrow()
                .child_keys(parent)
                .position(|k| k == key);
            match at {
                Some(at) if at == index => Some(true),
                Some(at) if at + 1 == index => Some(false),
                _ => None,
            }
        }
        _ => None,
    };
    let allowed = sidebar.allowed();
    let drags = !line.header && (line.drag && allowed.onto || allowed.reorder);
    let takes_paths = state.handlers.borrow().drop_paths.is_some();
    let accent = crate::platform::linux::style::accent();
    let (row_drag, row_move, row_drop) = (sidebar.clone(), sidebar.clone(), sidebar.clone());
    let (path_move, path_drop) = (sidebar.clone(), sidebar.clone());
    let title = line.title.clone();

    div()
        .id(("ng-sidebar-row", key))
        .role(Role::TreeItem)
        .aria_selected(selected)
        .when(line.expandable, |this| this.aria_expanded(expanded))
        .aria_level(line.depth + 1)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(m::ADW_SIDEBAR_ROW_SPACING))
        .min_h(height)
        .mx(px(m::SIDEBAR_ROW_MARGIN_X))
        .mb(px(m::SIDEBAR_ROW_MARGIN_BOTTOM))
        .pl(px(row_indent(line.depth, line.expandable)))
        .pr(px(m::ADW_SIDEBAR_ROW_PAD_X))
        .py(px(m::ADW_SIDEBAR_ROW_PAD_Y))
        .rounded(p.radius.button)
        .bg(rest)
        .when_some(border, |this, border| this.border_1().border_color(border))
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(active))
        .on_click(move |_: &ClickEvent, window, cx| {
            window.focus(&click_sidebar.0.focus, cx);
            click_sidebar.select(key, window, cx);
        })
        .when(has_menu, |this| {
            this.on_mouse_down(
                MouseButton::Right,
                move |event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    open_row_menu(&menu_sidebar, key, event.position, window, cx);
                },
            )
        })
        .when(line.expandable, |this| {
            this.child(
                div()
                    .id(("ng-sidebar-disclosure", key))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(DISCLOSURE))
                    .on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        disclosure_sidebar.expand(key, !expanded, window, cx);
                    })
                    .child(shape(
                        if expanded {
                            Glyph::PanDown
                        } else {
                            Glyph::PanEnd
                        },
                        px(DISCLOSURE),
                        p.fg(p.alpha.dim),
                    )),
            )
        })
        .children(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(line.title.clone()),
        )
        .when_some(line.badge.filter(|b| *b != 0), |this, badge| {
            this.child(
                div()
                    .flex_none()
                    .min_w(px(20.))
                    .h(px(20.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(p.fg(p.alpha.button))
                    .text_size(p.font_size / 1.2)
                    .font_weight(BOLD)
                    .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![(
                        "tnum".into(),
                        1,
                    )])))
                    .child(badge_text(badge)),
            )
        })
        .children(ring)
        .when(drop_onto, |this| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(p.radius.button)
                    .border_2()
                    .border_color(accent),
            )
        })
        .when_some(line_at, |this, above| {
            this.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .rounded_full()
                    .bg(accent)
                    .map(|bar| {
                        if above {
                            bar.top(px(-2.))
                        } else {
                            bar.bottom(px(-1.) - px(m::SIDEBAR_ROW_MARGIN_BOTTOM))
                        }
                    }),
            )
        })
        .when(drags, |this| {
            this.on_drag(RowDrag { key, title }, move |drag, _, _, cx| {
                row_drag.0.drag.borrow_mut().take();
                let title = drag.title.clone();
                cx.new(|_| Ghost { title })
            })
        })
        .on_drag_move(move |event: &DragMoveEvent<RowDrag>, window, cx| {
            if !event.bounds.contains(&event.event.position) {
                return;
            }
            let source = event.drag(cx).key;
            let y = fraction(event.event.position.y, event.bounds);
            let target = {
                let model = row_move.0.model.borrow();
                row_target(&model, source, key, y, row_move.allowed())
            };
            row_move.drag_over(Some(source), target, window);
        })
        .on_drop(move |drag: &RowDrag, window, cx| row_drop.drop_row(drag.key, window, cx))
        .when(takes_paths, |this| {
            this.on_drag_move(move |event: &DragMoveEvent<ExternalPaths>, window, cx| {
                if !event.bounds.contains(&event.event.position) {
                    return;
                }
                let y = fraction(event.event.position.y, event.bounds);
                let target = path_move.path_target(event.drag(cx), key, y);
                path_move.drag_over(None, target, window);
            })
            .on_drop(move |paths: &ExternalPaths, window, cx| {
                path_drop.drop_paths(paths, window, cx)
            })
        })
        .into_any_element()
}

/// How far down `bounds` the pointer is, 0 at its top to 1 at its foot.
fn fraction(y: Pixels, bounds: gpui::Bounds<Pixels>) -> f32 {
    let height = f32::from(bounds.size.height).max(1.);
    (f32::from(y - bounds.origin.y) / height).clamp(0., 1.)
}

const DISCLOSURE: f32 = 16.;
/// A level in: past a parent's disclosure and the gap after it, so a child's icon lines up
/// under its parent's.
const LEVEL: f32 = DISCLOSURE - 4. + m::ADW_SIDEBAR_ROW_SPACING;

/// `AdwSidebar`'s 14 px start padding; a disclosure, where there is one, sits 4 px into it.
fn row_indent(depth: usize, expandable: bool) -> f32 {
    let start = if expandable {
        m::ADW_SIDEBAR_ROW_PAD_X - 4.
    } else {
        m::ADW_SIDEBAR_ROW_PAD_X
    };
    start + LEVEL * depth as f32
}

fn badge_text(badge: i64) -> SharedString {
    if badge > 999 {
        SharedString::new_static("999+")
    } else {
        SharedString::from(badge.to_string())
    }
}

fn icon_of(icon: &SidebarIcon, ink: gpui::Hsla, cx: &mut App) -> AnyElement {
    let side = px(16.);
    match icon {
        SidebarIcon::Symbol(name)
        | SidebarIcon::SymbolOrResource(name, _)
        | SidebarIcon::SystemResource(name) => symbol(name, side, ink, cx),
        SidebarIcon::TintedSymbol(name, color) => symbol(
            name,
            side,
            crate::platform::linux::style::system_color(*color),
            cx,
        ),
        SidebarIcon::Dot(color) => {
            let fill = color.map_or(ink, |(r, g, b)| {
                gpui::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).into()
            });
            div()
                .size(side)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(10.)).rounded_full().bg(fill))
                .into_any_element()
        }
        SidebarIcon::Dots => div().size(side).into_any_element(),
    }
}

fn open_row_menu(
    sidebar: &NativeSidebar,
    key: u64,
    at: gpui::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let state = &*sidebar.0;
    let Some(id) = state.model.borrow().id_for(key) else {
        return;
    };
    let Some((entries, _)) = state.handlers.borrow().menu.clone() else {
        return;
    };
    let entries = entries(&id);
    if entries.is_empty() {
        return;
    }
    let open = OpenMenu::new(rows_of(&entries), Placement::At(at), window, cx);
    state.menu.update(cx, |menu, cx| {
        menu.id = Some(id);
        menu.open = Some(open);
        cx.notify();
    });
}

/// A row's context menu while it is open, and which row it is for.
pub(crate) struct RowMenu {
    id: Option<SharedString>,
    open: Option<OpenMenu>,
}

fn row_menu_open(menu: &mut RowMenu) -> &mut Option<OpenMenu> {
    &mut menu.open
}

/// The open row menu; a pick goes to `on_menu` with the row's id.
fn render_menu(sidebar: &NativeSidebar, p: &Palette, cx: &App) -> Option<AnyElement> {
    let state = &*sidebar.0;
    let menu = state.menu.read(cx);
    let open = menu.open.as_ref()?;
    let id = menu.id.clone()?;
    let picked = state.handlers.borrow().menu.as_ref()?.1.clone();
    let pick: Pick = Rc::new(move |row: &Row, window, cx| picked(&id, row.id, window, cx));
    Some(panel(
        &state.menu,
        open,
        p,
        px(0.),
        row_menu_open,
        Hooks {
            pick,
            restore: Some(state.focus.clone()),
            on_close: None,
        },
    ))
}

/// The pane's draggable trailing edge, 6 px wide around the 1 px border, which is the pane's
/// last column (`inset -1px 0`).
pub(crate) fn edge(sidebar: &NativeSidebar, palette: &Palette) -> AnyElement {
    let start = sidebar.clone();
    let moving = sidebar.clone();
    let dragging = sidebar.0.resize.borrow().is_some();
    div()
        .id("ng-sidebar-edge")
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(-3.))
        .w(px(6.))
        .cursor_col_resize()
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                *start.0.resize.borrow_mut() = Some(Resize {
                    from_x: event.position.x,
                    from_width: start.0.width.get(),
                });
                window.refresh();
            },
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(2.))
                .w(px(1.))
                .bg(if palette.high_contrast {
                    palette.border()
                } else {
                    palette.sidebar_border
                }),
        )
        .when(dragging, |this| {
            this.child(canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let sidebar = moving.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, _, window, _| {
                        let resize = sidebar.0.resize.borrow();
                        let Some(resize) = resize.as_ref() else {
                            return;
                        };
                        let (min, max) = sidebar.0.limits.get();
                        let width =
                            (resize.from_width + event.position.x - resize.from_x).clamp(min, max);
                        if sidebar.0.width.replace(width) != width {
                            sidebar.0.adaptive.set(false);
                            sidebar.0.resized.set(Some(width));
                            window.refresh();
                        }
                    });
                    let sidebar = moving.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, _, window, _| {
                        if sidebar.0.resize.borrow_mut().take().is_some() {
                            window.refresh();
                        }
                    });
                },
            ))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_is_a_quarter_of_the_window_within_the_limits() {
        assert_eq!(adaptive_width(px(1000.), px(180.), px(280.)), px(250.));
        assert_eq!(adaptive_width(px(640.), px(180.), px(280.)), px(180.));
        assert_eq!(adaptive_width(px(1920.), px(180.), px(280.)), px(280.));
        let options = SidebarOptions::default();
        assert_eq!(
            (options.min_thickness, options.max_thickness),
            (px(180.), px(280.))
        );
    }

    #[test]
    fn only_expandable_rows_make_room_for_a_disclosure() {
        assert_eq!(row_indent(0, false), 14.);
        assert_eq!(row_indent(0, true), 10.);
        let parent_icon = row_indent(0, true) + DISCLOSURE + m::ADW_SIDEBAR_ROW_SPACING;
        assert_eq!(
            row_indent(1, false),
            parent_icon,
            "a child's icon sits under its parent's"
        );
        assert_eq!(row_indent(2, false), row_indent(1, true) + DISCLOSURE + 12.);
    }
}
