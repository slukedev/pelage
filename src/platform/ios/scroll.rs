//! A real `UIScrollView` moves GPUI-drawn content. Its pan gesture recognizer is moved onto the
//! GPUI view, the documented way to let a scroll view take pans over content it does not contain,
//! so a pan that starts on GPUI's pixels or on a hosted control scrolls, and touch-down, tracking,
//! deceleration, the rubber band, the bounce and the status bar tap are UIKit's own. GPUI draws
//! the content at UIKit's offset: `ScrollHandle` takes the part within the content, a translation
//! the rubber band past an edge. The scroll view itself is empty and clear, above the content so
//! its indicators show, and passes every touch through. A pull to refresh is the scroll view's own
//! `UIRefreshControl`, its spinner in the gap the rubber band opens above the content.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use block2::RcBlock;
use gpui::{
    AnyElement, App, AsyncWindowContext, Axis, Bounds, ContentMask, DispatchPhase, Edges, Element,
    ElementId, EntityId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement,
    LayoutId, Pixels, Point, ScrollWheelEvent, Style, TouchDragEvent, TouchPhase, Window, point,
    prelude::*, px, size,
};
use objc2::rc::{Retained, Weak as ObjcWeak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject};
use objc2_ui_kit::{
    UIAction, UIControlEvents, UIEdgeInsets, UIEvent, UIGestureRecognizer,
    UIGestureRecognizerDelegate, UIRefreshControl, UIResponder, UIScrollView, UIScrollViewDelegate,
    UITouch, UIView,
};

use crate::controls::scroll::{Content, NativeScroll, scrolling_div};
use crate::core::scroll::{self, Candidate, ScrollAxes};
use crate::core::value::{Layer, element_key};
use crate::platform::ios::host::{NativeHost, defer, restack_generation};
use crate::platform::ios::plan::{Pull, refresh_spins};
use crate::platform::ios::uikit::{gpui_view, guard};

thread_local! {
    /// Every live scroll, for deciding which one a pan belongs to.
    static LIVE: RefCell<Vec<Weak<Shared>>> = const { RefCell::new(Vec::new()) };
    /// How many scrolls enclose the one painting now.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Whether content painting now scrolls itself, so the scroll around it yields.
    static CLAIMED: Cell<bool> = const { Cell::new(false) };
}

/// Called while painting content that scrolls itself, such as a form's list: the enclosing
/// scroll, if any, stops scrolling and hands it the status bar tap.
pub(crate) fn yield_to_inner() {
    if DEPTH.get() > 0 {
        CLAIMED.set(true);
    }
}

/// Whether the content painting now sits inside a scroll.
pub(crate) fn is_nested() -> bool {
    DEPTH.get() > 0
}

type RefreshHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// One scroll's state, shared by its GPUI element and its UIKit views.
struct Shared {
    handle: RefCell<gpui::ScrollHandle>,
    axes: Cell<ScrollAxes>,
    scrolls_to_top: Cell<bool>,
    depth: Cell<usize>,
    /// The visible part of the scroll, in the GPUI view's coordinates.
    frame: Cell<Bounds<Pixels>>,
    /// The adjusted content insets the content was last padded by.
    insets: Cell<Edges<f64>>,
    /// The offset this element left in the handle; anything else there was set by the app.
    written: Cell<Option<Point<Pixels>>>,
    /// An offset the app or GPUI chose, for the scroll view to adopt.
    push: Cell<Option<Point<Pixels>>>,
    proxy: RefCell<Option<Retained<Proxy>>>,
    wake: RefCell<Option<(AsyncWindowContext, EntityId)>>,
    wake_pending: Cell<bool>,
    painting: Cell<bool>,
    /// Whether the latest touch landed on GPUI's pixels rather than on a hosted view.
    touch_on_gpui: Cell<bool>,
    /// For a touch on GPUI's pixels: whether it landed on this scroll's content unclaimed.
    gpui_allows: Cell<Option<bool>>,
    /// The hosted UIKit scroll view the latest touch landed in, if any.
    hosted_scroller: RefCell<ObjcWeak<UIScrollView>>,
    /// The hosted scroll views over this one, as of a restack generation and this one's frame.
    inner: RefCell<Option<InnerScrollers>>,
    /// The app's latest refresh handler; `None` takes the refresh control away.
    on_refresh: RefCell<Option<RefreshHandler>>,
    pull: Cell<Pull>,
}

