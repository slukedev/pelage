use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use block2::RcBlock;
use gpui::{App, AsyncWindowContext, Bounds, Pixels, Window};
use objc2::rc::{Retained, Weak as ObjcWeak};
use objc2::runtime::AnyObject;
use objc2::runtime::NSObjectProtocol;
use objc2::{ClassType, MainThreadOnly, Message, sel};
use objc2_foundation::MainThreadMarker;
use objc2_ui_kit::{
    UIAction, UIControl, UIControlEvents, UIReturnKeyType, UISearchTextField, UISegmentedControl,
    UISlider, UIStepper, UISwitch, UITextField, UIView,
};

pub(crate) use crate::core::element::{full_size, hosted_element};
use crate::core::host::{Dispatch, Edge, Host, Read, Surface};
pub use crate::core::value::{Layer, NativeDispatch, NativeHandler, NativeValue, ValueKind};
use crate::platform::ios::system::tokens;
use crate::platform::ios::uikit::{Container, gpui_view, guard, send_forwarded, to_rect};

/// Runs inside the UIKit action, while the control still holds the value the user just set.
pub type NativeRead = Read<AnyObject>;

fn reader(kind: ValueKind) -> NativeRead {
    thread_local! {
        static CACHE: [OnceCell<NativeRead>; 5] = Default::default();
    }
    CACHE.with(|cache| {
        cache[kind as usize]
            .get_or_init(|| Rc::new(move |sender| Box::new(read(kind, sender))))
            .clone()
    })
}

/// A switch, a toggled button or a segmented control reads as on or off, and as an index.
fn read(kind: ValueKind, sender: &AnyObject) -> NativeValue {
    match kind {
        ValueKind::None => NativeValue::None,
        ValueKind::Bool => NativeValue::Bool(read_on(sender)),
        ValueKind::Int => {
            if let Some(segmented) = sender.downcast_ref::<UISegmentedControl>() {
                NativeValue::Int(segmented.selectedSegmentIndex() as i64)
            } else {
                NativeValue::Int(i64::from(read_on(sender)))
            }
        }
        ValueKind::Number => {
            if let Some(slider) = sender.downcast_ref::<UISlider>() {
                NativeValue::Number(f64::from(slider.value()))
            } else if let Some(stepper) = sender.downcast_ref::<UIStepper>() {
                NativeValue::Number(stepper.value())
            } else {
                NativeValue::None
            }
        }
        ValueKind::Text => match sender.downcast_ref::<UITextField>() {
            Some(field) => {
                NativeValue::Text(field.text().map(|t| t.to_string()).unwrap_or_default())
            }
            None => NativeValue::None,
        },
    }
}

fn read_on(sender: &AnyObject) -> bool {
    if let Some(switch) = sender.downcast_ref::<UISwitch>() {
        switch.isOn()
    } else if let Some(control) = sender.downcast_ref::<UIControl>() {
        control.isSelected()
    } else {
        false
    }
}

/// Builds the `UIAction`s that carry a control's events back to GPUI.
pub struct Target {
    dispatch: Weak<Dispatch<AnyObject>>,
    cx: AsyncWindowContext,
}

impl Target {
    /// Routes events to the handler under the sender's tag, xor `channel`.
    pub fn action(&self, mtm: MainThreadMarker, channel: u64) -> Retained<UIAction> {
        self.action_with(mtm, channel, |_| {})
    }

    /// As [`Self::action`], running `before` on the sender first, inside the UIKit callback.
    pub fn action_with(
        &self,
        mtm: MainThreadMarker,
        channel: u64,
        before: impl Fn(&UIView) + 'static,
    ) -> Retained<UIAction> {
        let dispatch = self.dispatch.clone();
        let cx = self.cx.clone();
        let block = RcBlock::new(move |action: NonNull<UIAction>| {
            guard(|| {
                // SAFETY: UIKit passes the live action that is firing.
                let action = unsafe { action.as_ref() };
                let Some(sender) = action.sender() else {
                    return;
                };
                let Some(view) = sender.downcast_ref::<UIView>() else {
                    return;
                };
                before(view);
                let Some(dispatch) = dispatch.upgrade() else {
                    return;
                };
                let Some((read, handler)) = dispatch.route(view.tag() as u64 ^ channel) else {
                    return;
                };
                let value = read(&sender);
                defer(&cx, move |window, cx| handler(value, window, cx));
            })
        });
        // SAFETY: the block is valid for the call, and UIKit copies it into the action.
        unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&block), mtm) }
    }

    /// Sends a value to the handler under `tag`, a turn later: a menu row's index, chosen.
    pub fn sender(&self, tag: u64) -> Rc<dyn Fn(Box<dyn Any>)> {
        let dispatch = self.dispatch.clone();
        let cx = self.cx.clone();
        Rc::new(move |value| {
            let Some((_, handler)) = dispatch.upgrade().and_then(|d| d.route(tag)) else {
                return;
            };
            defer(&cx, move |window, cx| handler(value, window, cx));
        })
    }
}

