//! The source list. Phase two shows it as a navigation list that pushes, as iPhone apps do; until
//! then it keeps the model and the selection, and shows nothing. Content starts at
//! the safe area, which [`native_root`](crate::native_root) publishes as [`SidebarMetrics`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyWindowHandle, App, Global, Pixels, SharedString, Window, px};

use crate::controls::MenuEntry;
use crate::core::sidebar::model::Model;
use crate::core::sidebar::plan::{Plan, plan_diff};
pub use crate::core::sidebar::{
    PaneAlign, SidebarDiff, SidebarDrop, SidebarExpand, SidebarIcon, SidebarItem, SidebarMetrics,
    SidebarMove, SidebarRowSize, sidebar_group, sidebar_item,
};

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
    /// macOS only; ignored elsewhere.
    pub reorderable: bool,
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
            content_min_thickness: px(0.),
            edge_rule: false,
        }
    }
}

struct State {
    model: RefCell<Model>,
    selected: RefCell<Option<SharedString>>,
    expanded: RefCell<HashMap<SharedString, bool>>,
    collapsed: Cell<bool>,
    expand_groups: Cell<bool>,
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
            model: RefCell::new(Model::build(&[])),
            selected: RefCell::new(None),
            expanded: RefCell::new(HashMap::new()),
            collapsed: Cell::new(options.collapsed),
            expand_groups: Cell::new(options.expand_groups),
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

    pub fn update(&self, items: &[SidebarItem]) -> SidebarDiff {
        let next = Model::build(items);
        let plan = plan_diff(&self.0.model.borrow(), &next);
        *self.0.model.borrow_mut() = next;
        let mut diff = SidebarDiff::default();
        match plan {
            Plan::Nothing => diff.unchanged = true,
            Plan::Content(keys) => diff.reloaded_items = keys.len(),
            Plan::Reload | Plan::Structural { .. } => diff.full_reloads = 1,
        }
        diff
    }

    pub fn set_selected(&self, id: Option<&str>) {
        *self.0.selected.borrow_mut() = id.map(|id| SharedString::from(id.to_owned()));
    }

    pub fn selected(&self) -> Option<SharedString> {
        self.0.selected.borrow().clone()
    }

    /// Called when the navigation list of phase two picks a row; nothing picks one yet.
    pub fn on_select(&self, _: impl Fn(&Option<SharedString>, &mut Window, &mut App) + 'static) {}

    /// Row menus come with the navigation list in phase two; ignored until then.
    pub fn on_menu(
        &self,
        _: impl Fn(&SharedString) -> Vec<MenuEntry> + 'static,
        _: impl Fn(&SharedString, usize, &mut Window, &mut App) + 'static,
    ) {
    }

    /// Windows only; ignored elsewhere.
    pub fn on_settings(&self, _: impl Fn(&mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_reorder(&self, _: impl Fn(&SidebarMove, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_drop_paths(&self, _: impl Fn(&SidebarDrop, &mut Window, &mut App) + 'static) {}

    /// macOS only; ignored elsewhere.
    pub fn on_eject(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    pub fn on_expand(&self, _: impl Fn(&SidebarExpand, &mut Window, &mut App) + 'static) {}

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
        self.0.expand_groups.set(expand);
    }

    pub fn expands_groups(&self) -> bool {
        self.0.expand_groups.get()
    }

    pub fn set_expanded(&self, id: &str, expanded: bool) {
        self.0
            .expanded
            .borrow_mut()
            .insert(SharedString::from(id.to_owned()), expanded);
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.0
            .expanded
            .borrow()
            .get(id)
            .copied()
            .unwrap_or(self.0.expand_groups.get())
    }

    pub fn scroll_offset(&self) -> f32 {
        0.
    }

    pub fn scroll_to(&self, _: f32) {}

    pub fn metrics(&self) -> SidebarMetrics {
        SidebarMetrics::default()
    }

    pub fn focus_content(&self) {}
}
