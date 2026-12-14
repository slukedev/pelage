//! [`NativeNavigation`] on Android: the tabs as Material 3 Expressive's navigation bar under
//! 600 dp and navigation rail from there (expanded from 1200 dp), Kotlin drawing either over
//! GPUI's surface; each tab keeps its own stack of pages, the selected tab's top page drawn under
//! the top app bar. Pages push and pop with Material's shared axis; a pushed page's bar shows
//! the back arrow, and the system back gesture scrubs the pop as it goes, as Navigation Compose
//! does. Each page's [`NativePage`] bar becomes its top app bar
//! actions, floating action button and floating toolbar ([`chrome`](super::chrome)).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
use gpui::{
    AnyElement, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Styled, div, px,
};
use gpui::{AnyWindowHandle, App, AsyncWindowContext, Global, SharedString, Window};

#[cfg(target_os = "android")]
use crate::controls::navigation::{NativePage, NativePages};
use crate::controls::navigation::{PageRef, Tab, TabAccessory};
use crate::core::motion::{Animation, Curve, Easing};
#[cfg(target_os = "android")]
use crate::core::theme::Theme;
#[cfg(target_os = "android")]
use crate::platform::android::chrome;
#[cfg(target_os = "android")]
use crate::platform::android::root::native_opacity;
#[cfg(target_os = "android")]
use crate::platform::android::rules::{PageMotion, shared_axis};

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
    transition: RefCell<Option<Transition>>,
    /// Set while a back gesture's pop lands, so the pop keeps the gesture's transition.
    committing: Cell<bool>,
}

/// Material's emphasized decelerate curve over the shared axis's 300 ms.
const AXIS: Easing = Easing::Curve(Curve::new(0.05, 0.7, 0.1, 1.), Duration::from_millis(300));
/// Reduce Motion crossfades instead.
const FADE: Easing = Easing::Curve(Curve::LINEAR, Duration::from_millis(150));

/// A push or pop under way: `t` runs from `from` to `to` once `started`, or rests at `from`
/// while a back gesture scrubs it.
pub(crate) struct Transition {
    pub(crate) leaving: PageRef,
    pub(crate) arriving: PageRef,
    pub(crate) forward: bool,
    from: f32,
    to: f32,
    started: Option<Instant>,
}

impl Transition {
    fn animation(&self, reduced: bool) -> Option<Animation> {
        self.started.map(|started| Animation {
            easing: if reduced { FADE } else { AXIS },
            started,
            reduced: false,
            when_reduced: crate::core::motion::WhenReduced::Jump,
        })
    }

    /// Where the transition is, and whether it has finished.
    pub(crate) fn at(&self, window: &Window, reduced: bool) -> (f32, bool) {
        match self.animation(reduced) {
            Some(motion) => {
                let p = crate::core::motion::animate(window, &motion);
                let done = motion.is_done(Instant::now());
                (self.from + (self.to - self.from) * p, done)
            }
            None => (self.from, false),
        }
    }
}

