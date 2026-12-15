//! The source-list sidebar as a WinUI `NavigationView` in an island along the window's left edge.
//!
//! GPUI's content keeps the whole window and starts at [`SidebarMetrics::left`], as it does on
//! macOS. Collapsing leaves Windows' compact rail of icons rather than hiding the pane. An
//! inspector is GPUI's to draw: its width is published as [`SidebarMetrics::right`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui::{
    AnyWindowHandle, App, AsyncWindowContext, Bounds, Global, Pixels, SharedString, Window, point,
    px, size,
};
use winui::bindings::{
    ContentControl, FrameworkElement, INavigationView2, INavigationViewItem2, INavigationViewItem3,
    INavigationViewSelectionChangedEventArgs2, IconElement, InfoBadge, MenuFlyout, NavigationView,
    NavigationViewBackButtonVisible, NavigationViewItem, NavigationViewItemBase,
    NavigationViewItemHeader, NavigationViewPaneDisplayMode, UIElement,
    XamlSourceFocusNavigationReason,
};
use winui::windows_core::{EventRevoker, IInspectable, Interface, Result};

use crate::controls::MenuEntry;
use crate::core::sidebar::model::{Model, Node};
use crate::core::sidebar::plan::{Plan, plan_diff};
pub use crate::core::sidebar::{
    PaneAlign, SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMetrics,
    SidebarMove, SidebarRowDrop, SidebarRowSize, sidebar_group, sidebar_item,
};
use crate::core::theme::{Appearance, Theme};
use crate::platform::windows::controls::build_menu;
use crate::platform::windows::focus::{Direction, PANE};
use crate::platform::windows::geometry::{PhysicalRect, to_physical};
use crate::platform::windows::palette::{fluent_color, rgb8};
use crate::platform::windows::surface::{defer, gpui_hwnd, surface_for, win32_rect};
use crate::platform::windows::xaml::{
    brush, contain, element_theme, read_text, report, symbol_icon, text,
};
use crate::platform::windows::{runtime, window};

/// Fluent's compact rail.
const RAIL: f32 = 48.;

#[derive(Clone, Debug)]
pub struct SidebarOptions {
    pub thickness: Pixels,
    pub min_thickness: Pixels,
    /// Ignored unless above `min_thickness`.
    pub max_thickness: Pixels,
    /// macOS only; ignored elsewhere.
    pub toolbar: bool,
    /// The compact rail of icons on Windows.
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

type SelectHandler = Rc<dyn Fn(&Option<SharedString>, &mut Window, &mut App)>;
type ExpandHandler = Rc<dyn Fn(&SidebarExpand, &mut Window, &mut App)>;
type MenuHandler = Rc<dyn Fn(&SharedString) -> Vec<MenuEntry>>;
type MenuPickHandler = Rc<dyn Fn(&SharedString, usize, &mut Window, &mut App)>;
type SettingsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

struct State {
    hwnd: isize,
    island: RefCell<Option<winui::Island>>,
    nav: Option<NavigationView>,
    model: RefCell<Model>,
    rows: RefCell<HashMap<u64, NavigationViewItemBase>>,
    on_select: RefCell<Option<SelectHandler>>,
    on_expand: RefCell<Option<ExpandHandler>>,
    on_menu: RefCell<Option<(MenuHandler, MenuPickHandler)>>,
    on_settings: RefCell<Option<SettingsHandler>>,
    quiet: Cell<u32>,
    toggle_outside: Cell<Option<bool>>,
    thickness: Cell<Pixels>,
    limits: Cell<(Pixels, Pixels)>,
    open: Cell<bool>,
    hidden: Cell<bool>,
    expand_groups: Cell<bool>,
    row_size: Cell<SidebarRowSize>,
    inspector: Cell<Option<Pixels>>,
    placed: Cell<Option<PhysicalRect>>,
    appearance: Cell<Option<Appearance>>,
    theme: RefCell<Theme>,
    metrics: Cell<SidebarMetrics>,
    cx: AsyncWindowContext,
    _events: RefCell<Vec<EventRevoker>>,
}

#[derive(Clone)]
pub struct NativeSidebar(Rc<State>);

#[derive(Default)]
struct Sidebars(HashMap<AnyWindowHandle, NativeSidebar>);

impl Global for Sidebars {}

fn tag_of(item: &NavigationViewItemBase) -> Option<SharedString> {
    let tag = item.cast::<FrameworkElement>().ok()?.Tag().ok()?;
    read_text(&tag).map(SharedString::from)
}

impl State {
    fn quietly<R>(&self, run: impl FnOnce() -> R) -> R {
        self.quiet.set(self.quiet.get() + 1);
        let result = run();
        self.quiet.set(self.quiet.get() - 1);
        result
    }

