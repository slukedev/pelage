//! A platform view the app builds itself, hosted like the built-in controls.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gpui::{
    AnyElement, App, AsyncWindowContext, ElementId, InteractiveElement, IntoElement, ParentElement,
    Refineable, StyleRefinement, Styled, Window, div,
};

use crate::core::value::{Layer, NativeHandler, NativeValue};

/// The view type the platform hosts: an `NSView` on macOS, a `UIView` on iOS, a WinUI
/// `UIElement` on Windows. Where nothing is hosted (Linux composes every control, and on
/// Android controls are Compose nodes in Kotlin) it is [`NoView`], which cannot be made, and
/// a [`NativeView`] draws its fallback.
#[cfg(target_os = "macos")]
pub type PlatformView = objc2::rc::Retained<objc2_app_kit::NSView>;
#[cfg(target_os = "ios")]
pub type PlatformView = objc2::rc::Retained<objc2_ui_kit::UIView>;
#[cfg(target_os = "windows")]
pub type PlatformView = winui::bindings::UIElement;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
pub type PlatformView = NoView;

/// No platform view exists here.
#[derive(Debug)]
pub enum NoView {}

/// Hands events from the platform view to the app's [`NativeView::on_event`] handler.
///
/// Call [`emit`](Self::emit) from the view's own callbacks (a target-action, a delegate, a
/// WinUI event). The handler runs a turn later, never inside the platform callback, so it can
/// update GPUI state freely. Events from a view that is no longer rendered are dropped.
#[derive(Clone)]
pub struct ViewEvents {
    cx: AsyncWindowContext,
    handler: Weak<RefCell<Option<NativeHandler>>>,
}

impl ViewEvents {
    pub fn emit(&self, value: NativeValue) {
        let handler = self.handler.clone();
        self.cx
            .spawn(async move |cx| {
                let Some(handler) = handler.upgrade().and_then(|cell| cell.borrow().clone()) else {
                    return;
                };
                let _ = cx.update(|window, cx| handler(value, window, cx));
            })
            .detach();
    }
}

type Create<P> = Rc<dyn Fn(&P, &ViewEvents) -> PlatformView>;
type Update<P> = Rc<dyn Fn(&PlatformView, &P)>;

/// A view the app makes with the platform's own toolkit, laid out by GPUI, clipped to the
/// content around it, stacked in paint order, linked into the keyboard's Tab order and removed
/// when a frame passes without it, exactly as the built-in controls are.
///
/// `props` is what the view shows. [`create`](Self::create) makes the view once per key;
/// [`update`](Self::update) applies `props` right after it is made and again only when they
/// differ from the last ones applied. Both run on the UI thread, during paint: they set the
/// view's properties and nothing else. The view never leaves the UI thread.
///
/// Give it a size: a platform view does not measure itself. It fills its parent by default.
///
/// ```ignore
/// let map = native_view("map", region).h(px(240.)).fallback(map_placeholder);
/// #[cfg(target_os = "macos")]
/// let map = map
///     .create(|_, _| make_map_view())
///     .update(|view, region| set_region(view, region));
/// ```
pub struct NativeView<P> {
    id: ElementId,
    props: P,
    style: StyleRefinement,
    layer: Layer,
    create: Option<Create<P>>,
    update: Option<Update<P>>,
    on_event: Option<NativeHandler>,
    fallback: Option<Box<dyn FnOnce(&P) -> AnyElement>>,
}

pub fn native_view<P: PartialEq + Clone + 'static>(
    id: impl Into<ElementId>,
    props: P,
) -> NativeView<P> {
    NativeView {
        id: id.into(),
        props,
        style: StyleRefinement::default(),
        layer: Layer::Above,
        create: None,
        update: None,
        on_event: None,
        fallback: None,
    }
    .size_full()
}

impl<P: PartialEq + Clone + 'static> NativeView<P> {
    /// Makes the view. It is not shown until it is laid out, and `update` runs right after.
    pub fn create(mut self, create: impl Fn(&P, &ViewEvents) -> PlatformView + 'static) -> Self {
        self.create = Some(Rc::new(create));
        self
    }

    /// Applies `props` to the view: after `create`, then whenever `props` change.
    pub fn update(mut self, update: impl Fn(&PlatformView, &P) + 'static) -> Self {
        self.update = Some(Rc::new(update));
        self
    }

    /// Receives what the view [`emit`](ViewEvents::emit)s, a turn after it does.
    pub fn on_event(
        mut self,
        handler: impl Fn(&NativeValue, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_event = Some(Rc::new(move |value, window, cx| {
            handler(&value, window, cx)
        }));
        self
    }

    /// Drawn from `props` instead where no view is hosted: on Linux and Android, or on a
    /// platform this view has no `create` for. Build it from [`kit`](crate::kit) so it still
    /// looks native there.
    pub fn fallback<E: IntoElement>(mut self, fallback: impl FnOnce(&P) -> E + 'static) -> Self {
        self.fallback = Some(Box::new(move |props| fallback(props).into_any_element()));
        self
    }

    /// [`Layer::Below`] puts the view beneath GPUI's content, which draws over it; such a view
    /// receives no input. Above by default.
    pub fn layer(mut self, layer: Layer) -> Self {
        self.layer = layer;
        self
    }

    fn into_fallback(self) -> AnyElement {
        let mut container = div().id(self.id);
        container.style().refine(&self.style);
        let props = self.props;
        container
            .children(self.fallback.map(|fallback| fallback(&props)))
            .into_any_element()
    }
}