struct InnerScrollers {
    generation: u64,
    frame: [u64; 4],
    views: Vec<ObjcWeak<UIScrollView>>,
}

impl Shared {
    fn new(handle: gpui::ScrollHandle) -> Rc<Self> {
        let shared = Rc::new(Self {
            handle: RefCell::new(handle),
            axes: Cell::new(ScrollAxes::VERTICAL),
            scrolls_to_top: Cell::new(true),
            depth: Cell::new(0),
            frame: Cell::new(Bounds::default()),
            insets: Cell::new(Edges::default()),
            written: Cell::new(None),
            push: Cell::new(None),
            proxy: RefCell::new(None),
            wake: RefCell::new(None),
            wake_pending: Cell::new(false),
            painting: Cell::new(false),
            touch_on_gpui: Cell::new(false),
            gpui_allows: Cell::new(None),
            inner: RefCell::new(None),
            hosted_scroller: RefCell::new(ObjcWeak::default()),
            on_refresh: RefCell::new(None),
            pull: Cell::new(Pull::Idle),
        });
        LIVE.with_borrow_mut(|live| {
            live.retain(|scroll| scroll.strong_count() > 0);
            live.push(Rc::downgrade(&shared));
        });
        shared
    }

    /// UIKit moved the content: draw the next frame. Never re-enters GPUI; it runs a turn later.
    fn wake(self: &Rc<Self>) {
        if self.painting.get() || self.wake_pending.replace(true) {
            return;
        }
        let Some((cx, view)) = self.wake.try_borrow().ok().and_then(|wake| wake.clone()) else {
            self.wake_pending.set(false);
            return;
        };
        let shared = Rc::downgrade(self);
        cx.spawn(async move |cx| {
            if let Some(shared) = shared.upgrade() {
                shared.wake_pending.set(false);
            }
            let _ = cx.update(|_, cx| cx.notify(view));
        })
        .detach();
    }

    /// Whether this scroll takes a pan that started at `at` and moved by `translation`.
    fn takes_pan(&self, at: Point<Pixels>, translation: Point<f64>) -> bool {
        if !self.frame.get().contains(&at) {
            return false;
        }
        if self.touch_on_gpui.get() && self.gpui_allows.get() == Some(false) {
            return false;
        }
        let axis = scroll::pan_axis(translation);
        let mut candidates = Vec::new();
        let mut mine = None;
        LIVE.with_borrow(|live| {
            for scroll in live.iter().filter_map(Weak::upgrade) {
                if !scroll.frame.get().contains(&at) || !scroll.on_screen() {
                    continue;
                }
                if std::ptr::eq(Rc::as_ptr(&scroll), self) {
                    mine = Some(candidates.len());
                }
                candidates.push(Candidate {
                    depth: scroll.depth.get(),
                    axes: scroll.axes.get(),
                });
            }
        });
        mine.is_some() && scroll::pan_owner(&candidates, axis) == mine
    }

    /// The refresh control fired: its spinner keeps going until the app's handler has run, a
    /// turn later, and the frame after it says whether it is still refreshing.
    fn pulled(self: &Rc<Self>) {
        let Some((cx, view)) = self.wake.try_borrow().ok().and_then(|wake| wake.clone()) else {
            return;
        };
        self.pull.set(Pull::Pulled);
        let shared = Rc::downgrade(self);
        defer(&cx, move |window, cx| {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let handler = shared.on_refresh.borrow().clone();
            if let Some(handler) = handler {
                handler(window, cx);
            }
            if shared.pull.get() == Pull::Pulled {
                shared.pull.set(Pull::Answered);
            }
            cx.notify(view);
        });
    }