/// Deferred a turn: UIKit can call back while GPUI already holds its `App` borrow.
pub(crate) fn defer(cx: &AsyncWindowContext, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.spawn(async move |cx| {
        let _ = cx.update(run);
    })
    .detach();
}

/// Tags `control` with its slot's key and sends `events` to the handler there.
pub fn wire(control: &UIControl, target: &Target, key: u64, events: UIControlEvents) {
    control.setTag(key as isize);
    let action = target.action(MainThreadMarker::from(control), 0);
    control.addAction_forControlEvents(&action, events);
}

thread_local! {
    /// Bumped whenever a hosted view is added, removed, restacked, shown or hidden.
    static RESTACKS: Cell<u64> = const { Cell::new(0) };
    /// Where hosted views go instead of over GPUI's view, while [`NativeHost::within`] runs.
    static PARENT: RefCell<Option<(Retained<UIView>, gpui::Point<Pixels>)>> =
        const { RefCell::new(None) };
    /// What [`NativeHost::within`] has placed in its parent so far: the bounds around them all.
    static PLACED: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    /// The view each hosted view hands focus to, in paint order: Return moves through fields.
    static NEXT: RefCell<HashMap<usize, (ObjcWeak<UIView>, ObjcWeak<UIView>)>> =
        RefCell::new(HashMap::new());
}

const NEXT_PRUNE_AT: usize = 512;

fn address(view: &UIView) -> usize {
    ptr::from_ref(view) as usize
}

/// Changes whenever the set or stacking of hosted views does, so a scan of them can be kept
/// until then.
pub(crate) fn restack_generation() -> u64 {
    RESTACKS.get()
}

/// The field Return moves to from `view`, if focus order puts one next.
pub(crate) fn next_field(view: &UIView) -> Option<Retained<UITextField>> {
    NEXT.with_borrow(|next| {
        let (from, to) = next.get(&address(view))?;
        let from = from.load()?;
        if !ptr::eq(&*from, view) {
            return None;
        }
        to.load()?.downcast::<UITextField>().ok()
    })
}

pub struct UIKitSurface {
    mtm: MainThreadMarker,
    above: Retained<UIView>,
    below: Retained<UIView>,
    terminus: Retained<UIView>,
    target: Target,
    native: Option<gpui_ios::NativeWindow>,
    /// When a hosted view last only moved.
    last_move: Cell<Option<Instant>>,
}

/// At or below this a hosted view is invisible, and VoiceOver skips it.
const VISIBLE_ALPHA: f64 = 0.01;

/// Moves closer together than this are one burst, such as views following a scroll.
const MOVE_BURST: Duration = Duration::from_millis(50);

impl UIKitSurface {
    /// A hosted view changed: present this frame with its CATransaction.
    fn changed(&self) {
        if let Some(native) = &self.native {
            native.sync_next_present();
        }
    }

    /// The set of hosted views changed: one was added, removed, restacked, shown or hidden.
    /// VoiceOver reads them again; frames that only move them never ask it to.
    fn restacked(&self) {
        RESTACKS.set(RESTACKS.get().wrapping_add(1));
        if let Some(native) = &self.native {
            native.hosted_views_changed();
        }
    }

    /// A hosted view only moved. The first frame of a burst of moves presents with the
    /// transaction; the rest present straight from the GPU, so a scroll that carries hosted
    /// views does not wait on the main thread every frame.
    fn moved(&self) {
        let now = Instant::now();
        let last = self.last_move.replace(Some(now));
        if last.is_none_or(|last| now.saturating_duration_since(last) > MOVE_BURST) {
            self.changed();
        }
    }
}

impl Surface for UIKitSurface {
    type View = Retained<UIView>;
    type Sender = AnyObject;

