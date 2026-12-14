//! [`NativeNavigation`] where iOS's tab bar does not exist: the tabs are the window's sidebar,
//! as a Mac, Windows, Linux or Android app with sections shows them, and the selected tab's top
//! page is drawn alone. Pages change without a transition, and bars are the platform's own to
//! fill: page bar items, the tab accessory and minimizing are iOS only.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, DispatchPhase, Element, ElementId, Global,
    GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId,
    ParentElement, Pixels, SharedString, Styled, Window, div,
};

use crate::controls::navigation::{NativePage, NativePages, PageRef, Tab, TabAccessory};
use crate::core::sidebar::sidebar_item;
use crate::{NativeSidebar, SidebarOptions};

type TabHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type StackHandler = Rc<dyn Fn(&SharedString, &[SharedString], &mut Window, &mut App)>;

struct State {
    sidebar: NativeSidebar,
    tabs: RefCell<Vec<Tab>>,
    selected: RefCell<Option<SharedString>>,
    stacks: RefCell<HashMap<SharedString, Vec<SharedString>>>,
    on_select: RefCell<Option<TabHandler>>,
    on_stack: RefCell<Option<StackHandler>>,
}

/// A window's tabs and their stacks of pages; see the iOS documentation of this type. Here the
/// tabs are the window's [`NativeSidebar`], installed with its default options.
#[derive(Clone)]
pub struct NativeNavigation(Rc<State>);

#[derive(Default)]
struct Navigations(HashMap<AnyWindowHandle, NativeNavigation>);

impl Global for Navigations {}

impl NativeNavigation {
    pub fn install(window: &mut Window, cx: &mut App) -> Self {
        if let Some(existing) = Self::get(window, cx) {
            return existing;
        }
        let sidebar = NativeSidebar::install(window, cx, SidebarOptions::default());
        let navigation = Self(Rc::new(State {
            sidebar: sidebar.clone(),
            tabs: RefCell::new(Vec::new()),
            selected: RefCell::new(None),
            stacks: RefCell::new(HashMap::new()),
            on_select: RefCell::new(None),
            on_stack: RefCell::new(None),
        }));
        let weak = Rc::downgrade(&navigation.0);
        sidebar.on_select(move |id, window, cx| picked(&weak, id.as_ref(), window, cx));
        if cx.try_global::<Navigations>().is_none() {
            cx.on_window_closed(|cx, closed| {
                cx.default_global::<Navigations>()
                    .0
                    .retain(|handle, _| handle.window_id() != closed);
            })
            .detach();
        }
        cx.default_global::<Navigations>()
            .0
            .insert(window.window_handle(), navigation.clone());
        navigation
    }

    pub fn get(window: &Window, cx: &App) -> Option<Self> {
        cx.try_global::<Navigations>()?
            .0
            .get(&window.window_handle())
            .cloned()
    }

    /// The tabs in order, as the sidebar's rows; a numeric badge is the row's count.
    pub fn set_tabs(&self, tabs: &[Tab]) {
        let items: Vec<_> = tabs
            .iter()
            .map(|tab| {
                let item =
                    sidebar_item(tab.id.clone(), tab.title.clone()).symbol(tab.symbol.clone());
                match tab
                    .badge
                    .as_deref()
                    .and_then(|badge| badge.parse::<i64>().ok())
                {
                    Some(count) => item.badge(count),
                    None => item,
                }
            })
            .collect();
        self.0.sidebar.update(&items);
        *self.0.tabs.borrow_mut() = tabs.to_vec();
        let selected = self.0.selected.borrow().clone();
        let keep = selected.filter(|id| tabs.iter().any(|tab| tab.id == *id));
        match keep.or_else(|| tabs.first().map(|tab| tab.id.clone())) {
            Some(id) => self.set_selected_tab(&id),
            None => *self.0.selected.borrow_mut() = None,
        }
    }

    pub fn set_selected_tab(&self, id: &str) {
        if !self.0.tabs.borrow().iter().any(|tab| tab.id.as_ref() == id) {
            return;
        }
        *self.0.selected.borrow_mut() = Some(SharedString::from(id.to_owned()));
        self.0.sidebar.set_selected(Some(id));
    }