    fn on_screen(&self) -> bool {
        self.proxy
            .try_borrow()
            .ok()
            .and_then(|proxy| proxy.as_ref().map(|proxy| proxy.window().is_some()))
            .unwrap_or(false)
    }
}

struct ProxyIvars {
    shared: Weak<Shared>,
    gpui: ObjcWeak<UIView>,
    delegate: Retained<ScrollDelegate>,
}

define_class!(
    /// The scroll view: empty, clear and above the content it scrolls, so only its indicators
    /// show. Its pan gesture recognizer lives on the GPUI view while it is in a window.
    #[unsafe(super(UIScrollView, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGScrollProxy"]
    #[ivars = ProxyIvars]
    struct Proxy;

    impl Proxy {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }

        #[unsafe(method(didMoveToWindow))]
        fn did_move_to_window(&self) {
            // SAFETY: UIView's `didMoveToWindow` takes no arguments and returns nothing.
            let _: () = unsafe { msg_send![super(self), didMoveToWindow] };
            guard(|| self.attach_pan());
        }

        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            // SAFETY: forwards UIKit's own argument to UIScrollView's implementation.
            let uikit = || -> bool { unsafe { msg_send![super(self), gestureRecognizerShouldBegin: gesture] } };
            guard(|| {
                if !self.is_pan(gesture) {
                    return uikit();
                }
                self.takes_pan(gesture) && uikit()
            })
        }
    }

    unsafe impl NSObjectProtocol for Proxy {}

    unsafe impl UIGestureRecognizerDelegate for Proxy {
        /// A hosted scroll view inside this one, such as a form's list, waits for this pan to
        /// decline before taking it: this one declines whenever the inner one has content to
        /// scroll that way, and takes pans the inner one could only bounce.
        #[unsafe(method(gestureRecognizer:shouldBeRequiredToFailByGestureRecognizer:))]
        fn should_be_required_to_fail(
            &self,
            gesture: &UIGestureRecognizer,
            other: &UIGestureRecognizer,
        ) -> bool {
            let uikit = || -> bool {
                let selector = sel!(gestureRecognizer:shouldBeRequiredToFailByGestureRecognizer:);
                if UIScrollView::class().instance_method(selector).is_none() {
                    return false;
                }
                // SAFETY: UIScrollView implements this delegate method, checked above.
                unsafe {
                    msg_send![
                        super(self),
                        gestureRecognizer: gesture,
                        shouldBeRequiredToFailByGestureRecognizer: other
                    ]
                }
            };
            guard(|| {
                let inner = self.is_pan(gesture)
                    && other.view().is_some_and(|view| {
                        !view.isKindOfClass(Proxy::class())
                            && view.isKindOfClass(UIScrollView::class())
                            && hosted_inside(self).iter().any(|inner| {
                                std::ptr::eq::<UIView>(&***inner, &*view)
                            })
                    });
                inner || uikit()
            })
        }

        #[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
        fn should_receive_touch(&self, gesture: &UIGestureRecognizer, touch: &UITouch) -> bool {
            let uikit = || -> bool {
                if UIScrollView::class()
                    .instance_method(sel!(gestureRecognizer:shouldReceiveTouch:))
                    .is_none()
                {
                    return true;
                }
                // SAFETY: UIScrollView implements this delegate method, checked above.
                unsafe { msg_send![super(self), gestureRecognizer: gesture, shouldReceiveTouch: touch] }
            };
            guard(|| {
                let shared = self.ivars().shared.upgrade().filter(|_| self.is_pan(gesture));
                if let (Some(shared), Some(gpui), Some(view)) =
                    (shared, self.ivars().gpui.load(), touch.view())
                {
                    if self.covered_by(&view, &gpui) {
                        return false;
                    }
                    let on_gpui = std::ptr::eq(&*view, &*gpui);
                    shared.touch_on_gpui.set(on_gpui);
                    shared.gpui_allows.set(None);
                    *shared.hosted_scroller.borrow_mut() = hosted_scroller(&view, &gpui)
                        .map(|scroller| ObjcWeak::from_retained(&scroller))
                        .unwrap_or_default();
                    // GPUI keeps its touch, so scroll containers it draws inside this one keep
                    // scrolling the way they always have; a hosted control loses its touch to the
                    // scroll as it does in any UIKit scroll view.
                    gesture.setCancelsTouchesInView(!on_gpui);
                }
                uikit()
            })
        }
    }
);