    fn width(&self) -> Pixels {
        if self.hidden.get() {
            px(0.)
        } else if self.open.get() {
            self.open_width()
        } else {
            px(RAIL)
        }
    }

    fn open_width(&self) -> Pixels {
        let (min, max) = self.limits.get();
        let thickness = self.thickness.get().max(min);
        if max > min {
            thickness.min(max)
        } else {
            thickness
        }
    }

    fn icon(&self, icon: Option<&SidebarIcon>) -> Option<IconElement> {
        let theme = self.theme.borrow().clone();
        let (name, tint) = match icon? {
            SidebarIcon::Symbol(name) | SidebarIcon::SymbolOrResource(name, _) => {
                (name.to_string(), None)
            }
            SidebarIcon::TintedSymbol(name, color) => (
                name.to_string(),
                Some(fluent_color(*color, theme.appearance, theme.accent)),
            ),
            SidebarIcon::Dot(Some(dot)) => ("circle.fill".into(), Some(rgb8(*dot))),
            SidebarIcon::Dot(None) => ("circle.fill".into(), Some(theme.accent)),
            SidebarIcon::SystemResource(_) | SidebarIcon::Dots => return None,
        };
        let icon = symbol_icon(&name, 16.)?;
        let element: IconElement = icon.cast().ok()?;
        if let Some(tint) = tint {
            report(
                "sidebar.tint",
                brush(tint).and_then(|tint| element.SetForeground(&tint)),
            );
        }
        Some(element)
    }

    /// A row's title, icon and badge, written to the item that shows it.
    fn fill(&self, node: &Node, item: &NavigationViewItemBase) -> Result<()> {
        item.cast::<ContentControl>()?
            .SetContent(&text(&node.title)?)?;
        if node.group {
            return Ok(());
        }
        let row: NavigationViewItem = item.cast()?;
        row.SetIcon(self.icon(node.icon.as_ref()).as_ref())?;
        let row: INavigationViewItem3 = row.cast()?;
        match node.badge.filter(|badge| *badge > 0) {
            Some(count) => {
                let badge = InfoBadge::new()?;
                badge.SetValue(count.clamp(0, i64::from(i32::MAX)) as i32)?;
                row.SetInfoBadge(&badge)?;
            }
            None => row.SetInfoBadge(None)?,
        }
        Ok(())
    }

    fn row(&self, model: &Model, index: usize) -> Result<NavigationViewItemBase> {
        let node = &model.nodes[index];
        let item: NavigationViewItemBase = if node.group {
            NavigationViewItemHeader::new()?.cast()?
        } else {
            let row = NavigationViewItem::new()?;
            let children = row.cast::<INavigationViewItem2>()?.MenuItems()?;
            for &child in &node.children {
                children.Append(&self.row(model, child)?)?;
            }
            if self.on_menu.borrow().is_some() {
                row.cast::<UIElement>()?
                    .SetContextFlyout(&self.menu_for(node.id.clone())?)?;
            }
            row.cast()?
        };
        item.cast::<FrameworkElement>()?.SetTag(&text(&node.id)?)?;
        self.fill(node, &item)?;
        self.rows.borrow_mut().insert(node.key, item.clone());
        Ok(item)
    }

