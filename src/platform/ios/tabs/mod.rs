//! iPhone's top level navigation: a tab bar whose tabs each push their own pages, as Music,
//! Photos and Settings' apps do. UIKit owns the bars, the tab bar, the search tab and the bottom
//! accessory; GPUI draws every page under them, moving with the bar through each push and pop.

mod bar;
mod controller;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, DispatchPhase, Element, ElementId, Global,
    GlobalElementId, Hsla, InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent,
    LayoutId, ParentElement, Pixels, SharedString, Styled, Window, div, px,
};
use objc2::rc::Retained;
use objc2_ui_kit::{UIScrollView, UIView};

use crate::controls::navigation::{NativePage, NativePages, PageRef, Tab, TabAccessory};
use crate::core::element::wrapper_element;
use crate::platform::ios::navigation::navigator::PARALLAX;
pub(crate) use crate::platform::ios::navigation::under_bars::UnderBars;
use crate::platform::ios::root::native_opacity;
use crate::platform::ios::system::tokens;
use controller::Shared;

/// UIKit's dimming of the page a push covers.
const DIM: f32 = 0.1;

/// A window's tabs and their stacks of pages. The app's state is the source of truth: it sets
/// the tabs, the selected tab and each tab's stack, and hears what a person changes.
///
/// iOS: a `UITabBarController`, each tab a `UINavigationController`; pushes and pops are
/// UIKit's, the back swipe included. Elsewhere the tabs are the window's
/// [`NativeSidebar`](crate::NativeSidebar) and only the selected tab's top page is drawn: use
/// one or the other on a window, not both.
#[derive(Clone)]
pub struct NativeNavigation(Rc<Shared>);

#[derive(Default)]
struct Navigations(HashMap<AnyWindowHandle, NativeNavigation>);

impl Global for Navigations {}

thread_local! {
    /// The page painting now, for its bar and the scroll its content moves with.
    static PAINTING: RefCell<Option<PageRef>> = const { RefCell::new(None) };
}