impl Proxy {
    fn new(mtm: MainThreadMarker, shared: &Rc<Shared>, gpui: &UIView) -> Retained<Self> {
        let delegate = ScrollDelegate::new(mtm, Rc::downgrade(shared));
        let this = Self::alloc(mtm).set_ivars(ProxyIvars {
            shared: Rc::downgrade(shared),
            gpui: ObjcWeak::new(gpui),
            delegate,
        });
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        let this: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: objc2_core_foundation::CGRect::default()]
        };
        // SAFETY: the proxy keeps its delegate alive in its ivars for as long as it lives.
        unsafe {
            this.setDelegate(Some(ProtocolObject::from_ref(&*this.ivars().delegate)));
        }
        this.setBackgroundColor(None);
        this.setDirectionalLockEnabled(true);
        this.setKeyboardDismissMode(objc2_ui_kit::UIScrollViewKeyboardDismissMode::Interactive);
        this
    }

    fn is_pan(&self, gesture: &UIGestureRecognizer) -> bool {
        let pan = self.panGestureRecognizer();
        std::ptr::eq(gesture, &**pan as &UIGestureRecognizer)
    }

    fn takes_pan(&self, gesture: &UIGestureRecognizer) -> bool {
        let (Some(shared), Some(gpui)) = (self.ivars().shared.upgrade(), self.ivars().gpui.load())
        else {
            return false;
        };
        let at = gesture.locationInView(Some(&gpui));
        let translation = self.panGestureRecognizer().translationInView(Some(&gpui));
        let axis = scroll::pan_axis(point(translation.x, translation.y));
        let hosted = shared.hosted_scroller.borrow().load();
        if hosted.is_some_and(|scroller| scrolls_along(&scroller, axis)) {
            return false;
        }
        shared.takes_pan(
            point(px(at.x as f32), px(at.y as f32)),
            point(translation.x, translation.y),
        )
    }

    /// Whether `view`, a view under the GPUI view, is stacked above this scroll view: a hosted
    /// view placed after it, such as a bar floating over the content, keeps its own touches.
    fn covered_by(&self, view: &UIView, gpui: &UIView) -> bool {
        let lineage = |from: &UIView| {
            let mut chain = vec![from.retain()];
            while let Some(parent) = chain.last().and_then(|view| view.superview()) {
                let done = std::ptr::eq(&*parent, gpui);
                chain.push(parent);
                if done {
                    break;
                }
            }
            chain
        };
        let mine = lineage(self);
        let theirs = lineage(view);
        for (depth, ancestor) in theirs.iter().enumerate().skip(1) {
            let Some(at) = mine
                .iter()
                .position(|seen| std::ptr::eq(&**seen, &**ancestor))
            else {
                continue;
            };
            if at == 0 {
                return false;
            }
            let siblings = ancestor.subviews();
            let index = |child: &UIView| siblings.indexOfObject(child);
            return index(&theirs[depth - 1]) > index(&mine[at - 1]);
        }
        false
    }

    /// The pan recognizer follows the proxy into and out of a window.
    fn attach_pan(&self) {
        let Some(gpui) = self.ivars().gpui.load() else {
            return;
        };
        let pan = self.panGestureRecognizer();
        let on_gpui = pan.view().is_some_and(|view| std::ptr::eq(&*view, &*gpui));
        if self.window().is_some() {
            if !on_gpui {
                gpui.addGestureRecognizer(&pan);
            }
        } else if on_gpui {
            gpui.removeGestureRecognizer(&pan);
        }
    }
}