    /// A row's context menu, its entries asked of the app each time it opens.
    fn menu_for(&self, id: SharedString) -> Result<winui::bindings::FlyoutBase> {
        let flyout = MenuFlyout::new()?;
        let base: winui::bindings::FlyoutBase = flyout.cast()?;
        let Some((entries, picked)) = self.on_menu.borrow().clone() else {
            return Ok(base);
        };
        let cx = self.cx.clone();
        base.Opening(move |sender, _| {
            contain("sidebar.Opening", || {
                let Some(flyout) = sender.as_ref().and_then(|s| s.cast::<MenuFlyout>().ok()) else {
                    return;
                };
                let (picked, id_, cx_) = (picked.clone(), id.clone(), cx.clone());
                let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
                    let (picked, id) = (picked.clone(), id_.clone());
                    defer(&cx_, move |window, cx| picked(&id, index, window, cx));
                });
                let result = flyout.Items().and_then(|items| {
                    items.Clear()?;
                    build_menu(&items, &entries(&id), &Cell::new(0), &pick)
                });
                report("sidebar.menu", result);
            })
        })?
        .into_token();
        Ok(base)
    }

    fn reload(&self) -> Result<()> {
        let Some(nav) = &self.nav else {
            return Ok(());
        };
        let selected = self.selected_id();
        let items = nav.MenuItems()?;
        self.rows.borrow_mut().clear();
        self.quietly(|| -> Result<()> {
            items.Clear()?;
            let model = self.model.borrow();
            // A group is a header with its rows after it at the top level, as Windows lists them.
            for &root in &model.roots {
                items.Append(&self.row(&model, root)?)?;
                if model.nodes[root].group {
                    for &child in &model.nodes[root].children {
                        items.Append(&self.row(&model, child)?)?;
                    }
                }
            }
            Ok(())
        })?;
        if let Some(id) = selected {
            self.select(Some(&id));
        }
        Ok(())
    }

    fn selected_id(&self) -> Option<SharedString> {
        let item: NavigationViewItemBase = self.nav.as_ref()?.SelectedItem().ok()?.cast().ok()?;
        tag_of(&item)
    }

    fn select(&self, id: Option<&str>) {
        let Some(nav) = &self.nav else {
            return;
        };
        let key = id.and_then(|id| self.model.borrow().key_for_id(id));
        let item = key.and_then(|key| self.rows.borrow().get(&key).cloned());
        let result = self.quietly(|| match &item {
            Some(item) => nav.SetSelectedItem(item),
            None => nav.SetSelectedItem(None),
        });
        report("sidebar.select", result);
    }

    fn sync(&self, window: &Window, cx: &mut App, top: Pixels, bounds: Bounds<Pixels>) {
        let appearance = Theme::global(cx).appearance;
        if *self.theme.borrow() != *Theme::global(cx) {
            *self.theme.borrow_mut() = Theme::global(cx).clone();
        }
        if self.appearance.replace(Some(appearance)) != Some(appearance) {
            if let Some(nav) = &self.nav {
                let themed = nav
                    .cast::<FrameworkElement>()
                    .and_then(|nav| nav.SetRequestedTheme(element_theme(appearance)));
                report("sidebar.theme", themed);
            }
        }
        let width = self.width();
        let frame = Bounds::new(
            point(bounds.origin.x, top),
            size(width, (bounds.size.height - top).max(px(0.))),
        );
        let rect = to_physical(frame, window.scale_factor());
        if self.placed.replace(Some(rect)) != Some(rect) {
            if let Some(island) = self.island.borrow().as_ref() {
                let moved = island.move_and_resize(win32_rect(rect));
                report("sidebar.place", moved.map_err(Into::into));
            }
        }
        // The content already starts below the menu bar; only the pane is placed past it.
        let metrics = SidebarMetrics {
            left: if self.nav.is_some() && !self.hidden.get() {
                width
            } else {
                px(0.)
            },
            top: px(0.),
            right: self.inspector.get().unwrap_or(px(0.)),
            bottom: px(0.),
            chrome: gpui::size(px(0.), top),
            thickness: self.thickness.get(),
            collapsed: !self.open.get(),
        };
        if self.metrics.replace(metrics) != metrics {
            defer(&self.cx, move |window, cx| {
                cx.set_global(metrics);
                window.refresh();
            });
        }
    }
}

