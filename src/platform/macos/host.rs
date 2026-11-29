use std::any::Any;
use std::cell::OnceCell;
use std::ptr;
use std::rc::Rc;

use gpui::{App, AsyncWindowContext, Bounds, Pixels, Window};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSControl, NSControlSize, NSView, NSWindowOrderingMode};
use objc2_foundation::{MainThreadMarker, NSObject, NSRect, NSString};

pub(crate) use crate::core::element::full_size;
pub(crate) use crate::core::element::hosted_element;
use crate::core::host::{Dispatch, Edge, Host, Read, Surface};
pub use crate::core::value::{
    ControlSize, Layer, NativeDispatch, NativeHandler, NativeValue, ValueKind, element_key,
};
use crate::platform::macos::appkit::{
    Container, adopt_hosted_accessibility, adopt_key_path, gpui_view, to_rect,
};

impl From<ControlSize> for NSControlSize {
    fn from(size: ControlSize) -> Self {
        match size {
            ControlSize::Mini => NSControlSize::Mini,
            ControlSize::Small => NSControlSize::Small,
            ControlSize::Regular => NSControlSize::Regular,
            ControlSize::Large => NSControlSize::Large,
            ControlSize::ExtraLarge => NSControlSize::ExtraLarge,
        }
    }
}

/// Runs inside the AppKit action, while transient values such as a clicked path item still exist.
pub type NativeRead = Read<AnyObject>;

impl ValueKind {
    pub fn reader(self) -> NativeRead {
        thread_local! {
            static CACHE: [OnceCell<NativeRead>; 5] = Default::default();
        }
        CACHE.with(|cache| {
            cache[self as usize]
                .get_or_init(|| Rc::new(move |sender| self.read(sender)))
                .clone()
        })
    }

    fn read(self, sender: &AnyObject) -> Box<dyn Any> {
        let value = match self {
            ValueKind::None => NativeValue::None,
            ValueKind::Bool => {
                let raw: isize = unsafe { msg_send![sender, integerValue] };
                NativeValue::Bool(raw != 0)
            }
            ValueKind::Number => NativeValue::Number(unsafe { msg_send![sender, doubleValue] }),
            ValueKind::Int => {
                let raw: isize = unsafe { msg_send![sender, integerValue] };
                NativeValue::Int(raw as i64)
            }
            ValueKind::Text => {
                let raw: Retained<NSString> = unsafe { msg_send![sender, stringValue] };
                NativeValue::Text(raw.to_string())
            }
        };
        Box::new(value)
    }
}

pub struct TargetIvars {
    dispatch: Rc<Dispatch<AnyObject>>,
    cx: AsyncWindowContext,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGTarget"]
    #[ivars = TargetIvars]
    pub struct Target;

    impl Target {
        #[unsafe(method(ngAction:))]
        fn ng_action(&self, sender: *mut AnyObject) {
            let ivars = self.ivars();
            let tag: isize = unsafe { msg_send![sender, tag] };
            let Some((read, dispatch)) = ivars.dispatch.route(tag as u64) else {
                return;
            };
            let value = read(unsafe { &*sender });
            defer(&ivars.cx, move |window, app| dispatch(value, window, app));
        }
    }
);

impl Target {
    fn new(
        mtm: MainThreadMarker,
        dispatch: Rc<Dispatch<AnyObject>>,
        cx: AsyncWindowContext,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars { dispatch, cx });
        unsafe { msg_send![super(this), init] }
    }
}

/// Deferred a turn: AppKit can call back while gpui already holds its `App` borrow.
pub(crate) fn defer(cx: &AsyncWindowContext, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.spawn(async move |cx| {
        let _ = cx.update(run);
    })
    .detach();
}

pub fn wire(control: &NSControl, target: &Target, key: u64) {
    control.setTag(key as isize);
    unsafe {
        control.setTarget(Some(target.as_ref()));
        control.setAction(Some(sel!(ngAction:)));
    }
}

struct TerminusIvars {
    gpui: Retained<NSView>,
}

define_class!(
    /// Hands Tab focus back to GPUI's view, which never accepts first responder itself.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGKeyViewTerminus"]
    #[ivars = TerminusIvars]
    struct Terminus;

    impl Terminus {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            // `makeFirstResponder:` assigns after this returns and would overwrite a nested call.
            unsafe {
                let _: () = msg_send![
                    self,
                    performSelector: sel!(ngHandOff),
                    withObject: ptr::null::<AnyObject>(),
                    afterDelay: 0.0,
                ];
            }
            true
        }

        #[unsafe(method(ngHandOff))]
        fn hand_off(&self) {
            let Some(window) = self.window() else {
                return;
            };
            let holding = window.firstResponder().is_some_and(|responder| {
                ptr::eq(Retained::as_ptr(&responder).cast::<Terminus>(), self)
            });
            if holding {
                window.makeFirstResponder(Some(&self.ivars().gpui));
            }
        }
    }
);

impl Terminus {
    fn new(mtm: MainThreadMarker, gpui: Retained<NSView>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TerminusIvars { gpui });
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }
}

pub struct AppKitSurface {
    mtm: MainThreadMarker,
    above: Retained<NSView>,
    below: Retained<NSView>,
    terminus: Retained<NSView>,
    target: Retained<Target>,
}

impl Surface for AppKitSurface {
    type View = Retained<NSView>;
    type Sender = AnyObject;