    fn new(window: &mut Window, cx: &mut App, dispatch: Rc<Dispatch<AnyObject>>) -> Self {
        let mtm = MainThreadMarker::new().expect("gpui runs its windows on the main thread");
        let gpui = gpui_view(window);

        let above = Container::new(mtm, gpui.bounds(), false);
        above.autoresize();
        gpui.addSubview(&above);

        let below = Container::new(mtm, gpui.frame(), false);
        below.autoresize();
        match gpui.superview() {
            Some(parent) => parent.insertSubview_belowSubview(&below, &gpui),
            None => gpui.insertSubview_atIndex(&below, 0),
        }

        let terminus = UIView::initWithFrame(UIView::alloc(mtm), Default::default());
        terminus.setHidden(true);
        above.addSubview(&terminus);

        tokens::observe(&gpui, cx);

        Self {
            mtm,
            above: Retained::into_super(above),
            below: Retained::into_super(below),
            terminus,
            target: Target {
                dispatch: Rc::downgrade(&dispatch),
                cx: window.to_async(cx),
            },
            native: gpui_ios::NativeWindow::from_window_handle(window),
            last_move: Cell::new(None),
        }
    }

    fn release(&self) {
        self.terminus.removeFromSuperview();
        self.above.removeFromSuperview();
        self.below.removeFromSuperview();
    }

    fn reader(kind: ValueKind) -> NativeRead {
        reader(kind)
    }

    fn layer(&self, layer: Layer) -> &Retained<UIView> {
        match layer {
            Layer::Above => &self.above,
            Layer::Below => &self.below,
        }
    }

    fn terminus(&self) -> &Retained<UIView> {
        &self.terminus
    }

    fn clip(&self, frame: Bounds<Pixels>) -> Retained<UIView> {
        Retained::into_super(Container::new(self.mtm, to_rect(frame), true))
    }

    fn same(a: &Retained<UIView>, b: &Retained<UIView>) -> bool {
        ptr::eq(&**a, &**b)
    }

    fn add(&self, parent: &Retained<UIView>, child: &Retained<UIView>) {
        self.restacked();
        parent.addSubview(child);
    }

    fn insert(
        &self,
        parent: &Retained<UIView>,
        child: &Retained<UIView>,
        edge: Edge,
        sibling: Option<&Retained<UIView>>,
    ) {
        self.restacked();
        match (edge, sibling) {
            (Edge::Above, Some(sibling)) => parent.insertSubview_aboveSubview(child, sibling),
            (Edge::Below, Some(sibling)) => parent.insertSubview_belowSubview(child, sibling),
            (Edge::Above, None) => {
                if child
                    .superview()
                    .is_some_and(|held| ptr::eq(&*held, &**parent))
                {
                    parent.bringSubviewToFront(child);
                } else {
                    parent.addSubview(child);
                }
            }
            (Edge::Below, None) => parent.insertSubview_atIndex(child, 0),
        }
    }

    fn remove(&self, view: &Retained<UIView>) {
        self.restacked();
        view.removeFromSuperview();
    }

    fn set_frame(&self, view: &Retained<UIView>, frame: Bounds<Pixels>) {
        let rect = to_rect(frame);
        let moved = view.frame().size == rect.size;
        if moved {
            self.moved();
        } else {
            self.changed();
        }
        view.setFrame(rect);
        let container = view.isKindOfClass(Container::class());
        // A clip that only moved still holds its control as it did: as rows follow a scroll.
        if moved && container {
            return;
        }
        let clip = if container {
            Some(view.clone())
        } else {
            view.superview()
                .filter(|parent| parent.isKindOfClass(Container::class()))
        };
        if let Some(clip) = clip {
            sync_clipping(&clip);
        }
    }

    fn set_hidden(&self, view: &Retained<UIView>, hidden: bool) {
        self.restacked();
        // A hidden field keeps the keyboard unless it gives up first responder.
        if hidden {
            view.endEditing(true);
        }
        view.setHidden(hidden);
    }

    fn set_alpha(&self, view: &Retained<UIView>, alpha: f32) {
        let alpha = f64::from(alpha);
        if (view.alpha() <= VISIBLE_ALPHA) != (alpha <= VISIBLE_ALPHA) {
            self.restacked();
        } else {
            self.changed();
        }
        view.setAlpha(alpha);
    }

    /// UIKit has no key-view loop: the order is kept for Return to walk through fields.
    fn link_focus(&self, from: &Retained<UIView>, to: Option<&Retained<UIView>>) {
        NEXT.with_borrow_mut(|next| {
            if next.len() >= NEXT_PRUNE_AT {
                next.retain(|_, (from, _)| from.load().is_some());
            }
            match to {
                Some(to) => {
                    next.insert(
                        address(from),
                        (ObjcWeak::from_retained(from), ObjcWeak::from_retained(to)),
                    );
                }
                None => {
                    next.remove(&address(from));
                }
            }
        });
        if let Some(field) = from.downcast_ref::<UITextField>() {
            sync_return_key(
                field,
                to.is_some_and(|to| to.isKindOfClass(UITextField::class())),
            );
        }
    }
}