fn build(window: &mut Window, cx: &mut App, options: SidebarOptions) -> NativeSidebar {
    let hwnd = gpui_hwnd(window);
    let made = runtime::ensure(cx)
        .then(|| make_nav(hwnd, &options))
        .and_then(|made| made.map_err(|error| report("sidebar", Err(error))).ok());
    let (island, nav) = match made {
        Some((island, nav)) => (Some(island), Some(nav)),
        None => (None, None),
    };
    let state = Rc::new(State {
        hwnd,
        island: RefCell::new(island),
        nav,
        model: RefCell::new(Model::default()),
        rows: RefCell::new(HashMap::new()),
        on_select: RefCell::new(None),
        on_expand: RefCell::new(None),
        on_menu: RefCell::new(None),
        on_settings: RefCell::new(None),
        quiet: Cell::new(0),
        toggle_outside: Cell::new(None),
        thickness: Cell::new(options.thickness),
        limits: Cell::new((options.min_thickness, options.max_thickness)),
        open: Cell::new(!options.collapsed),
        hidden: Cell::new(false),
        expand_groups: Cell::new(options.expand_groups),
        row_size: Cell::new(options.row_size),
        inspector: Cell::new(None),
        placed: Cell::new(None),
        appearance: Cell::new(None),
        theme: RefCell::new(Theme::global(cx).clone()),
        metrics: Cell::new(SidebarMetrics::default()),
        cx: window.to_async(cx),
        _events: RefCell::new(Vec::new()),
    });
    if let Err(error) = wire(&state) {
        report("sidebar.events", Err(error));
    }
    NativeSidebar(state)
}

fn make_nav(hwnd: isize, options: &SidebarOptions) -> Result<(winui::Island, NavigationView)> {
    let island =
        winui::Island::new(hwnd as winui::HWND).map_err(winui::windows_core::Error::from)?;
    let nav = NavigationView::new()?;
    let nav2: INavigationView2 = nav.cast()?;
    nav2.SetPaneDisplayMode(NavigationViewPaneDisplayMode::Left)?;
    nav.SetIsSettingsVisible(false)?;
    nav2.SetIsBackButtonVisible(NavigationViewBackButtonVisible::Collapsed)?;
    nav.SetIsTitleBarAutoPaddingEnabled(false)?;
    nav.SetOpenPaneLength(f64::from(f32::from(options.thickness)))?;
    nav.SetIsPaneOpen(!options.collapsed)?;
    island
        .set_content(&nav)
        .map_err(winui::windows_core::Error::from)?;
    island.show().map_err(winui::windows_core::Error::from)?;
    Ok((island, nav))
}