    pub fn selected_tab(&self) -> Option<SharedString> {
        self.0.selected.borrow().clone()
    }

    pub fn on_select_tab(&self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {
        *self.0.on_select.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_stack(&self, tab: &str, pages: &[SharedString]) {
        self.0
            .stacks
            .borrow_mut()
            .insert(SharedString::from(tab.to_owned()), pages.to_vec());
    }

    pub fn stack(&self, tab: &str) -> Vec<SharedString> {
        self.0.stacks.borrow().get(tab).cloned().unwrap_or_default()
    }

    pub fn push(&self, tab: &str, page: impl Into<SharedString>) {
        let mut pages = self.stack(tab);
        pages.push(page.into());
        self.set_stack(tab, &pages);
    }

    pub fn pop(&self, tab: &str) {
        let mut pages = self.stack(tab);
        if pages.pop().is_some() {
            self.set_stack(tab, &pages);
        }
    }

    pub fn pop_to_root(&self, tab: &str) {
        self.set_stack(tab, &[]);
    }

    /// Command-[ went back on the selected tab: the app hears it as a person's pop.
    fn key_back(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(tab) = self.selected_tab() else {
            return false;
        };
        let mut pages = self.stack(&tab);
        if pages.pop().is_none() {
            return false;
        }
        self.set_stack(&tab, &pages);
        let handler = self.0.on_stack.borrow().clone();
        if let Some(handler) = handler {
            handler(&tab, &pages, window, cx);
        }
        window.refresh();
        true
    }

    pub fn on_stack(
        &self,
        handler: impl Fn(&SharedString, &[SharedString], &mut Window, &mut App) + 'static,
    ) {
        *self.0.on_stack.borrow_mut() = Some(Rc::new(handler));
    }

    /// iOS only; ignored elsewhere, where the search tab is an ordinary tab whose page draws
    /// its own field.
    pub fn on_search(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    /// iOS only; ignored elsewhere.
    pub fn set_accessory(&self, _: Option<TabAccessory>) {}

    /// iOS only; ignored elsewhere.
    pub fn set_minimizes_on_scroll(&self, _: bool) {}
}

fn picked(state: &Weak<State>, id: Option<&SharedString>, window: &mut Window, cx: &mut App) {
    let (Some(state), Some(id)) = (state.upgrade(), id) else {
        return;
    };
    if state.selected.borrow().as_ref() == Some(id) {
        return;
    }
    *state.selected.borrow_mut() = Some(id.clone());
    let handler = state.on_select.borrow().clone();
    if let Some(handler) = handler {
        handler(id, window, cx);
    }
    window.refresh();
}

impl NativePages {
    fn render(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let Some(navigation) = NativeNavigation::get(window, cx) else {
            return div().size_full().into_any_element();
        };
        let Some(tab) = navigation.selected_tab() else {
            return div().size_full().into_any_element();
        };
        let pages = navigation.stack(&tab);
        let page = PageRef {
            key: pages.last().cloned().unwrap_or_else(|| tab.clone()),
            depth: pages.len(),
            tab,
        };
        let id = ElementId::Name(format!("pelage-page:{}:{}", page.tab, page.key).into());
        let child = (self.content)(&page, window, cx);
        div().id(id).size_full().child(child).into_any_element()
    }
}

impl Element for NativePages {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.render(window, cx);
        (child.request_layout(window, cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
        window.on_key_event(|event: &KeyDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let keystroke = &event.keystroke;
            let back =
                keystroke.key == "[" && keystroke.modifiers.platform && !keystroke.modifiers.shift;
            if !back {
                return;
            }
            if NativeNavigation::get(window, cx)
                .is_some_and(|navigation| navigation.key_back(window, cx))
            {
                cx.stop_propagation();
            }
        });
    }
}

impl IntoElement for NativePages {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl NativePage {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

crate::core::element::wrapper_element!(NativePage);