/// A slot clips only while the content mask cuts its control: iOS 26 controls draw their glass
/// and shadows past their frames, which a clip would cut off.
fn sync_clipping(clip: &UIView) {
    let Some(control) = clip.subviews().firstObject() else {
        return;
    };
    let (inner, outer) = (control.frame(), clip.bounds());
    let whole = inner.origin.x >= 0.
        && inner.origin.y >= 0.
        && inner.origin.x + inner.size.width <= outer.size.width + 0.5
        && inner.origin.y + inner.size.height <= outer.size.height + 0.5;
    if clip.clipsToBounds() == whole {
        clip.setClipsToBounds(!whole);
    }
}

/// Search fields keep Search; others say Next when a field follows and Done at the last one.
/// Written only when the focus order changes, which is when this runs.
fn sync_return_key(field: &UITextField, field_follows: bool) {
    if field.isKindOfClass(UISearchTextField::class()) {
        return;
    }
    let key = if field_follows {
        UIReturnKeyType::Next
    } else {
        UIReturnKeyType::Done
    };
    // SAFETY: `setReturnKeyType:` takes one `UIReturnKeyType`, an `NSInteger`.
    unsafe { send_forwarded(field, sel!(setReturnKeyType:), key.0) };
}

pub type NativeHost = Host<UIKitSurface>;

impl NativeHost {
    pub fn stacking(&self, layer: Layer) -> Vec<u64> {
        self.inspect(|surface, slots| {
            surface
                .layer(layer)
                .subviews()
                .iter()
                .filter_map(|subview| slots.by_clip(&subview))
                .collect()
        })
    }

    pub fn place<V: Message + AsRef<UIView> + 'static>(
        &self,
        key: u64,
        layer: Layer,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        let parent = PARENT.with_borrow(|parent| parent.clone());
        match parent {
            // Inside a native container: its own coordinates, and only its bounds clip.
            Some((parent, origin)) => {
                let frame = parent.bounds().size;
                let local = Bounds {
                    origin: bounds.origin - origin,
                    size: bounds.size,
                };
                PLACED.set(Some(PLACED.get().map_or(local, |all| all.union(&local))));
                let whole = Bounds {
                    origin: gpui::Point::default(),
                    size: gpui::size(gpui::px(frame.width as f32), gpui::px(frame.height as f32)),
                };
                self.place_in(key, layer, Some(&parent), local, whole, new)
            }
            None => self.place_in(key, layer, None, bounds, mask, new),
        }
    }

    /// Places every view `paint` hosts inside `parent` instead of over GPUI's view, with `origin`
    /// (in window coordinates) as the parent's top left: a list cell's control moves with the
    /// cell. Returns the bounds around the views it placed there, in the parent's coordinates.
    pub(crate) fn within(
        parent: &UIView,
        origin: gpui::Point<Pixels>,
        paint: impl FnOnce(),
    ) -> Option<Bounds<Pixels>> {
        let previous = PARENT.with_borrow_mut(|held| held.replace((parent.retain(), origin)));
        let before = PLACED.replace(None);
        paint();
        let placed = PLACED.replace(before);
        PARENT.set(previous);
        placed
    }

    pub fn place_in<V: Message + AsRef<UIView> + 'static>(
        &self,
        key: u64,
        layer: Layer,
        parent: Option<&UIView>,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        let parent = parent.map(Message::retain);
        let view = self.claim(key, layer, parent.as_ref(), bounds, mask, |surface| {
            let view = new(surface.mtm, &surface.target);
            let plain = (*view).as_ref().retain();
            (view, plain)
        });
        self.record(key);
        view
    }

    /// The action builder this window's controls report through.
    pub(crate) fn with_target<R>(&self, run: impl FnOnce(&Target) -> R) -> R {
        self.inspect(|surface, _| run(&surface.target))
    }
}

pub type Slot<'a> = crate::core::element::Slot<'a, NativeHost>;

impl Slot<'_> {
    pub fn place<V: Message + AsRef<UIView> + 'static>(
        &self,
        layer: Layer,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        self.host
            .place(self.key, layer, self.bounds, self.mask, new)
    }
}