impl NativeNavigation {
    pub fn install(window: &mut Window, cx: &mut App) -> Self {
        if let Some(existing) = Self::get(window, cx) {
            return existing;
        }
        let navigation = Self(Shared::new(window, cx));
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

    /// The tabs in order, at most five beside a search tab. A tab keeps its stack while its id
    /// stays.
    pub fn set_tabs(&self, tabs: &[Tab]) {
        self.0.set_tabs(tabs);
    }

    pub fn set_selected_tab(&self, id: &str) {
        self.0.select(id);
    }

    pub fn selected_tab(&self) -> Option<SharedString> {
        self.0.selected()
    }

    /// A person picked a tab; the app hears it a turn later.
    pub fn on_select_tab(&self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {
        self.0.on_select(Rc::new(handler));
    }

    /// The pages pushed over `tab`'s root, bottom first. A change to the top page pushes or
    /// pops; a change only under it is made without a transition.
    pub fn set_stack(&self, tab: &str, pages: &[SharedString]) {
        let mut stack = vec![SharedString::from(tab.to_owned())];
        stack.extend(pages.iter().cloned());
        self.0.want(tab, stack);
    }

    /// The pages pushed over `tab`'s root, as the app last wanted them or a person left them.
    pub fn stack(&self, tab: &str) -> Vec<SharedString> {
        self.0.stack(tab).into_iter().skip(1).collect()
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

    /// Goes back on the selected tab, as the back button does.
    pub(crate) fn back(&self) {
        self.0.back();
    }

    /// A person changed a tab's stack: the back button, its menu of earlier pages, the edge
    /// swipe or a key. Reports the tab and its pages over the root, a turn later.
    pub fn on_stack(
        &self,
        handler: impl Fn(&SharedString, &[SharedString], &mut Window, &mut App) + 'static,
    ) {
        self.0.on_stack(Rc::new(handler));
    }

    /// The search tab's text, a turn after each change; leaving search sends an empty query.
    pub fn on_search(&self, handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static) {
        self.0.on_search(Rc::new(handler));
    }

    /// iOS only: what runs now, above the tab bar. Changing only its handler keeps its views.
    pub fn set_accessory(&self, accessory: Option<TabAccessory>) {
        self.0.set_accessory(accessory.as_ref());
    }

    /// iOS only: the tab bar shrinks as a page scrolls down, as Music's does. On by default.
    pub fn set_minimizes_on_scroll(&self, minimizes: bool) {
        self.0.set_minimizes(minimizes);
    }

    /// Where page content starts below the bar and ends above the tab bar, once a page has
    /// been shown.
    pub(crate) fn insets(&self) -> Option<(Pixels, Pixels)> {
        self.0.insets().map(|(top, bottom)| (px(top), px(bottom)))
    }
}

/// The outermost scroll of the page painting now moves its bar's large title and the tab bar.
pub(crate) fn page_scrolls(window: &Window, cx: &App, scroll: &UIScrollView) {
    let Some(page) = PAINTING.with_borrow(Clone::clone) else {
        return;
    };
    if let Some(navigation) = NativeNavigation::get(window, cx) {
        navigation.0.page_scrolls(&page.tab, &page.key, scroll);
    }
}

/// The view of the page painting now: UIKit gives a bar's scroll edge effect only to a content
/// scroll view inside its page's view, so the page's outermost list is hosted there.
pub(crate) fn page_view(window: &Window, cx: &App) -> Option<Retained<UIView>> {
    let page = PAINTING.with_borrow(Clone::clone)?;
    NativeNavigation::get(window, cx)?
        .0
        .page_view(&page.tab, &page.key)
}

pub(crate) fn insets(window: &Window, cx: &App) -> Option<(Pixels, Pixels)> {
    NativeNavigation::get(window, cx)?.insets()
}

pub(crate) fn is_installed(window: &Window, cx: &App) -> bool {
    NativeNavigation::get(window, cx).is_some()
}

/// The page painting now, if any, lets its outermost scroll at `bounds` run under the bars.
pub(crate) fn under_bars(window: &Window, cx: &App, bounds: Bounds<Pixels>) -> Option<UnderBars> {
    PAINTING.with_borrow(Option::is_some).then_some(())?;
    let (top, bottom) = insets(window, cx)?;
    Some(UnderBars::reach(
        bounds,
        window.viewport_size().height,
        top,
        bottom,
    ))
}

impl NativePages {
    fn render(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let empty = || div().size_full().into_any_element();
        let Some(navigation) = NativeNavigation::get(window, cx) else {
            return empty();
        };
        let Some((tab, visible, reduced)) = navigation.0.step(window) else {
            return empty();
        };
        let depth = |key: &SharedString| {
            navigation
                .0
                .tab(&tab)
                .map_or(0, |state| state.navigator.borrow().depth_of(key))
        };
        let page = |key: SharedString, window: &mut Window, cx: &mut App| {
            let page = PageRef {
                tab: tab.clone(),
                depth: depth(&key),
                key,
            };
            let id = ElementId::Name(format!("pelage-page:{}:{}", page.tab, page.key).into());
            let child = (self.content)(&page, window, cx);
            div()
                .id(id)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(tokens::window_background())
                .child(PageScope { page, child })
        };
        let width: f32 = window.viewport_size().width.into();
        let sign = if navigation.0.is_rtl() { -1. } else { 1. };
        let shown = visible.shown;
        let mut layers = div().relative().size_full().overflow_hidden();
        if let Some(under) = visible.under.clone() {
            let under = page(under, window, cx);
            layers = if reduced {
                layers.child(under)
            } else {
                layers.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(-sign * PARALLAX * width * shown))
                        .size_full()
                        .child(under)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .bg(Hsla::black().opacity(DIM * shown)),
                        ),
                )
            };
        }
        let top = page(visible.top.clone(), window, cx);
        layers = if visible.under.is_none() {
            layers.child(top)
        } else if reduced {
            layers.child(native_opacity(
                shown,
                div().absolute().size_full().child(top),
            ))
        } else {
            layers.child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(sign * width * (1. - shown)))
                    .size_full()
                    .child(top),
            )
        };
        layers.into_any_element()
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
            let modifiers = keystroke.modifiers;
            let back = (keystroke.key == "[" && modifiers.platform && !modifiers.shift)
                || (keystroke.key == "escape"
                    && !modifiers.modified()
                    && window.focused(cx).is_none());
            if !back {
                return;
            }
            if let Some(navigation) = NativeNavigation::get(window, cx) {
                navigation.back();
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

/// One page's content, painted with the page known to its bar and its scroll.
struct PageScope {
    page: PageRef,
    child: AnyElement,
}

impl PageScope {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let outer = PAINTING.replace(Some(self.page.clone()));
        self.child.paint(window, cx);
        PAINTING.set(outer);
    }
}

wrapper_element!(PageScope);

impl NativePage {
    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
        let Some(page) = PAINTING.with_borrow(Clone::clone) else {
            return;
        };
        if let Some(navigation) = NativeNavigation::get(window, cx) {
            navigation.0.apply_bar(&page.tab, &page.key, &self.bar);
        }
    }
}

wrapper_element!(NativePage);
