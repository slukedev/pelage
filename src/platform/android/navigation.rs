//! [`NativeNavigation`] on Android: the tabs as Material 3 Expressive's navigation bar under
//! 600 dp and navigation rail from there (expanded from 1200 dp), Kotlin drawing either over
//! GPUI's surface; each tab keeps its own stack of pages, the selected tab's top page drawn under
//! the top app bar. A pushed page's bar shows the back arrow, and the system back gesture, with
//! its predictive preview, pops it. Each page's [`NativePage`] bar becomes its top app bar
//! actions, floating action button and floating toolbar ([`chrome`](super::chrome)).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

#[cfg(target_os = "android")]
use gpui::{
    AnyElement, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Styled, div,
};
use gpui::{AnyWindowHandle, App, AsyncWindowContext, Global, SharedString, Window};

#[cfg(target_os = "android")]
use crate::controls::navigation::{NativePage, NativePages, PageRef};
use crate::controls::navigation::{Tab, TabAccessory};
#[cfg(target_os = "android")]
use crate::platform::android::chrome;

type TabHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type StackHandler = Rc<dyn Fn(&SharedString, &[SharedString], &mut Window, &mut App)>;

pub(crate) struct State {
    /// Where a change made outside a frame asks for one.
    cx: AsyncWindowContext,
    tabs: RefCell<Vec<Tab>>,
    selected: RefCell<Option<SharedString>>,
    stacks: RefCell<HashMap<SharedString, Vec<SharedString>>>,
    on_select: RefCell<Option<TabHandler>>,
    on_stack: RefCell<Option<StackHandler>>,
    /// Bumped by every change Kotlin shows; the tab bar's props are rewritten only then.
    generation: Cell<u64>,
}

/// A window's tabs and their stacks of pages; see the iOS documentation of this type.
#[derive(Clone)]
pub struct NativeNavigation(pub(crate) Rc<State>);

#[derive(Default)]
struct Navigations(HashMap<AnyWindowHandle, NativeNavigation>);

impl Global for Navigations {}

impl NativeNavigation {
    pub fn install(window: &mut Window, cx: &mut App) -> Self {
        if let Some(existing) = Self::get(window, cx) {
            return existing;
        }
        let navigation = Self(Rc::new(State {
            cx: window.to_async(cx),
            tabs: RefCell::default(),
            selected: RefCell::default(),
            stacks: RefCell::default(),
            on_select: RefCell::default(),
            on_stack: RefCell::default(),
            generation: Cell::new(1),
        }));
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
        window.refresh();
        navigation
    }

    pub fn get(window: &Window, cx: &App) -> Option<Self> {
        cx.try_global::<Navigations>()?
            .0
            .get(&window.window_handle())
            .cloned()
    }

    /// The tabs in order. A badge shows on the tab's icon; the search tab is an ordinary tab.
    pub fn set_tabs(&self, tabs: &[Tab]) {
        if *self.0.tabs.borrow() == tabs {
            return;
        }
        *self.0.tabs.borrow_mut() = tabs.to_vec();
        let selected = self.0.selected.borrow().clone();
        let keep = selected.filter(|id| tabs.iter().any(|tab| tab.id == *id));
        *self.0.selected.borrow_mut() = keep.or_else(|| tabs.first().map(|tab| tab.id.clone()));
        self.changed();
    }

    pub fn set_selected_tab(&self, id: &str) {
        if !self.0.tabs.borrow().iter().any(|tab| tab.id.as_ref() == id) {
            return;
        }
        if self.0.selected.borrow().as_deref() != Some(id) {
            *self.0.selected.borrow_mut() = Some(SharedString::from(id.to_owned()));
            self.changed();
        }
    }

    pub fn selected_tab(&self) -> Option<SharedString> {
        self.0.selected.borrow().clone()
    }

    /// Called a turn after a person picks another tab, with its id.
    pub fn on_select_tab(&self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {
        *self.0.on_select.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_stack(&self, tab: &str, pages: &[SharedString]) {
        let old = self
            .0
            .stacks
            .borrow_mut()
            .insert(SharedString::from(tab.to_owned()), pages.to_vec());
        if old.as_deref() != Some(pages) {
            self.changed();
        }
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

    /// Called after a person pops a page, by the back arrow or Back, with the tab and its new
    /// stack.
    pub fn on_stack(
        &self,
        handler: impl Fn(&SharedString, &[SharedString], &mut Window, &mut App) + 'static,
    ) {
        *self.0.on_stack.borrow_mut() = Some(Rc::new(handler));
    }

    /// iOS only; ignored elsewhere, where the search tab is an ordinary tab. A page searches
    /// with [`NativePage::search`].
    pub fn on_search(&self, _: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {}

    /// iOS only; ignored elsewhere.
    pub fn set_accessory(&self, _: Option<TabAccessory>) {}

    /// iOS only; ignored elsewhere.
    pub fn set_minimizes_on_scroll(&self, _: bool) {}

    pub(crate) fn tabs(&self) -> Vec<Tab> {
        self.0.tabs.borrow().clone()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.0.generation.get()
    }

    /// The selected tab's stack depth: 0 at its root.
    pub(crate) fn depth(&self) -> usize {
        self.selected_tab().map_or(0, |tab| self.stack(&tab).len())
    }

    /// A person picked `id` in the bar or rail.
    pub(crate) fn picked(&self, id: &str, window: &mut Window, cx: &mut App) {
        let Some(id) = self
            .0
            .tabs
            .borrow()
            .iter()
            .find(|tab| tab.id.as_ref() == id)
            .map(|tab| tab.id.clone())
        else {
            return;
        };
        if self.0.selected.borrow().as_ref() == Some(&id) {
            return;
        }
        *self.0.selected.borrow_mut() = Some(id.clone());
        self.0.generation.set(self.0.generation.get() + 1);
        let handler = self.0.on_select.borrow().clone();
        if let Some(handler) = handler {
            handler(&id, window, cx);
        }
        window.refresh();
    }

    /// A person went back on the selected tab: the app hears it as a pop.
    pub(crate) fn back(&self, window: &mut Window, cx: &mut App) {
        let Some(tab) = self.selected_tab() else {
            return;
        };
        let mut pages = self.stack(&tab);
        if pages.pop().is_none() {
            return;
        }
        self.set_stack(&tab, &pages);
        let handler = self.0.on_stack.borrow().clone();
        if let Some(handler) = handler {
            handler(&tab, &pages, window, cx);
        }
        window.refresh();
    }

    fn changed(&self) {
        self.0.generation.set(self.0.generation.get() + 1);
        // A turn later: this can run inside a frame or a handler already updating the window.
        self.0
            .cx
            .spawn(async move |cx| {
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }
}

#[cfg(target_os = "android")]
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

#[cfg(target_os = "android")]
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
    }
}

#[cfg(target_os = "android")]
impl IntoElement for NativePages {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

#[cfg(target_os = "android")]
impl NativePage {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        chrome::declare(self.bar.clone());
        self.child.paint(window, cx);
    }
}

#[cfg(target_os = "android")]
crate::core::element::wrapper_element!(NativePage);