impl<P> Styled for NativeView<P> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<P: PartialEq + Clone + 'static> IntoElement for NativeView<P> {
    type Element = AnyElement;

    fn into_element(self) -> AnyElement {
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
        if let Some(create) = self.create.clone() {
            return hosted::HostedView {
                id: self.id,
                props: self.props,
                style: self.style,
                layer: self.layer,
                create,
                update: self.update,
                on_event: self.on_event,
            }
            .into_any_element();
        }
        self.into_fallback()
    }
}

/// What a hosted view remembers between frames: the view it last placed and the props it last
/// applied to it.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", test))]
struct Mounted<P, V> {
    view: Option<V>,
    applied: Option<P>,
    #[cfg_attr(test, allow(dead_code))]
    handler: Rc<RefCell<Option<NativeHandler>>>,
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", test))]
impl<P, V> Default for Mounted<P, V> {
    fn default() -> Self {
        Self {
            view: None,
            applied: None,
            handler: Rc::default(),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", test))]
impl<P: PartialEq + Clone, V> Mounted<P, V> {
    /// Whether `view`, placed this frame, needs `props` applied: it was just made (or made
    /// again, after a move to another layer), or the props changed since the last update.
    fn needs_update(&mut self, view: V, props: &P, same: impl Fn(&V, &V) -> bool) -> bool {
        let fresh = !self.view.as_ref().is_some_and(|held| same(held, &view));
        let changed = self.applied.as_ref() != Some(props);
        self.view = Some(view);
        if fresh || changed {
            self.applied = Some(props.clone());
        }
        fresh || changed
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
mod hosted {
    use gpui::{
        App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
        LayoutId, Pixels, Refineable, Style, StyleRefinement, Window,
    };

    use super::{Create, Mounted, PlatformView, Update, ViewEvents};
    use crate::core::value::{Layer, NativeHandler};
    use crate::platform::kit::{place_view, same_view};

    pub(super) struct HostedView<P> {
        pub id: ElementId,
        pub props: P,
        pub style: StyleRefinement,
        pub layer: Layer,
        pub create: Create<P>,
        pub update: Option<Update<P>>,
        pub on_event: Option<NativeHandler>,
    }

    impl<P: PartialEq + Clone + 'static> Element for HostedView<P> {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            Some(self.id.clone())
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
        ) -> (LayoutId, ()) {
            let mut style = Style::default();
            style.refine(&self.style);
            (window.request_layout(style, [], cx), ())
        }

        fn prepaint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut (),
            _: &mut Window,
            _: &mut App,
        ) {
        }

        fn paint(
            &mut self,
            id: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            bounds: Bounds<Pixels>,
            _: &mut (),
            _: &mut (),
            window: &mut Window,
            cx: &mut App,
        ) {
            let id = id.expect("a hosted view always has an ElementId");
            let mask = window.content_mask().bounds;
            window.with_element_state::<Mounted<P, PlatformView>, _>(id, |mounted, window| {
                let mut mounted = mounted.unwrap_or_default();
                *mounted.handler.borrow_mut() = self.on_event.clone();
                let events = ViewEvents {
                    cx: window.to_async(cx),
                    handler: std::rc::Rc::downgrade(&mounted.handler),
                };
                let (create, props) = (&self.create, &self.props);
                let placed = place_view(id, bounds, mask, self.layer, window, cx, &mut || {
                    create(props, &events)
                });
                if let Some(view) = placed {
                    if mounted.needs_update(view.clone(), props, same_view) {
                        if let Some(update) = &self.update {
                            update(&view, props);
                        }
                    }
                }
                ((), mounted)
            });
        }
    }

    impl<P: PartialEq + Clone + 'static> IntoElement for HostedView<P> {
        type Element = Self;

        fn into_element(self) -> Self {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: &Rc<()>, b: &Rc<()>) -> bool {
        Rc::ptr_eq(a, b)
    }

    #[test]
    fn a_new_view_gets_its_props_even_when_they_did_not_change() {
        let mut mounted = Mounted::<u32, Rc<()>>::default();
        let first = Rc::new(());
        assert!(mounted.needs_update(first.clone(), &1, same));
        assert!(!mounted.needs_update(first, &1, same));
        assert!(mounted.needs_update(Rc::new(()), &1, same));
    }

    #[test]
    fn only_changed_props_are_applied_again() {
        let mut mounted = Mounted::<u32, Rc<()>>::default();
        let view = Rc::new(());
        assert!(mounted.needs_update(view.clone(), &1, same));
        assert!(mounted.needs_update(view.clone(), &2, same));
        assert!(!mounted.needs_update(view.clone(), &2, same));
        assert!(mounted.needs_update(view, &1, same));
    }
}