/// Subscriptions hold the state weakly: the view owns them, and the state owns the view.
fn wire(state: &Rc<State>) -> Result<()> {
    let Some(nav) = &state.nav else {
        return Ok(());
    };
    let weak = Rc::downgrade(state);
    let mut events = Vec::new();
    let this = weak.clone();
    events.push(nav.SelectionChanged(move |_, args| {
        contain("sidebar.SelectionChanged", || {
            let Some(state) = this.upgrade() else {
                return;
            };
            if state.quiet.get() > 0 {
                return;
            }
            let Some(args) = args.as_ref() else {
                return;
            };
            if args.IsSettingsSelected().unwrap_or(false) {
                let handler = state.on_settings.borrow().clone();
                if let Some(handler) = handler {
                    defer(&state.cx, move |window, cx| handler(window, cx));
                }
                return;
            }
            let id = args
                .cast::<INavigationViewSelectionChangedEventArgs2>()
                .and_then(|args| args.SelectedItemContainer())
                .ok()
                .and_then(|item| tag_of(&item));
            let handler = state.on_select.borrow().clone();
            if let Some(handler) = handler {
                defer(&state.cx, move |window, cx| handler(&id, window, cx));
            }
        })
    })?);
    let expanded = |weak: Weak<State>, expanded: bool| {
        move |container: Option<NavigationViewItemBase>| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            let Some(id) = container.and_then(|item| tag_of(&item)) else {
                return;
            };
            let handler = state.on_expand.borrow().clone();
            if let Some(handler) = handler {
                let change = SidebarExpand { id, expanded };
                defer(&state.cx, move |window, cx| handler(&change, window, cx));
            }
        }
    };
    let nav2: INavigationView2 = nav.cast()?;
    let expanding = expanded(weak.clone(), true);
    events.push(nav2.Expanding(move |_, args| {
        contain("sidebar.Expanding", || {
            expanding(
                args.as_ref()
                    .and_then(|args| args.ExpandingItemContainer().ok()),
            );
        })
    })?);
    let collapsing = expanded(weak.clone(), false);
    events.push(nav2.Collapsed(move |_, args| {
        contain("sidebar.Collapsed", || {
            collapsing(
                args.as_ref()
                    .and_then(|args| args.CollapsedItemContainer().ok()),
            );
        })
    })?);
    let pane = |weak: Weak<State>, open: bool| {
        move |_: winui::windows_core::Ref<NavigationView>,
              _: winui::windows_core::Ref<IInspectable>| {
            contain("sidebar.pane", || {
                if let Some(state) = weak.upgrade() {
                    state.open.set(open);
                    defer(&state.cx, |window, _| window.refresh());
                }
            })
        }
    };
    events.push(nav2.PaneOpening(pane(weak.clone(), true))?);
    events.push(nav2.PaneClosed(pane(weak.clone(), false))?);
    let hwnd = state.hwnd;
    if let Some(island) = state.island.borrow_mut().as_mut() {
        island
            .on_take_focus_requested(move |reason| {
                contain("sidebar.take_focus", || {
                    let direction = match reason {
                        XamlSourceFocusNavigationReason::Last => Direction::Backward,
                        _ => Direction::Forward,
                    };
                    if let Some(surface) = surface_for(hwnd) {
                        surface.move_focus(PANE, direction);
                    }
                })
            })
            .map_err(winui::windows_core::Error::from)?;
    }
    *state._events.borrow_mut() = events;
    Ok(())
}

thread_local! {
    static PANES: RefCell<HashMap<isize, Weak<State>>> = RefCell::new(HashMap::new());
}

/// Moves keyboard focus into the pane of GPUI's window `hwnd`, at its first or last stop; whether
/// the pane took it. The pane is the Tab ring's first stop after GPUI's own content.
pub(crate) fn enter(hwnd: isize, direction: Direction) -> bool {
    let Some(state) = PANES.with_borrow(|panes| panes.get(&hwnd).and_then(Weak::upgrade)) else {
        return false;
    };
    let reason = match direction {
        Direction::Forward => XamlSourceFocusNavigationReason::First,
        Direction::Backward => XamlSourceFocusNavigationReason::Last,
    };
    let island = state.island.try_borrow();
    let Some(island) = island.as_ref().ok().and_then(|island| island.as_ref()) else {
        return false;
    };
    island.navigate_focus(reason, None).unwrap_or(false)
}

pub(crate) fn has_pane(hwnd: isize) -> bool {
    PANES.with_borrow(|panes| panes.get(&hwnd).is_some_and(|pane| pane.strong_count() > 0))
}

/// Places every window's sidebar below its title and menu bars; once per frame from `native_root`.
pub(crate) fn sync(window: &mut Window, cx: &mut App, top: Pixels, bounds: Bounds<Pixels>) {
    let Some(sidebar) = NativeSidebar::get(window, cx) else {
        return;
    };
    sidebar.0.sync(window, cx, top, bounds);
}