    fn new(window: &mut Window, cx: &mut App, dispatch: Rc<Dispatch<AnyObject>>) -> Self {
        let mtm = MainThreadMarker::new().expect("gpui runs its windows on the main thread");
        let parent = gpui_view(window);
        adopt_key_path(&parent);

        let above = Container::new(mtm, parent.bounds(), false);
        above.autoresize();
        parent.addSubview(&above);

        // A sibling of gpui's view, so `frame()`: a sidebar offsets gpui's view.
        let below = Container::new(mtm, parent.frame(), false);
        below.autoresize();
        let content =
            unsafe { parent.superview() }.expect("gpui's view is always inside a content view");
        content.addSubview_positioned_relativeTo(&below, NSWindowOrderingMode::Below, None);

        let target = Target::new(mtm, dispatch, window.to_async(cx));
        let terminus = Terminus::new(mtm, parent.clone());
        above.addSubview(&terminus);

        // AppKit's own loop walks into hosted views' private subviews; `commit` writes it instead.
        if let Some(ns_window) = parent.window() {
            ns_window.setAutorecalculatesKeyViewLoop(false);
            if ns_window
                .contentView()
                .is_some_and(|view| ptr::eq(&*view, &*content))
            {
                adopt_hosted_accessibility(&content);
            }
        }

        Self {
            mtm,
            above: Retained::into_super(above),
            below: Retained::into_super(below),
            terminus: Retained::into_super(terminus),
            target,
        }
    }

    fn release(&self) {
        self.terminus.removeFromSuperview();
        self.above.removeFromSuperview();
        self.below.removeFromSuperview();
    }

    fn reader(kind: ValueKind) -> NativeRead {
        kind.reader()
    }

    fn layer(&self, layer: Layer) -> &Retained<NSView> {
        match layer {
            Layer::Above => &self.above,
            Layer::Below => &self.below,
        }
    }

    fn terminus(&self) -> &Retained<NSView> {
        &self.terminus
    }

    fn clip(&self, frame: Bounds<Pixels>) -> Retained<NSView> {
        Retained::into_super(Container::new(self.mtm, to_rect(frame), true))
    }

    fn same(a: &Retained<NSView>, b: &Retained<NSView>) -> bool {
        ptr::eq(&**a, &**b)
    }

    fn add(&self, parent: &Retained<NSView>, child: &Retained<NSView>) {
        parent.addSubview(child);
    }

    fn insert(
        &self,
        parent: &Retained<NSView>,
        child: &Retained<NSView>,
        edge: Edge,
        sibling: Option<&Retained<NSView>>,
    ) {
        let edge = match edge {
            Edge::Above => NSWindowOrderingMode::Above,
            Edge::Below => NSWindowOrderingMode::Below,
        };
        parent.addSubview_positioned_relativeTo(child, edge, sibling.map(|view| &**view));
    }

    fn remove(&self, view: &Retained<NSView>) {
        view.removeFromSuperview();
    }

    fn set_frame(&self, view: &Retained<NSView>, frame: Bounds<Pixels>) {
        view.setFrame(to_rect(frame));
    }

    fn set_hidden(&self, view: &Retained<NSView>, hidden: bool) {
        view.setHidden(hidden);
    }

    fn set_alpha(&self, view: &Retained<NSView>, alpha: f32) {
        view.setAlphaValue(alpha.into());
    }

    fn link_focus(&self, from: &Retained<NSView>, to: Option<&Retained<NSView>>) {
        // SAFETY: both views are retained by their slots or the surface on the main thread, and
        // AppKit drops the unretained link itself when either view is deallocated.
        unsafe { from.setNextKeyView(to.map(|view| &**view)) };
    }
}

pub type NativeHost = Host<AppKitSurface>;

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

    pub fn key_loop(&self) -> Vec<u64> {
        self.inspect(|surface, slots| {
            let start: &NSView = surface.terminus();
            let mut keys = Vec::new();
            let mut view = unsafe { start.nextKeyView() };
            while let Some(current) = view {
                if ptr::eq(&*current, start) || keys.len() > slots.len() {
                    break;
                }
                let Some(key) = slots.by_view(&current) else {
                    break;
                };
                keys.push(key);
                view = unsafe { current.nextKeyView() };
            }
            keys
        })
    }

    pub fn place<V: Message + AsRef<NSView> + 'static>(
        &self,
        key: u64,
        layer: Layer,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        self.place_in(key, layer, None, bounds, mask, new)
    }

    pub fn place_in<V: Message + AsRef<NSView> + 'static>(
        &self,
        key: u64,
        layer: Layer,
        parent: Option<&NSView>,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        let view = self.place_between_frames(key, layer, parent, bounds, mask, new);
        self.record(key);
        view
    }

    pub(crate) fn place_between_frames<V: Message + AsRef<NSView> + 'static>(
        &self,
        key: u64,
        layer: Layer,
        parent: Option<&NSView>,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        let parent = parent.map(Message::retain);
        self.claim(key, layer, parent.as_ref(), bounds, mask, |surface| {
            let view = new(surface.mtm, &surface.target);
            let plain = (*view).as_ref().retain();
            (view, plain)
        })
    }
}

pub type Slot<'a> = crate::core::element::Slot<'a, NativeHost>;

impl Slot<'_> {
    pub fn place<V: Message + AsRef<NSView> + 'static>(
        &self,
        layer: Layer,
        new: impl FnOnce(MainThreadMarker, &Target) -> Retained<V>,
    ) -> Retained<V> {
        self.host
            .place(self.key, layer, self.bounds, self.mask, new)
    }
}