/// The UIKit scroll view a touch on a hosted view lands in, such as a hosted list or text view:
/// it scrolls its own content, so a pan it can take is its own, as in nested UIKit scroll views.
fn hosted_scroller(view: &UIView, gpui: &UIView) -> Option<Retained<UIScrollView>> {
    let mut at = Some(view.retain());
    while let Some(view) = at {
        if std::ptr::eq(&*view, gpui) {
            return None;
        }
        if !view.isKindOfClass(Proxy::class()) {
            if let Ok(scroller) = view.clone().downcast::<UIScrollView>() {
                return Some(scroller);
            }
        }
        at = view.superview();
    }
    None
}

/// Whether a hosted scroll view has more content along `axis` than it shows. One that only
/// bounces, such as a list sized to fit all its rows, leaves the pan to the scroll around it.
fn scrolls_along(scroller: &UIScrollView, axis: Axis) -> bool {
    if !scroller.isScrollEnabled() || scroller.isHidden() {
        return false;
    }
    let (size, bounds, inset) = (
        scroller.contentSize(),
        scroller.bounds().size,
        scroller.adjustedContentInset(),
    );
    match axis {
        Axis::Vertical => size.height + inset.top + inset.bottom > bounds.height + 0.5,
        Axis::Horizontal => size.width + inset.left + inset.right > bounds.width + 0.5,
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGScrollDelegate"]
    #[ivars = Weak<Shared>]
    struct ScrollDelegate;

    unsafe impl NSObjectProtocol for ScrollDelegate {}

    unsafe impl UIScrollViewDelegate for ScrollDelegate {
        #[unsafe(method(scrollViewDidScroll:))]
        fn did_scroll(&self, _: &UIScrollView) {
            guard(|| {
                if let Some(shared) = self.ivars().upgrade() {
                    shared.wake();
                }
            });
        }

        #[unsafe(method(scrollViewShouldScrollToTop:))]
        fn should_scroll_to_top(&self, _: &UIScrollView) -> bool {
            guard(|| {
                self.ivars()
                    .upgrade()
                    .is_some_and(|shared| shared.scrolls_to_top.get())
            })
        }
    }
);

impl ScrollDelegate {
    fn new(mtm: MainThreadMarker, shared: Weak<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: NSObject's `init`.
        unsafe { msg_send![super(this), init] }
    }
}

pub struct ScrollElement {
    scroll: NativeScroll,
}

impl IntoElement for NativeScroll {
    type Element = ScrollElement;

    fn into_element(self) -> ScrollElement {
        ScrollElement { scroll: self }
    }
}

pub struct Layout {
    shared: Rc<Shared>,
    child: AnyElement,
    /// Whether the content is padded by the scroll view's insets.
    padded: bool,
    /// Painted behind the content: the builder's background, border and corners.
    style: Style,
}

pub struct Prepaint {
    hitbox: Hitbox,
}

impl Element for ScrollElement {
    type RequestLayoutState = Layout;
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        Some(self.scroll.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Layout) {
        let scroll = &mut self.scroll;
        let shared = window.with_element_state(
            id.expect("a native scroll has an id"),
            |state: Option<Rc<Shared>>, _| {
                let shared = state.unwrap_or_else(|| Shared::new(scroll.handle.clone()));
                (shared.clone(), shared)
            },
        );
        *shared.handle.borrow_mut() = scroll.handle.clone();
        shared.axes.set(scroll.axes);
        shared
            .scrolls_to_top
            .set(scroll.scrolls_to_top_or_default());
        *shared.on_refresh.borrow_mut() = scroll.on_refresh.take();
        let content = std::mem::replace(&mut scroll.content, Content::Children(Vec::new()));
        let padded = matches!(content, Content::Children(_));
        let mut child = match content {
            Content::Children(children) => {
                let insets = shared.insets.get();
                scrolling_div(&scroll.handle, scroll.axes)
                    .pt(px(insets.top as f32))
                    .pr(px(insets.right as f32))
                    .pb(px(insets.bottom as f32))
                    .pl(px(insets.left as f32))
                    .children(children)
                    .into_any_element()
            }
            Content::Container(container) => container,
        };
        let child_layout = child.request_layout(window, cx);
        let mut style = Style::default();
        style.refine(&scroll.style);
        let layout = window.request_layout(style.clone(), [child_layout], cx);
        (
            layout,
            Layout {
                shared,
                child,
                padded,
                style,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Layout,
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let shared = &layout.shared;
        shared.wake_pending.set(false);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let handle = shared.handle.borrow().clone();
        let current = handle.offset();
        let mut overscroll = Point::default();
        let mut set = current;
        let proxy = shared.proxy.borrow().clone();
        match (shared.written.get(), proxy) {
            (Some(written), _) if written != current => shared.push.set(Some(current)),
            (_, Some(proxy)) => {
                let placement = scroll::place(
                    to_point(shown_offset(&proxy)),
                    to_edges(proxy.adjustedContentInset()),
                    to_f64(handle.max_offset()),
                );
                set = point(px(placement.offset.x as f32), px(placement.offset.y as f32));
                if set != current {
                    handle.set_offset(set);
                }
                overscroll = point(
                    px(placement.overscroll.x as f32),
                    px(placement.overscroll.y as f32),
                );
            }
            _ => {}
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_element_offset(overscroll, |window| layout.child.prepaint(window, cx));
        });
        let settled = handle.offset();
        if settled != set {
            shared.push.set(Some(settled));
        }
        shared.written.set(Some(settled));
        Prepaint { hitbox }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Layout,
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shared = layout.shared.clone();
        shared.painting.set(true);
        let mask = window.content_mask().bounds;
        let depth = DEPTH.get();
        shared.depth.set(depth);
        shared.frame.set(bounds.intersect(&mask));
        let view = window.current_view();
        if shared.wake.borrow().as_ref().map(|(_, held)| *held) != Some(view) {
            *shared.wake.borrow_mut() = Some((window.to_async(cx), view));
        }

        // Registered before the content's listeners, so these run after them while bubbling.
        let hitbox = prepaint.hitbox.clone();
        let listening = shared.clone();
        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble && event.phase == TouchPhase::Started {
                listening.gpui_allows.set(Some(
                    hitbox.should_handle_scroll(window) && !window.default_prevented(),
                ));
            }
        });
        // GPUI's own pan recognizer scrolls the content a few points before UIKit's takes the
        // pan, and keeps scrolling it for pans UIKit declines: the scroll view alone moves it.
        let hitbox = prepaint.hitbox.clone();
        let listening = shared.clone();
        window.on_mouse_event(move |_: &ScrollWheelEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                return;
            }
            let handle = listening.handle.borrow();
            match listening.written.get() {
                Some(written) if handle.offset() != written => handle.set_offset(written),
                _ => {}
            }
        });

        DEPTH.set(depth + 1);
        let outer_claimed = CLAIMED.replace(false);
        let child = &mut layout.child;
        layout.style.paint(bounds, window, cx, |window, cx| {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                child.paint(window, cx)
            });
        });
        let yielded = CLAIMED.replace(outer_claimed);
        DEPTH.set(depth);

        let gpui = gpui_view(window);
        let key = element_key(id);
        let proxy = NativeHost::get(window, cx).place(key, Layer::Above, bounds, mask, |mtm, _| {
            Proxy::new(mtm, &shared, &gpui)
        });
        let relayout = configure(&proxy, &shared, bounds, window, yielded);
        sync_refresh(&proxy, &shared, self.scroll.refreshing);
        let moving = proxy.isDragging()
            || proxy.isDecelerating()
            || proxy.isScrollAnimating()
            || animating(&proxy);
        if depth == 0 {
            crate::platform::ios::tabs::page_scrolls(window, cx, &proxy);
        }
        *shared.proxy.borrow_mut() = Some(proxy);
        // While UIKit moves the content, GPUI draws on its own display link and reads the offset
        // then: steadier than drawing from UIKit's callbacks. It stops the frame UIKit settles.
        if moving {
            window.request_animation_frame();
        }
        shared.painting.set(false);
        if relayout && layout.padded {
            window.request_animation_frame();
        }
    }
}