impl NativeSidebar {
    pub fn install(window: &mut Window, cx: &mut App, options: SidebarOptions) -> Self {
        if let Some(existing) = Self::get(window, cx) {
            return existing;
        }
        let sidebar = build(window, cx, options);
        if cx.try_global::<Sidebars>().is_none() {
            cx.on_window_closed(|cx, closed| {
                cx.default_global::<Sidebars>().0.retain(|handle, sidebar| {
                    let open = handle.window_id() != closed;
                    if !open {
                        sidebar.0.island.borrow_mut().take();
                    }
                    open
                });
            })
            .detach();
        }
        cx.default_global::<Sidebars>()
            .0
            .insert(window.window_handle(), sidebar.clone());
        let hwnd = sidebar.0.hwnd;
        PANES.with_borrow_mut(|panes| {
            panes.retain(|_, pane| pane.strong_count() > 0);
            panes.insert(hwnd, Rc::downgrade(&sidebar.0));
        });
        let closing = Rc::downgrade(&sidebar.0);
        window::on_destroy(hwnd, move || {
            if let Some(state) = closing.upgrade() {
                let island = state
                    .island
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut i| i.take());
                if let Some(island) = island {
                    report("sidebar.close", island.close().map_err(Into::into));
                }
            }
        });
        window.refresh();
        sidebar
    }

    /// The title bar holds the pane button once the window draws its own; the pane keeps it
    /// otherwise.
    pub(crate) fn toggle_in_title_bar(&self, in_title_bar: bool) {
        if self.0.toggle_outside.replace(Some(in_title_bar)) == Some(in_title_bar) {
            return;
        }
        if let Some(nav) = &self.0.nav {
            let shown = nav.SetIsPaneToggleButtonVisible(!in_title_bar);
            report("sidebar.toggle_button", shown);
        }
    }

    pub fn get(window: &Window, cx: &App) -> Option<Self> {
        cx.try_global::<Sidebars>()?
            .0
            .get(&window.window_handle())
            .cloned()
    }

    pub fn update(&self, items: &[SidebarItem]) -> SidebarDiff {
        let state = &*self.0;
        let next = Model::build(items);
        let plan = plan_diff(&state.model.borrow(), &next);
        *state.model.borrow_mut() = next;
        let mut diff = SidebarDiff::default();
        let result = match plan {
            Plan::Nothing => {
                diff.unchanged = true;
                Ok(())
            }
            Plan::Content(keys) => {
                diff.reloaded_items = keys.len();
                let model = state.model.borrow();
                keys.iter().try_for_each(|key| {
                    let (Some(node), Some(item)) =
                        (model.node(*key), state.rows.borrow().get(key).cloned())
                    else {
                        return Ok(());
                    };
                    state.fill(node, &item)
                })
            }
            Plan::Reload | Plan::Structural { .. } => {
                diff.full_reloads = 1;
                state.reload()
            }
        };
        report("sidebar.update", result);
        diff
    }

    pub fn set_selected(&self, id: Option<&str>) {
        if self.0.selected_id().as_deref() != id {
            self.0.select(id);
        }
    }

    pub fn selected(&self) -> Option<SharedString> {
        self.0.selected_id()
    }

    pub fn on_select(
        &self,
        handler: impl Fn(&Option<SharedString>, &mut Window, &mut App) + 'static,
    ) {
        *self.0.on_select.borrow_mut() = Some(Rc::new(handler));
    }

    /// Rows get the menu `entries` builds for them each time it opens; a pick calls `picked`.
    pub fn on_menu(
        &self,
        entries: impl Fn(&SharedString) -> Vec<MenuEntry> + 'static,
        picked: impl Fn(&SharedString, usize, &mut Window, &mut App) + 'static,
    ) {
        *self.0.on_menu.borrow_mut() = Some((Rc::new(entries), Rc::new(picked)));
        report("sidebar.menus", self.0.reload());
    }

    /// iOS only; ignored elsewhere.
    pub fn on_search(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    /// Shows the Settings row at the pane's foot, which calls `handler`. Windows only; ignored
    /// elsewhere.
    pub fn on_settings(&self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        *self.0.on_settings.borrow_mut() = Some(Rc::new(handler));
        if let Some(nav) = &self.0.nav {
            report("sidebar.settings", nav.SetIsSettingsVisible(true));
        }
    }

    /// macOS only; ignored elsewhere.
    pub fn on_reorder(&self, _: impl Fn(&SidebarMove, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_drop_paths(&self, _: impl Fn(&SidebarDrop, &mut Window, &mut App) + 'static) {}
    /// Not on Windows: rows do not drag, so this never fires.
    pub fn on_drop_row(&self, _: impl Fn(&SidebarRowDrop, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_eject(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    pub fn on_expand(&self, handler: impl Fn(&SidebarExpand, &mut Window, &mut App) + 'static) {
        *self.0.on_expand.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn toggle(&self) {
        self.set_collapsed(!self.is_collapsed());
    }

    pub fn set_collapsed(&self, collapsed: bool) {
        if self.is_collapsed() == collapsed {
            return;
        }
        self.0.open.set(!collapsed);
        if let Some(nav) = &self.0.nav {
            report("sidebar.collapse", nav.SetIsPaneOpen(!collapsed));
        }
        defer(&self.0.cx, |window, _| window.refresh());
    }

    pub fn is_collapsed(&self) -> bool {
        !self.0.open.get()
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
        if let Some(nav) = &self.0.nav {
            report(
                "sidebar.thickness",
                nav.SetOpenPaneLength(f64::from(f32::from(self.0.width()))),
            );
        }
        defer(&self.0.cx, |window, _| window.refresh());
    }

    /// The pane's width while open.
    pub fn thickness(&self) -> Pixels {
        self.0.open_width()
    }

    /// The pane is not dragged on Windows, so there is never a resize to take.
    pub fn take_sidebar_resize(&self) -> Option<Pixels> {
        None
    }

    pub fn set_thickness_limits(&self, min: Pixels, max: Pixels) {
        self.0.limits.set((min, max));
        self.set_thickness(self.0.thickness.get());
    }

    /// Reserves `thickness` at the right edge for an inspector GPUI draws.
    pub fn set_inspector(&self, thickness: Option<Pixels>, _: Pixels, _: Pixels) {
        self.0.inspector.set(thickness);
        defer(&self.0.cx, |window, _| window.refresh());
    }

    pub fn set_inspector_thickness(&self, thickness: Pixels) {
        if self.0.inspector.get().is_some() {
            self.set_inspector(Some(thickness), thickness, thickness);
        }
    }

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

    /// Windows lists a group's rows under its header, always shown.
    pub fn set_expand_groups(&self, expand: bool) {
        self.0.expand_groups.set(expand);
    }

    pub fn expands_groups(&self) -> bool {
        self.0.expand_groups.get()
    }

    pub fn set_expanded(&self, id: &str, expanded: bool) {
        let key = self.0.model.borrow().key_for_id(id);
        let item = key.and_then(|key| self.0.rows.borrow().get(&key).cloned());
        if let Some(row) = item.and_then(|item| item.cast::<INavigationViewItem2>().ok()) {
            report(
                "sidebar.expand",
                self.0.quietly(|| row.SetIsExpanded(expanded)),
            );
        }
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        let key = self.0.model.borrow().key_for_id(id);
        key.and_then(|key| self.0.rows.borrow().get(&key).cloned())
            .and_then(|item| item.cast::<INavigationViewItem2>().ok())
            .is_some_and(|row| row.IsExpanded().unwrap_or(false))
    }

    /// The pane scrolls itself on Windows.
    pub fn scroll_offset(&self) -> f32 {
        0.
    }

    /// macOS only; ignored elsewhere.
    pub fn scroll_to(&self, _: f32) {}

    pub fn metrics(&self) -> SidebarMetrics {
        self.0.metrics.get()
    }

    pub fn focus_content(&self) {
        if let Some(surface) = surface_for(self.0.hwnd) {
            surface.focus_gpui();
        }
    }

    /// The pane always sits beside the content on Windows, so the content always shows.
    pub fn show_content(&self, _: bool) {}

    pub fn is_showing_content(&self) -> bool {
        true
    }

    /// Hides the pane, rail included, so the content fills the window, as a first-run welcome
    /// does; `false` brings it back.
    pub fn set_hidden(&self, hidden: bool) {
        if self.0.hidden.replace(hidden) == hidden {
            return;
        }
        if let Some(island) = self.0.island.borrow().as_ref() {
            let shown = if hidden { island.hide() } else { island.show() };
            report("sidebar.hide", shown.map_err(Into::into));
        }
        defer(&self.0.cx, |window, _| window.refresh());
    }

    pub fn is_hidden(&self) -> bool {
        self.0.hidden.get()
    }

    /// The pane has no back button on Windows, so the app's own Back is the only one; ignored.
    pub fn set_content_back(&self, _: bool) {}

    /// Never called on Windows; see [`Self::set_content_back`].
    pub fn on_content_back(&self, _: impl Fn(&mut Window, &mut App) + 'static) {}
}