fn page_ref(tab: &SharedString, pages: &[SharedString]) -> PageRef {
    PageRef {
        tab: tab.clone(),
        key: pages.last().cloned().unwrap_or_else(|| tab.clone()),
        depth: pages.len(),
    }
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
            transition: RefCell::default(),
            committing: Cell::new(false),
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
            *self.0.transition.borrow_mut() = None;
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
        let tab = SharedString::from(tab.to_owned());
        let old = self
            .0
            .stacks
            .borrow_mut()
            .insert(tab.clone(), pages.to_vec())
            .unwrap_or_default();
        if old == pages {
            return;
        }
        let shown = self.0.selected.borrow().as_ref() == Some(&tab);
        if shown && !self.0.committing.get() {
            *self.0.transition.borrow_mut() = Some(Transition {
                leaving: page_ref(&tab, &old),
                arriving: page_ref(&tab, pages),
                forward: pages.len() > old.len(),
                from: 0.,
                to: 1.,
                started: Some(Instant::now()),
            });
        }
        self.changed();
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
        *self.0.transition.borrow_mut() = None;
        self.0.generation.set(self.0.generation.get() + 1);
        let handler = self.0.on_select.borrow().clone();
        if let Some(handler) = handler {
            handler(&id, window, cx);
        }
        window.refresh();
    }

    /// The back gesture's progress over a pushed page: the pop, scrubbed to `progress`.
    pub(crate) fn preview(&self, progress: f32, window: &mut Window) {
        let Some(tab) = self.selected_tab() else {
            return;
        };
        let pages = self.stack(&tab);
        if pages.is_empty() {
            return;
        }
        *self.0.transition.borrow_mut() = Some(Transition {
            leaving: page_ref(&tab, &pages),
            arriving: page_ref(&tab, &pages[..pages.len() - 1]),
            forward: false,
            from: progress.clamp(0., 1.),
            to: progress.clamp(0., 1.),
            started: None,
        });
        window.refresh();
    }

    /// The back gesture was let go before it committed: the page settles back.
    pub(crate) fn cancel_preview(&self, window: &mut Window) {
        let mut transition = self.0.transition.borrow_mut();
        if let Some(scrub) = transition.as_mut().filter(|t| t.started.is_none()) {
            scrub.to = 0.;
            scrub.started = Some(Instant::now());
        }
        window.refresh();
    }

    /// A person went back on the selected tab: the app hears it as a pop. A gesture's pop
    /// finishes from where the gesture left it.
    pub(crate) fn back(&self, window: &mut Window, cx: &mut App) {
        let Some(tab) = self.selected_tab() else {
            return;
        };
        let mut pages = self.stack(&tab);
        if pages.pop().is_none() {
            return;
        }
        let scrubbed = {
            let mut transition = self.0.transition.borrow_mut();
            match transition.as_mut().filter(|t| t.started.is_none()) {
                Some(scrub) => {
                    scrub.to = 1.;
                    scrub.started = Some(Instant::now());
                    true
                }
                None => false,
            }
        };
        self.0.committing.set(scrubbed);
        self.set_stack(&tab, &pages);
        self.0.committing.set(false);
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
        let page = page_ref(&tab, &navigation.stack(&tab));
        let reduced = Theme::global(cx).reduced_motion;
        let moving = {
            let mut transition = navigation.0.transition.borrow_mut();
            let at = transition
                .as_ref()
                .filter(|t| t.leaving.tab == tab)
                .map(|t| t.at(window, reduced));
            match at {
                Some((t, false)) => transition
                    .as_ref()
                    .map(|m| (m.leaving.clone(), m.arriving.clone(), m.forward, t)),
                _ => {
                    *transition = None;
                    None
                }
            }
        };
        let Some((leaving, arriving, forward, t)) = moving else {
            return self.page(&page, None, window, cx);
        };
        let (out, into) = shared_axis(t, forward, reduced);
        let leaving = self.page(&leaving, Some(out), window, cx);
        let arriving = self.page(&arriving, Some(into), window, cx);
        // The page painted last declares the bar, so the bar changes halfway through.
        let (under, over) = if t < 0.5 {
            (arriving, leaving)
        } else {
            (leaving, arriving)
        };
        div()
            .relative()
            .size_full()
            .child(under)
            .child(over)
            .into_any_element()
    }

    fn page(
        &self,
        page: &PageRef,
        motion: Option<PageMotion>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = ElementId::Name(format!("pelage-page:{}:{}", page.tab, page.key).into());
        let child = (self.content)(page, window, cx);
        let Some(motion) = motion else {
            return div().id(id).size_full().child(child).into_any_element();
        };
        native_opacity(
            motion.opacity,
            div()
                .id(id)
                .absolute()
                .top_0()
                .left(px(motion.dx))
                .size_full()
                .child(child),
        )
        .into_any_element()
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