/// Brings the scroll view up to date with GPUI's layout; true when the content needs new insets.
/// `yielded`: the content holds a view that scrolls itself; while it does, this one stands aside.
fn configure(
    proxy: &Proxy,
    shared: &Shared,
    bounds: Bounds<Pixels>,
    window: &Window,
    yielded: bool,
) -> bool {
    let axes = shared.axes.get();
    if proxy.alwaysBounceVertical() != axes.vertical {
        proxy.setAlwaysBounceVertical(axes.vertical);
        proxy.setShowsVerticalScrollIndicator(axes.vertical);
    }
    if proxy.alwaysBounceHorizontal() != axes.horizontal {
        proxy.setAlwaysBounceHorizontal(axes.horizontal);
        proxy.setShowsHorizontalScrollIndicator(axes.horizontal);
    }
    // Content that scrolls itself takes over only while it has more than it shows: a list sized
    // to all its rows scrolls with the page around it.
    let inner: Vec<_> = cached_hosted_inside(proxy, shared)
        .into_iter()
        .filter(|scroller| scrolls_along(scroller, Axis::Vertical))
        .collect();
    let enabled = !(yielded && !inner.is_empty());
    if proxy.isScrollEnabled() != enabled {
        proxy.setScrollEnabled(enabled);
    }
    let inner_to_top = inner.iter().any(|scroller| scroller.scrollsToTop());
    let to_top = shared.scrolls_to_top.get() && enabled && !inner_to_top;
    if proxy.scrollsToTop() != to_top {
        proxy.setScrollsToTop(to_top);
    }

    let keyboard = scroll::keyboard_inset(
        bounds.bottom().to_f64(),
        window.fully_visible_bounds().bottom().to_f64(),
        proxy.safeAreaInsets().bottom,
    );
    // Only the bottom is ours: a refresh control may hold the top open while it spins.
    let held = proxy.contentInset();
    if held.bottom != keyboard {
        proxy.setContentInset(UIEdgeInsets {
            bottom: keyboard,
            ..held
        });
    }

    let insets = to_edges(proxy.adjustedContentInset());
    let viewport = size(bounds.size.width.to_f64(), bounds.size.height.to_f64());
    let content = scroll::content_size(
        viewport,
        to_f64(shared.handle.borrow().max_offset()),
        insets,
        axes,
    );
    let content = CGSize::new(content.width, content.height);
    if proxy.contentSize() != content {
        proxy.setContentSize(content);
    }

    let moving = proxy.isTracking() || proxy.isDecelerating() || proxy.isScrollAnimating();
    if let Some(offset) = shared.push.take().filter(|_| !moving) {
        let target = scroll::content_offset(to_f64(offset), insets);
        let target = CGPoint::new(target.x, target.y);
        if proxy.contentOffset() != target {
            proxy.setContentOffset(target);
        }
    }

    let relayout = shared.insets.get() != insets;
    shared.insets.set(insets);
    relayout
}

/// Gives the scroll view a refresh control while the app has a handler, and spins it while a pull
/// waits for the app or the app says it is refreshing.
fn sync_refresh(proxy: &Proxy, shared: &Rc<Shared>, refreshing: bool) {
    let held = proxy.refreshControl();
    if shared.on_refresh.borrow().is_none() {
        if let Some(control) = held {
            if control.isRefreshing() {
                control.endRefreshing();
            }
            proxy.setRefreshControl(None);
        }
        shared.pull.set(Pull::Idle);
        return;
    }
    let control = held.unwrap_or_else(|| {
        let mtm = MainThreadMarker::from(proxy);
        let control = UIRefreshControl::init(UIRefreshControl::alloc(mtm));
        let weak = Rc::downgrade(shared);
        let fired = RcBlock::new(move |_: NonNull<UIAction>| {
            guard(|| {
                if let Some(shared) = weak.upgrade() {
                    shared.pulled();
                }
            })
        });
        // SAFETY: the block is valid for the call, and UIKit copies it into the action.
        let action = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&fired), mtm) };
        control.addAction_forControlEvents(&action, UIControlEvents::ValueChanged);
        proxy.setRefreshControl(Some(&control));
        control
    });
    let (spins, pull) = refresh_spins(shared.pull.get(), refreshing);
    shared.pull.set(pull);
    if spins != control.isRefreshing() {
        if spins {
            control.beginRefreshing();
        } else {
            control.endRefreshing();
        }
    }
}

/// Whether Core Animation is moving the scroll view's bounds, as UIKit does when a refresh ends.
fn animating(proxy: &Proxy) -> bool {
    proxy
        .layer()
        .animationKeys()
        .is_some_and(|keys| keys.count() > 0)
}

/// The offset on screen. UIKit animates the end of a refresh with Core Animation, which moves
/// only the presentation layer: reading it there keeps GPUI's content with the spinner, where the
/// model value would jump. Without an animation the model value is current and the presentation
/// a frame behind, so it is read only then.
fn shown_offset(proxy: &Proxy) -> CGPoint {
    if !animating(proxy) {
        return proxy.contentOffset();
    }
    // SAFETY: reading a layer's presentation copy on the main thread has no other requirement.
    unsafe { proxy.layer().presentationLayer() }
        .map(|shown| shown.bounds().origin)
        .unwrap_or_else(|| proxy.contentOffset())
}

/// [`hosted_inside`], scanned again only when hosted views were restacked or this one moved.
fn cached_hosted_inside(proxy: &Proxy, shared: &Shared) -> Vec<Retained<UIScrollView>> {
    let generation = restack_generation();
    let frame = proxy.convertRect_toView(proxy.bounds(), None);
    let frame = [
        frame.origin.x.to_bits(),
        frame.origin.y.to_bits(),
        frame.size.width.to_bits(),
        frame.size.height.to_bits(),
    ];
    if let Some(held) = shared.inner.borrow().as_ref() {
        if held.generation == generation && held.frame == frame {
            return held.views.iter().filter_map(ObjcWeak::load).collect();
        }
    }
    let views = hosted_inside(proxy);
    *shared.inner.borrow_mut() = Some(InnerScrollers {
        generation,
        frame,
        views: views.iter().map(ObjcWeak::from_retained).collect(),
    });
    views
}

/// The hosted UIKit scroll views over this one's frame, such as a form's list among its content.
fn hosted_inside(proxy: &Proxy) -> Vec<Retained<UIScrollView>> {
    let Some(clip) = proxy.superview() else {
        return Vec::new();
    };
    let Some(layer) = clip.superview() else {
        return Vec::new();
    };
    let frame = proxy.convertRect_toView(proxy.bounds(), Some(&layer));
    layer
        .subviews()
        .iter()
        .filter(|slot| !std::ptr::eq(&**slot, &*clip))
        .filter_map(|slot| slot.subviews().firstObject())
        .filter(|view| !view.isKindOfClass(Proxy::class()))
        .filter_map(|view| view.downcast::<UIScrollView>().ok())
        .filter(|scroller| {
            let at = scroller.convertRect_toView(scroller.bounds(), Some(&layer));
            at.origin.x < frame.origin.x + frame.size.width
                && frame.origin.x < at.origin.x + at.size.width
                && at.origin.y < frame.origin.y + frame.size.height
                && frame.origin.y < at.origin.y + at.size.height
        })
        .collect()
}

fn to_point(point: CGPoint) -> Point<f64> {
    gpui::point(point.x, point.y)
}

fn to_f64(point: Point<Pixels>) -> Point<f64> {
    gpui::point(point.x.to_f64(), point.y.to_f64())
}

fn to_edges(insets: UIEdgeInsets) -> Edges<f64> {
    Edges {
        top: insets.top,
        right: insets.right,
        bottom: insets.bottom,
        left: insets.left,
    }
}

impl IntoElement for ScrollElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
